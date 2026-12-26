use mafius_core::audits::{build_timer_resolution_info, is_display_refresh_trap};
use mafius_core::store::{SystemStore, WindowsSystemStore};
use mafius_core::types::{
    format_nvidia_driver_version, parse_smbios_memory_table, read_motherboard_info, AntiCheatInfo,
    CpuInfo, DisplayInfo, GpuInfo, MemoryInfo, MotherboardInfo, NicInfo, QuickStatusSnapshot,
    RegHive, RegValue, SystemProfile, TimerResolutionInfo, VbsHvciStatus, WindowsInfo,
};
use chrono::Utc;
use sysinfo::{CpuRefreshKind, RefreshKind, System};

/// Pure topology classification helper (unit-testable without hardware).
pub fn detect_topology_hint(
    cpu_name: &str,
    physical_cores: usize,
    logical_threads: usize,
) -> (String, String) {
    detect_topology_hint_with_efficiency(cpu_name, physical_cores, logical_threads, None)
}

/// Topology classification preferring live Win32 `EfficiencyClass` diversity over name heuristics
/// so non-hybrid 12th/13th/14th-gen SKUs (e.g. i5-12400, i3-12100) are not misclassified as hybrid.
pub fn detect_topology_hint_with_efficiency(
    cpu_name: &str,
    physical_cores: usize,
    logical_threads: usize,
    has_heterogeneous_efficiency_classes: Option<bool>,
) -> (String, String) {
    let lower = cpu_name
        .to_ascii_lowercase()
        .replace("(r)", "")
        .replace("(tm)", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");

    // Dual-CCD AMD Ryzen X3D processors (e.g., 7900X3D, 7950X3D, 9900X3D, 9950X3D).
    let is_dual_ccd_x3d_model = lower.contains("7900x3d")
        || lower.contains("7950x3d")
        || lower.contains("9900x3d")
        || lower.contains("9950x3d")
        || (lower.contains("x3d") && physical_cores >= 12);

    if is_dual_ccd_x3d_model {
        return (
            "likely_dual_ccd_x3d".to_string(),
            "Likely Dual-CCD X3D (Asymmetric V-Cache)".to_string(),
        );
    }

    // Prefer authoritative Win32 EfficiencyClass heterogeneity when available.
    if let Some(is_hybrid) = has_heterogeneous_efficiency_classes {
        if is_hybrid {
            return (
                "hybrid_p_e".to_string(),
                "Hybrid P-Core / E-Core Architecture".to_string(),
            );
        }
        return (
            "single_ccd_or_uniform".to_string(),
            "Single-CCD / Uniform Core Topology".to_string(),
        );
    }

    // Fallback name heuristic only when Win32 topology data is unavailable.
    let is_intel = lower.contains("intel");
    let is_known_non_hybrid_sku = [
        "i3-12100", "i3-12300", "i5-12400", "i5-12490", "i5-12500", "i5-12600",
        "i3-13100", "i3-14100",
    ]
    .iter()
    .any(|sku| {
        if let Some((_, tail)) = lower.split_once(sku) {
            !tail.starts_with('k') && !tail.starts_with('h') && !tail.starts_with("hx")
        } else {
            false
        }
    });
    let is_intel_hybrid_name = !is_known_non_hybrid_sku
        && (lower.contains("core ultra")
            || lower.contains("-12")
            || lower.contains("-13")
            || lower.contains("-14")
            || lower.contains("12th gen")
            || lower.contains("13th gen")
            || lower.contains("14th gen"));
    let has_hybrid_ratio = physical_cores > 6
        && logical_threads > physical_cores
        && logical_threads < physical_cores * 2;

    if (is_intel && is_intel_hybrid_name) || (is_intel && has_hybrid_ratio) {
        return (
            "hybrid_p_e".to_string(),
            "Hybrid P-Core / E-Core Architecture".to_string(),
        );
    }

    (
        "single_ccd_or_uniform".to_string(),
        "Single-CCD / Uniform Core Topology".to_string(),
    )
}

#[cfg(windows)]
pub fn is_process_elevated() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut return_len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut return_len,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
pub fn is_process_elevated() -> bool {
    false
}

#[cfg(windows)]
fn query_service_running(service_name: &str) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Services::{
        CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus,
        SC_MANAGER_CONNECT, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS,
    };

    let wide_name: Vec<u16> = OsStr::new(service_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return false;
        }
        let svc = OpenServiceW(scm, wide_name.as_ptr(), SERVICE_QUERY_STATUS);
        if svc.is_null() {
            CloseServiceHandle(scm);
            return false;
        }
        let mut status: SERVICE_STATUS = std::mem::zeroed();
        let ok = QueryServiceStatus(svc, &mut status);
        CloseServiceHandle(svc);
        CloseServiceHandle(scm);
        ok != 0 && status.dwCurrentState == SERVICE_RUNNING
    }
}

#[cfg(not(windows))]
fn query_service_running(_service_name: &str) -> bool {
    false
}

fn format_start_type(val: Option<u32>) -> Option<String> {
    val.map(|v| match v {
        0 => "Boot".to_string(),
        1 => "System".to_string(),
        2 => "Automatic".to_string(),
        3 => "Manual".to_string(),
        4 => "Disabled".to_string(),
        other => format!("Unknown({other})"),
    })
}

fn read_string(store: &dyn SystemStore, hive: RegHive, path: &str, name: &str) -> Option<String> {
    match store.read_reg(hive, path, name) {
        Ok(RegValue::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    }
}

fn read_dword(store: &dyn SystemStore, hive: RegHive, path: &str, name: &str) -> Option<u32> {
    match store.read_reg(hive, path, name) {
        Ok(RegValue::Dword(v)) => Some(v),
        _ => None,
    }
}

fn is_basic_display_adapter(name: &str) -> bool {
    let lower = name.to_lowercase().replace('\u{0307}', "").replace('ı', "i");
    lower.contains("basic display")
        || lower.contains("basis-anzeigetreiber")
        || lower.contains("temel görüntü")
        || lower.contains("temel goruntu")
        || lower.contains("carte vidéo de base")
        || lower.contains("adaptador de pantalla básico")
}

fn is_generic_monitor_name(name: &str) -> bool {
    let lower = name.trim().to_lowercase().replace('\u{0307}', "").replace('ı', "i");
    lower.is_empty()
        || lower == "generic pnp monitor"
        || lower == "generic non-pnp monitor"
        || lower == "pnp-monitor (standard)"
        || lower == "generischer pnp-monitor"
        || lower == "genel pnp monitör"
        || lower == "moniteur plug-and-play générique"
        || lower == "monitor pnp genérico"
}

#[cfg(windows)]
fn query_logical_processor_info_raw(
    relationship: windows_sys::Win32::System::SystemInformation::LOGICAL_PROCESSOR_RELATIONSHIP,
) -> Option<(Vec<u64>, usize)> {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_INSUFFICIENT_BUFFER};
    use windows_sys::Win32::System::SystemInformation::{
        GetLogicalProcessorInformationEx, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    };

    const _: () = assert!(
        std::mem::align_of::<u64>()
            >= std::mem::align_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>()
    );

    let mut byte_len: u32 = 0;
    for _ in 0..3 {
        let ok = unsafe {
            GetLogicalProcessorInformationEx(relationship, std::ptr::null_mut(), &mut byte_len)
        };
        if ok != 0 {
            return None;
        }
        let err = unsafe { GetLastError() };
        if err != ERROR_INSUFFICIENT_BUFFER || byte_len == 0 {
            return None;
        }
        let words = (byte_len as usize).saturating_add(7) / 8;
        let mut buf: Vec<u64> = vec![0u64; words];
        let mut actual_len = (buf.len() * std::mem::size_of::<u64>()) as u32;
        let ok2 = unsafe {
            GetLogicalProcessorInformationEx(
                relationship,
                buf.as_mut_ptr() as *mut SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
                &mut actual_len,
            )
        };
        if ok2 != 0 && actual_len > 0 {
            let clamped = (actual_len as usize).min(buf.len() * std::mem::size_of::<u64>());
            return Some((buf, clamped));
        }
        let err2 = unsafe { GetLastError() };
        if err2 != ERROR_INSUFFICIENT_BUFFER {
            return None;
        }
        byte_len = actual_len;
    }
    None
}

/// Queries Win32 `GetLogicalProcessorInformationEx` (`RelationProcessorCore` +
/// `RelationCache`) with strict alignment, bounds, and Group 0 checks to extract the
/// exact sorted primary logical thread IDs of the primary gaming domain.
#[cfg(windows)]
fn query_primary_gaming_cores() -> (Vec<u32>, Option<bool>) {
    use mafius_core::tweaks::irq::{
        select_primary_gaming_cores, L3CacheDomain, PhysicalCoreTopology,
    };
    use windows_sys::Win32::System::SystemInformation::{
        CacheData, CacheUnified, RelationCache, RelationProcessorCore, CACHE_RELATIONSHIP,
        GROUP_AFFINITY, PROCESSOR_RELATIONSHIP, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    };

    let mut cores = Vec::new();
    let header_min = std::mem::size_of::<u32>() * 2;
    let ga_size = std::mem::size_of::<GROUP_AFFINITY>();

    if let Some((core_buf, byte_len)) = query_logical_processor_info_raw(RelationProcessorCore) {
        let base = core_buf.as_ptr() as *const u8;
        let proc_header = std::mem::offset_of!(PROCESSOR_RELATIONSHIP, GroupMask);
        let union_offset = std::mem::offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous);
        let mut offset = 0usize;
        while offset.saturating_add(header_min) <= byte_len {
            let rec_ptr = unsafe { base.add(offset) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX };
            let rel = unsafe { std::ptr::read_unaligned(std::ptr::addr_of!((*rec_ptr).Relationship)) };
            let size = unsafe { std::ptr::read_unaligned(std::ptr::addr_of!((*rec_ptr).Size)) } as usize;
            if size == 0 || offset.saturating_add(size) > byte_len {
                break;
            }
            if rel == RelationProcessorCore && size >= union_offset.saturating_add(proc_header) {
                let proc_ptr = unsafe { base.add(offset + union_offset) as *const PROCESSOR_RELATIONSHIP };
                let eff_class =
                    unsafe { std::ptr::read_unaligned(std::ptr::addr_of!((*proc_ptr).EfficiencyClass)) };
                let group_count =
                    unsafe { std::ptr::read_unaligned(std::ptr::addr_of!((*proc_ptr).GroupCount)) } as usize;
                let masks_start = union_offset.saturating_add(proc_header);
                let max_groups = size.saturating_sub(masks_start) / ga_size;
                let safe_groups = group_count.min(max_groups);
                for g in 0..safe_groups {
                    let ga_ptr = unsafe {
                        base.add(offset + masks_start + g * ga_size) as *const GROUP_AFFINITY
                    };
                    let ga = unsafe { std::ptr::read_unaligned(ga_ptr) };
                    if ga.Group == 0 && ga.Mask != 0 {
                        cores.push(PhysicalCoreTopology {
                            mask: ga.Mask as u64,
                            efficiency_class: eff_class,
                        });
                    }
                }
            }
            offset = offset.saturating_add(size);
        }
    }

    let mut l3_domains = Vec::new();
    if let Some((cache_buf, byte_len)) = query_logical_processor_info_raw(RelationCache) {
        let base = cache_buf.as_ptr() as *const u8;
        let cache_header = std::mem::offset_of!(CACHE_RELATIONSHIP, Anonymous);
        let union_offset = std::mem::offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous);
        let mut offset = 0usize;
        while offset.saturating_add(header_min) <= byte_len {
            let rec_ptr = unsafe { base.add(offset) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX };
            let rel = unsafe { std::ptr::read_unaligned(std::ptr::addr_of!((*rec_ptr).Relationship)) };
            let size = unsafe { std::ptr::read_unaligned(std::ptr::addr_of!((*rec_ptr).Size)) } as usize;
            if size == 0 || offset.saturating_add(size) > byte_len {
                break;
            }
            if rel == RelationCache && size >= union_offset.saturating_add(cache_header) {
                let cache_ptr = unsafe { base.add(offset + union_offset) as *const CACHE_RELATIONSHIP };
                let level = unsafe { std::ptr::read_unaligned(std::ptr::addr_of!((*cache_ptr).Level)) };
                let ctype = unsafe { std::ptr::read_unaligned(std::ptr::addr_of!((*cache_ptr).Type)) };
                let cache_size =
                    unsafe { std::ptr::read_unaligned(std::ptr::addr_of!((*cache_ptr).CacheSize)) };
                let group_count =
                    unsafe { std::ptr::read_unaligned(std::ptr::addr_of!((*cache_ptr).GroupCount)) } as usize;
                if level == 3 && (ctype == CacheUnified || ctype == CacheData) {
                    let masks_start = union_offset.saturating_add(cache_header);
                    let max_groups = size.saturating_sub(masks_start) / ga_size;
                    // On Windows, GroupCount == 0 means the single legacy GroupMask field is populated.
                    let safe_groups = if group_count == 0 {
                        1.min(max_groups)
                    } else {
                        group_count.min(max_groups)
                    };
                    for g in 0..safe_groups {
                        let ga_ptr = unsafe {
                            base.add(offset + masks_start + g * ga_size) as *const GROUP_AFFINITY
                        };
                        let ga = unsafe { std::ptr::read_unaligned(ga_ptr) };
                        if ga.Group == 0 && ga.Mask != 0 {
                            l3_domains.push(L3CacheDomain {
                                mask: ga.Mask as u64,
                                cache_size_bytes: cache_size,
                            });
                        }
                    }
                }
            }
            offset = offset.saturating_add(size);
        }
    }

    let has_heterogeneous_eff = cores
        .first()
        .map(|first| cores.iter().any(|c| c.efficiency_class != first.efficiency_class));
    (select_primary_gaming_cores(&cores, &l3_domains), has_heterogeneous_eff)
}

#[cfg(not(windows))]
fn query_primary_gaming_cores() -> (Vec<u32>, Option<bool>) {
    (Vec::new(), None)
}

fn scan_cpu(store: &WindowsSystemStore) -> CpuInfo {
    let sys = System::new_with_specifics(
        RefreshKind::nothing().with_cpu(CpuRefreshKind::nothing()),
    );
    let logical_threads = sys.cpus().len().max(1);
    let physical_cores = sys.physical_core_count().unwrap_or(logical_threads);
    let mut name = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .unwrap_or_default();

    if name.is_empty() {
        name = read_string(
            store,
            RegHive::Hklm,
            r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
            "ProcessorNameString",
        )
        .unwrap_or_else(|| "Unknown Processor".to_string());
    }

    let (mut primary_gaming_cores, has_heterogeneous_eff) = query_primary_gaming_cores();
    let (topology_hint, topology_label) = detect_topology_hint_with_efficiency(
        &name,
        physical_cores,
        logical_threads,
        has_heterogeneous_eff,
    );
    if primary_gaming_cores.is_empty() {
        primary_gaming_cores = mafius_core::tweaks::irq::fallback_primary_gaming_cores(
            physical_cores,
            logical_threads,
            &topology_hint,
        );
    }
    CpuInfo {
        name,
        physical_cores,
        logical_threads,
        topology_hint,
        topology_label,
        primary_gaming_cores,
    }
}

fn scan_gpus(store: &WindowsSystemStore) -> Vec<GpuInfo> {
    #[cfg(windows)]
    {
        let base = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
        let mut gpus = Vec::new();
        if let Ok(subkeys) = store.list_subkeys(RegHive::Hklm, base) {
            for sub in subkeys {
                if sub.len() != 4 || !sub.chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                let path = format!(r"{base}\{sub}");
                let name = read_string(store, RegHive::Hklm, &path, "DriverDesc")
                    .or_else(|| read_string(store, RegHive::Hklm, &path, "HardwareInformation.AdapterString"));
                let Some(name) = name else {
                    continue;
                };
                let driver_version = read_string(store, RegHive::Hklm, &path, "DriverVersion")
                    .unwrap_or_else(|| "Unknown".to_string());
                let driver_date = read_string(store, RegHive::Hklm, &path, "DriverDate")
                    .map(|raw| {
                        mafius_core::drivers::parse_driver_date(&raw)
                            .map(|d| d.format("%Y-%m-%d").to_string())
                            .unwrap_or(raw)
                    });
                let pnp_device_id = read_string(store, RegHive::Hklm, &path, "MatchingDeviceId");
                let driver_short_version = format_nvidia_driver_version(
                    &driver_version,
                    pnp_device_id.as_deref(),
                    Some(&name),
                );

                gpus.push(GpuInfo {
                    name,
                    driver_version,
                    driver_short_version,
                    driver_date,
                    pnp_device_id,
                    pcie_current_speed: None,
                    pcie_max_speed: None,
                    pcie_current_width: None,
                    pcie_max_width: None,
                    pcie_width_warning: false,
                });
            }
        }

        // Hide Microsoft Basic Display Adapter when at least one hardware adapter exists.
        if gpus.len() > 1 {
            let filtered: Vec<GpuInfo> = gpus
                .iter()
                .filter(|g| !is_basic_display_adapter(&g.name))
                .cloned()
                .collect();
            if !filtered.is_empty() {
                gpus = filtered;
            }
        }

        // Enrich discrete/hardware GPUs with live PCIe link width & speed via cfgmgr32.
        crate::irq_win::enrich_gpus_pcie_link(&mut gpus);

        // Prefer discrete GPU (with PCIe link telemetry or NVIDIA/discrete AMD/discrete Intel) first when multiple GPUs exist.
        gpus.sort_by_key(|g| {
            let norm = mafius_core::bios::normalize_brand_text(&g.name);
            let is_discrete_vendor = norm.contains("nvidia")
                || norm.contains("geforce")
                || norm.contains("quadro")
                || norm.contains("rtx")
                || mafius_core::bios::is_discrete_amd_gpu_name(&norm)
                || mafius_core::bios::is_discrete_intel_gpu_name(&norm);
            let has_pcie = g.pcie_max_width.is_some();
            (!is_discrete_vendor, !has_pcie)
        });
        gpus
    }

    #[cfg(not(windows))]
    {
        let _ = store;
        Vec::new()
    }
}

/// Pure selector for primary GPU display name prioritizing NVIDIA, then discrete AMD
/// or discrete Intel Arc GPUs (excluding integrated Intel Core Ultra Arc GPUs).
fn select_primary_gpu_name(names: &[String]) -> Option<String> {
    let candidates: Vec<&String> = if names.len() > 1 {
        let filtered: Vec<&String> = names
            .iter()
            .filter(|n| !is_basic_display_adapter(n))
            .collect();
        if filtered.is_empty() {
            names.iter().collect()
        } else {
            filtered
        }
    } else {
        names.iter().collect()
    };

    candidates
        .iter()
        .find(|n| {
            let norm = mafius_core::bios::normalize_brand_text(n);
            norm.contains("nvidia")
                || norm.contains("geforce")
                || norm.contains("quadro")
                || norm.contains("rtx")
        })
        .or_else(|| {
            candidates.iter().find(|n| {
                let norm = mafius_core::bios::normalize_brand_text(n);
                mafius_core::bios::is_discrete_amd_gpu_name(&norm)
                    || mafius_core::bios::is_discrete_intel_gpu_name(&norm)
            })
        })
        .or_else(|| candidates.first())
        .map(|s| (*s).clone())
}

/// Fast read of primary GPU name from Display Class registry without walking `Enum\PCI`
/// for PCIe link widths (used by `current_gpu_security_hint`).
fn scan_primary_gpu_name_fast(store: &WindowsSystemStore) -> Option<String> {
    #[cfg(windows)]
    {
        let base = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
        let mut names = Vec::new();
        if let Ok(subkeys) = store.list_subkeys(RegHive::Hklm, base) {
            for sub in subkeys {
                if sub.len() != 4 || !sub.chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                let path = format!(r"{base}\{sub}");
                if let Some(name) = read_string(store, RegHive::Hklm, &path, "DriverDesc")
                    .or_else(|| read_string(store, RegHive::Hklm, &path, "HardwareInformation.AdapterString"))
                {
                    names.push(name);
                }
            }
        }
        select_primary_gpu_name(&names)
    }
    #[cfg(not(windows))]
    {
        let _ = store;
        None
    }
}

fn scan_memory() -> MemoryInfo {
    let sys = System::new_with_specifics(
        RefreshKind::nothing().with_memory(sysinfo::MemoryRefreshKind::nothing().with_ram()),
    );
    let fallback_total_gb = (sys.total_memory() as f64 / 1_073_741_824.0).round() as u64;

    #[cfg(windows)]
    {
        extern "system" {
            fn GetSystemFirmwareTable(
                firmware_table_provider_signature: u32,
                firmware_table_id: u32,
                p_firmware_table_buffer: *mut u8,
                buffer_size: u32,
            ) -> u32;
        }
        const RSMB_SIG: u32 = 0x5253_4D42; // 'RSMB'
        let needed = unsafe { GetSystemFirmwareTable(RSMB_SIG, 0, std::ptr::null_mut(), 0) };
        if (8..=4 * 1024 * 1024).contains(&needed) {
            let mut buf = vec![0u8; needed as usize];
            let written = unsafe { GetSystemFirmwareTable(RSMB_SIG, 0, buf.as_mut_ptr(), needed) };
            if written >= 8 && written <= needed {
                buf.truncate(written as usize);
                let mut info = parse_smbios_memory_table(&buf);
                if info.total_gb == 0 {
                    info.total_gb = fallback_total_gb;
                }
                return info;
            }
        }
    }

    MemoryInfo {
        total_gb: fallback_total_gb,
        ..MemoryInfo::default()
    }
}

fn scan_motherboard(store: &dyn SystemStore) -> MotherboardInfo {
    read_motherboard_info(store)
}

#[cfg(windows)]
fn parse_edid_monitor_name(edid: &[u8]) -> Option<String> {
    if edid.len() < 128 {
        return None;
    }
    // Detailed timing / monitor descriptors start at offset 54 (4 x 18 bytes).
    for slot in 0..4 {
        let base = 54 + slot * 18;
        if base + 18 > edid.len() {
            break;
        }
        let d = &edid[base..base + 18];
        if d[0] == 0 && d[1] == 0 && d[2] == 0 && d[3] == 0xFC {
            let raw = &d[5..18];
            let end = raw
                .iter()
                .position(|&b| b == 0x0A || b == 0x00)
                .unwrap_or(raw.len());
            let name = String::from_utf8_lossy(&raw[..end]).trim().to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

#[cfg(windows)]
fn lookup_monitor_edid_name(store: &WindowsSystemStore, device_id: &str) -> Option<String> {
    // Monitor DeviceID looks like: MONITOR\AUS2782\{4d36e96e-...}\0001
    let upper = device_id.to_ascii_uppercase();
    let rest = upper.strip_prefix(r"MONITOR\")?;
    let hw_id = rest.split('\\').next()?;
    let base = format!(r"SYSTEM\CurrentControlSet\Enum\DISPLAY\{hw_id}");
    let subkeys = store.list_subkeys(RegHive::Hklm, &base).ok()?;
    let mut friendly_fallback: Option<String> = None;
    for sub in subkeys {
        let dev_path = format!(r"{base}\{sub}");
        let params = format!(r"{dev_path}\Device Parameters");
        if let Ok(RegValue::Binary(edid)) = store.read_reg(RegHive::Hklm, &params, "EDID") {
            if let Some(name) = parse_edid_monitor_name(&edid) {
                return Some(name);
            }
        }
        if friendly_fallback.is_none() {
            if let Some(f) = read_string(store, RegHive::Hklm, &dev_path, "FriendlyName") {
                if !is_generic_monitor_name(&f) {
                    friendly_fallback = Some(f);
                }
            }
        }
    }
    friendly_fallback
}

fn scan_displays(store: &WindowsSystemStore) -> Vec<DisplayInfo> {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct DisplayDeviceW {
            cb: u32,
            device_name: [u16; 32],
            device_string: [u16; 128],
            state_flags: u32,
            device_id: [u16; 128],
            device_key: [u16; 128],
        }

        // Prefix layout of DEVMODEW matching Windows SDK Win32 ABI.
        #[repr(C)]
        struct DevModeW {
            dm_device_name: [u16; 32],
            dm_spec_version: u16,
            dm_driver_version: u16,
            dm_size: u16,
            dm_driver_extra: u16,
            dm_fields: u32,
            dm_position_x: i32,
            dm_position_y: i32,
            dm_display_orientation: u32,
            dm_display_fixed_output: u32,
            dm_color: i16,
            dm_duplex: i16,
            dm_y_resolution: i16,
            dm_tt_option: i16,
            dm_collate: i16,
            dm_form_name: [u16; 32],
            dm_log_pixels: u16,
            dm_bits_per_pel: u32,
            dm_pels_width: u32,
            dm_pels_height: u32,
            dm_display_flags: u32,
            dm_display_frequency: u32,
            dm_icm_method: u32,
            dm_icm_intent: u32,
            dm_media_type: u32,
            dm_dither_type: u32,
            dm_reserved1: u32,
            dm_reserved2: u32,
            dm_panning_width: u32,
            dm_panning_height: u32,
        }

        #[link(name = "user32")]
        extern "system" {
            fn EnumDisplayDevicesW(
                lp_device: *const u16,
                i_dev_num: u32,
                lp_display_device: *mut DisplayDeviceW,
                dw_flags: u32,
            ) -> i32;
            fn EnumDisplaySettingsW(
                lpsz_device_name: *const u16,
                i_mode_num: u32,
                lp_dev_mode: *mut DevModeW,
            ) -> i32;
        }

        const DISPLAY_DEVICE_ATTACHED_TO_DESKTOP: u32 = 0x0000_0001;
        const DISPLAY_DEVICE_PRIMARY_DEVICE: u32 = 0x0000_0004;
        const ENUM_CURRENT_SETTINGS: u32 = 0xFFFF_FFFF;

        let wide_to_string = |buf: &[u16]| -> String {
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            String::from_utf8_lossy(&String::from_utf16_lossy(&buf[..end]).into_bytes())
                .trim()
                .to_string()
        };

        let mut displays = Vec::new();
        for idx in 0..16u32 {
            let mut dd: DisplayDeviceW = unsafe { std::mem::zeroed() };
            dd.cb = std::mem::size_of::<DisplayDeviceW>() as u32;
            let ok = unsafe { EnumDisplayDevicesW(std::ptr::null(), idx, &mut dd, 0) };
            if ok == 0 {
                break;
            }
            if (dd.state_flags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) == 0 {
                continue;
            }
            let primary = (dd.state_flags & DISPLAY_DEVICE_PRIMARY_DEVICE) != 0;

            let mut dm: DevModeW = unsafe { std::mem::zeroed() };
            dm.dm_size = std::mem::size_of::<DevModeW>() as u16;
            let s_ok =
                unsafe { EnumDisplaySettingsW(dd.device_name.as_ptr(), ENUM_CURRENT_SETTINGS, &mut dm) };
            if s_ok == 0 || dm.dm_pels_width == 0 || dm.dm_pels_height == 0 {
                continue;
            }

            let mut mon: DisplayDeviceW = unsafe { std::mem::zeroed() };
            mon.cb = std::mem::size_of::<DisplayDeviceW>() as u32;
            let mon_ok = unsafe { EnumDisplayDevicesW(dd.device_name.as_ptr(), 0, &mut mon, 0) };

            let mut name = if mon_ok != 0 {
                let mon_id = wide_to_string(&mon.device_id);
                lookup_monitor_edid_name(store, &mon_id)
                    .unwrap_or_else(|| wide_to_string(&mon.device_string))
            } else {
                String::new()
            };

            if is_generic_monitor_name(&name) {
                name = format!("Display {}", displays.len() + 1);
            }

            // Enumerate all supported display modes at the current resolution to detect 60 Hz trap.
            let mut max_hz = dm.dm_display_frequency;
            for mode_num in 0u32..4096 {
                let mut mode_dm: DevModeW = unsafe { std::mem::zeroed() };
                mode_dm.dm_size = std::mem::size_of::<DevModeW>() as u16;
                let m_ok = unsafe {
                    EnumDisplaySettingsW(dd.device_name.as_ptr(), mode_num, &mut mode_dm)
                };
                if m_ok == 0 {
                    break;
                }
                if mode_dm.dm_pels_width == dm.dm_pels_width
                    && mode_dm.dm_pels_height == dm.dm_pels_height
                    && mode_dm.dm_display_frequency > max_hz
                {
                    max_hz = mode_dm.dm_display_frequency;
                }
            }
            let max_refresh_hz = if max_hz > 0 { Some(max_hz) } else { None };
            let refresh_trap = is_display_refresh_trap(dm.dm_display_frequency, max_refresh_hz);

            displays.push(DisplayInfo {
                name,
                width: dm.dm_pels_width,
                height: dm.dm_pels_height,
                refresh_hz: dm.dm_display_frequency,
                primary,
                max_refresh_hz,
                refresh_trap,
            });
        }

        displays.sort_by(|a, b| b.refresh_hz.cmp(&a.refresh_hz).then_with(|| b.primary.cmp(&a.primary)));
        displays
    }

    #[cfg(not(windows))]
    {
        let _ = store;
        Vec::new()
    }
}

fn build_quick_status(
    store: &WindowsSystemStore,
    cpu: &CpuInfo,
    vbs_hvci: &VbsHvciStatus,
) -> QuickStatusSnapshot {
    use mafius_core::tweaks::irq::{IrqCategory, PeripheralKind};
    use mafius_core::tweaks::power::PowerControl;

    let power_ctl = crate::power_win::WindowsPowerControl::new();
    let power_plan_name = power_ctl
        .get_active_scheme()
        .map(|s| s.name)
        .unwrap_or_else(|_| "Unknown".to_string());

    let gaming = mafius_core::tweaks::gaming::read_state(store).ok();
    let (
        game_mode_enabled,
        game_dvr_off,
        hags_enabled,
        windowed_opt_enabled,
        priority_separation_hex,
    ) = match gaming {
        Some(g) => (
            g.game_mode_enabled,
            g.game_dvr_off,
            g.hags_enabled,
            g.windowed_opt_enabled,
            g.win32_priority_decoded.hex,
        ),
        None => (false, false, false, false, "0x02".to_string()),
    };

    let memory_integrity_on = vbs_hvci
        .hvci_running_cim
        .or(vbs_hvci.hvci_enabled_reg)
        .unwrap_or(false);

    let usb_map = crate::irq_win::detect_attached_usb_peripherals();
    let mut gpu_irq_cpus = Vec::new();
    let mut mouse_device_name = None;
    let mut mouse_controller_bus = None;
    let mut mouse_irq_cpus = Vec::new();
    let mut keyboard_device_name = None;
    let mut keyboard_controller_bus = None;
    let mut keyboard_irq_cpus = Vec::new();
    let mut msi_total_count = 0usize;
    let mut msi_enabled_count = 0usize;
    let mut msi_needed_count = 0usize;
    let mut msi_undeclared_count = 0usize;
    let mut core0_free = true;

    if let Ok(mut irq_devs) =
        mafius_core::tweaks::irq::read_irq_devices(store, cpu.logical_threads.max(1), &usb_map)
    {
        crate::irq_win::enrich_irq_devices(&mut irq_devs);
        let msi_summary = mafius_core::tweaks::irq::summarize_gaming_msi(&irq_devs);
        msi_total_count = msi_summary.total;
        msi_enabled_count = msi_summary.enabled;
        msi_needed_count = msi_summary.needed;
        msi_undeclared_count = msi_summary.undeclared;
        for dev in &irq_devs {
            if dev.category == IrqCategory::Gpu && gpu_irq_cpus.is_empty() {
                gpu_irq_cpus = dev.affinity_cpus.clone();
                if gpu_irq_cpus.contains(&0) {
                    core0_free = false;
                }
            }
            for p in &dev.attached_peripherals {
                if p.kind == PeripheralKind::Mouse && mouse_device_name.is_none() {
                    mouse_device_name = Some(p.name.clone());
                    mouse_controller_bus = dev.controller_bus_type.clone();
                    mouse_irq_cpus = dev.affinity_cpus.clone();
                    if mouse_irq_cpus.contains(&0) {
                        core0_free = false;
                    }
                }
                if p.kind == PeripheralKind::Keyboard && keyboard_device_name.is_none() {
                    keyboard_device_name = Some(p.name.clone());
                    keyboard_controller_bus = dev.controller_bus_type.clone();
                    keyboard_irq_cpus = dev.affinity_cpus.clone();
                    if keyboard_irq_cpus.contains(&0) {
                        core0_free = false;
                    }
                }
            }
        }
    }

    let dns_ctl = crate::net_win::WindowsDnsControl::new();
    let (active_dns_label, active_dns_servers, active_dns_doh, active_dns_dhcp) =
        match mafius_core::tweaks::dns::read_dns_state(&dns_ctl) {
            Ok(ds) => {
                let adapter = ds
                    .adapters
                    .iter()
                    .find(|a| a.link_up == Some(true))
                    .or_else(|| ds.adapters.first());
                if let Some(a) = adapter {
                    let label = if let Some(pid) = a.active_preset_id.as_deref() {
                        ds.presets
                            .iter()
                            .find(|p| p.id == pid)
                            .map(|p| p.short_label.clone())
                            .unwrap_or_else(|| pid.to_string())
                    } else if a.ipv4_dhcp {
                        "DHCP".to_string()
                    } else {
                        "Custom".to_string()
                    };
                    (Some(label), a.ipv4_servers.clone(), a.doh_enabled, a.ipv4_dhcp)
                } else {
                    (None, Vec::new(), false, false)
                }
            }
            Err(_) => (None, Vec::new(), false, false),
        };

    QuickStatusSnapshot {
        power_plan_name,
        game_mode_enabled,
        game_dvr_off,
        hags_enabled,
        windowed_opt_enabled,
        priority_separation_hex,
        memory_integrity_on,
        gpu_irq_cpus,
        mouse_device_name,
        mouse_controller_bus,
        mouse_irq_cpus,
        keyboard_device_name,
        keyboard_controller_bus,
        keyboard_irq_cpus,
        msi_total_count,
        msi_enabled_count,
        msi_needed_count,
        msi_undeclared_count,
        active_dns_label,
        active_dns_servers,
        active_dns_doh,
        active_dns_dhcp,
        core0_free,
    }
}

fn scan_active_nics(store: &WindowsSystemStore, notes: &mut Vec<String>) -> Vec<NicInfo> {
    #[cfg(windows)]
    {
        if let Some(nics) = crate::net_win::scan_present_physical_nics_native(store) {
            return nics;
        }
        notes.push(
            "Native SetupAPI/IpHelper NIC probe unavailable; used registry fallback for physical NIC scan."
                .to_string(),
        );
        scan_physical_nics_fast_win32(store)
    }

    #[cfg(not(windows))]
    {
        let _ = store;
        let _ = notes;
        Vec::new()
    }
}

fn scan_anti_cheats(store: &WindowsSystemStore) -> Vec<AntiCheatInfo> {
    #[cfg(windows)]
    {
        let checks: &[(&str, &str, &str, &str)] = &[
            (
                "vanguard",
                "Riot Vanguard",
                "vgk",
                "Kernel anti-cheat enforces HVCI / driver integrity locks on Windows 11. Do not disable VBS/HVCI or unload vgk.",
            ),
            (
                "vanguard",
                "Riot Vanguard",
                "vgc",
                "User-mode Vanguard service. Keep startup policy untouched to avoid Vanguard error codes.",
            ),
            (
                "faceit",
                "FACEIT Anti-Cheat",
                "FACEIT",
                "Requires Secure Boot, TPM 2.0, and intact kernel security policy.",
            ),
            (
                "faceit",
                "FACEIT Anti-Cheat",
                "FACEITService",
                "FACEIT Anti-Cheat helper service; avoid disabling or blocking telemetry.",
            ),
            (
                "eac",
                "Easy Anti-Cheat",
                "EasyAntiCheat",
                "Monitors kernel driver signatures and system integrity settings.",
            ),
            (
                "eac",
                "Easy Anti-Cheat",
                "EasyAntiCheat_EOS",
                "Epic Online Services Easy Anti-Cheat service detected.",
            ),
            (
                "battleye",
                "BattlEye",
                "BEService",
                "Monitors kernel drivers, timers, and debugger/test-signing flags.",
            ),
        ];

        let mut found = Vec::new();
        for (id, name, svc, note) in checks {
            let path = format!(r"SYSTEM\CurrentControlSet\Services\{svc}");
            if store.key_exists(RegHive::Hklm, &path) {
                let start_type = format_start_type(read_dword(store, RegHive::Hklm, &path, "Start"));
                let running = query_service_running(svc);
                found.push(AntiCheatInfo {
                    id: (*id).to_string(),
                    name: (*name).to_string(),
                    service_name: (*svc).to_string(),
                    running,
                    start_type,
                    note: (*note).to_string(),
                });
            }
        }
        found
    }

    #[cfg(not(windows))]
    {
        let _ = store;
        Vec::new()
    }
}

/// Queries live VBS (`SecureKernelRunning`) and HVCI (`HvciEnabled` /
/// `CODEINTEGRITY_OPTION_HVCI_KMCI_ENABLED`) status directly from `ntdll.dll::NtQuerySystemInformation`
/// (<0.1 ms, zero PowerShell / WMI spawn).
#[cfg(windows)]
fn query_live_vbs_hvci_nt() -> (Option<bool>, Option<bool>) {
    use std::ffi::{c_char, c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const c_char) -> *mut c_void;
    }

    type FnNtQuerySystemInformation = unsafe extern "system" fn(
        u32,
        *mut c_void,
        u32,
        *mut u32,
    ) -> i32;

    const SYSTEM_CODEINTEGRITY_INFORMATION: u32 = 103; // 0x67
    const SYSTEM_ISOLATED_USER_MODE_INFORMATION: u32 = 165; // 0xA5
    const CODEINTEGRITY_OPTION_HVCI_KMCI_ENABLED: u32 = 0x0000_0400;

    #[repr(C)]
    struct SystemCodeIntegrityInfo {
        length: u32,
        code_integrity_options: u32,
    }

    let wide_ntdll: Vec<u16> = OsStr::new("ntdll.dll")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let func: FnNtQuerySystemInformation = unsafe {
        let hmod = GetModuleHandleW(wide_ntdll.as_ptr());
        if hmod.is_null() {
            return (None, None);
        }
        let proc_ptr = GetProcAddress(
            hmod,
            c"NtQuerySystemInformation".as_ptr() as *const c_char,
        );
        if proc_ptr.is_null() {
            return (None, None);
        }
        std::mem::transmute(proc_ptr)
    };

    let mut vbs_running: Option<bool> = None;
    let mut hvci_running: Option<bool> = None;

    // 1. SystemIsolatedUserModeInformation (16 bytes): bit 0 = SecureKernelRunning, bit 1 = HvciEnabled.
    let mut ium_buf = [0u8; 16];
    let mut ret_len: u32 = 0;
    let st_ium = unsafe {
        func(
            SYSTEM_ISOLATED_USER_MODE_INFORMATION,
            ium_buf.as_mut_ptr() as *mut c_void,
            ium_buf.len() as u32,
            &mut ret_len,
        )
    };
    if st_ium >= 0 {
        vbs_running = Some((ium_buf[0] & 0x01) != 0);
        hvci_running = Some((ium_buf[0] & 0x02) != 0);
    }

    // 2. SystemCodeIntegrityInformation (8 bytes): cross-check HVCI KMCI enforcement flag.
    let mut sci = SystemCodeIntegrityInfo {
        length: std::mem::size_of::<SystemCodeIntegrityInfo>() as u32,
        code_integrity_options: 0,
    };
    let mut sci_len: u32 = 0;
    let st_sci = unsafe {
        func(
            SYSTEM_CODEINTEGRITY_INFORMATION,
            (&mut sci as *mut SystemCodeIntegrityInfo).cast(),
            std::mem::size_of::<SystemCodeIntegrityInfo>() as u32,
            &mut sci_len,
        )
    };
    if st_sci >= 0 {
        let kmci = (sci.code_integrity_options & CODEINTEGRITY_OPTION_HVCI_KMCI_ENABLED) != 0;
        hvci_running = Some(hvci_running.unwrap_or(false) || kmci);
    }

    (vbs_running, hvci_running)
}

fn scan_vbs_hvci(store: &WindowsSystemStore, _notes: &mut Vec<String>) -> VbsHvciStatus {
    let vbs_enabled_reg = read_dword(
        store,
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\DeviceGuard",
        "EnableVirtualizationBasedSecurity",
    )
    .map(|v| v != 0);

    let hvci_enabled_reg = read_dword(
        store,
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity",
        "Enabled",
    )
    .map(|v| v != 0);

    #[cfg(windows)]
    let (vbs_running_cim, hvci_running_cim) = query_live_vbs_hvci_nt();
    #[cfg(not(windows))]
    let (vbs_running_cim, hvci_running_cim): (Option<bool>, Option<bool>) = (None, None);

    let source = if vbs_running_cim.is_some() || hvci_running_cim.is_some() {
        "ntquery+registry".to_string()
    } else {
        "registry".to_string()
    };

    let vbs_active = vbs_running_cim.or(vbs_enabled_reg).unwrap_or(false);
    let hvci_active = hvci_running_cim.or(hvci_enabled_reg).unwrap_or(false);

    let status_label = match (vbs_active, hvci_active) {
        (true, true) => "VBS + HVCI ACTIVE".to_string(),
        (true, false) => "VBS ACTIVE / HVCI OFF".to_string(),
        (false, true) => "HVCI CONFIGURED".to_string(),
        (false, false) => "VBS + HVCI OFF".to_string(),
    };

    VbsHvciStatus {
        vbs_enabled_reg,
        hvci_enabled_reg,
        vbs_running_cim,
        hvci_running_cim,
        status_label,
        source,
    }
}

fn scan_windows(store: &WindowsSystemStore) -> WindowsInfo {
    let path = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let mut product_name = read_string(store, RegHive::Hklm, path, "ProductName")
        .unwrap_or_else(|| "Windows".to_string());
    let display_version = read_string(store, RegHive::Hklm, path, "DisplayVersion")
        .or_else(|| read_string(store, RegHive::Hklm, path, "ReleaseId"))
        .unwrap_or_else(|| "Unknown".to_string());
    let build_number = read_string(store, RegHive::Hklm, path, "CurrentBuildNumber")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let ubr = read_dword(store, RegHive::Hklm, path, "UBR");
    let edition = read_string(store, RegHive::Hklm, path, "EditionID")
        .unwrap_or_else(|| "Unknown".to_string());

    // Windows 11 keeps "Windows 10 ..." in ProductName for legacy compatibility.
    if build_number >= 22000 && product_name.starts_with("Windows 10") {
        product_name = product_name.replacen("Windows 10", "Windows 11", 1);
    }

    WindowsInfo {
        product_name,
        display_version,
        build_number,
        ubr,
        edition,
    }
}

/// Lightweight pure-Win32 hardware subset needed by the BIOS audit when no cached
/// `SystemProfile` is available (or on explicit rescan). Never spawns PowerShell or WMI.
pub(crate) struct BiosHardwareSnapshot {
    pub cpu: CpuInfo,
    pub gpus: Vec<GpuInfo>,
    pub memory: MemoryInfo,
    pub motherboard: MotherboardInfo,
    pub active_nics: Vec<NicInfo>,
    pub anti_cheats: Vec<AntiCheatInfo>,
}

fn scan_physical_nics_fast_win32(store: &WindowsSystemStore) -> Vec<NicInfo> {
    #[cfg(windows)]
    {
        if let Some(nics) = crate::net_win::scan_present_physical_nics_native(store) {
            return nics;
        }
        let link_map = crate::net_win::query_guid_link_up_map();
        let base = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}";
        let mut nics = Vec::new();
        if let Ok(subkeys) = store.list_subkeys(RegHive::Hklm, base) {
            for sub in subkeys {
                if sub.len() != 4 || !sub.chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                let path = format!(r"{base}\{sub}");
                let Some(desc) = read_string(store, RegHive::Hklm, &path, "DriverDesc") else {
                    continue;
                };
                let lower = desc.to_ascii_lowercase();
                if lower.contains("loopback")
                    || lower.contains("virtual")
                    || lower.contains("wan miniport")
                    || lower.contains("hyper-v")
                    || lower.contains("tap-")
                    || lower.contains("vpn")
                    || lower.contains("bluetooth")
                    || lower.contains("debug")
                {
                    continue;
                }
                let pnp_id = read_string(store, RegHive::Hklm, &path, "DeviceInstanceID")
                    .or_else(|| read_string(store, RegHive::Hklm, &path, "ComponentId"))
                    .unwrap_or_else(|| "Unavailable".to_string());
                let driver_version = read_string(store, RegHive::Hklm, &path, "DriverVersion");
                let interface_guid = read_string(store, RegHive::Hklm, &path, "NetCfgInstanceId");
                let status = interface_guid.as_deref().and_then(|raw| {
                    let key = if raw.starts_with('{') && raw.ends_with('}') {
                        raw.to_ascii_uppercase()
                    } else {
                        format!(
                            "{{{}}}",
                            raw.trim_matches('{')
                                .trim_matches('}')
                                .to_ascii_uppercase()
                        )
                    };
                    link_map
                        .get(&key)
                        .map(|&up| if up { "Up".to_string() } else { "Disconnected".to_string() })
                });
                nics.push(NicInfo {
                    name: desc.clone(),
                    pnp_device_id: pnp_id,
                    interface_description: Some(desc),
                    status,
                    link_speed: None,
                    driver_version,
                    interface_guid,
                });
            }
        }
        nics
    }

    #[cfg(not(windows))]
    {
        let _ = store;
        Vec::new()
    }
}

pub(crate) fn scan_bios_hardware_snapshot() -> BiosHardwareSnapshot {
    let store = WindowsSystemStore::new();
    let (cpu, gpus, memory, motherboard, active_nics, anti_cheats) = std::thread::scope(|s| {
        let h_cpu = s.spawn(|| scan_cpu(&store));
        let h_gpus = s.spawn(|| scan_gpus(&store));
        let h_mem = s.spawn(scan_memory);
        let h_mobo = s.spawn(|| scan_motherboard(&store));
        let h_nics = s.spawn(|| scan_physical_nics_fast_win32(&store));
        let h_ac = s.spawn(|| scan_anti_cheats(&store));
        (
            h_cpu.join().unwrap_or_else(|_| scan_cpu(&store)),
            h_gpus.join().unwrap_or_default(),
            h_mem.join().unwrap_or_default(),
            h_mobo.join().unwrap_or_default(),
            h_nics.join().unwrap_or_default(),
            h_ac.join().unwrap_or_default(),
        )
    });
    BiosHardwareSnapshot {
        cpu,
        gpus,
        memory,
        motherboard,
        active_nics,
        anti_cheats,
    }
}

/// Lightweight read-only CPU topology hint helper (avoids PowerShell CIM queries).
pub fn current_topology_hint() -> String {
    let store = WindowsSystemStore::new();
    scan_cpu(&store).topology_hint
}

/// Lightweight read-only CPU core/thread count helper for IRQ affinity bounds.
pub fn current_cpu_info() -> CpuInfo {
    let store = WindowsSystemStore::new();
    scan_cpu(&store)
}

/// Fast read-only runtime context for GPU & Security (primary GPU name, anti-cheat
/// detection via registry/SCM, and live VBS/HVCI NtQuery + registry status without spawning PowerShell).
pub fn current_gpu_security_hint() -> mafius_core::tweaks::gpu_security::VbsRuntimeHint {
    let store = WindowsSystemStore::new();
    let gpu_name = scan_primary_gpu_name_fast(&store);
    let anti_cheats = scan_anti_cheats(&store);
    let vanguard = anti_cheats.iter().find(|ac| ac.id == "vanguard");
    let mut anti_cheat_names = Vec::new();
    for ac in &anti_cheats {
        if !anti_cheat_names.iter().any(|n: &String| n == &ac.name) {
            anti_cheat_names.push(ac.name.clone());
        }
    }

    #[cfg(windows)]
    let (vbs_live, hvci_live) = query_live_vbs_hvci_nt();
    #[cfg(not(windows))]
    let (vbs_live, hvci_live): (Option<bool>, Option<bool>) = (None, None);

    let vbs_enabled_reg = read_dword(
        &store,
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\DeviceGuard",
        "EnableVirtualizationBasedSecurity",
    )
    .map(|v| v != 0);
    let hvci_enabled_reg = read_dword(
        &store,
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity",
        "Enabled",
    )
    .map(|v| v != 0);

    mafius_core::tweaks::gpu_security::VbsRuntimeHint {
        vbs_running_cim: vbs_live.or(vbs_enabled_reg),
        hvci_running_cim: hvci_live.or(hvci_enabled_reg),
        gpu_name,
        vanguard_detected: vanguard.is_some(),
        vanguard_service_name: vanguard.map(|v| v.service_name.clone()),
        anti_cheat_names,
    }
}

/// Queries the live Windows kernel timer resolution via `ntdll.dll::NtQueryTimerResolution`.
/// Win32 parameter order is inverted: (coarsest/min_res, finest/max_res, current_res) in 100-ns units.
#[cfg(windows)]
fn scan_timer_resolution() -> Option<TimerResolutionInfo> {
    use std::ffi::{c_char, c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const c_char) -> *mut c_void;
    }

    let wide_ntdll: Vec<u16> = OsStr::new("ntdll.dll")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let hmod = GetModuleHandleW(wide_ntdll.as_ptr());
        if hmod.is_null() {
            return None;
        }
        let proc_ptr =
            GetProcAddress(hmod, c"NtQueryTimerResolution".as_ptr() as *const c_char);
        if proc_ptr.is_null() {
            return None;
        }
        let func: unsafe extern "system" fn(*mut u32, *mut u32, *mut u32) -> i32 =
            std::mem::transmute(proc_ptr);
        let mut coarsest: u32 = 0;
        let mut finest: u32 = 0;
        let mut current: u32 = 0;
        let status = func(&mut coarsest, &mut finest, &mut current);
        if status == 0 && coarsest > 0 && current > 0 {
            Some(build_timer_resolution_info(coarsest, finest, current))
        } else {
            None
        }
    }
}

#[cfg(not(windows))]
fn scan_timer_resolution() -> Option<TimerResolutionInfo> {
    None
}

/// Strictly read-only hardware, OS, anti-cheat, and VBS/HVCI boot scanner.
/// Parallelizes independent native Win32/Registry probes across scoped threads (<100 ms cold).
pub fn scan_system_profile() -> SystemProfile {
    let store = WindowsSystemStore::new();

    let (
        (is_admin, cpu, gpus),
        (memory, motherboard, windows, timer_resolution),
        (displays, anti_cheats, vbs_hvci),
        (active_nics, nic_notes),
    ) = std::thread::scope(|s| {
        let h_core = s.spawn(|| {
            let is_admin = is_process_elevated();
            let cpu = scan_cpu(&store);
            let gpus = scan_gpus(&store);
            (is_admin, cpu, gpus)
        });
        let h_sys = s.spawn(|| {
            let memory = scan_memory();
            let motherboard = scan_motherboard(&store);
            let windows = scan_windows(&store);
            let timer_resolution = scan_timer_resolution();
            (memory, motherboard, windows, timer_resolution)
        });
        let h_disp_sec = s.spawn(|| {
            let displays = scan_displays(&store);
            let anti_cheats = scan_anti_cheats(&store);
            let mut vbs_notes = Vec::new();
            let vbs_hvci = scan_vbs_hvci(&store, &mut vbs_notes);
            (displays, anti_cheats, vbs_hvci)
        });
        let h_nics = s.spawn(|| {
            let mut notes = Vec::new();
            let nics = scan_active_nics(&store, &mut notes);
            (nics, notes)
        });

        (
            h_core.join().unwrap_or_else(|_| (is_process_elevated(), scan_cpu(&store), Vec::new())),
            h_sys.join().unwrap_or_else(|_| {
                (
                    scan_memory(),
                    scan_motherboard(&store),
                    scan_windows(&store),
                    scan_timer_resolution(),
                )
            }),
            h_disp_sec.join().unwrap_or_else(|_| {
                let mut vbs_notes = Vec::new();
                (Vec::new(), Vec::new(), scan_vbs_hvci(&store, &mut vbs_notes))
            }),
            h_nics.join().unwrap_or_else(|_| (Vec::new(), Vec::new())),
        )
    });

    let quick_status = build_quick_status(&store, &cpu, &vbs_hvci);

    SystemProfile {
        scan_timestamp_utc: Utc::now().to_rfc3339(),
        is_admin,
        cpu,
        gpus,
        memory,
        motherboard,
        displays,
        active_nics,
        windows,
        anti_cheats,
        vbs_hvci,
        timer_resolution,
        quick_status,
        scan_notes: nic_notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topology_hint_classifies_known_architectures() {
        let (hint, _) = detect_topology_hint("AMD Ryzen 9 7950X3D 16-Core Processor", 16, 32);
        assert_eq!(hint, "likely_dual_ccd_x3d");

        let (hint, _) = detect_topology_hint("AMD Ryzen 9 9950X3D 16-Core Processor", 16, 32);
        assert_eq!(hint, "likely_dual_ccd_x3d");

        let (hint, _) = detect_topology_hint("AMD Ryzen 7 9800X3D 8-Core Processor", 8, 16);
        assert_eq!(hint, "single_ccd_or_uniform");

        let (hint, _) = detect_topology_hint("13th Gen Intel(R) Core(TM) i9-13900K", 24, 32);
        assert_eq!(hint, "hybrid_p_e");

        let (hint, _) = detect_topology_hint("Intel(R) Core(TM) Ultra 9 285K", 24, 24);
        assert_eq!(hint, "hybrid_p_e");

        let (hint, _) = detect_topology_hint("AMD Ryzen 5 5600X 6-Core Processor", 6, 12);
        assert_eq!(hint, "single_ccd_or_uniform");

        // Non-hybrid 12th/13th/14th-gen Intel SKUs must NOT be classified as hybrid_p_e
        let (hint, _) =
            detect_topology_hint("12th Gen Intel(R) Core(TM) i5-12400", 6, 12);
        assert_eq!(hint, "single_ccd_or_uniform");

        let (hint, _) =
            detect_topology_hint_with_efficiency("12th Gen Intel(R) Core(TM) i5-12400F", 6, 12, Some(false));
        assert_eq!(hint, "single_ccd_or_uniform");

        let (hint, _) =
            detect_topology_hint_with_efficiency("13th Gen Intel(R) Core(TM) i5-13600K", 14, 20, Some(true));
        assert_eq!(hint, "hybrid_p_e");
    }

    #[test]
    fn lookup_nic_driver_version_skips_subkey_missing_driver_desc() {
        use mafius_core::store::MockSystemStore;
        use mafius_core::tweaks::network::lookup_nic_driver_version;
        let store = MockSystemStore::new();
        let base = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}";
        // 0000 exists with unrelated value and NO DriverDesc
        store.seed(RegHive::Hklm, &format!(r"{base}\0000"), "Characteristics", RegValue::Dword(0));
        // 0001 has our target NIC
        store.seed(
            RegHive::Hklm,
            &format!(r"{base}\0001"),
            "DriverDesc",
            RegValue::String("Realtek PCIe 2.5GbE Family Controller".to_string()),
        );
        store.seed(
            RegHive::Hklm,
            &format!(r"{base}\0001"),
            "DriverVersion",
            RegValue::String("10.68.815.2023".to_string()),
        );

        assert_eq!(
            lookup_nic_driver_version(&store, Some("Realtek PCIe 2.5GbE Family Controller"))
                .as_deref(),
            Some("10.68.815.2023")
        );
    }

    #[test]
    fn parse_net_adapter_json_uses_locale_independent_oper_status() {
        use mafius_core::store::MockSystemStore;
        use mafius_core::tweaks::network::parse_net_adapter_json;
        let store = MockSystemStore::new();
        // Simulated German/Turkish localized Status strings paired with numeric InterfaceOperationalStatus
        let json = r#"[
            {
                "Name": "WLAN",
                "InterfaceDescription": "Intel(R) Wi-Fi 6E AX211",
                "PnPDeviceID": "PCI\\VEN_8086&DEV_51F0",
                "Status": "Getrennt",
                "InterfaceOperationalStatus": 2,
                "InterfaceGuid": "{AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE}",
                "LinkSpeed": "0 bps"
            },
            {
                "Name": "Ethernet",
                "InterfaceDescription": "Realtek Gaming 2.5GbE Family Controller",
                "PnPDeviceID": "PCI\\VEN_10EC&DEV_8125",
                "Status": "Bağlı",
                "InterfaceOperationalStatus": 1,
                "InterfaceGuid": "{11111111-2222-3333-4444-555555555555}",
                "LinkSpeed": "2.5 Gbps"
            }
        ]"#;
        let nics = parse_net_adapter_json(&store, json);
        assert_eq!(nics.len(), 2);
        assert_eq!(nics[0].status.as_deref(), Some("Disconnected"));
        assert_eq!(nics[1].status.as_deref(), Some("Up"));
        assert_eq!(
            nics[1].interface_guid.as_deref(),
            Some("{11111111-2222-3333-4444-555555555555}")
        );
    }

    #[test]
    fn scan_motherboard_falls_back_from_oem_placeholders_for_laptops() {
        use mafius_core::store::MockSystemStore;
        let store = MockSystemStore::new();
        let path = r"HARDWARE\DESCRIPTION\System\BIOS";
        store.seed(RegHive::Hklm, path, "BaseBoardManufacturer", RegValue::String("To Be Filled By O.E.M.".into()));
        store.seed(RegHive::Hklm, path, "BaseBoardProduct", RegValue::String("Default string".into()));
        store.seed(RegHive::Hklm, path, "SystemManufacturer", RegValue::String("LENOVO".into()));
        store.seed(RegHive::Hklm, path, "SystemProductName", RegValue::String("Legion Pro 7 16IRX9H".into()));
        store.seed(RegHive::Hklm, path, "BIOSVersion", RegValue::String("N2CN24WW".into()));

        let mobo = scan_motherboard(&store);
        assert_eq!(mobo.manufacturer.as_deref(), Some("LENOVO"));
        assert_eq!(mobo.product.as_deref(), Some("Legion Pro 7 16IRX9H"));
        assert_eq!(mobo.bios_version.as_deref(), Some("N2CN24WW"));
    }

    #[test]
    fn select_primary_gpu_name_prefers_discrete_over_integrated_arc() {
        // Integrated Intel Core Ultra Arc iGPU listed before discrete AMD GPU must NOT win.
        let core_ultra_amd = vec![
            "Intel(R) Arc(TM) Graphics".to_string(),
            "AMD Radeon(TM) RX 7900 XTX".to_string(),
        ];
        assert_eq!(
            select_primary_gpu_name(&core_ultra_amd).as_deref(),
            Some("AMD Radeon(TM) RX 7900 XTX")
        );

        let arc_140v_amd_pro = vec![
            "Intel(R) Arc(TM) 140V GPU".to_string(),
            "AMD Radeon PRO W7900".to_string(),
        ];
        assert_eq!(
            select_primary_gpu_name(&arc_140v_amd_pro).as_deref(),
            Some("AMD Radeon PRO W7900")
        );

        // Discrete Intel Arc B580 beats integrated Intel UHD.
        let uhd_plus_b580 = vec![
            "Intel(R) UHD Graphics 770".to_string(),
            "Intel(R) Arc(TM) B580 Graphics".to_string(),
        ];
        assert_eq!(
            select_primary_gpu_name(&uhd_plus_b580).as_deref(),
            Some("Intel(R) Arc(TM) B580 Graphics")
        );

        // Basic Display Adapter is filtered when a real hardware GPU is present.
        let basic_plus_nv = vec![
            "Microsoft Basic Display Adapter".to_string(),
            "NVIDIA GeForce RTX 4080 SUPER".to_string(),
        ];
        assert_eq!(
            select_primary_gpu_name(&basic_plus_nv).as_deref(),
            Some("NVIDIA GeForce RTX 4080 SUPER")
        );
    }
}
