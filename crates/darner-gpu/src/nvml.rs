//! Dynamic NVIDIA NVML hardware telemetry (`nvml.dll`), live Dynamic Resolution
//! Scaling (`DARNER_DRS=1`), and optional NaN firewall (`DARNER_NAN_FIREWALL=1`).
//!
//! `nvml.dll` is loaded opportunistically at runtime via `LoadLibraryExW` +
//! `GetProcAddress` — zero link-time dependencies, zero external crates, and
//! clean `None` fallback on AMD/Intel GPUs or systems without NVML installed.

#[cfg(windows)]
use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

/// Live NVML telemetry sample rendered in the F3 panel when NVML is available.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct NvmlSample {
    /// Board power draw in watts.
    pub watts: f32,
    /// Graphics SM clock in MHz.
    pub core_mhz: u32,
    /// GDDR memory clock in MHz.
    pub mem_mhz: u32,
    /// GPU die temperature in degrees Celsius.
    pub temp_c: u32,
    /// PCIe transmit throughput in MB/s (GPU -> Host).
    pub pcie_tx_mb_s: f32,
    /// PCIe receive throughput in MB/s (Host -> GPU).
    pub pcie_rx_mb_s: f32,
}

impl NvmlSample {
    /// Compact single-line HUD summary fitting inside the F3 40-column box.
    pub(crate) fn format_hud_line(&self, hot_pso_pct: Option<f32>) -> String {
        match hot_pso_pct {
            Some(pct) => format!(
                "{:.0}W {}MHZ {}C  PSO {:.0}%",
                self.watts, self.core_mhz, self.temp_c, pct.clamp(0.0, 100.0)
            ),
            None => format!(
                "{:.0}W {}/{}MHZ {}C",
                self.watts, self.core_mhz, self.mem_mhz, self.temp_c
            ),
        }
    }
}

/// `DARNER_NAN_FIREWALL=1`: enables NaN/Inf sanitization guards on post-process
/// and HDR luminance passes so corrupted console float values cannot bloom into
/// black-screen artifacts.
pub(crate) fn nan_firewall_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("DARNER_NAN_FIREWALL").is_some_and(|v| v == "1"))
}

/// Live DRS (Dynamic Resolution Scaling) state: `DARNER_DRS=1` enables it at
/// start and F1/F3 can toggle it live without restarting.
static DRS_ENABLED: AtomicBool = AtomicBool::new(false);
static DRS_INIT: OnceLock<()> = OnceLock::new();
static DRS_SCALE_PCT: AtomicU32 = AtomicU32::new(100);

pub(crate) fn drs_enabled() -> bool {
    DRS_INIT.get_or_init(|| {
        let on = std::env::var_os("DARNER_DRS").is_some_and(|v| v == "1");
        DRS_ENABLED.store(on, Ordering::Relaxed);
    });
    DRS_ENABLED.load(Ordering::Relaxed)
}

#[allow(dead_code)]
pub(crate) fn set_drs_enabled(on: bool) {
    let _ = DRS_INIT.set(());
    DRS_ENABLED.store(on, Ordering::Relaxed);
    if !on {
        DRS_SCALE_PCT.store(100, Ordering::Relaxed);
    }
}

#[allow(dead_code)]
pub(crate) fn drs_scale_pct() -> u32 {
    DRS_SCALE_PCT.load(Ordering::Relaxed).clamp(92, 100)
}

/// Feeds one measured GPU frame time in milliseconds into the live global DRS
/// controller when `DARNER_DRS=1` is active, returning the active scale percentage.
pub(crate) fn step_drs(gpu_ms: f32) -> u32 {
    static CTRL: OnceLock<Mutex<DrsController>> = OnceLock::new();
    if !drs_enabled() {
        return 100;
    }
    let ctrl = CTRL.get_or_init(|| Mutex::new(DrsController::default()));
    let mut guard = ctrl.lock().unwrap_or_else(|e| e.into_inner());
    guard.update(gpu_ms)
}

/// Pure hysteresis controller for 92%–100% Dynamic Resolution Scaling targeting
/// `16.4 ms` (60 FPS with 0.26 ms headroom for Ada laptop power fluctuations).
#[derive(Clone, Debug)]
pub(crate) struct DrsController {
    target_ms: f32,
    min_pct: u32,
    max_pct: u32,
    scale_pct: u32,
    over_streak: u32,
    under_streak: u32,
}

impl Default for DrsController {
    fn default() -> Self {
        Self::new(16.4, 92, 100)
    }
}

impl DrsController {
    pub(crate) const fn new(target_ms: f32, min_pct: u32, max_pct: u32) -> Self {
        Self {
            target_ms,
            min_pct,
            max_pct,
            scale_pct: max_pct,
            over_streak: 0,
            under_streak: 0,
        }
    }

    /// Feeds one smoothed GPU frame time in ms and returns the updated scale
    /// percentage in `[min_pct, max_pct]`.
    pub(crate) fn update(&mut self, gpu_ms: f32) -> u32 {
        if !gpu_ms.is_finite() || gpu_ms <= 0.0 {
            return self.scale_pct;
        }
        if gpu_ms > self.target_ms {
            self.over_streak = self.over_streak.saturating_add(1);
            self.under_streak = 0;
            if self.over_streak >= 2 && self.scale_pct > self.min_pct {
                self.scale_pct = self.scale_pct.saturating_sub(2).max(self.min_pct);
                self.over_streak = 0;
            }
        } else if gpu_ms < self.target_ms * 0.88 {
            self.under_streak = self.under_streak.saturating_add(1);
            self.over_streak = 0;
            if self.under_streak >= 6 && self.scale_pct < self.max_pct {
                self.scale_pct = (self.scale_pct + 1).min(self.max_pct);
                self.under_streak = 0;
            }
        } else {
            self.over_streak = 0;
            self.under_streak = 0;
        }
        DRS_SCALE_PCT.store(self.scale_pct, Ordering::Relaxed);
        self.scale_pct
    }

    pub(crate) const fn scale_pct(&self) -> u32 {
        self.scale_pct
    }
}

/// Dynamic NVML library bindings loaded from `nvml.dll` at runtime.
#[cfg(windows)]
struct NvmlApi {
    device: *mut c_void,
    get_power_usage: unsafe extern "C" fn(*mut c_void, *mut u32) -> i32,
    get_clock_info: unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32,
    get_temperature: unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32,
    get_pcie_throughput: Option<unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32>,
}

// SAFETY: NVML device handles and C function pointers are thread-safe to query.
#[cfg(windows)]
unsafe impl Send for NvmlApi {}
// SAFETY: as above.
#[cfg(windows)]
unsafe impl Sync for NvmlApi {}

#[cfg(windows)]
fn load_nvml() -> Option<NvmlApi> {
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    let name: Vec<u16> = "nvml.dll\0".encode_utf16().collect();
    // SAFETY: NUL-terminated system DLL name; System32 search avoids DLL planting.
    let module = unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if module.is_null() {
        return None;
    }
    let sym = |n: &CStr| -> Option<*const c_void> {
        // SAFETY: live module handle and NUL-terminated symbol name.
        let p = unsafe { GetProcAddress(module, n.as_ptr().cast()) };
        p.map(|f| f as *const c_void)
    };
    let init_fn: unsafe extern "C" fn() -> i32 =
        // SAFETY: matches NVML C ABI `nvmlReturn_t nvmlInit_v2(void)`.
        unsafe { std::mem::transmute(sym(c"nvmlInit_v2")?) };
    let get_dev: unsafe extern "C" fn(u32, *mut *mut c_void) -> i32 =
        // SAFETY: matches NVML C ABI `nvmlDeviceGetHandleByIndex_v2`.
        unsafe { std::mem::transmute(sym(c"nvmlDeviceGetHandleByIndex_v2")?) };
    let get_power_usage: unsafe extern "C" fn(*mut c_void, *mut u32) -> i32 =
        // SAFETY: matches NVML C ABI `nvmlDeviceGetPowerUsage`.
        unsafe { std::mem::transmute(sym(c"nvmlDeviceGetPowerUsage")?) };
    let get_clock_info: unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32 =
        // SAFETY: matches NVML C ABI `nvmlDeviceGetClockInfo`.
        unsafe { std::mem::transmute(sym(c"nvmlDeviceGetClockInfo")?) };
    let get_temperature: unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32 =
        // SAFETY: matches NVML C ABI `nvmlDeviceGetTemperature`.
        unsafe { std::mem::transmute(sym(c"nvmlDeviceGetTemperature")?) };
    let get_pcie_throughput: Option<unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32> =
        // SAFETY: matches NVML C ABI `nvmlDeviceGetPcieThroughput`.
        sym(c"nvmlDeviceGetPcieThroughput").map(|p| unsafe { std::mem::transmute(p) });

    // SAFETY: calls initialized NVML functions with valid out pointers.
    unsafe {
        if init_fn() != 0 {
            return None;
        }
        let mut device = std::ptr::null_mut();
        if get_dev(0, &mut device) != 0 || device.is_null() {
            return None;
        }
        Some(NvmlApi {
            device,
            get_power_usage,
            get_clock_info,
            get_temperature,
            get_pcie_throughput,
        })
    }
}

/// Samples live NVIDIA GPU power, clocks, temperature, and PCIe throughput.
/// Returns `None` cleanly on non-NVIDIA hardware or when `nvml.dll` is absent.
pub(crate) fn sample() -> Option<NvmlSample> {
    #[cfg(windows)]
    {
        static API: OnceLock<Option<NvmlApi>> = OnceLock::new();
        let api = API.get_or_init(load_nvml).as_ref()?;
        const NVML_CLOCK_GRAPHICS: u32 = 0;
        const NVML_CLOCK_MEM: u32 = 2;
        const NVML_TEMPERATURE_GPU: u32 = 0;
        const NVML_PCIE_UTIL_TX_BYTES: u32 = 0;
        const NVML_PCIE_UTIL_RX_BYTES: u32 = 1;
        let (mut mw, mut core_mhz, mut mem_mhz, mut temp_c) = (0u32, 0u32, 0u32, 0u32);
        let (mut tx_kb, mut rx_kb) = (0u32, 0u32);
        // SAFETY: valid NVML device handle and writable local out pointers.
        unsafe {
            let _ = (api.get_power_usage)(api.device, &mut mw);
            let _ = (api.get_clock_info)(api.device, NVML_CLOCK_GRAPHICS, &mut core_mhz);
            let _ = (api.get_clock_info)(api.device, NVML_CLOCK_MEM, &mut mem_mhz);
            let _ = (api.get_temperature)(api.device, NVML_TEMPERATURE_GPU, &mut temp_c);
            if let Some(pcie) = api.get_pcie_throughput {
                let _ = pcie(api.device, NVML_PCIE_UTIL_TX_BYTES, &mut tx_kb);
                let _ = pcie(api.device, NVML_PCIE_UTIL_RX_BYTES, &mut rx_kb);
            }
        }
        Some(NvmlSample {
            watts: mw as f32 / 1000.0,
            core_mhz,
            mem_mhz,
            temp_c,
            pcie_tx_mb_s: tx_kb as f32 / 1024.0,
            pcie_rx_mb_s: rx_kb as f32 / 1024.0,
        })
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drs_controller_steps_down_under_load_and_recovers_with_hysteresis() {
        let mut drs = DrsController::new(16.4, 92, 100);
        assert_eq!(drs.scale_pct(), 100);
        // Single spike does not thrash scale.
        assert_eq!(drs.update(18.0), 100);
        // Sustained > 16.4 ms drops by 2% per 2-frame streak down to 92%.
        assert_eq!(drs.update(18.0), 98);
        for _ in 0..10 {
            drs.update(19.0);
        }
        assert_eq!(drs.scale_pct(), 92);
        // Sustained headroom (< 88% of 16.4 ms) steps back up gently.
        for _ in 0..6 {
            drs.update(13.0);
        }
        assert_eq!(drs.scale_pct(), 93);
    }

    #[test]
    fn nvml_hud_line_fits_within_panel_40_columns() {
        let s = NvmlSample {
            watts: 112.4,
            core_mhz: 2490,
            mem_mhz: 8001,
            temp_c: 74,
            pcie_tx_mb_s: 12.0,
            pcie_rx_mb_s: 450.0,
        };
        let line1 = s.format_hud_line(Some(98.4));
        let line2 = s.format_hud_line(None);
        assert!(line1.len() <= 40, "line1 too wide: {line1}");
        assert!(line2.len() <= 40, "line2 too wide: {line2}");
        assert!(line1.contains("112W") && line1.contains("PSO 98%"));
    }
}
