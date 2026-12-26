//! Pure user-mode Win32 live telemetry sampler with persistent handles and zero subprocess spawns.
//!
//! - CPU %: `GetSystemTimes` 64-bit tick deltas.
//! - RAM: `GlobalMemoryStatusEx`.
//! - GPU % (+ Temp on NVIDIA): dynamic `nvml.dll` loaded once, falling back to a persistent
//!   PDH `\GPU Engine(*)\Utilization Percentage` query on AMD / Intel / non-NVML GPUs.

use mafius_core::telemetry::{
    aggregate_gpu_pdh_samples, compute_cpu_usage_pct, compute_ram_stats, CpuTickSample,
    LiveTelemetrySample,
};

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::ffi::{c_char, c_void, OsStr};
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::GetSystemTimes;

    const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x0000_0100;
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

    pub(super) fn nvml_load_flags(is_bare_name: bool) -> u32 {
        if is_bare_name {
            LOAD_LIBRARY_SEARCH_SYSTEM32
        } else {
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32
        }
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(
            lp_lib_file_name: *const u16,
            h_file: *mut c_void,
            dw_flags: u32,
        ) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const c_char) -> *mut c_void;
        fn FreeLibrary(h_lib_module: *mut c_void) -> i32;
    }

    #[link(name = "pdh")]
    extern "system" {
        fn PdhOpenQueryW(
            sz_data_source: *const u16,
            dw_user_data: usize,
            ph_query: *mut isize,
        ) -> u32;
        fn PdhAddEnglishCounterW(
            h_query: isize,
            sz_full_counter_path: *const u16,
            dw_user_data: usize,
            ph_counter: *mut isize,
        ) -> u32;
        fn PdhCollectQueryData(h_query: isize) -> u32;
        fn PdhGetFormattedCounterArrayW(
            h_counter: isize,
            dw_format: u32,
            lpdw_buffer_size: *mut u32,
            lpdw_item_count: *mut u32,
            item_buffer: *mut u8,
        ) -> u32;
        fn PdhCloseQuery(h_query: isize) -> u32;
    }

    const NVML_SUCCESS: i32 = 0;
    const NVML_TEMPERATURE_GPU: u32 = 0;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct NvmlUtilization {
        gpu: u32,
        memory: u32,
    }

    type NvmlInitFn = unsafe extern "C" fn() -> i32;
    type NvmlShutdownFn = unsafe extern "C" fn() -> i32;
    type NvmlGetHandleByIndexFn = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
    type NvmlGetUtilizationFn = unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> i32;
    type NvmlGetTemperatureFn = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;

    struct NvmlHandle {
        hmodule: *mut c_void,
        device: *mut c_void,
        shutdown_fn: NvmlShutdownFn,
        get_util_fn: NvmlGetUtilizationFn,
        get_temp_fn: Option<NvmlGetTemperatureFn>,
    }

    // SAFETY: `TelemetrySampler` is always accessed through a `Mutex`.
    unsafe impl Send for NvmlHandle {}

    impl Drop for NvmlHandle {
        fn drop(&mut self) {
            unsafe {
                let _ = (self.shutdown_fn)();
                if !self.hmodule.is_null() {
                    let _ = FreeLibrary(self.hmodule);
                }
            }
        }
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn try_load_nvml() -> Option<NvmlHandle> {
        let mut candidates: Vec<String> = vec!["nvml.dll".to_string()];
        if let Ok(pf) = std::env::var("ProgramFiles") {
            if !pf.trim().is_empty() {
                candidates.push(format!(r"{pf}\NVIDIA Corporation\NVSMI\nvml.dll"));
            }
        }

        let mut hmodule: *mut c_void = std::ptr::null_mut();
        for (idx, path) in candidates.iter().enumerate() {
            let wide = to_wide_null(path);
            let flags = nvml_load_flags(idx == 0);
            let h = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), flags) };
            if !h.is_null() {
                hmodule = h;
                break;
            }
        }
        if hmodule.is_null() {
            return None;
        }

        unsafe {
            let init_ptr = GetProcAddress(hmodule, c"nvmlInit_v2".as_ptr() as *const c_char);
            let shutdown_ptr = GetProcAddress(hmodule, c"nvmlShutdown".as_ptr() as *const c_char);
            let handle_ptr = GetProcAddress(
                hmodule,
                c"nvmlDeviceGetHandleByIndex_v2".as_ptr() as *const c_char,
            );
            let util_ptr = GetProcAddress(
                hmodule,
                c"nvmlDeviceGetUtilizationRates".as_ptr() as *const c_char,
            );
            let temp_ptr = GetProcAddress(
                hmodule,
                c"nvmlDeviceGetTemperature".as_ptr() as *const c_char,
            );

            if init_ptr.is_null()
                || shutdown_ptr.is_null()
                || handle_ptr.is_null()
                || util_ptr.is_null()
            {
                let _ = FreeLibrary(hmodule);
                return None;
            }

            let init_fn: NvmlInitFn = std::mem::transmute(init_ptr);
            let shutdown_fn: NvmlShutdownFn = std::mem::transmute(shutdown_ptr);
            let get_handle_fn: NvmlGetHandleByIndexFn = std::mem::transmute(handle_ptr);
            let get_util_fn: NvmlGetUtilizationFn = std::mem::transmute(util_ptr);
            let get_temp_fn: Option<NvmlGetTemperatureFn> = if temp_ptr.is_null() {
                None
            } else {
                Some(std::mem::transmute::<*mut c_void, NvmlGetTemperatureFn>(temp_ptr))
            };

            if init_fn() != NVML_SUCCESS {
                let _ = FreeLibrary(hmodule);
                return None;
            }

            let mut device: *mut c_void = std::ptr::null_mut();
            if get_handle_fn(0, &mut device) != NVML_SUCCESS || device.is_null() {
                let _ = shutdown_fn();
                let _ = FreeLibrary(hmodule);
                return None;
            }

            Some(NvmlHandle {
                hmodule,
                device,
                shutdown_fn,
                get_util_fn,
                get_temp_fn,
            })
        }
    }

    impl NvmlHandle {
        fn sample(&self) -> (Option<f32>, Option<u32>) {
            let mut util = NvmlUtilization::default();
            let usage = unsafe {
                if (self.get_util_fn)(self.device, &mut util) == NVML_SUCCESS {
                    Some((util.gpu as f32).clamp(0.0, 100.0))
                } else {
                    None
                }
            };
            let temp = self.get_temp_fn.and_then(|f| {
                let mut t: u32 = 0;
                unsafe {
                    if f(self.device, NVML_TEMPERATURE_GPU, &mut t) == NVML_SUCCESS && t < 150 {
                        Some(t)
                    } else {
                        None
                    }
                }
            });
            (usage, temp)
        }
    }

    const PDH_ERROR_SUCCESS: u32 = 0;
    const PDH_MORE_DATA: u32 = 0x8000_07D2;
    const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
    const PDH_CSTATUS_VALID_DATA: u32 = 0x0000_0000;
    const PDH_CSTATUS_NEW_DATA: u32 = 0x0000_0001;
    const MAX_PDH_BUFFER_BYTES: usize = 8 * 1024 * 1024;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct PdhFmtCounterValue {
        c_status: u32,
        double_value: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct PdhFmtCounterValueItemW {
        sz_name: *mut u16,
        fmt_value: PdhFmtCounterValue,
    }

    #[cfg(target_pointer_width = "64")]
    const _: () = {
        assert!(size_of::<PdhFmtCounterValue>() == 16);
        assert!(size_of::<PdhFmtCounterValueItemW>() == 24);
    };

    struct PdhGpuHandle {
        query: isize,
        counter: isize,
        // 8-byte aligned backing storage for PDH_FMT_COUNTERVALUE_ITEM_W arrays.
        buf: Vec<u64>,
    }

    // SAFETY: `TelemetrySampler` is always accessed through a `Mutex`.
    unsafe impl Send for PdhGpuHandle {}

    impl Drop for PdhGpuHandle {
        fn drop(&mut self) {
            if self.query != 0 {
                unsafe {
                    let _ = PdhCloseQuery(self.query);
                }
            }
        }
    }

    fn try_open_pdh_gpu() -> Option<PdhGpuHandle> {
        let mut query: isize = 0;
        let rc = unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut query) };
        if rc != PDH_ERROR_SUCCESS || query == 0 {
            return None;
        }
        let path = to_wide_null(r"\GPU Engine(*)\Utilization Percentage");
        let mut counter: isize = 0;
        let rc2 = unsafe { PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) };
        if rc2 != PDH_ERROR_SUCCESS || counter == 0 {
            unsafe {
                let _ = PdhCloseQuery(query);
            }
            return None;
        }
        // Prime initial PDH counter baseline.
        unsafe {
            let _ = PdhCollectQueryData(query);
        }
        Some(PdhGpuHandle {
            query,
            counter,
            buf: Vec::new(),
        })
    }

    unsafe fn wide_ptr_to_string(ptr: *const u16, max_chars: usize) -> String {
        if ptr.is_null() {
            return String::new();
        }
        let mut len = 0usize;
        while len < max_chars && *ptr.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }

    impl PdhGpuHandle {
        fn sample(&mut self) -> Option<f32> {
            let rc = unsafe { PdhCollectQueryData(self.query) };
            if rc != PDH_ERROR_SUCCESS {
                return None;
            }

            let mut buf_size: u32 = (self.buf.len() * size_of::<u64>()) as u32;
            let mut item_count: u32 = 0;

            for _ in 0..3 {
                let ptr = if self.buf.is_empty() {
                    std::ptr::null_mut()
                } else {
                    self.buf.as_mut_ptr() as *mut u8
                };
                let status = unsafe {
                    PdhGetFormattedCounterArrayW(
                        self.counter,
                        PDH_FMT_DOUBLE,
                        &mut buf_size,
                        &mut item_count,
                        ptr,
                    )
                };

                if status == PDH_MORE_DATA {
                    let needed = (buf_size as usize).saturating_add(4096);
                    if needed == 0 || needed > MAX_PDH_BUFFER_BYTES {
                        return None;
                    }
                    let words = needed.div_ceil(size_of::<u64>());
                    self.buf.resize(words, 0);
                    buf_size = (self.buf.len() * size_of::<u64>()) as u32;
                    continue;
                }

                if status != PDH_ERROR_SUCCESS {
                    return None;
                }

                let byte_len = self.buf.len() * size_of::<u64>();
                let item_size = size_of::<PdhFmtCounterValueItemW>();
                let max_items = byte_len / item_size;
                let count = (item_count as usize).min(max_items);
                if count == 0 {
                    return Some(0.0);
                }

                let mut entries: Vec<(String, f64)> = Vec::with_capacity(count);
                let base = self.buf.as_ptr() as *const u8;
                let buf_start = base as usize;
                let buf_end = buf_start.saturating_add(byte_len);
                for i in 0..count {
                    let item = unsafe {
                        std::ptr::read_unaligned(
                            base.add(i * item_size) as *const PdhFmtCounterValueItemW
                        )
                    };
                    if item.fmt_value.c_status != PDH_CSTATUS_VALID_DATA
                        && item.fmt_value.c_status != PDH_CSTATUS_NEW_DATA
                    {
                        continue;
                    }
                    let name_addr = item.sz_name as usize;
                    let name = if name_addr >= buf_start && name_addr < buf_end {
                        let max_chars = ((buf_end - name_addr) / size_of::<u16>()).min(512);
                        unsafe { wide_ptr_to_string(item.sz_name, max_chars) }
                    } else {
                        String::new()
                    };
                    entries.push((name, item.fmt_value.double_value));
                }

                return aggregate_gpu_pdh_samples(&entries).or(Some(0.0));
            }

            None
        }
    }

    enum GpuBackend {
        Uninitialized,
        Nvml(NvmlHandle),
        Pdh(PdhGpuHandle),
        Unavailable,
    }

    /// Persistent pure user-mode telemetry sampler held in Tauri state.
    pub struct TelemetrySampler {
        prev_cpu: Option<CpuTickSample>,
        gpu_backend: GpuBackend,
    }

    impl Default for TelemetrySampler {
        fn default() -> Self {
            Self::new()
        }
    }

    impl TelemetrySampler {
        pub fn new() -> Self {
            Self {
                prev_cpu: None,
                gpu_backend: GpuBackend::Uninitialized,
            }
        }

        fn ensure_gpu_initialized(&mut self) {
            if !matches!(self.gpu_backend, GpuBackend::Uninitialized) {
                return;
            }
            if let Some(nvml) = try_load_nvml() {
                self.gpu_backend = GpuBackend::Nvml(nvml);
            } else if let Some(pdh) = try_open_pdh_gpu() {
                self.gpu_backend = GpuBackend::Pdh(pdh);
            } else {
                self.gpu_backend = GpuBackend::Unavailable;
            }
        }

        fn sample_cpu(&mut self) -> f32 {
            let mut idle_ft = FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            };
            let mut kernel_ft = idle_ft;
            let mut user_ft = idle_ft;
            let ok = unsafe { GetSystemTimes(&mut idle_ft, &mut kernel_ft, &mut user_ft) };
            if ok == 0 {
                return 0.0;
            }
            let curr = CpuTickSample::new(
                CpuTickSample::filetime_to_u64(idle_ft.dwLowDateTime, idle_ft.dwHighDateTime),
                CpuTickSample::filetime_to_u64(kernel_ft.dwLowDateTime, kernel_ft.dwHighDateTime),
                CpuTickSample::filetime_to_u64(user_ft.dwLowDateTime, user_ft.dwHighDateTime),
            );
            let pct = compute_cpu_usage_pct(self.prev_cpu, curr);
            self.prev_cpu = Some(curr);
            pct
        }

        fn sample_ram() -> (f32, f32, f32) {
            let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
            status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
            if ok == 0 {
                return (0.0, 0.0, 0.0);
            }
            compute_ram_stats(status.ullTotalPhys, status.ullAvailPhys)
        }

        pub fn sample(&mut self) -> LiveTelemetrySample {
            self.ensure_gpu_initialized();

            let cpu_usage_pct = self.sample_cpu();
            let (ram_used_gb, ram_total_gb, ram_usage_pct) = Self::sample_ram();
            let (gpu_usage_pct, gpu_temp_c, gpu_source) = match &mut self.gpu_backend {
                GpuBackend::Nvml(nvml) => {
                    let (u, t) = nvml.sample();
                    (u, t, "nvml".to_string())
                }
                GpuBackend::Pdh(pdh) => (pdh.sample(), None, "pdh".to_string()),
                GpuBackend::Uninitialized | GpuBackend::Unavailable => {
                    (None, None, "unavailable".to_string())
                }
            };

            LiveTelemetrySample {
                cpu_usage_pct,
                gpu_usage_pct,
                gpu_temp_c,
                ram_used_gb,
                ram_total_gb,
                ram_usage_pct,
                gpu_source,
            }
        }
    }
}

#[cfg(not(windows))]
mod win_impl {
    use super::*;

    #[derive(Default)]
    pub struct TelemetrySampler;

    impl TelemetrySampler {
        pub fn new() -> Self {
            Self
        }

        pub fn sample(&mut self) -> LiveTelemetrySample {
            LiveTelemetrySample {
                cpu_usage_pct: 0.0,
                gpu_usage_pct: None,
                gpu_temp_c: None,
                ram_used_gb: 0.0,
                ram_total_gb: 0.0,
                ram_usage_pct: 0.0,
                gpu_source: "unavailable".to_string(),
            }
        }
    }
}

pub use win_impl::TelemetrySampler;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampler_delta_math_delegates_safely() {
        let s0 = CpuTickSample::new(100, 200, 50);
        let s1 = CpuTickSample::new(150, 300, 150);
        assert_eq!(compute_cpu_usage_pct(None, s0), 0.0);
        // kernel_delta=100, user_delta=100 => total=200; idle_delta=50 => busy=150 => 75%
        assert!((compute_cpu_usage_pct(Some(s0), s1) - 75.0).abs() < 1e-4);
    }

    #[cfg(windows)]
    #[test]
    fn nvml_load_flags_never_falls_back_to_unsafe_cwd_search() {
        assert_eq!(win_impl::nvml_load_flags(true), 0x0000_0800);
        assert_eq!(win_impl::nvml_load_flags(false), 0x0000_0100 | 0x0000_0800);
        assert_ne!(win_impl::nvml_load_flags(false), 0);
    }
}
