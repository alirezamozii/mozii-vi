//! Profiling markers (`DARNER_PIX_MARKERS=1`) and lightweight telemetry
//! counters (`tracy` feature + `DARNER_PANEL_IO=1`).
//!
//! Works out of the box with NVIDIA Nsight Graphics and Microsoft PIX without
//! external DLL dependencies: [`pix`] emits standard UTF-16 `BeginEvent` /
//! `EndEvent` markers (`UNICODE = 0`) around render pass boundaries, RT BVH
//! builds, GPU detile dispatches, and shadow sync points.
//!
//! When built with `--features tracy` (or when telemetry is queried), the
//! atomic I/O and sync counters track `pcie_upload_bytes`,
//! `pcie_readback_bytes`, `sync_wait_us`, and `draw_calls` per frame / per second.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList;
use windows::core::Interface;

/// Logical zone categories tracked under `--features tracy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum ZoneKind {
    RenderPass = 0,
    RtBvhBuild = 1,
    GpuDetile = 2,
    ShadowSync = 3,
    BarrierBatch = 4,
    Present = 5,
}

const ZONE_COUNT: usize = 6;
const ZONE_NAMES: [&str; ZONE_COUNT] = [
    "RenderPass",
    "RtBvhBuild",
    "GpuDetile",
    "ShadowSync",
    "BarrierBatch",
    "Present",
];

/// Whether UTF-16 PIX/Nsight command-list markers are enabled (`DARNER_PIX_MARKERS=1`).
#[inline]
pub(crate) fn pix_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("DARNER_PIX_MARKERS").is_some_and(|v| v == "1"))
}

/// Global lock-free telemetry counters reset/sampled per panel interval or second.
static PCIE_UPLOAD_BYTES: AtomicU64 = AtomicU64::new(0);
static PCIE_READBACK_BYTES: AtomicU64 = AtomicU64::new(0);
static SYNC_WAIT_US: AtomicU64 = AtomicU64::new(0);
static DRAW_CALLS: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "tracy")]
static ZONE_CALLS: [AtomicU64; ZONE_COUNT] = [const { AtomicU64::new(0) }; ZONE_COUNT];
#[cfg(feature = "tracy")]
static ZONE_US: [AtomicU64; ZONE_COUNT] = [const { AtomicU64::new(0) }; ZONE_COUNT];
#[cfg(feature = "tracy")]
static ZONE_MAX_US: [AtomicU64; ZONE_COUNT] = [const { AtomicU64::new(0) }; ZONE_COUNT];

/// Records PCIe upload traffic in bytes (shadow/texture/staging DMA).
#[inline]
pub(crate) fn record_pcie_upload(bytes: u64) {
    if bytes > 0 {
        PCIE_UPLOAD_BYTES.fetch_add(bytes, Relaxed);
    }
}

/// Records PCIe readback traffic in bytes (async/sync card-to-host readbacks).
#[inline]
pub(crate) fn record_pcie_readback(bytes: u64) {
    if bytes > 0 {
        PCIE_READBACK_BYTES.fetch_add(bytes, Relaxed);
    }
}

/// Records CPU/fence synchronization wait duration in microseconds.
#[inline]
pub(crate) fn record_sync_wait(us: u64) {
    if us > 0 {
        SYNC_WAIT_US.fetch_add(us, Relaxed);
    }
}

/// Records an emitted draw or dispatch command.
#[inline]
pub(crate) fn record_draw_call() {
    DRAW_CALLS.fetch_add(1, Relaxed);
}

static FRAME_DRAW_PREV: AtomicU64 = AtomicU64::new(0);

/// Returns draw calls recorded since the previous present frame query.
pub(crate) fn last_draw_calls() -> u64 {
    let total = DRAW_CALLS.load(Relaxed);
    let prev = FRAME_DRAW_PREV.swap(total, Relaxed);
    total.saturating_sub(prev)
}

/// Monotonic snapshot of raw counters for rate calculations in `host::panel`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TelemetrySnapshot {
    pub(crate) pcie_upload_bytes: u64,
    pub(crate) pcie_readback_bytes: u64,
    pub(crate) sync_wait_us: u64,
    pub(crate) draw_calls: u64,
}

/// Per-second rate metrics exposed to `host::panel`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct TelemetryRate {
    pub(crate) pcie_upload_mb_s: f64,
    pub(crate) pcie_readback_mb_s: f64,
    pub(crate) sync_wait_ms_s: f64,
    pub(crate) draw_calls_s: f64,
}

impl TelemetrySnapshot {
    /// Captures the current monotonic totals.
    pub(crate) fn now() -> Self {
        Self {
            pcie_upload_bytes: PCIE_UPLOAD_BYTES.load(Relaxed),
            pcie_readback_bytes: PCIE_READBACK_BYTES.load(Relaxed),
            sync_wait_us: SYNC_WAIT_US.load(Relaxed),
            draw_calls: DRAW_CALLS.load(Relaxed),
        }
    }

    /// Computes per-second rates relative to `before` over `elapsed_secs`.
    pub(crate) fn rate_since(self, before: Self, elapsed_secs: f64) -> TelemetryRate {
        let secs = elapsed_secs.max(1e-6);
        let delta = |now: u64, old: u64| now.saturating_sub(old) as f64;
        const MIB: f64 = (1024 * 1024) as f64;
        TelemetryRate {
            pcie_upload_mb_s: delta(self.pcie_upload_bytes, before.pcie_upload_bytes) / MIB / secs,
            pcie_readback_mb_s: delta(self.pcie_readback_bytes, before.pcie_readback_bytes) / MIB / secs,
            sync_wait_ms_s: (delta(self.sync_wait_us, before.sync_wait_us) / 1000.0) / secs,
            draw_calls_s: delta(self.draw_calls, before.draw_calls) / secs,
        }
    }
}

/// Encodes an event label into UTF-16 with NUL terminator (`UNICODE = 0`).
pub(crate) fn event_text(label: &str) -> Vec<u16> {
    label.encode_utf16().chain([0]).collect()
}

/// Scoped GPU PIX/Nsight event (`BeginEvent` / `EndEvent`) and optional `tracy` zone timer.
pub(crate) struct PixScope {
    list: Option<ID3D12GraphicsCommandList>,
    #[cfg(feature = "tracy")]
    zone: ZoneKind,
    #[cfg(feature = "tracy")]
    started: Instant,
    #[cfg(not(feature = "tracy"))]
    _unused: Option<Instant>,
}

/// Opens a scoped PIX event named `label` on `list` when `DARNER_PIX_MARKERS=1`.
#[inline]
pub(crate) fn pix(list: &impl Interface, zone: ZoneKind, label: &str) -> PixScope {
    #[cfg(not(feature = "tracy"))]
    let _ = zone;
    #[cfg(feature = "tracy")]
    let started = Instant::now();
    let list = if pix_on() {
        if let Ok(cmd) = list.cast::<ID3D12GraphicsCommandList>() {
            let text = event_text(label);
            // SAFETY: open command list; D3D12 copies the UTF-16 event string immediately.
            unsafe { cmd.BeginEvent(0, Some(text.as_ptr().cast()), (text.len() * 2) as u32) };
            Some(cmd)
        } else {
            None
        }
    } else {
        None
    };
    PixScope {
        list,
        #[cfg(feature = "tracy")]
        zone,
        #[cfg(feature = "tracy")]
        started,
        #[cfg(not(feature = "tracy"))]
        _unused: None,
    }
}

/// Opens a CPU-only scoped profiling zone (no GPU command list marker).
#[inline]
pub(crate) fn cpu_zone(zone: ZoneKind) -> PixScope {
    #[cfg(not(feature = "tracy"))]
    let _ = zone;
    PixScope {
        list: None,
        #[cfg(feature = "tracy")]
        zone,
        #[cfg(feature = "tracy")]
        started: Instant::now(),
        #[cfg(not(feature = "tracy"))]
        _unused: Some(Instant::now()),
    }
}

impl Drop for PixScope {
    fn drop(&mut self) {
        if let Some(cmd) = &self.list {
            // SAFETY: paired with `BeginEvent` on the same open command list.
            unsafe { cmd.EndEvent() };
        }
        #[cfg(feature = "tracy")]
        {
            let us = self.started.elapsed().as_micros() as u64;
            let idx = self.zone as usize;
            ZONE_CALLS[idx].fetch_add(1, Relaxed);
            ZONE_US[idx].fetch_add(us, Relaxed);
            ZONE_MAX_US[idx].fetch_max(us, Relaxed);
        }
    }
}

/// Formats accumulated `tracy` zone metrics (empty string when `tracy` feature is disabled).
pub(crate) fn zone_summary() -> String {
    #[cfg(feature = "tracy")]
    {
        let mut out = String::new();
        for (idx, name) in ZONE_NAMES.iter().enumerate() {
            let calls = ZONE_CALLS[idx].load(Relaxed);
            if calls == 0 {
                continue;
            }
            let total_us = ZONE_US[idx].load(Relaxed);
            let max_us = ZONE_MAX_US[idx].load(Relaxed);
            if !out.is_empty() {
                out.push_str(", ");
            }
            let _ = std::fmt::Write::write_fmt(
                &mut out,
                format_args!("{name}:{calls} ({:.2} ms total, max {max_us} us)", total_us as f64 / 1000.0),
            );
        }
        out
    }
    #[cfg(not(feature = "tracy"))]
    {
        let _ = (&ZONE_NAMES, ZONE_COUNT, ZoneKind::BarrierBatch, ZoneKind::Present);
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_event_text_is_nul_terminated() {
        assert_eq!(event_text("RT:BVH"), vec![b'R' as u16, b'T' as u16, b':' as u16, b'B' as u16, b'V' as u16, b'H' as u16, 0]);
        assert_eq!(event_text(""), vec![0]);
    }

    #[test]
    fn telemetry_rates_compute_per_second_deltas() {
        let before = TelemetrySnapshot {
            pcie_upload_bytes: 10 * 1024 * 1024,
            pcie_readback_bytes: 2 * 1024 * 1024,
            sync_wait_us: 5_000,
            draw_calls: 1_000,
        };
        let after = TelemetrySnapshot {
            pcie_upload_bytes: 26 * 1024 * 1024,
            pcie_readback_bytes: 4 * 1024 * 1024,
            sync_wait_us: 15_000,
            draw_calls: 2_500,
        };
        let rate = after.rate_since(before, 0.5);
        assert!((rate.pcie_upload_mb_s - 32.0).abs() < 1e-6);
        assert!((rate.pcie_readback_mb_s - 4.0).abs() < 1e-6);
        assert!((rate.sync_wait_ms_s - 20.0).abs() < 1e-6);
        assert!((rate.draw_calls_s - 3000.0).abs() < 1e-6);
    }

    #[test]
    fn atomic_counters_accumulate_safely() {
        let s0 = TelemetrySnapshot::now();
        record_pcie_upload(4096);
        record_pcie_readback(1024);
        record_sync_wait(250);
        record_draw_call();
        let _z = cpu_zone(ZoneKind::ShadowSync);
        let s1 = TelemetrySnapshot::now();
        assert!(s1.pcie_upload_bytes >= s0.pcie_upload_bytes + 4096);
        assert!(s1.pcie_readback_bytes >= s0.pcie_readback_bytes + 1024);
        assert!(s1.sync_wait_us >= s0.sync_wait_us + 250);
        assert!(s1.draw_calls >= s0.draw_calls + 1);
        let _ = zone_summary();
    }
}
