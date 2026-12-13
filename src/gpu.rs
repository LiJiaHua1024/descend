use std::ffi::c_void;
use std::mem::transmute;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use windows::core::{s, w};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

const NVML_SUCCESS: u32 = 0;
const NVML_TEMPERATURE_GPU: u32 = 0;
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpuStats {
    pub vram_used_gb: f32,
    pub vram_total_gb: f32,
    pub util_pct: u32,
    pub temp_c: u32,
}

impl GpuStats {
    pub fn format_vram(&self) -> String {
        let tot = if (self.vram_total_gb - self.vram_total_gb.round()).abs() < 0.05 {
            format!("{:.0}", self.vram_total_gb.round())
        } else {
            format!("{:.1}", self.vram_total_gb)
        };
        format!("{:.1}/{}G", self.vram_used_gb, tot)
    }
}

#[repr(C)]
#[derive(Default)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

#[repr(C)]
#[derive(Default)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

type NvmlDevice = *mut c_void;
type FnNvmlInit = unsafe extern "C" fn() -> u32;
type FnNvmlShutdown = unsafe extern "C" fn() -> u32;
type FnNvmlDeviceGetCount = unsafe extern "C" fn(*mut u32) -> u32;
type FnNvmlDeviceGetHandleByIndex = unsafe extern "C" fn(u32, *mut NvmlDevice) -> u32;
type FnNvmlDeviceGetMemoryInfo = unsafe extern "C" fn(NvmlDevice, *mut NvmlMemory) -> u32;
type FnNvmlDeviceGetUtilizationRates = unsafe extern "C" fn(NvmlDevice, *mut NvmlUtilization) -> u32;
type FnNvmlDeviceGetTemperature = unsafe extern "C" fn(NvmlDevice, u32, *mut u32) -> u32;

struct NvmlApi {
    module: HMODULE,
    shutdown: FnNvmlShutdown,
    device_get_count: FnNvmlDeviceGetCount,
    device_get_handle: FnNvmlDeviceGetHandleByIndex,
    device_get_memory: FnNvmlDeviceGetMemoryInfo,
    device_get_utilization: FnNvmlDeviceGetUtilizationRates,
    device_get_temperature: FnNvmlDeviceGetTemperature,
}

unsafe impl Send for NvmlApi {}
unsafe impl Sync for NvmlApi {}

impl NvmlApi {
    fn load() -> Option<Self> {
        unsafe {
            let module = LoadLibraryW(w!("nvml.dll"))
                .or_else(|_| LoadLibraryW(w!("C:\\Windows\\System32\\nvml.dll")))
                .ok()?;

            let init_ptr = GetProcAddress(module, s!("nvmlInit_v2"))
                .or_else(|| GetProcAddress(module, s!("nvmlInit")));
            let shutdown_ptr = GetProcAddress(module, s!("nvmlShutdown"));
            let count_ptr = GetProcAddress(module, s!("nvmlDeviceGetCount_v2"))
                .or_else(|| GetProcAddress(module, s!("nvmlDeviceGetCount")));
            let handle_ptr = GetProcAddress(module, s!("nvmlDeviceGetHandleByIndex_v2"))
                .or_else(|| GetProcAddress(module, s!("nvmlDeviceGetHandleByIndex")));
            let mem_ptr = GetProcAddress(module, s!("nvmlDeviceGetMemoryInfo"));
            let util_ptr = GetProcAddress(module, s!("nvmlDeviceGetUtilizationRates"));
            let temp_ptr = GetProcAddress(module, s!("nvmlDeviceGetTemperature"));

            let (
                Some(init_raw),
                Some(shutdown_raw),
                Some(count_raw),
                Some(handle_raw),
                Some(mem_raw),
                Some(util_raw),
                Some(temp_raw),
            ) = (
                init_ptr,
                shutdown_ptr,
                count_ptr,
                handle_ptr,
                mem_ptr,
                util_ptr,
                temp_ptr,
            )
            else {
                let _ = FreeLibrary(module);
                return None;
            };

            let init: FnNvmlInit = transmute(init_raw);
            if init() != NVML_SUCCESS {
                let _ = FreeLibrary(module);
                return None;
            }

            Some(Self {
                module,
                shutdown: transmute(shutdown_raw),
                device_get_count: transmute(count_raw),
                device_get_handle: transmute(handle_raw),
                device_get_memory: transmute(mem_raw),
                device_get_utilization: transmute(util_raw),
                device_get_temperature: transmute(temp_raw),
            })
        }
    }

    fn sample(&self) -> Option<GpuStats> {
        unsafe {
            let mut count: u32 = 0;
            if (self.device_get_count)(&mut count) != NVML_SUCCESS || count == 0 {
                return None;
            }

            let mut best: Option<(u64, GpuStats)> = None;
            for idx in 0..count {
                let mut dev: NvmlDevice = std::ptr::null_mut();
                if (self.device_get_handle)(idx, &mut dev) != NVML_SUCCESS || dev.is_null() {
                    continue;
                }
                let mut mem = NvmlMemory::default();
                if (self.device_get_memory)(dev, &mut mem) != NVML_SUCCESS || mem.total == 0 {
                    continue;
                }
                let mut util = NvmlUtilization::default();
                let util_ok = (self.device_get_utilization)(dev, &mut util) == NVML_SUCCESS;
                let mut temp: u32 = 0;
                let temp_ok =
                    (self.device_get_temperature)(dev, NVML_TEMPERATURE_GPU, &mut temp)
                        == NVML_SUCCESS;

                let used_gb = ((mem.used as f64 / GIB) * 10.0).round() as f32 / 10.0;
                let total_gb = ((mem.total as f64 / GIB) * 10.0).round() as f32 / 10.0;
                let stats = GpuStats {
                    vram_used_gb: used_gb,
                    vram_total_gb: total_gb,
                    util_pct: if util_ok { util.gpu.min(100) } else { 0 },
                    temp_c: if temp_ok { temp } else { 0 },
                };

                if best.as_ref().is_none_or(|(best_used, _)| mem.used > *best_used) {
                    best = Some((mem.used, stats));
                }
            }
            best.map(|(_, s)| s)
        }
    }
}

impl Drop for NvmlApi {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.shutdown)();
            let _ = FreeLibrary(self.module);
        }
    }
}

struct PollerState {
    enabled: bool,
    stop: bool,
    latest: Option<GpuStats>,
}

pub struct GpuPoller {
    shared: Arc<(Mutex<PollerState>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl GpuPoller {
    pub fn start(initial_enabled: bool) -> Self {
        let shared = Arc::new((
            Mutex::new(PollerState {
                enabled: initial_enabled,
                stop: false,
                latest: None,
            }),
            Condvar::new(),
        ));
        let shared_bg = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("descend-gpu".into())
            .spawn(move || {
                let Some(api) = NvmlApi::load() else {
                    return;
                };
                let (lock, cvar) = &*shared_bg;
                loop {
                    let enabled = {
                        let mut g = lock.lock().unwrap();
                        while !g.stop && !g.enabled {
                            g.latest = None;
                            g = cvar.wait(g).unwrap();
                        }
                        if g.stop {
                            break;
                        }
                        g.enabled
                    };

                    if enabled {
                        let next = api.sample();
                        let mut g = lock.lock().unwrap();
                        if g.stop {
                            break;
                        }
                        if g.enabled {
                            g.latest = next;
                        } else {
                            g.latest = None;
                        }
                        let _ = cvar.wait_timeout(g, Duration::from_millis(1500)).unwrap();
                    }
                }
            })
            .ok();

        Self { shared, worker }
    }

    pub fn set_enabled(&self, enabled: bool) {
        let (lock, cvar) = &*self.shared;
        let mut g = lock.lock().unwrap();
        g.enabled = enabled;
        if !enabled {
            g.latest = None;
        }
        cvar.notify_all();
    }

    pub fn latest(&self) -> Option<GpuStats> {
        let (lock, _) = &*self.shared;
        lock.lock().unwrap().latest
    }
}

impl Drop for GpuPoller {
    fn drop(&mut self) {
        {
            let (lock, cvar) = &*self.shared;
            let mut g = lock.lock().unwrap();
            g.stop = true;
            cvar.notify_all();
        }
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_stats_compact_formatting() {
        let s1 = GpuStats {
            vram_used_gb: 14.2,
            vram_total_gb: 24.0,
            util_pct: 96,
            temp_c: 68,
        };
        assert_eq!(s1.format_vram(), "14.2/24G");

        let s2 = GpuStats {
            vram_used_gb: 7.5,
            vram_total_gb: 11.2,
            util_pct: 52,
            temp_c: 59,
        };
        assert_eq!(s2.format_vram(), "7.5/11.2G");
    }

    #[test]
    fn nvml_probe_does_not_panic_and_reads_valid_metrics_if_present() {
        if let Some(api) = NvmlApi::load() {
            if let Some(stats) = api.sample() {
                assert!(stats.vram_total_gb > 0.0);
                assert!(stats.vram_used_gb <= stats.vram_total_gb + 0.5);
                assert!(stats.util_pct <= 100);
            }
        }
    }
}
