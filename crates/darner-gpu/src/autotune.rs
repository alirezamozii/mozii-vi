//! Autonomous self-optimizing runtime (`DARNER_AUTOTUNE`, on by default; `0`
//! disables).
//!
//! Gathers live frame-time, DXGI VRAM/shared-memory spillover, texture
//! detiling, and pipeline hotness telemetry while the title runs, adjusts
//! runtime knobs on the fly, and persists the learned per-adapter profile to
//! `<cache_dir>/autotune-profile.txt` (strictly outside the repository via
//! `darner_core::ensure_outside_repo`) so every subsequent run starts faster
//! and smoother without external scripts.
//!
//! What runs automatically (every explicit `DARNER_*` override still wins):
//! 1. **Dynamic VRAM Cliff Guardian**: watches DXGI local usage and shared
//!    system-memory spillover once a second. On `<= 10 GiB` cards it starts
//!    with protective headroom and dynamically tightens/relaxes planned budget
//!    headroom before Windows evicts active targets over PCIe, remembering the
//!    cliff-free headroom across sessions.
//! 2. **Automatic Maximum Residency**: enables `D3D12_RESIDENCY_PRIORITY_MAXIMUM`
//!    for render targets, depth buffers, alias heaps, and RT acceleration
//!    structures on cards with `<= 10 GiB` VRAM.
//! 3. **Live GPU vs CPU Texture Detiling Crossover**: defaults compute detiling
//!    on for discrete NVIDIA/AMD GPUs and dynamically falls back to CPU detiling
//!    if a card exhibits high refusal rates or slower detiling.
//! 4. **Profile-Guided Hot-Pipeline Prioritization**: tracks actual live
//!    draw/dispatch hit counts and driver compile times, persists the top 256
//!    hottest pipelines, and expedites them at `REQUESTED` priority during
//!    loading on the next run.
//! 5. **Adaptive Non-UI Hardware VRS**: smoothly applies conservative `1x2` or
//!    `2x2` shading rates only on depth-buffered 3D geometry draws when the GPU
//!    is over frame budget and the title did not set its own shading rate,
//!    never touching 2D HUD/UI passes, and returns to `1x1` when headroom
//!    recovers.
//! 6. **Automatic 16x Anisotropic Filtering**: promotes world surface samplers
//!    on live discrete GPUs to 16x AF (stepping to 8x under severe GPU stress).
//! 7. **Live RT Compaction & BLAS Budget Scaling**: increases DXR 1.1 BLAS
//!    compaction throughput and trims dynamic BLAS budgets under VRAM pressure.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

const PROFILE_FILE: &str = "autotune-profile.txt";
const PROFILE_VERSION: u32 = 1;
const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

/// PCI vendor ids.
const VENDOR_NVIDIA: u32 = 0x10DE;
const VENDOR_AMD: u32 = 0x1002;

/// Maximum hot pipelines retained in the persistent PGO profile.
const MAX_HOT_PIPELINES: usize = 256;
/// Minimum seconds between atomic profile flushes to disk.
const FLUSH_INTERVAL: Duration = Duration::from_secs(30);
/// Default 60 FPS frame budget target (ms) for adaptive GPU pressure detection.
const TARGET_FRAME_MS: f64 = 16.67;

/// D3D12 shading rate raw enum values (`D3D12_SHADING_RATE_*`).
const VRS_1X1: u32 = 0x0;
const VRS_1X2: u32 = 0x1;
const VRS_2X2: u32 = 0x5;

/// Whether autonomous self-optimization is enabled (`DARNER_AUTOTUNE=0` disables).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !cfg!(test) && std::env::var_os("DARNER_AUTOTUNE").is_none_or(|v| v != "0"))
}

/// Whether adaptive non-UI VRS is allowed (`DARNER_ADAPTIVE_VRS=0` or `DARNER_VRS=0` disables).
fn adaptive_vrs_allowed() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        on()
            && std::env::var_os("DARNER_VRS").is_none_or(|v| v != "0")
            && std::env::var_os("DARNER_ADAPTIVE_VRS").is_none_or(|v| v != "0")
    })
}

// ---------------------------------------------------------------------------
// Lock-free hot-path atomic state (single relaxed load on draw / sampler paths)
// ---------------------------------------------------------------------------

static ADAPTER_ATTACHED: AtomicBool = AtomicBool::new(false);
static VRS_SUPPORTED: AtomicBool = AtomicBool::new(false);
static SMALL_VRAM_GPU: AtomicBool = AtomicBool::new(false);
static GPU_DETILE_ACTIVE: AtomicBool = AtomicBool::new(false);
static VRAM_HEADROOM_MB: AtomicU64 = AtomicU64::new(0);
static ADAPTIVE_VRS_RATE: AtomicU32 = AtomicU32::new(VRS_1X1);
static AUTO_ANISO: AtomicU32 = AtomicU32::new(0);
static RT_COMPACTS_PER_FRAME: AtomicU32 = AtomicU32::new(64);
static RT_BLAS_CAP_MB: AtomicU64 = AtomicU64::new(0);

/// Hot pipeline keys loaded from prior sessions for O(1) lock-free-friendly lookup
/// during `pipeline::make::early_start`.
static PREWARM_HOT: OnceLock<RwLock<HashSet<String>>> = OnceLock::new();

fn prewarm_hot() -> &'static RwLock<HashSet<String>> {
    PREWARM_HOT.get_or_init(|| RwLock::new(HashSet::new()))
}

// ---------------------------------------------------------------------------
// Public hot-path queries
// ---------------------------------------------------------------------------

/// Dynamic VRAM headroom in bytes (0 when inactive or not needed).
pub(crate) fn vram_headroom_bytes() -> u64 {
    if !on() {
        return 0;
    }
    VRAM_HEADROOM_MB.load(Ordering::Relaxed) << 20
}

/// Whether `D3D12_RESIDENCY_PRIORITY_MAXIMUM` should be enabled automatically
/// when `DARNER_RESIDENCY_HIGH` is not explicitly configured.
pub(crate) fn residency_high_auto() -> bool {
    on() && SMALL_VRAM_GPU.load(Ordering::Relaxed)
}

/// Whether GPU compute texture detiling is currently preferred when
/// `DARNER_GPU_DETILE` is unset.
pub(crate) fn gpu_detile_active() -> bool {
    on() && GPU_DETILE_ACTIVE.load(Ordering::Relaxed)
}

/// Automatic anisotropic filtering level (`16`, `8`, or `0` when inactive /
/// unattached / in unit tests) when `DARNER_ANISOTROPY` is unset.
pub(crate) fn auto_anisotropy() -> u32 {
    if !on() || !ADAPTER_ATTACHED.load(Ordering::Relaxed) {
        return 0;
    }
    AUTO_ANISO.load(Ordering::Relaxed)
}

/// Current adaptive VRS shading rate (`D3D12_SHADING_RATE_*`) for eligible 3D
/// depth-buffered passes when the title did not specify a shading rate.
pub(crate) fn adaptive_vrs_rate() -> u32 {
    if !adaptive_vrs_allowed()
        || !ADAPTER_ATTACHED.load(Ordering::Relaxed)
        || !VRS_SUPPORTED.load(Ordering::Relaxed)
    {
        return VRS_1X1;
    }
    ADAPTIVE_VRS_RATE.load(Ordering::Relaxed)
}

/// Dynamic DXR 1.1 BLAS compaction dispatches per frame.
pub(crate) fn rt_compacts_per_frame() -> usize {
    if !on() {
        return 64;
    }
    (RT_COMPACTS_PER_FRAME.load(Ordering::Relaxed) as usize).clamp(32, 128)
}

/// Dynamic BLAS VRAM cap in bytes (`None` when no autotune trim is active).
pub(crate) fn rt_blas_budget_cap_bytes() -> Option<u64> {
    if !on() {
        return None;
    }
    let mb = RT_BLAS_CAP_MB.load(Ordering::Relaxed);
    (mb >= 256).then_some(mb << 20)
}

/// Whether `key` was observed as one of the hottest pipelines in earlier runs
/// and should be compiled/loaded immediately at `REQUESTED` priority.
pub(crate) fn is_hot_pipeline(key: &str) -> bool {
    if !on() {
        return false;
    }
    prewarm_hot()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .contains(key)
}

// ---------------------------------------------------------------------------
// Persistent profile model & pure closed-loop decision logic (unit-tested)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct AdapterId {
    vendor_id: u32,
    device_id: u32,
    dedicated_mb: u64,
    name: String,
}

impl AdapterId {
    fn tag(&self) -> String {
        format!("{:04x}:{:04x}:{}", self.vendor_id, self.device_id, self.dedicated_mb)
    }

    fn is_discrete_supported(&self) -> bool {
        (self.vendor_id == VENDOR_NVIDIA || self.vendor_id == VENDOR_AMD) && self.dedicated_mb >= 3500
    }

    fn is_small_vram(&self) -> bool {
        self.dedicated_mb > 0 && self.dedicated_mb <= 10_500
    }

    fn default_headroom_mb(&self) -> u64 {
        if self.dedicated_mb > 0 && self.dedicated_mb <= 6_500 {
            640
        } else if self.dedicated_mb > 0 && self.dedicated_mb <= 8_800 {
            // 8 GB laptops/desktops (e.g. RTX 4070 Laptop): DXGI local budget is
            // ~7,250-7,450 MB; keeping ~896 MB headroom holds usage around
            // ~6.25-6.45 GB, safely below the ~6.8 GB WDDM eviction cliff.
            896
        } else if self.dedicated_mb > 0 && self.dedicated_mb <= 10_500 {
            640
        } else {
            0
        }
    }
}

/// Returns the configured external cache directory (outside the repository), if set.
pub(crate) fn cache_dir() -> Option<PathBuf> {
    if let Ok(rt) = runtime().lock()
        && let Some(dir) = &rt.cache_dir
    {
        return Some(dir.clone());
    }
    std::env::var_os("DARNER_CACHE_DIR")
        .map(PathBuf::from)
        .filter(|p| darner_core::ensure_outside_repo(p).is_ok())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HotStat {
    draws: u64,
    compile_ms: u64,
}

impl HotStat {
    fn score(self) -> u64 {
        let weight = self.compile_ms.clamp(1, 5000);
        self.draws.saturating_mul(weight)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Profile {
    version: u32,
    adapter_tag: String,
    sessions: u64,
    vram_headroom_mb: u64,
    gpu_detile_preferred: bool,
    rt_blas_cap_mb: u64,
    hot_pipelines: HashMap<String, HotStat>,
}

impl Profile {
    fn fresh(adapter: &AdapterId) -> Self {
        let rt_blas_cap_mb = if adapter.dedicated_mb > 0 && adapter.dedicated_mb <= 8_800 {
            768
        } else {
            0
        };
        Self {
            version: PROFILE_VERSION,
            adapter_tag: adapter.tag(),
            sessions: 1,
            vram_headroom_mb: adapter.default_headroom_mb(),
            gpu_detile_preferred: adapter.is_discrete_supported(),
            rt_blas_cap_mb,
            hot_pipelines: HashMap::new(),
        }
    }

    fn top_hot_keys(&self, limit: usize) -> Vec<(String, HotStat)> {
        let mut items: Vec<(String, HotStat)> = self
            .hot_pipelines
            .iter()
            .filter(|(_, s)| s.draws > 0 || s.compile_ms >= 25)
            .map(|(k, &s)| (k.clone(), s))
            .collect();
        items.sort_by(|a, b| b.1.score().cmp(&a.1.score()).then_with(|| a.0.cmp(&b.0)));
        items.truncate(limit);
        items
    }

    fn encode(&self) -> String {
        let mut out = String::with_capacity(4096);
        out.push_str("# Darner autonomous runtime profile (generated outside repo)\n");
        out.push_str(&format!("version={}\n", self.version));
        out.push_str(&format!("adapter={}\n", self.adapter_tag));
        out.push_str(&format!("sessions={}\n", self.sessions));
        out.push_str(&format!("vram_headroom_mb={}\n", self.vram_headroom_mb));
        out.push_str(&format!("gpu_detile={}\n", u8::from(self.gpu_detile_preferred)));
        out.push_str(&format!("rt_blas_cap_mb={}\n", self.rt_blas_cap_mb));
        for (key, stat) in self.top_hot_keys(MAX_HOT_PIPELINES) {
            out.push_str(&format!("hot={} {} {}\n", key, stat.draws, stat.compile_ms));
        }
        out
    }

    fn decode(text: &str, expected_tag: &str) -> Option<Self> {
        let mut version = 0u32;
        let mut adapter_tag = String::new();
        let mut sessions = 0u64;
        let mut vram_headroom_mb = 0u64;
        let mut gpu_detile_preferred = true;
        let mut rt_blas_cap_mb = 0u64;
        let mut hot_pipelines = HashMap::new();

        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            match k.trim() {
                "version" => version = v.trim().parse().ok()?,
                "adapter" => adapter_tag = v.trim().to_owned(),
                "sessions" => sessions = v.trim().parse().unwrap_or(0),
                "vram_headroom_mb" => vram_headroom_mb = v.trim().parse().unwrap_or(0).min(2048),
                "gpu_detile" => gpu_detile_preferred = v.trim() != "0",
                "rt_blas_cap_mb" => rt_blas_cap_mb = v.trim().parse().unwrap_or(0).min(4096),
                "hot" => {
                    let mut parts = v.split_whitespace();
                    if let (Some(key), Some(draws), Some(compile_ms)) = (parts.next(), parts.next(), parts.next())
                        && !key.is_empty()
                        && let (Ok(draws), Ok(compile_ms)) = (draws.parse::<u64>(), compile_ms.parse::<u64>())
                        && hot_pipelines.len() < MAX_HOT_PIPELINES * 2
                    {
                        hot_pipelines.insert(key.to_owned(), HotStat { draws, compile_ms });
                    }
                }
                _ => {}
            }
        }
        if version != PROFILE_VERSION || adapter_tag != expected_tag {
            return None;
        }
        Some(Self {
            version,
            adapter_tag,
            sessions: sessions.saturating_add(1),
            vram_headroom_mb,
            gpu_detile_preferred,
            rt_blas_cap_mb,
            hot_pipelines,
        })
    }
}

/// Live per-second sample fed from `host.rs`'s 1-second frame loop.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SecondSample {
    pub(crate) frame_ms: f64,
    pub(crate) cpu_prep_ms: f64,
    pub(crate) gpu_wait_ms: f64,
    pub(crate) detile_cpu_ms: f64,
    pub(crate) detile_gpu_ms: f64,
    pub(crate) detile_made: f64,
    pub(crate) detile_refused: f64,
    /// `[local_budget, local_usage, shared_budget, shared_usage]` in bytes.
    pub(crate) vram: Option<[u64; 4]>,
}

/// Pure controller state machine, cleanly separated from global locks & disk I/O
/// so every closed-loop adaptation rule is unit-tested deterministically.
#[derive(Debug)]
struct Controller {
    adapter: AdapterId,
    profile: Profile,
    vrs_supported: bool,
    frame_ms_ema: f64,
    prev_shared_usage: u64,
    calm_vram_secs: u32,
    over_budget_secs: u32,
    under_budget_secs: u32,
    vrs_level: u8,
    detile_bad_secs: u32,
    pressure_level: u8,
    dirty: bool,
}

impl Controller {
    fn new(adapter: AdapterId, loaded: Option<Profile>, vrs_supported: bool) -> Self {
        let profile = loaded.unwrap_or_else(|| Profile::fresh(&adapter));
        Self {
            adapter,
            profile,
            vrs_supported,
            frame_ms_ema: 0.0,
            prev_shared_usage: 0,
            calm_vram_secs: 0,
            over_budget_secs: 0,
            under_budget_secs: 0,
            vrs_level: 0,
            detile_bad_secs: 0,
            pressure_level: 0,
            dirty: false,
        }
    }

    fn step(&mut self, s: SecondSample) -> bool {
        let mut changed = false;
        if s.frame_ms.is_finite() && s.frame_ms > 0.5 && s.frame_ms < 250.0 {
            self.frame_ms_ema = if self.frame_ms_ema == 0.0 {
                s.frame_ms
            } else {
                self.frame_ms_ema * 0.7 + s.frame_ms * 0.3
            };
        }

        // 1. Dynamic VRAM Cliff Guardian
        if let Some([local_budget, local_usage, _shared_budget, shared_usage]) = s.vram
            && local_budget >= 2 * GIB
        {
            let shared_delta = shared_usage.saturating_sub(self.prev_shared_usage);
            self.prev_shared_usage = shared_usage;

            let local_pct = local_usage.saturating_mul(100) / local_budget;
            let max_headroom_mb = ((local_budget * 35 / 100) >> 20).clamp(512, 2048);
            let min_headroom_mb = self.adapter.default_headroom_mb().min(max_headroom_mb);

            let spilling = (local_pct >= 88 && shared_delta >= 128 * MIB) || local_pct >= 94;
            if spilling {
                self.calm_vram_secs = 0;
                self.pressure_level = (self.pressure_level + 1).min(2);
                let next = self.profile.vram_headroom_mb.saturating_add(128).min(max_headroom_mb);
                if next != self.profile.vram_headroom_mb {
                    self.profile.vram_headroom_mb = next;
                    self.dirty = true;
                    changed = true;
                }
                if self.adapter.is_small_vram() {
                    let cur = if self.profile.rt_blas_cap_mb == 0 { 768 } else { self.profile.rt_blas_cap_mb };
                    let next_rt = cur.saturating_sub(64).max(512);
                    if next_rt != self.profile.rt_blas_cap_mb {
                        self.profile.rt_blas_cap_mb = next_rt;
                        self.dirty = true;
                        changed = true;
                    }
                }
            } else if local_pct < 80 && shared_delta < 32 * MIB {
                self.calm_vram_secs = self.calm_vram_secs.saturating_add(1);
                if self.calm_vram_secs >= 15 {
                    self.calm_vram_secs = 0;
                    self.pressure_level = self.pressure_level.saturating_sub(1);
                    if self.profile.vram_headroom_mb > min_headroom_mb {
                        self.profile.vram_headroom_mb =
                            self.profile.vram_headroom_mb.saturating_sub(64).max(min_headroom_mb);
                        self.dirty = true;
                        changed = true;
                    }
                }
            } else {
                self.calm_vram_secs = 0;
            }
        }

        // 2. Live GPU vs CPU Texture Detiling Crossover
        if self.profile.gpu_detile_preferred {
            let high_refusal = s.detile_refused >= 8.0 && s.detile_refused > s.detile_made * 2.0;
            let slow_gpu_detile = s.detile_gpu_ms > 3.5 && s.detile_gpu_ms > s.detile_cpu_ms + 2.0;
            if high_refusal || slow_gpu_detile {
                self.detile_bad_secs += 1;
                if self.detile_bad_secs >= 5 {
                    self.profile.gpu_detile_preferred = false;
                    self.detile_bad_secs = 0;
                    self.dirty = true;
                    changed = true;
                }
            } else {
                self.detile_bad_secs = 0;
            }
        }

        // 3. Adaptive Non-UI Hardware VRS Hysteresis (GPU-bound only)
        if self.vrs_supported {
            let gpu_bound = s.gpu_wait_ms > s.cpu_prep_ms + 0.5 || s.gpu_wait_ms >= 8.0;
            if self.frame_ms_ema > TARGET_FRAME_MS + 0.8 && gpu_bound {
                self.over_budget_secs = self.over_budget_secs.saturating_add(1);
                self.under_budget_secs = 0;
                let wanted = if self.frame_ms_ema > 23.0 { 2 } else { 1 };
                if self.over_budget_secs >= 3 && wanted > self.vrs_level {
                    self.vrs_level = wanted;
                    changed = true;
                }
            } else if self.frame_ms_ema > 0.0 && self.frame_ms_ema < TARGET_FRAME_MS - 2.2 {
                self.under_budget_secs = self.under_budget_secs.saturating_add(1);
                self.over_budget_secs = 0;
                if self.under_budget_secs >= 5 && self.vrs_level > 0 {
                    self.vrs_level -= 1;
                    self.under_budget_secs = 0;
                    changed = true;
                }
            } else {
                self.over_budget_secs = 0;
                self.under_budget_secs = 0;
            }
        } else if self.vrs_level != 0 {
            self.vrs_level = 0;
            changed = true;
        }

        changed
    }

    fn vrs_rate(&self) -> u32 {
        if !self.vrs_supported {
            return VRS_1X1;
        }
        match self.vrs_level {
            0 => VRS_1X1,
            1 => VRS_1X2,
            _ => VRS_2X2,
        }
    }

    fn auto_anisotropy(&self) -> u32 {
        if !self.adapter.is_discrete_supported() {
            return 0;
        }
        if self.vrs_level >= 2 { 8 } else { 16 }
    }

    fn rt_compacts_per_frame(&self) -> u32 {
        match self.pressure_level {
            0 => 64,
            1 => 96,
            _ => 128,
        }
    }
}

// ---------------------------------------------------------------------------
// Global runtime state & safe disk persistence
// ---------------------------------------------------------------------------

struct Runtime {
    cache_dir: Option<PathBuf>,
    controller: Option<Controller>,
    last_flush: Instant,
    last_log: Instant,
}

impl Default for Runtime {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            cache_dir: None,
            controller: None,
            last_flush: now,
            last_log: now,
        }
    }
}

fn runtime() -> &'static Mutex<Runtime> {
    static RT: OnceLock<Mutex<Runtime>> = OnceLock::new();
    RT.get_or_init(|| Mutex::new(Runtime::default()))
}

fn sync_atomics(ctrl: &Controller) {
    SMALL_VRAM_GPU.store(ctrl.adapter.is_small_vram(), Ordering::Relaxed);
    GPU_DETILE_ACTIVE.store(ctrl.profile.gpu_detile_preferred, Ordering::Relaxed);
    VRAM_HEADROOM_MB.store(ctrl.profile.vram_headroom_mb, Ordering::Relaxed);
    ADAPTIVE_VRS_RATE.store(ctrl.vrs_rate(), Ordering::Relaxed);
    AUTO_ANISO.store(ctrl.auto_anisotropy(), Ordering::Relaxed);
    RT_COMPACTS_PER_FRAME.store(ctrl.rt_compacts_per_frame(), Ordering::Relaxed);
    RT_BLAS_CAP_MB.store(ctrl.profile.rt_blas_cap_mb, Ordering::Relaxed);
}

fn profile_path(cache_dir: &Path) -> Option<PathBuf> {
    let base = cache_dir.parent().unwrap_or(cache_dir);
    let path = base.join(PROFILE_FILE);
    if darner_core::ensure_outside_repo(&path).is_err() {
        return None;
    }
    Some(path)
}

fn load_profile(cache_dir: &Path, adapter: &AdapterId) -> Option<Profile> {
    let path = profile_path(cache_dir)?;
    let text = std::fs::read_to_string(&path).ok()?;
    Profile::decode(&text, &adapter.tag())
}

fn save_profile(cache_dir: &Path, profile: &Profile) -> bool {
    let Some(path) = profile_path(cache_dir) else {
        return false;
    };
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    if std::fs::write(&tmp, profile.encode().as_bytes()).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    if std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    true
}

fn hydrate_prewarm_set(profile: &Profile) {
    let mut set = prewarm_hot().write().unwrap_or_else(|e| e.into_inner());
    set.clear();
    for (key, _) in profile.top_hot_keys(MAX_HOT_PIPELINES) {
        set.insert(key);
    }
}

/// Registers the external cache directory (called from `shader_cache` /
/// `pipeline::library` at startup). If an adapter is already attached, loads
/// the persisted profile immediately.
pub(crate) fn use_cache_dir(dir: PathBuf) {
    if !on() {
        return;
    }
    let mut rt = runtime().lock().unwrap_or_else(|e| e.into_inner());
    if rt.cache_dir.is_some() {
        return;
    }
    rt.cache_dir = Some(dir.clone());
    if let Some(ctrl) = rt.controller.as_mut()
        && let Some(loaded) = load_profile(&dir, &ctrl.adapter)
    {
        hydrate_prewarm_set(&loaded);
        ctrl.profile = loaded;
        sync_atomics(ctrl);
        tracing::info!(
            adapter = %ctrl.adapter.name,
            sessions = ctrl.profile.sessions,
            vram_headroom_mb = ctrl.profile.vram_headroom_mb,
            gpu_detile = ctrl.profile.gpu_detile_preferred,
            hot_pipelines = ctrl.profile.hot_pipelines.len(),
            "autotune: loaded persistent profile"
        );
    }
}

/// Attaches the active host D3D12 adapter and activates learned / hardware-aware
/// defaults immediately.
pub(crate) fn attach_adapter(
    vendor_id: u32,
    device_id: u32,
    dedicated_bytes: u64,
    vrs_tier: u32,
    name: &str,
) {
    if !on() {
        return;
    }
    let vrs_supported = vrs_tier > 0;
    let adapter = AdapterId {
        vendor_id,
        device_id,
        dedicated_mb: dedicated_bytes >> 20,
        name: name.to_owned(),
    };
    let mut rt = runtime().lock().unwrap_or_else(|e| e.into_inner());
    let loaded = rt.cache_dir.as_deref().and_then(|dir| load_profile(dir, &adapter));
    let had_profile = loaded.is_some();
    let ctrl = Controller::new(adapter, loaded, vrs_supported);
    hydrate_prewarm_set(&ctrl.profile);
    sync_atomics(&ctrl);
    VRS_SUPPORTED.store(vrs_supported, Ordering::Relaxed);
    ADAPTER_ATTACHED.store(true, Ordering::Relaxed);
    tracing::info!(
        adapter = %ctrl.adapter.name,
        dedicated_mb = ctrl.adapter.dedicated_mb,
        vrs_tier,
        loaded = had_profile,
        sessions = ctrl.profile.sessions,
        vram_headroom_mb = ctrl.profile.vram_headroom_mb,
        residency_high = ctrl.adapter.is_small_vram(),
        gpu_detile = ctrl.profile.gpu_detile_preferred,
        anisotropy = ctrl.auto_anisotropy(),
        hot_pipelines = ctrl.profile.hot_pipelines.len(),
        "autotune: active (DARNER_AUTOTUNE=0 disables)"
    );
    rt.controller = Some(ctrl);
}

/// Records a pipeline's compile time in milliseconds for PGO hot-pipeline ranking.
pub(crate) fn note_pipeline_compile(key: &str, compile_ms: u64) {
    if !on() || compile_ms < 10 {
        return;
    }
    let mut rt = runtime().lock().unwrap_or_else(|e| e.into_inner());
    let Some(ctrl) = rt.controller.as_mut() else {
        return;
    };
    let entry = ctrl.profile.hot_pipelines.entry(key.to_owned()).or_default();
    if compile_ms > entry.compile_ms {
        entry.compile_ms = compile_ms;
        ctrl.dirty = true;
    }
}

/// Records sampled live draws/dispatches for `key` so the most frequently used
/// shaders are automatically pre-warmed first on future runs.
pub(crate) fn note_pipeline_use(key: &str, draws: u64) {
    if !on() || draws == 0 {
        return;
    }
    let mut rt = runtime().lock().unwrap_or_else(|e| e.into_inner());
    let Some(ctrl) = rt.controller.as_mut() else {
        return;
    };
    let entry = ctrl.profile.hot_pipelines.entry(key.to_owned()).or_default();
    if draws > entry.draws {
        entry.draws = draws;
        ctrl.dirty = true;
    }
    if ctrl.profile.hot_pipelines.len() > MAX_HOT_PIPELINES * 4 {
        let kept: HashMap<String, HotStat> = ctrl.profile.top_hot_keys(MAX_HOT_PIPELINES).into_iter().collect();
        ctrl.profile.hot_pipelines = kept;
    }
}

/// Feeds one second of live engine telemetry into the autonomous controller and
/// periodically persists improvements to `<cache_dir>/autotune-profile.txt`.
pub(crate) fn observe_second(sample: SecondSample) {
    if !on() {
        return;
    }
    let mut rt = runtime().lock().unwrap_or_else(|e| e.into_inner());
    let Some(ctrl) = rt.controller.as_mut() else {
        return;
    };
    let changed = ctrl.step(sample);
    sync_atomics(ctrl);
    let now = Instant::now();
    if changed || now.duration_since(rt.last_log) >= Duration::from_secs(30) {
        rt.last_log = now;
        tracing::info!(
            frame_ms_ema = format_args!("{:.1}", ctrl.frame_ms_ema),
            vram_headroom_mb = ctrl.profile.vram_headroom_mb,
            gpu_detile = ctrl.profile.gpu_detile_preferred,
            vrs_rate = ctrl.vrs_rate(),
            anisotropy = ctrl.auto_anisotropy(),
            rt_compacts = ctrl.rt_compacts_per_frame(),
            hot_pipelines = ctrl.profile.hot_pipelines.len(),
            "autotune: live state"
        );
    }
    if ctrl.dirty && (changed || now.duration_since(rt.last_flush) >= FLUSH_INTERVAL) {
        let snapshot = ctrl.profile.clone();
        let dir = rt.cache_dir.clone();
        if let Some(dir) = dir
            && save_profile(&dir, &snapshot)
        {
            ctrl.dirty = false;
            rt.last_flush = now;
        }
    }
}

/// Persists any pending PGO / VRAM profile updates immediately on shutdown.
pub(crate) fn flush() {
    if !on() {
        return;
    }
    let mut rt = runtime().lock().unwrap_or_else(|e| e.into_inner());
    let dir = rt.cache_dir.clone();
    let Some(dir) = dir else {
        return;
    };
    let Some(ctrl) = rt.controller.as_mut() else {
        return;
    };
    if ctrl.dirty && save_profile(&dir, &ctrl.profile) {
        ctrl.dirty = false;
        rt.last_flush = Instant::now();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rtx_4070_laptop() -> AdapterId {
        AdapterId {
            vendor_id: VENDOR_NVIDIA,
            device_id: 0x2860,
            dedicated_mb: 7957,
            name: "NVIDIA GeForce RTX 4070 Laptop GPU".into(),
        }
    }

    #[test]
    fn profile_round_trips_and_ranks_hot_pipelines() {
        let adapter = rtx_4070_laptop();
        let mut p = Profile::fresh(&adapter);
        assert_eq!(p.vram_headroom_mb, 896);
        assert!(p.gpu_detile_preferred);
        assert_eq!(p.rt_blas_cap_mb, 768);
        p.hot_pipelines.insert("cold".into(), HotStat { draws: 4, compile_ms: 5 });
        p.hot_pipelines.insert("hot_rt".into(), HotStat { draws: 500, compile_ms: 800 });
        p.hot_pipelines.insert("hot_geo".into(), HotStat { draws: 2000, compile_ms: 50 });

        let encoded = p.encode();
        let decoded = Profile::decode(&encoded, &adapter.tag()).expect("matching adapter decodes");
        assert_eq!(decoded.sessions, 2);
        assert_eq!(decoded.vram_headroom_mb, 896);
        assert!(decoded.gpu_detile_preferred);
        let top = decoded.top_hot_keys(2);
        assert_eq!(top[0].0, "hot_rt");
        assert_eq!(top[1].0, "hot_geo");

        // Another GPU never inherits a mismatched profile.
        assert!(Profile::decode(&encoded, "1002:744c:16384").is_none());
    }

    #[test]
    fn vram_cliff_guardian_tightens_on_spill_and_relaxes_when_calm() {
        let adapter = rtx_4070_laptop();
        let mut c = Controller::new(adapter, None, true);
        let start = c.profile.vram_headroom_mb;
        let local_budget = 7300 * MIB;
        // Local usage high + shared usage jumps by 256 MB -> immediately tightens headroom.
        assert!(c.step(SecondSample {
            frame_ms: 18.0,
            vram: Some([local_budget, 6600 * MIB, 8192 * MIB, 300 * MIB]),
            ..Default::default()
        }));
        assert_eq!(c.profile.vram_headroom_mb, start + 128);
        assert_eq!(c.rt_compacts_per_frame(), 96);
        assert_eq!(c.profile.rt_blas_cap_mb, 704);

        // 15 calm seconds below 80% local usage relax headroom back down by 64 MiB.
        for _ in 0..15 {
            c.step(SecondSample {
                frame_ms: 14.0,
                vram: Some([local_budget, 5000 * MIB, 8192 * MIB, 300 * MIB]),
                ..Default::default()
            });
        }
        assert_eq!(c.profile.vram_headroom_mb, start + 64);
    }

    #[test]
    fn adaptive_vrs_engages_when_gpu_bound_and_recovers_when_fast() {
        let mut c = Controller::new(rtx_4070_laptop(), None, true);
        assert_eq!(c.vrs_rate(), VRS_1X1);
        assert_eq!(c.auto_anisotropy(), 16);
        // 3 consecutive GPU-bound seconds at 26 ms engage 2x2 VRS and step AF to 8x.
        for _ in 0..3 {
            c.step(SecondSample {
                frame_ms: 26.0,
                cpu_prep_ms: 4.0,
                gpu_wait_ms: 18.0,
                ..Default::default()
            });
        }
        assert_eq!(c.vrs_rate(), VRS_2X2);
        assert_eq!(c.auto_anisotropy(), 8);

        // Fast frames (< 14.5 ms) step smoothly back down to 1x2 and then 1x1.
        for _ in 0..20 {
            c.step(SecondSample {
                frame_ms: 12.0,
                cpu_prep_ms: 4.0,
                gpu_wait_ms: 6.0,
                ..Default::default()
            });
        }
        assert_eq!(c.vrs_rate(), VRS_1X1);
        assert_eq!(c.auto_anisotropy(), 16);

        // Non-VRS adapters stay at 1x1 even under sustained GPU pressure.
        let mut no_vrs = Controller::new(rtx_4070_laptop(), None, false);
        for _ in 0..5 {
            no_vrs.step(SecondSample {
                frame_ms: 26.0,
                cpu_prep_ms: 4.0,
                gpu_wait_ms: 18.0,
                ..Default::default()
            });
        }
        assert_eq!(no_vrs.vrs_rate(), VRS_1X1);
    }

    #[test]
    fn gpu_detile_falls_back_on_sustained_refusals() {
        let mut c = Controller::new(rtx_4070_laptop(), None, true);
        assert!(c.profile.gpu_detile_preferred);
        for _ in 0..5 {
            c.step(SecondSample {
                frame_ms: 16.0,
                detile_made: 2.0,
                detile_refused: 16.0,
                ..Default::default()
            });
        }
        assert!(!c.profile.gpu_detile_preferred);
    }
}
