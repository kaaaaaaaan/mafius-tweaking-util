//! Windows collectors for the Drivers & Firmware tab: service probe, HID `bcdDevice`,
//! DriverStore size scan and the safe `ShellExecuteW` URL opener.
//!
//! All parsing/evaluation lives in `mafius_core::drivers` (pure + unit-tested); this module only
//! gathers raw facts through locale-independent Win32/registry/filesystem APIs.

use mafius_core::drivers::{
    analyze_driver_store, build_peripheral_rows, classify_gpu_package_dir, collect_audio_drivers,
    collect_nic_drivers, detect_active_adapter, evaluate_bios, evaluate_chipset,
    evaluate_gpu_driver, filetime_to_iso_date, find_amd_chipset_software_with_path,
    find_intel_mei_driver, find_newest_amd_chipset_driver_date, parse_driver_date, parse_vid_pid,
    read_cpu_vendor, validate_external_url, CpuVendor, DriverStoreBloat, DriversFirmwareState,
    HealthStatus, PeripheralInput, ServiceProbe, AMD_3D_VCACHE_SERVICE,
    AMD_3D_VCACHE_SERVICE_REG_PATH,
};
use mafius_core::store::{SystemStore, WindowsSystemStore};
use mafius_core::tweaks::irq::PeripheralKind;
use mafius_core::tweaks::network::read_nic_state;
use mafius_core::types::RegHive;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Collects the full read-only Drivers & Firmware state in parallel across scoped threads.
pub fn collect_drivers_firmware_state() -> DriversFirmwareState {
    let store = WindowsSystemStore::new();
    let today = chrono::Local::now().date_naive();

    let (cpu, gpu, (network, audio), peripherals, driver_store) = std::thread::scope(|s| {
        let h_cpu = s.spawn(crate::scanner::current_cpu_info);
        let h_gpu = s.spawn(|| {
            let adapter = detect_active_adapter(&store);
            evaluate_gpu_driver(adapter.as_ref(), today)
        });
        let h_net_audio = s.spawn(|| {
            let active_subkeys: Option<Vec<String>> = match read_nic_state(&store) {
                Ok(mut nics) => {
                    crate::net_win::enrich_nic_link_status(&mut nics);
                    let up: Vec<String> = nics
                        .iter()
                        .filter(|n| n.link_up == Some(true))
                        .map(|n| n.class_subkey.clone())
                        .collect();
                    if up.is_empty() {
                        let present: Vec<String> =
                            nics.iter().map(|n| n.class_subkey.clone()).collect();
                        if present.is_empty() {
                            None
                        } else {
                            Some(present)
                        }
                    } else {
                        Some(up)
                    }
                }
                Err(_) => None,
            };
            let network = collect_nic_drivers(&store, active_subkeys.as_deref(), today);
            let audio = collect_audio_drivers(&store, today);
            (network, audio)
        });
        let h_periph = s.spawn(collect_peripherals);
        let h_store = s.spawn(scan_gpu_driver_store);

        (
            h_cpu.join().unwrap_or_else(|_| crate::scanner::current_cpu_info()),
            h_gpu.join().unwrap_or_default(),
            h_net_audio.join().unwrap_or_default(),
            h_periph.join().unwrap_or_default(),
            h_store.join().unwrap_or_default(),
        )
    });

    let cpu_vendor = read_cpu_vendor(&store, &cpu.name);

    // Chipset + dual-CCD X3D guard + BIOS/microcode
    let svc = if cpu_vendor == CpuVendor::Amd {
        probe_service(AMD_3D_VCACHE_SERVICE, AMD_3D_VCACHE_SERVICE_REG_PATH, &store)
    } else {
        ServiceProbe::default()
    };
    let amd_pkg = if cpu_vendor == CpuVendor::Amd {
        find_amd_chipset_software_with_path(&store).map(|(mut pkg, reg_path)| {
            let parsed = pkg.install_date_raw.as_deref().and_then(parse_driver_date);
            if parsed.is_none() {
                pkg.install_date_raw = query_hklm_key_last_write_date(&reg_path)
                    .or_else(|| find_newest_amd_chipset_driver_date(&store));
            }
            pkg
        })
    } else {
        None
    };
    let intel_mei = if cpu_vendor == CpuVendor::Intel {
        find_intel_mei_driver(&store)
    } else {
        None
    };
    let chipset = evaluate_chipset(
        cpu_vendor,
        &cpu.name,
        &cpu.topology_hint,
        amd_pkg.as_ref(),
        intel_mei.as_ref(),
        svc,
        today,
    );

    let bios = evaluate_bios(&store, cpu_vendor, today);

    let mut state = DriversFirmwareState {
        scanned_at_utc: chrono::Utc::now().to_rfc3339(),
        gpu,
        chipset,
        bios,
        network,
        audio,
        peripherals,
        driver_store,
        attention_count: 0,
    };
    state.recount_attention();
    state
}

fn probe_service(name: &str, reg_path: &str, store: &WindowsSystemStore) -> ServiceProbe {
    let reg_installed = SystemStore::key_exists(store, RegHive::Hklm, reg_path).unwrap_or(false);
    let (scm_installed, running) = query_service(name);
    ServiceProbe {
        installed: reg_installed || scm_installed,
        running,
    }
}

/// `(installed, running)` through the Service Control Manager (locale independent state codes).
#[cfg(windows)]
fn query_service(service_name: &str) -> (bool, bool) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Services::{
        CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
        SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS,
    };

    let wide: Vec<u16> = OsStr::new(service_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return (false, false);
        }
        let svc = OpenServiceW(scm, wide.as_ptr(), SERVICE_QUERY_STATUS);
        if svc.is_null() {
            CloseServiceHandle(scm);
            return (false, false);
        }
        let mut status: SERVICE_STATUS = std::mem::zeroed();
        let ok = QueryServiceStatus(svc, &mut status);
        CloseServiceHandle(svc);
        CloseServiceHandle(scm);
        (true, ok != 0 && status.dwCurrentState == SERVICE_RUNNING)
    }
}

#[cfg(not(windows))]
fn query_service(_service_name: &str) -> (bool, bool) {
    (false, false)
}

/// Reads an HKLM registry key's `LastWriteTime` via `RegQueryInfoKeyW` and converts it to
/// ISO `YYYY-MM-DD`. Returns `None` if the key cannot be opened or has no valid timestamp.
#[cfg(windows)]
fn query_hklm_key_last_write_date(subkey_path: &str) -> Option<String> {
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::FILETIME;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegOpenKeyExW(
            hkey: *mut c_void,
            lp_sub_key: *const u16,
            ul_options: u32,
            sam_desired: u32,
            phk_result: *mut *mut c_void,
        ) -> i32;
        fn RegQueryInfoKeyW(
            hkey: *mut c_void,
            lp_class: *mut u16,
            lpc_ch_class: *mut u32,
            lp_reserved: *mut u32,
            lpc_sub_keys: *mut u32,
            lpcb_max_sub_key_len: *mut u32,
            lpcb_max_class_len: *mut u32,
            lpc_values: *mut u32,
            lpcb_max_value_name_len: *mut u32,
            lpcb_max_value_len: *mut u32,
            lpcb_security_descriptor: *mut u32,
            lpft_last_write_time: *mut FILETIME,
        ) -> i32;
        fn RegCloseKey(hkey: *mut c_void) -> i32;
    }

    // Win64 HKEY_LOCAL_MACHINE is sign-extended ((LONG)0x80000002 = 0xFFFF_FFFF_8000_0002).
    const HKEY_LOCAL_MACHINE: *mut c_void =
        windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    const KEY_READ: u32 = 0x0002_0019;

    let wide: Vec<u16> = OsStr::new(subkey_path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let mut hkey: *mut c_void = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, wide.as_ptr(), 0, KEY_READ, &mut hkey) != 0
            || hkey.is_null()
        {
            return None;
        }
        let mut ft: FILETIME = std::mem::zeroed();
        let rc = RegQueryInfoKeyW(
            hkey,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut ft,
        );
        RegCloseKey(hkey);
        if rc != 0 {
            return None;
        }
        let ticks = ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
        filetime_to_iso_date(ticks)
    }
}

#[cfg(not(windows))]
fn query_hklm_key_last_write_date(_subkey_path: &str) -> Option<String> {
    None
}

// ───────────────────────────── Peripherals / HID bcdDevice ─────────────────────────────

fn collect_peripherals() -> Vec<mafius_core::drivers::PeripheralRow> {
    let usb_map = crate::irq_win::detect_attached_usb_peripherals();
    let mut devices = Vec::new();
    for list in usb_map.values() {
        for d in list {
            if matches!(d.kind, PeripheralKind::Mouse | PeripheralKind::Keyboard) {
                devices.push(d.clone());
            }
        }
    }
    let wanted: HashSet<(u16, u16)> = devices
        .iter()
        .filter_map(|d| d.vid_pid.as_deref().and_then(parse_vid_pid))
        .collect();
    let versions = read_hid_version_numbers(&wanted);

    let inputs = devices
        .into_iter()
        .map(|d| {
            let bcd = d
                .vid_pid
                .as_deref()
                .and_then(parse_vid_pid)
                .and_then(|k| versions.get(&k).copied());
            PeripheralInput {
                kind: d.kind,
                name: d.name,
                vid_pid: d.vid_pid,
                bcd_device: bcd,
            }
        })
        .collect();
    build_peripheral_rows(inputs)
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[cfg(windows)]
#[link(name = "cfgmgr32")]
extern "system" {
    fn CM_Get_Device_Interface_List_SizeW(
        pul_len: *mut u32,
        interface_class_guid: *const Guid,
        p_device_id: *const u16,
        ul_flags: u32,
    ) -> u32;
    fn CM_Get_Device_Interface_ListW(
        interface_class_guid: *const Guid,
        p_device_id: *const u16,
        buffer: *mut u16,
        buffer_len: u32,
        ul_flags: u32,
    ) -> u32;
}

/// Reads `HIDD_ATTRIBUTES::VersionNumber` (= USB `bcdDevice`) for every present HID interface whose
/// VID/PID is in `wanted`. Handles are opened with zero access rights, which is sufficient for
/// `HidD_GetAttributes` and never interferes with the exclusive system mouse/keyboard readers.
#[cfg(windows)]
fn read_hid_version_numbers(wanted: &HashSet<(u16, u16)>) -> HashMap<(u16, u16), u16> {
    use windows_sys::Win32::Devices::HumanInterfaceDevice::{HidD_GetAttributes, HIDD_ATTRIBUTES};
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };

    let mut out: HashMap<(u16, u16), u16> = HashMap::new();
    if wanted.is_empty() {
        return out;
    }

    // GUID_DEVINTERFACE_HID {4D1E55B2-F16F-11CF-88CB-001111000030}
    let hid_guid = Guid {
        data1: 0x4D1E_55B2,
        data2: 0xF16F,
        data3: 0x11CF,
        data4: [0x88, 0xCB, 0x00, 0x11, 0x11, 0x00, 0x00, 0x30],
    };

    let mut len: u32 = 0;
    // CM_GET_DEVICE_INTERFACE_LIST_PRESENT = 0
    let rc = unsafe { CM_Get_Device_Interface_List_SizeW(&mut len, &hid_guid, std::ptr::null(), 0) };
    if rc != 0 || !(2..=4 * 1024 * 1024).contains(&len) {
        return out;
    }
    let mut buf = vec![0u16; len as usize];
    let rc = unsafe {
        CM_Get_Device_Interface_ListW(&hid_guid, std::ptr::null(), buf.as_mut_ptr(), len, 0)
    };
    if rc != 0 {
        return out;
    }

    for path_units in buf.split(|&c| c == 0).filter(|s| !s.is_empty()) {
        let path = String::from_utf16_lossy(path_units);
        let Some(vid_pid) = mafius_core::tweaks::irq::extract_vid_pid(&path) else {
            continue;
        };
        let Some(key) = parse_vid_pid(&vid_pid) else {
            continue;
        };
        if !wanted.contains(&key) || out.contains_key(&key) {
            continue;
        }
        let mut wide: Vec<u16> = path_units.to_vec();
        wide.push(0);
        unsafe {
            let handle = CreateFileW(
                wide.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE || handle.is_null() {
                continue;
            }
            let mut attrs: HIDD_ATTRIBUTES = std::mem::zeroed();
            attrs.Size = std::mem::size_of::<HIDD_ATTRIBUTES>() as u32;
            if HidD_GetAttributes(handle, &mut attrs) != 0 {
                out.insert(key, attrs.VersionNumber);
            }
            CloseHandle(handle);
        }
    }
    out
}

#[cfg(not(windows))]
fn read_hid_version_numbers(_wanted: &HashSet<(u16, u16)>) -> HashMap<(u16, u16), u16> {
    HashMap::new()
}

// ───────────────────────────── DriverStore bloat ─────────────────────────────

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

fn is_reparse_point(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

fn dir_size(path: &Path) -> u64 {
    let Ok(root_meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if is_reparse_point(&root_meta) || !root_meta.is_dir() {
        return 0;
    }
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if is_reparse_point(&meta) {
                continue;
            }
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// Counts stacked GPU driver packages by scanning `DriverStore\FileRepository` directory NAMES —
/// never parses localized `pnputil` output.
fn scan_gpu_driver_store() -> DriverStoreBloat {
    let sysroot = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("windir"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let repo = sysroot.join(r"System32\DriverStore\FileRepository");
    let Ok(rd) = std::fs::read_dir(&repo) else {
        return DriverStoreBloat {
            scanned: false,
            status: HealthStatus::Unknown,
            note: "DriverStore FileRepository could not be read.".to_string(),
            ..Default::default()
        };
    };
    let mut entries = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if is_reparse_point(&meta) || !meta.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if classify_gpu_package_dir(&name).is_none() {
            continue;
        }
        entries.push((name, dir_size(&path)));
    }
    analyze_driver_store(&entries)
}

// ───────────────────────────── Safe URL opener ─────────────────────────────

/// Validates `url` against the official-vendor allowlist and opens it in the default browser via
/// Win32 `ShellExecuteW` (never `cmd /C start`, so no shell metacharacter can be interpreted).
pub fn open_external_url(url: &str) -> Result<(), String> {
    let validated = validate_external_url(url)?;
    shell_open(&validated)
}

#[cfg(windows)]
fn shell_open(url: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb: Vec<u16> = OsStr::new("open").encode_wide().chain(std::iter::once(0)).collect();
    let target: Vec<u16> = OsStr::new(url).encode_wide().chain(std::iter::once(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW returns a value > 32 on success.
    if (result as isize) > 32 {
        Ok(())
    } else {
        Err(format!(
            "Windows could not open the default browser (ShellExecute code {}).",
            result as isize
        ))
    }
}

#[cfg(not(windows))]
fn shell_open(_url: &str) -> Result<(), String> {
    Err("Opening external links is only supported on Windows.".to_string())
}
