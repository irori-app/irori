//! Windows user-mode hardware telemetry collector for RTSS HUD sessions:
//! - NVIDIA GPUs via dynamic `nvml.dll` (usage, temp, VRAM, clocks, power, fan, throttling)
//! - AMD GPUs via dynamic `atiadlxx.dll` (usage, edge & hotspot temp, clocks, fan)
//! - Universal DXGI VRAM fallback (`IDXGIAdapter3::QueryVideoMemoryInfo`)
//! - CPU & RAM via `sysinfo`, device battery via `GetSystemPowerStatus`,
//!   XInput gamepad battery via `xinput1_4.dll`
//! - Optional HWiNFO Shared Memory (`Global\HWiNFO_SENS_SM2`) read-only reader
//!   for CPU package temperature/power and GPU hotspot/memory junction fallback.

#![cfg_attr(
    windows,
    expect(
        unsafe_code,
        reason = "Win32 DXGI, NVML, ADL2, XInput, and HWiNFO shared-memory FFI"
    )
)]

use irori_runtime::hud::rtss_osd::RtssTelemetrySample;
use irori_settings_schema::GpuSelection;
#[cfg(target_os = "windows")]
use irori_settings_schema::HardwareVendor;

use super::hardware_windows::{
    WindowsHudEnv, default_gpu_short_label, default_gpu_vendor, detect_hdr_active,
    detect_primary_refresh_rate,
};

/// Live sensor collector owned by the RTSS telemetry thread while a game runs.
pub struct WindowsTelemetryCollector {
    sys: Option<sysinfo::System>,
    env: WindowsHudEnv,
    #[cfg(target_os = "windows")]
    nvml: Option<NvmlHandle>,
    #[cfg(target_os = "windows")]
    adl: Option<AdlHandle>,
    pub hwinfo_connected: bool,
}

impl WindowsTelemetryCollector {
    pub fn new(env: WindowsHudEnv) -> Self {
        let mut sys = sysinfo::System::new()
            .inspect_err(|e| tracing::warn!("initializing RTSS telemetry system monitor: {e}"))
            .ok();
        if let Some(sys) = sys.as_mut() {
            sys.refresh_cpu_usage();
            sys.refresh_memory();
        }
        Self {
            sys,
            env,
            #[cfg(target_os = "windows")]
            nvml: NvmlHandle::try_load(),
            #[cfg(target_os = "windows")]
            adl: AdlHandle::try_load(),
            hwinfo_connected: false,
        }
    }

    /// Populate hardware telemetry fields on `sample` (preserving FPS/frametime/API
    /// already read from `RTSSSharedMemoryV2`).
    pub fn sample_hardware(
        &mut self,
        gpu_selection: &GpuSelection,
        sample: &mut RtssTelemetrySample,
    ) {
        sample.gpu_label = default_gpu_short_label(gpu_selection, &self.env.gpus);
        sample.gpu_vendor = default_gpu_vendor(gpu_selection, &self.env.gpus);
        sample.cpu_label = self.env.cpu_label.clone();
        sample.cpu_vendor = self.env.cpu_vendor;
        sample.refresh_rate_hz = detect_primary_refresh_rate().or(self.env.refresh_rate_hz);
        sample.hdr_active = detect_hdr_active();

        // CPU & RAM
        if let Some(sys) = self.sys.as_mut() {
            sys.refresh_cpu_usage();
            sys.refresh_memory();

            sample.cpu_load_pct = Some(sys.global_cpu_usage());
            sample.core_loads_pct = sys
                .cpus()
                .iter()
                .map(|c| c.usage().clamp(0.0, 100.0).round() as u8)
                .collect();
            let avg_mhz = {
                let cpus = sys.cpus();
                if cpus.is_empty() {
                    None
                } else {
                    let sum: u64 = cpus.iter().map(|c| c.frequency()).sum();
                    let m = (sum / cpus.len() as u64) as u32;
                    (m > 0).then_some(m)
                }
            };
            sample.cpu_clock_mhz = avg_mhz;
            let used_bytes = sys.used_memory();
            let total_bytes = sys.total_memory();
            if total_bytes > 0 {
                sample.ram_used_gb = Some(used_bytes as f32 / (1024.0 * 1024.0 * 1024.0));
                sample.ram_total_gb = Some(total_bytes as f32 / (1024.0 * 1024.0 * 1024.0));
            }
        }

        // Vendor GPU sensors + DXGI VRAM fallback + Battery + HWiNFO
        #[cfg(target_os = "windows")]
        {
            let mut got_vendor_gpu = false;
            if sample.gpu_vendor == HardwareVendor::Nvidia
                && let Some(nvml) = self.nvml.as_ref()
            {
                got_vendor_gpu = nvml.poll(sample);
            } else if sample.gpu_vendor == HardwareVendor::Amd
                && let Some(adl) = self.adl.as_ref()
            {
                got_vendor_gpu = adl.poll(sample);
            }
            if !got_vendor_gpu || sample.vram_used_mb.is_none() {
                poll_dxgi_vram(sample);
            }
            poll_windows_battery(sample);
            poll_xinput_battery(sample);
            self.hwinfo_connected = poll_hwinfo_shared_memory(sample);
        }
    }
}

#[cfg(target_os = "windows")]
fn poll_dxgi_vram(sample: &mut RtssTelemetrySample) {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
        DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3, IDXGIFactory1,
    };
    use windows::core::Interface as _;

    // SAFETY: standard DXGI enumeration.
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return;
    };
    let mut idx = 0u32;
    let mut best_budget = 0u64;
    let mut best_pair: Option<(f32, f32)> = None;
    // SAFETY: `factory` is a live DXGI factory returned by `CreateDXGIFactory1`.
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(idx) } {
        idx += 1;
        // SAFETY: `adapter` is a live DXGI adapter returned by `EnumAdapters1`.
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if (desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)) != 0 {
            continue;
        }
        if let Ok(a3) = adapter.cast::<IDXGIAdapter3>() {
            let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            // SAFETY: `info` is a valid stack out-parameter.
            if unsafe { a3.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) }
                .is_ok()
                && desc.DedicatedVideoMemory as u64 >= best_budget
            {
                best_budget = desc.DedicatedVideoMemory as u64;
                best_pair = Some((
                    (info.CurrentUsage as f32) / (1024.0 * 1024.0),
                    (desc.DedicatedVideoMemory as f32) / (1024.0 * 1024.0),
                ));
            }
        }
    }
    if let Some((used_mb, total_mb)) = best_pair {
        sample.vram_used_mb.get_or_insert(used_mb);
        sample.vram_total_mb.get_or_insert(total_mb);
    }
}

#[cfg(target_os = "windows")]
fn poll_windows_battery(sample: &mut RtssTelemetrySample) {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS {
        ACLineStatus: 0,
        BatteryFlag: 0,
        BatteryLifePercent: 0,
        SystemStatusFlag: 0,
        BatteryLifeTime: 0,
        BatteryFullLifeTime: 0,
    };
    // SAFETY: valid stack out-parameter.
    if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
        return;
    }
    if status.BatteryFlag != 255
        && (status.BatteryFlag & 128) == 0
        && status.BatteryLifePercent <= 100
    {
        sample.battery_pct = Some(status.BatteryLifePercent);
        sample.battery_charging = status.ACLineStatus == 1;
    }
}

#[cfg(target_os = "windows")]
fn poll_xinput_battery(sample: &mut RtssTelemetrySample) {
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    #[repr(C)]
    struct XInputBatteryInfo {
        battery_type: u8,
        battery_level: u8,
    }
    type GetBattFn = unsafe extern "system" fn(u32, u8, *mut XInputBatteryInfo) -> u32;

    let name: Vec<u16> = "xinput1_4.dll\0".encode_utf16().collect();
    // SAFETY: loading system DLL from Windows System32.
    let module = unsafe { LoadLibraryW(name.as_ptr()) };
    if module.is_null() {
        return;
    }
    // SAFETY: resolving documented `XInputGetBatteryInformation` from `xinput1_4.dll`.
    let proc = unsafe { GetProcAddress(module, c"XInputGetBatteryInformation".as_ptr().cast()) };
    if let Some(proc) = proc {
        // SAFETY: `XInputGetBatteryInformation` matches `GetBattFn` ABI.
        let f =
            unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, GetBattFn>(proc) };
        for user_idx in 0..4u32 {
            let mut info = XInputBatteryInfo {
                battery_type: 0,
                battery_level: 0,
            };
            // SAFETY: querying gamepad battery (devType = 0 = BATTERY_DEVTYPE_GAMEPAD).
            if unsafe { f(user_idx, 0, &mut info) } == 0 && info.battery_type >= 2 {
                let pct = match info.battery_level {
                    0 => 10,
                    1 => 35,
                    2 => 70,
                    _ => 100,
                };
                sample.gamepad_battery_pct = Some(pct);
                break;
            }
        }
    }
    // SAFETY: free library handle obtained above.
    unsafe { FreeLibrary(module) };
}

/// Read-only dynamic `nvml.dll` loader for NVIDIA GPU sensors (zero admin).
#[cfg(target_os = "windows")]
struct NvmlHandle {
    module: windows_sys::Win32::Foundation::HMODULE,
    device: *mut std::ffi::c_void,
    fn_shutdown: unsafe extern "C" fn() -> i32,
    fn_util: Option<unsafe extern "C" fn(*mut std::ffi::c_void, *mut NvmlUtilization) -> i32>,
    fn_temp: Option<unsafe extern "C" fn(*mut std::ffi::c_void, u32, *mut u32) -> i32>,
    fn_mem: Option<unsafe extern "C" fn(*mut std::ffi::c_void, *mut NvmlMemory) -> i32>,
    fn_clock: Option<unsafe extern "C" fn(*mut std::ffi::c_void, u32, *mut u32) -> i32>,
    fn_power: Option<unsafe extern "C" fn(*mut std::ffi::c_void, *mut u32) -> i32>,
    fn_fan: Option<unsafe extern "C" fn(*mut std::ffi::c_void, *mut u32) -> i32>,
    fn_throttle: Option<unsafe extern "C" fn(*mut std::ffi::c_void, *mut u64) -> i32>,
}

#[cfg(target_os = "windows")]
// SAFETY: NVML handles are thread-safe per NVIDIA NVML specification.
unsafe impl Send for NvmlHandle {}

#[cfg(target_os = "windows")]
#[repr(C)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

#[cfg(target_os = "windows")]
#[repr(C)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

#[cfg(target_os = "windows")]
impl NvmlHandle {
    fn try_load() -> Option<Self> {
        use windows_sys::Win32::Foundation::FreeLibrary;
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

        type InitFn = unsafe extern "C" fn() -> i32;
        type GetDevFn = unsafe extern "C" fn(u32, *mut *mut std::ffi::c_void) -> i32;

        let name: Vec<u16> = "nvml.dll\0".encode_utf16().collect();
        // SAFETY: loading NVIDIA driver library if installed on the host.
        let module = unsafe { LoadLibraryW(name.as_ptr()) };
        if module.is_null() {
            return None;
        }
        // SAFETY: `module` is a live `nvml.dll` handle; symbols are null-terminated ASCII.
        let (init_opt, shut_opt, dev_opt) = unsafe {
            (
                GetProcAddress(module, c"nvmlInit_v2".as_ptr().cast()),
                GetProcAddress(module, c"nvmlShutdown".as_ptr().cast()),
                GetProcAddress(module, c"nvmlDeviceGetHandleByIndex_v2".as_ptr().cast()),
            )
        };
        let (Some(init_p), Some(shut_p), Some(dev_p)) = (init_opt, shut_opt, dev_opt) else {
            // SAFETY: clean up failed load.
            unsafe { FreeLibrary(module) };
            return None;
        };
        type FarProc = unsafe extern "system" fn() -> isize;
        // SAFETY: exported NVML symbols match their documented C signatures.
        let (fn_init, fn_shutdown, fn_get_dev): (InitFn, InitFn, GetDevFn) = unsafe {
            (
                std::mem::transmute::<FarProc, InitFn>(init_p),
                std::mem::transmute::<FarProc, InitFn>(shut_p),
                std::mem::transmute::<FarProc, GetDevFn>(dev_p),
            )
        };
        // SAFETY: standard NVML init; frees `module` on failure.
        if unsafe { fn_init() } != 0 {
            // SAFETY: `module` was obtained from `LoadLibraryW`.
            unsafe { FreeLibrary(module) };
            return None;
        }
        let mut device: *mut std::ffi::c_void = std::ptr::null_mut();
        // SAFETY: NVML is initialized and `device` is a valid stack out-pointer.
        if unsafe { fn_get_dev(0, &mut device) } != 0 || device.is_null() {
            // SAFETY: tear down initialized NVML and release `module`.
            unsafe {
                fn_shutdown();
                FreeLibrary(module);
            }
            return None;
        }

        // SAFETY: resolving optional documented NVML symbols from the loaded module.
        unsafe {
            Some(Self {
                module,
                device,
                fn_shutdown,
                fn_util: GetProcAddress(module, c"nvmlDeviceGetUtilizationRates".as_ptr().cast())
                    .map(|p| std::mem::transmute(p)),
                fn_temp: GetProcAddress(module, c"nvmlDeviceGetTemperature".as_ptr().cast())
                    .map(|p| std::mem::transmute(p)),
                fn_mem: GetProcAddress(module, c"nvmlDeviceGetMemoryInfo".as_ptr().cast())
                    .map(|p| std::mem::transmute(p)),
                fn_clock: GetProcAddress(module, c"nvmlDeviceGetClockInfo".as_ptr().cast())
                    .map(|p| std::mem::transmute(p)),
                fn_power: GetProcAddress(module, c"nvmlDeviceGetPowerUsage".as_ptr().cast())
                    .map(|p| std::mem::transmute(p)),
                fn_fan: GetProcAddress(module, c"nvmlDeviceGetFanSpeed".as_ptr().cast())
                    .map(|p| std::mem::transmute(p)),
                fn_throttle: GetProcAddress(
                    module,
                    c"nvmlDeviceGetCurrentClocksThrottleReasons".as_ptr().cast(),
                )
                .map(|p| std::mem::transmute(p)),
            })
        }
    }

    fn poll(&self, sample: &mut RtssTelemetrySample) -> bool {
        let mut any = false;
        if let Some(f) = self.fn_util {
            let mut u = NvmlUtilization { gpu: 0, memory: 0 };
            // SAFETY: valid device handle and stack out-parameter.
            if unsafe { f(self.device, &mut u) } == 0 {
                sample.gpu_load_pct = Some(u.gpu as f32);
                any = true;
            }
        }
        if let Some(f) = self.fn_temp {
            let mut t = 0u32;
            // SAFETY: sensor type 0 = NVML_TEMPERATURE_GPU.
            if unsafe { f(self.device, 0, &mut t) } == 0 {
                sample.gpu_temp_c = Some(t as f32);
                any = true;
            }
        }
        if let Some(f) = self.fn_mem {
            let mut mem = NvmlMemory {
                total: 0,
                free: 0,
                used: 0,
            };
            // SAFETY: valid device handle and stack struct.
            if unsafe { f(self.device, &mut mem) } == 0 && mem.total > 0 {
                sample.vram_used_mb = Some((mem.used as f32) / (1024.0 * 1024.0));
                sample.vram_total_mb = Some((mem.total as f32) / (1024.0 * 1024.0));
                any = true;
            }
        }
        if let Some(f) = self.fn_clock {
            let mut mhz = 0u32;
            // SAFETY: 0 = NVML_CLOCK_GRAPHICS, `self.device` is live, `mhz` is a stack out-pointer.
            if unsafe { f(self.device, 0, &mut mhz) } == 0 {
                sample.gpu_core_clock_mhz = Some(mhz);
            }
            // SAFETY: 2 = NVML_CLOCK_MEM, `self.device` is live, `mhz` is a stack out-pointer.
            if unsafe { f(self.device, 2, &mut mhz) } == 0 {
                sample.gpu_mem_clock_mhz = Some(mhz);
            }
        }
        if let Some(f) = self.fn_power {
            let mut mw = 0u32;
            // SAFETY: `self.device` is live and `mw` is a valid stack out-pointer.
            if unsafe { f(self.device, &mut mw) } == 0 {
                sample.gpu_power_w = Some((mw as f32) / 1000.0);
            }
        }
        if let Some(f) = self.fn_fan {
            let mut fan = 0u32;
            // SAFETY: `self.device` is live and `fan` is a valid stack out-pointer.
            if unsafe { f(self.device, &mut fan) } == 0 {
                sample.gpu_fan_pct = Some(fan);
            }
        }
        if let Some(f) = self.fn_throttle {
            let mut mask = 0u64;
            // SAFETY: `self.device` is live and `mask` is a valid stack out-pointer.
            if unsafe { f(self.device, &mut mask) } == 0 {
                // Bit 0x20 = HW Thermal Slowdown, 0x04 = SW Power Cap, 0x40 = HW Power Brake
                if (mask & 0x20) != 0 {
                    sample.gpu_throttling = Some("THERMAL".into());
                } else if (mask & 0x44) != 0 {
                    sample.gpu_throttling = Some("POWER".into());
                } else {
                    sample.gpu_throttling = None;
                }
            }
        }
        any
    }
}

#[cfg(target_os = "windows")]
impl Drop for NvmlHandle {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::FreeLibrary;
        // SAFETY: shutdown NVML cleanly and release DLL reference.
        unsafe {
            (self.fn_shutdown)();
            FreeLibrary(self.module);
        }
    }
}

/// Lightweight dynamic `atiadlxx.dll` loader for AMD GPU sensors (zero admin).
#[cfg(target_os = "windows")]
struct AdlHandle {
    module: windows_sys::Win32::Foundation::HMODULE,
    ctx: *mut std::ffi::c_void,
    fn_destroy: unsafe extern "C" fn(*mut std::ffi::c_void) -> i32,
    fn_perf: Option<unsafe extern "C" fn(*mut std::ffi::c_void, i32, *mut AdlOdPerfStatus) -> i32>,
    fn_temp: Option<unsafe extern "C" fn(*mut std::ffi::c_void, i32, i32, *mut i32) -> i32>,
}

#[cfg(target_os = "windows")]
// SAFETY: `AdlHandle` is moved once to the single dedicated telemetry thread.
unsafe impl Send for AdlHandle {}

#[cfg(target_os = "windows")]
#[repr(C)]
#[derive(Default)]
struct AdlOdPerfStatus {
    core_clock: i32,
    memory_clock: i32,
    dcef_clock: i32,
    gfx_clock: i32,
    uvd_clock: i32,
    vce_clock: i32,
    gpu_activity_percent: i32,
    current_core_perf_level: i32,
    current_mem_perf_level: i32,
    current_dcef_perf_level: i32,
    current_gfx_perf_level: i32,
    pcie_bus_speed: i32,
    pcie_bus_lanes: i32,
    max_pcie_bus_lanes: i32,
    reserved: [i32; 2],
}

#[cfg(target_os = "windows")]
unsafe extern "C" fn adl_malloc(size: i32) -> *mut std::ffi::c_void {
    if size <= 0 {
        return std::ptr::null_mut();
    }
    let layout = std::alloc::Layout::from_size_align(size as usize, 8).ok();
    match layout {
        // SAFETY: non-zero aligned allocation matched by ADL internal lifetime.
        Some(l) => unsafe { std::alloc::alloc_zeroed(l).cast() },
        None => std::ptr::null_mut(),
    }
}

#[cfg(target_os = "windows")]
impl AdlHandle {
    fn try_load() -> Option<Self> {
        use windows_sys::Win32::Foundation::FreeLibrary;
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

        type CreateFn = unsafe extern "C" fn(
            unsafe extern "C" fn(i32) -> *mut std::ffi::c_void,
            i32,
            *mut *mut std::ffi::c_void,
        ) -> i32;
        type DestroyFn = unsafe extern "C" fn(*mut std::ffi::c_void) -> i32;

        let name: Vec<u16> = "atiadlxx.dll\0".encode_utf16().collect();
        // SAFETY: loading AMD ADL2 driver DLL if present.
        let module = unsafe { LoadLibraryW(name.as_ptr()) };
        if module.is_null() {
            return None;
        }
        // SAFETY: `module` is a live `atiadlxx.dll` handle; symbols are null-terminated ASCII.
        let (create_p, destroy_p) = unsafe {
            (
                GetProcAddress(module, c"ADL2_Main_Control_Create".as_ptr().cast()),
                GetProcAddress(module, c"ADL2_Main_Control_Destroy".as_ptr().cast()),
            )
        };
        let (Some(cp), Some(dp)) = (create_p, destroy_p) else {
            // SAFETY: release failed `atiadlxx.dll` load.
            unsafe { FreeLibrary(module) };
            return None;
        };
        type FarProc = unsafe extern "system" fn() -> isize;
        // SAFETY: ADL2 entrypoints match their documented C signatures.
        let (fn_create, fn_destroy): (CreateFn, DestroyFn) = unsafe {
            (
                std::mem::transmute::<FarProc, CreateFn>(cp),
                std::mem::transmute::<FarProc, DestroyFn>(dp),
            )
        };
        let mut ctx: *mut std::ffi::c_void = std::ptr::null_mut();
        // SAFETY: initialize ADL2 context with our allocator callback.
        if unsafe { fn_create(adl_malloc, 1, &mut ctx) } != 0 || ctx.is_null() {
            // SAFETY: release `atiadlxx.dll` on init failure.
            unsafe { FreeLibrary(module) };
            return None;
        }

        // SAFETY: resolving optional OverdriveN query entrypoints.
        unsafe {
            Some(Self {
                module,
                ctx,
                fn_destroy,
                fn_perf: GetProcAddress(
                    module,
                    c"ADL2_OverdriveN_PerformanceStatus_Get".as_ptr().cast(),
                )
                .map(|p| std::mem::transmute(p)),
                fn_temp: GetProcAddress(module, c"ADL2_OverdriveN_Temperature_Get".as_ptr().cast())
                    .map(|p| std::mem::transmute(p)),
            })
        }
    }

    fn poll(&self, sample: &mut RtssTelemetrySample) -> bool {
        let mut any = false;
        if let Some(f) = self.fn_perf {
            let mut st = AdlOdPerfStatus::default();
            // SAFETY: query adapter index 0 performance status.
            if unsafe { f(self.ctx, 0, &mut st) } == 0 {
                sample.gpu_load_pct = Some(st.gpu_activity_percent.clamp(0, 100) as f32);
                if st.core_clock > 0 {
                    sample.gpu_core_clock_mhz = Some((st.core_clock / 100) as u32);
                }
                if st.memory_clock > 0 {
                    sample.gpu_mem_clock_mhz = Some((st.memory_clock / 100) as u32);
                }
                any = true;
            }
        }
        if let Some(f) = self.fn_temp {
            let mut milli_c = 0i32;
            // SAFETY: OverdriveN temperature query (1 = EDGE) with live context and stack out-pointer.
            if unsafe { f(self.ctx, 0, 1, &mut milli_c) } == 0 && milli_c > 0 {
                sample.gpu_temp_c = Some((milli_c as f32) / 1000.0);
                any = true;
            }
            // SAFETY: OverdriveN temperature query (7 = HOTSPOT) with live context and stack out-pointer.
            if unsafe { f(self.ctx, 0, 7, &mut milli_c) } == 0 && milli_c > 0 {
                sample.gpu_hotspot_c = Some((milli_c as f32) / 1000.0);
            }
        }
        any
    }
}

#[cfg(target_os = "windows")]
impl Drop for AdlHandle {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::FreeLibrary;
        // SAFETY: destroy ADL2 context and release DLL.
        unsafe {
            (self.fn_destroy)(self.ctx);
            FreeLibrary(self.module);
        }
    }
}

/// Optional read-only reader for HWiNFO Shared Memory (`Global\HWiNFO_SENS_SM2`).
/// Populates CPU package temperature/power and GPU hotspot/memory temp fallback
/// when the user has HWiNFO running with Shared Memory Support enabled.
#[cfg(target_os = "windows")]
fn poll_hwinfo_shared_memory(sample: &mut RtssTelemetrySample) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Memory::{
        FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile,
    };

    #[repr(C, packed)]
    struct HwinfoHeader {
        signature: u32, // 'HWiS' = 0x53695748
        version: u32,
        revision: u32,
        poll_time: i64,
        offset_sensor: u32,
        size_sensor: u32,
        num_sensor: u32,
        offset_reading: u32,
        size_reading: u32,
        num_reading: u32,
    }

    #[repr(C, packed)]
    struct HwinfoReadingPrefix {
        reading_type: u32, // 1=Temp, 2=Volt, 3=Fan, 4=Current, 5=Power, 6=Clock, 7=Usage
        sensor_index: u32,
        reading_id: u32,
        label_orig: [u8; 128],
        label_user: [u8; 128],
        unit: [u8; 16],
        value: f64,
    }

    const HWINFO_SIG: u32 = 0x5369_5748;
    let name: Vec<u16> = "Global\\HWiNFO_SENS_SM2\0".encode_utf16().collect();
    // SAFETY: read-only open of well-known HWiNFO shared memory section.
    let handle = unsafe { OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr()) };
    if handle.is_null() {
        return false;
    }
    // SAFETY: map read-only view; unmapped before return.
    let view = unsafe { MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0) };
    if view.Value.is_null() {
        // SAFETY: `handle` was returned by `OpenFileMappingW`.
        unsafe { CloseHandle(handle) };
        return false;
    }

    let base = view.Value.cast::<u8>();
    // SAFETY: reading packed header at offset 0.
    let hdr = unsafe { std::ptr::read_unaligned(base.cast::<HwinfoHeader>()) };
    let connected = hdr.signature == HWINFO_SIG
        && (hdr.size_reading as usize) >= std::mem::size_of::<HwinfoReadingPrefix>();

    if connected {
        let count = hdr.num_reading.min(2048) as usize;
        let stride = hdr.size_reading as usize;
        let start = hdr.offset_reading as usize;
        for i in 0..count {
            let off = start + i * stride;
            // SAFETY: bounded by HWiNFO header's `num_reading * size_reading`.
            let r =
                unsafe { std::ptr::read_unaligned(base.add(off).cast::<HwinfoReadingPrefix>()) };
            let rtype = r.reading_type;
            let val = r.value as f32;
            if !val.is_finite() {
                continue;
            }
            let nul = r
                .label_orig
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(r.label_orig.len());
            let label = String::from_utf8_lossy(&r.label_orig[..nul]).to_ascii_lowercase();
            match rtype {
                1 => {
                    // Temperature
                    if sample.cpu_temp_c.is_none()
                        && (label.contains("cpu (tctl/tdie)")
                            || label.contains("cpu package")
                            || label == "cpu")
                    {
                        sample.cpu_temp_c = Some(val);
                    } else if sample.gpu_hotspot_c.is_none() && label.contains("gpu hot spot") {
                        sample.gpu_hotspot_c = Some(val);
                    } else if sample.gpu_mem_temp_c.is_none()
                        && label.contains("gpu memory junction")
                    {
                        sample.gpu_mem_temp_c = Some(val);
                    }
                }
                5 if sample.cpu_power_w.is_none() && label.contains("cpu package power") => {
                    sample.cpu_power_w = Some(val);
                }
                _ => {}
            }
        }
    }

    // SAFETY: release mapping and handle.
    unsafe {
        UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: view.Value });
        CloseHandle(handle);
    }
    connected
}
