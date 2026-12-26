use mafius_core::tweaks::dns::{
    lookup_preset_doh_template_for_ip, parse_registry_dns_list, AdapterDnsSnapshot, DnsControl,
    FlushDnsResult,
};
use mafius_core::tweaks::gpu_security::is_nvidia_telemetry_task_name;
use mafius_core::tweaks::network::PhysicalNicInfo;
use mafius_core::tweaks::services::{parse_task_xml_enabled, TaskControl};
use mafius_core::types::NicInfo;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Returns `C:\Windows\System32\Tasks` (respecting `%SystemRoot%`).
#[cfg(windows)]
fn tasks_root_dir() -> PathBuf {
    let sys_root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    sys_root.join("System32").join("Tasks")
}

/// Converts a Windows Task Scheduler path like `\Microsoft\Windows\...\Foo`
/// to its XML file path under `C:\Windows\System32\Tasks\...`.
#[cfg(windows)]
fn task_xml_fs_path(full_path: &str) -> Option<PathBuf> {
    let rel = full_path
        .trim()
        .replace('/', "\\")
        .trim_start_matches('\\')
        .to_string();
    let mut p = tasks_root_dir();
    for seg in rel.split('\\').filter(|s| !s.is_empty()) {
        if seg == "." || seg == ".." || seg.contains(':') {
            return None;
        }
        p.push(seg);
    }
    Some(p)
}

/// Scans `C:\Windows\System32\Tasks` root directory for optional NVIDIA telemetry
/// and profile updater tasks (`NvTmRep_*`, `NvTmMon_*`, `NvProfileUpdaterDaily_*`,
/// `NvProfileUpdaterOnLogon_*`). Instant pure-Rust directory scan (no PowerShell).
#[cfg(windows)]
pub fn discover_nvidia_telemetry_tasks() -> Vec<String> {
    let root = tasks_root_dir();
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_nvidia_telemetry_task_name(&name) {
            found.push(format!("\\{name}"));
        }
    }
    found.sort_by_key(|a| a.to_ascii_lowercase());
    found
}

#[cfg(not(windows))]
pub fn discover_nvidia_telemetry_tasks() -> Vec<String> {
    Vec::new()
}

/// Splits a full Windows Task Scheduler path like
/// `\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser`
/// into (`\Microsoft\Windows\Application Experience\`, `Microsoft Compatibility Appraiser`).
#[cfg(windows)]
fn split_task_path(full_path: &str) -> (String, String) {
    let normalized = full_path.trim().replace('/', "\\");
    let with_leading = if normalized.starts_with('\\') {
        normalized
    } else {
        format!("\\{normalized}")
    };
    if let Some(pos) = with_leading.rfind('\\') {
        let dir = &with_leading[..=pos];
        let name = &with_leading[pos + 1..];
        (dir.to_string(), name.to_string())
    } else {
        ("\\".to_string(), with_leading)
    }
}

#[cfg(windows)]
fn ps_escape(s: &str) -> String {
    // PowerShell treats ASCII apostrophe and Unicode curly single quotes U+2018..U+201B as delimiters.
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if matches!(ch, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            out.push(ch);
            out.push(ch);
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(windows)]
fn powershell_exe() -> PathBuf {
    let sys32 = crate::system32_exe("powershell.exe");
    let nested = sys32
        .parent()
        .map(|p| p.join("WindowsPowerShell").join("v1.0").join("powershell.exe"))
        .unwrap_or(sys32);
    if nested.is_file() {
        nested
    } else {
        crate::system32_exe("powershell.exe")
    }
}

/// Windows Task Scheduler bridge:
/// - Reads are instant pure-Rust XML reads from `C:\Windows\System32\Tasks\<path>` (no PowerShell).
/// - Writes use hidden PowerShell `Enable-ScheduledTask` / `Disable-ScheduledTask`.
#[derive(Default)]
pub struct WindowsTaskControl;

impl WindowsTaskControl {
    pub fn new() -> Self {
        Self
    }
}

impl TaskControl for WindowsTaskControl {
    #[cfg(windows)]
    fn get_tasks_enabled(&self, paths: &[&str]) -> Result<HashMap<String, Option<bool>>, String> {
        let mut map = HashMap::with_capacity(paths.len());
        for &full in paths {
            let enabled = match task_xml_fs_path(full) {
                Some(fs_path) => match std::fs::read(&fs_path) {
                    Ok(bytes) => parse_task_xml_enabled(&bytes),
                    Err(_) => None,
                },
                None => None,
            };
            map.insert(full.to_string(), enabled);
        }
        Ok(map)
    }

    #[cfg(not(windows))]
    fn get_tasks_enabled(&self, _paths: &[&str]) -> Result<HashMap<String, Option<bool>>, String> {
        Err("WindowsTaskControl is only supported on Windows.".to_string())
    }

    #[cfg(windows)]
    fn set_task_enabled(&self, path: &str, enabled: bool) -> Result<(), String> {
        use std::os::windows::process::CommandExt;
        use std::process::Command;

        let (dir, name) = split_task_path(path);
        let cmdlet = if enabled {
            "Enable-ScheduledTask"
        } else {
            "Disable-ScheduledTask"
        };
        let ps_script = format!(
            "$ErrorActionPreference='Stop'; {cmdlet} -TaskPath '{}' -TaskName '{}' | Out-Null",
            ps_escape(&dir),
            ps_escape(&name)
        );

        let output = Command::new(powershell_exe())
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps_script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to invoke {cmdlet}: {e}"))?;

        if output.status.success() {
            Ok(())
        } else {
            let stderr = crate::decode_oem_output(&output.stderr).trim().to_string();
            let stdout = crate::decode_oem_output(&output.stdout).trim().to_string();
            let detail = if !stderr.is_empty() {
                stderr
            } else if !stdout.is_empty() {
                stdout
            } else {
                format!("{cmdlet} exited with status {}", output.status)
            };
            Err(detail)
        }
    }

    #[cfg(not(windows))]
    fn set_task_enabled(&self, _path: &str, _enabled: bool) -> Result<(), String> {
        Err("WindowsTaskControl is only supported on Windows.".to_string())
    }
}

/// Restarts ONLY the physical network adapter matching `net_cfg_instance_id`
/// (`NetCfgInstanceId` GUID from the adapter's class registry key).
#[cfg(windows)]
pub fn restart_net_adapter(net_cfg_instance_id: &str) -> Result<bool, String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let raw = net_cfg_instance_id.trim();
    if raw.is_empty()
        || !raw
            .chars()
            .all(|c| c.is_ascii_hexdigit() || c == '-' || c == '{' || c == '}')
    {
        return Err(format!("Invalid adapter GUID: {raw}"));
    }

    let normalized = if raw.starts_with('{') && raw.ends_with('}') {
        raw.to_ascii_uppercase()
    } else {
        format!("{{{}}}", raw.trim_matches('{').trim_matches('}').to_ascii_uppercase())
    };

    let ps_script = format!(
        "$ErrorActionPreference='Stop'; \
         $a = Get-NetAdapter | Where-Object {{ $_.InterfaceGuid.ToString('B').ToUpperInvariant() -eq '{}' }}; \
         if (-not $a) {{ exit 3 }}; \
         $a | Restart-NetAdapter -Confirm:$false",
        ps_escape(&normalized)
    );

    let output = Command::new(powershell_exe())
        .args(["-NoProfile", "-NonInteractive", "-Command", &ps_script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed to invoke Restart-NetAdapter: {e}"))?;

    if output.status.success() {
        Ok(true)
    } else if output.status.code() == Some(3) {
        Ok(false)
    } else {
        let stderr = crate::decode_oem_output(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            format!("Restart-NetAdapter failed with status {}", output.status)
        } else {
            stderr
        })
    }
}

#[cfg(not(windows))]
pub fn restart_net_adapter(_net_cfg_instance_id: &str) -> Result<bool, String> {
    Err("NIC restart is only supported on Windows.".to_string())
}

#[cfg(windows)]
mod iphlp {
    use mafius_core::tweaks::network::{extract_braced_guid, PhysicalNicInfo};
    use std::collections::HashMap;
    use std::mem::size_of;

    const NO_ERROR: u32 = 0;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    const IF_OPER_STATUS_CONNECTED: u32 = 4;
    const IF_OPER_STATUS_OPERATIONAL: u32 = 5;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct MibIfRow {
        wsz_name: [u16; 256],
        dw_index: u32,
        dw_type: u32,
        dw_mtu: u32,
        dw_speed: u32,
        dw_phys_addr_len: u32,
        b_phys_addr: [u8; 8],
        dw_admin_status: u32,
        dw_oper_status: u32,
        dw_last_change: u32,
        dw_in_octets: u32,
        dw_in_ucast_pkts: u32,
        dw_in_nucast_pkts: u32,
        dw_in_discards: u32,
        dw_in_errors: u32,
        dw_in_unknown_protos: u32,
        dw_out_octets: u32,
        dw_out_ucast_pkts: u32,
        dw_out_nucast_pkts: u32,
        dw_out_discards: u32,
        dw_out_errors: u32,
        dw_out_qlen: u32,
        dw_descr_len: u32,
        b_descr: [u8; 256],
    }

    // Compile-time Win32 ABI size guarantee for MIB_IFROW (860 bytes).
    const _: () = assert!(size_of::<MibIfRow>() == 860);

    #[link(name = "iphlpapi")]
    extern "system" {
        fn GetIfTable(p_if_table: *mut u8, pdw_size: *mut u32, b_order: i32) -> u32;
    }

    pub(super) struct IfRowSummary {
        pub interface_index: u32,
        pub link_up: bool,
    }

    pub(super) fn query_guid_interface_map() -> HashMap<String, IfRowSummary> {
        let mut map: HashMap<String, IfRowSummary> = HashMap::new();
        let mut size: u32 = 0;
        let first_rc = unsafe { GetIfTable(std::ptr::null_mut(), &mut size, 0) };
        if first_rc != ERROR_INSUFFICIENT_BUFFER || !(4..=16 * 1024 * 1024).contains(&size) {
            return map;
        }

        // Allocate aligned u32 buffer with extra headroom in case an adapter appears between calls.
        let alloc_bytes = (size as usize).saturating_add(size_of::<MibIfRow>() * 4);
        let word_len = alloc_bytes.div_ceil(4);
        let mut buf: Vec<u32> = vec![0u32; word_len];
        let mut actual_size = (buf.len() * 4) as u32;

        let rc = unsafe { GetIfTable(buf.as_mut_ptr() as *mut u8, &mut actual_size, 0) };
        if rc != NO_ERROR || (actual_size as usize) < 4 {
            return map;
        }

        let num_entries = buf[0] as usize;
        let row_size = size_of::<MibIfRow>();
        let bytes_avail = (actual_size as usize).saturating_sub(4).min(buf.len() * 4 - 4);
        let max_entries = bytes_avail / row_size;
        let count = num_entries.min(max_entries);

        let base_ptr = unsafe { (buf.as_ptr() as *const u8).add(4) };
        for i in 0..count {
            let row =
                unsafe { std::ptr::read_unaligned(base_ptr.add(i * row_size) as *const MibIfRow) };
            let end = row
                .wsz_name
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(row.wsz_name.len());
            let name = String::from_utf16_lossy(&row.wsz_name[..end]);
            if let Some(guid) = extract_braced_guid(&name) {
                let is_up = matches!(
                    row.dw_oper_status,
                    IF_OPER_STATUS_CONNECTED | IF_OPER_STATUS_OPERATIONAL
                );
                map.entry(guid)
                    .and_modify(|prev| {
                        prev.link_up = prev.link_up || is_up;
                        if prev.interface_index == 0 {
                            prev.interface_index = row.dw_index;
                        }
                    })
                    .or_insert(IfRowSummary {
                        interface_index: row.dw_index,
                        link_up: is_up,
                    });
            }
        }
        map
    }

    pub(super) fn enrich(nics: &mut [PhysicalNicInfo]) {
        if nics.is_empty() {
            return;
        }
        let map = query_guid_interface_map();
        if map.is_empty() {
            return;
        }
        for nic in nics.iter_mut() {
            if let Some(ref raw_guid) = nic.net_cfg_instance_id {
                let key = if raw_guid.starts_with('{') && raw_guid.ends_with('}') {
                    raw_guid.to_ascii_uppercase()
                } else {
                    format!(
                        "{{{}}}",
                        raw_guid
                            .trim_matches('{')
                            .trim_matches('}')
                            .to_ascii_uppercase()
                    )
                };
                if let Some(summary) = map.get(&key) {
                    nic.link_up = Some(summary.link_up);
                }
            }
        }
    }

    #[cfg(test)]
    mod abi_tests {
        use super::*;

        #[test]
        fn mib_if_row_matches_win32_abi_size() {
            assert_eq!(size_of::<MibIfRow>(), 860);
        }
    }
}

pub use mafius_core::tweaks::network::{extract_driver_class_subkey, retain_present_nics};

/// Formats a Win32 `MIB_IF_ROW2.TransmitLinkSpeed` value in bits/sec into a concise string
/// matching `Get-NetAdapter` (e.g., `"2.5 Gbps"`, `"1 Gbps"`, `"100 Mbps"`).
pub fn format_link_speed_bps(bps: u64) -> Option<String> {
    if bps == 0 || bps == u64::MAX {
        return None;
    }
    if bps >= 1_000_000_000 {
        let gbps = bps as f64 / 1_000_000_000.0;
        if (gbps - gbps.round()).abs() < 0.05 {
            Some(format!("{} Gbps", gbps.round() as u64))
        } else {
            Some(format!("{gbps:.1} Gbps"))
        }
    } else if bps >= 1_000_000 {
        let mbps = bps as f64 / 1_000_000.0;
        Some(format!("{} Mbps", mbps.round() as u64))
    } else if bps >= 1_000 {
        Some(format!("{} Kbps", bps / 1_000))
    } else {
        Some(format!("{bps} bps"))
    }
}

/// Returns `true` when Windows 11 `DohWellKnownServers\<IP>\Flags` has the AutoUpgrade bit (`0x08`) set.
pub fn doh_flags_has_autoupgrade(flags: u64) -> bool {
    (flags & 0x08) != 0
}

/// Enumerates currently present (`DIGCF_PRESENT`) `GUID_DEVCLASS_NET` adapters via SetupAPI,
/// returning a map of 4-digit class subkey (`"0000"`) -> uppercase PnP `DeviceInstanceID`.
#[cfg(windows)]
pub(crate) fn enumerate_present_net_class_map() -> Option<HashMap<String, String>> {
    use std::mem::size_of;
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_DevNode_Status, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo,
        SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW, SetupDiGetDeviceRegistryPropertyW,
        CR_SUCCESS, DIGCF_PRESENT, GUID_DEVCLASS_NET, HDEVINFO, SPDRP_DRIVER, SP_DEVINFO_DATA,
    };

    struct DevInfoGuard(HDEVINFO);
    impl Drop for DevInfoGuard {
        fn drop(&mut self) {
            unsafe {
                SetupDiDestroyDeviceInfoList(self.0);
            }
        }
    }

    let handle = unsafe {
        SetupDiGetClassDevsW(
            &GUID_DEVCLASS_NET,
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT,
        )
    };
    if handle == -1isize {
        return None;
    }
    let set = DevInfoGuard(handle);
    let mut map = HashMap::new();
    let mut index: u32 = 0;

    loop {
        let mut info: SP_DEVINFO_DATA = unsafe { std::mem::zeroed() };
        info.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
        if unsafe { SetupDiEnumDeviceInfo(set.0, index, &mut info) } == 0 {
            break;
        }
        index = index.saturating_add(1);

        let (mut status, mut problem) = (0u32, 0u32);
        if unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, info.DevInst, 0) } != CR_SUCCESS
        {
            continue;
        }

        // Read SPDRP_DRIVER -> "{4d36e972-e325-11ce-bfc1-08002be10318}\0000"
        let mut reg_type: u32 = 0;
        let mut required: u32 = 0;
        unsafe {
            SetupDiGetDeviceRegistryPropertyW(
                set.0,
                &info,
                SPDRP_DRIVER,
                &mut reg_type,
                std::ptr::null_mut(),
                0,
                &mut required,
            );
        }
        if !(2..=4096).contains(&required) {
            continue;
        }
        let mut bytes = vec![0u8; required as usize];
        let ok = unsafe {
            SetupDiGetDeviceRegistryPropertyW(
                set.0,
                &info,
                SPDRP_DRIVER,
                &mut reg_type,
                bytes.as_mut_ptr(),
                required,
                &mut required,
            )
        };
        if ok == 0 {
            continue;
        }
        let u16s: Vec<u16> = bytes[..(required as usize).min(bytes.len())]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let end = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
        let driver_key = String::from_utf16_lossy(&u16s[..end]);
        let Some(subkey) = extract_driver_class_subkey(&driver_key) else {
            continue;
        };

        // Read DeviceInstanceId for PNP correlation
        let mut id_len: u32 = 0;
        unsafe {
            SetupDiGetDeviceInstanceIdW(set.0, &info, std::ptr::null_mut(), 0, &mut id_len);
        }
        let instance_id = if (1..=4096).contains(&id_len) {
            let mut id_buf = vec![0u16; id_len as usize];
            if unsafe {
                SetupDiGetDeviceInstanceIdW(set.0, &info, id_buf.as_mut_ptr(), id_len, &mut id_len)
            } != 0
            {
                let id_end = id_buf.iter().position(|&c| c == 0).unwrap_or(id_buf.len());
                String::from_utf16_lossy(&id_buf[..id_end])
                    .trim()
                    .to_ascii_uppercase()
            } else {
                String::new()
            }
        } else {
            String::new()
        };

        map.insert(subkey, instance_id);
    }

    Some(map)
}

/// Filters `nics` strictly to currently present (`DIGCF_PRESENT`) network adapters and enriches
/// `PhysicalNicInfo::link_up` via fast (<1 ms), locale-independent Win32 `iphlpapi::GetIfTable`.
pub fn enrich_nic_link_status(nics: &mut Vec<PhysicalNicInfo>) {
    #[cfg(windows)]
    {
        if let Some(present_map) = enumerate_present_net_class_map() {
            let present_subkeys: HashSet<String> = present_map.into_keys().collect();
            retain_present_nics(nics, &present_subkeys);
        }
        iphlp::enrich(nics);
    }
    #[cfg(not(windows))]
    {
        let _ = nics;
    }
}

/// Fast (<2 ms), zero-PowerShell physical NIC scanner combining SetupAPI `DIGCF_PRESENT`,
/// `NET_CLASS_PATH` physical adapter metadata, and `iphlpapi::GetIfTable2` live link speeds.
#[cfg(windows)]
pub(crate) fn scan_present_physical_nics_native(
    store: &mafius_core::store::WindowsSystemStore,
) -> Option<Vec<NicInfo>> {
    use mafius_core::store::SystemStore;
    use mafius_core::tweaks::network::NET_CLASS_PATH;
    use mafius_core::types::{RegHive, RegValue};
    use windows_sys::Win32::Foundation::NO_ERROR;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;

    let present_map = enumerate_present_net_class_map()?;

    let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    let rc = unsafe { GetIfTable2(&mut table_ptr) };
    struct MibGuard(*mut MIB_IF_TABLE2);
    impl Drop for MibGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    FreeMibTable(self.0 as *const core::ffi::c_void);
                }
            }
        }
    }
    let _guard = MibGuard(table_ptr);

    struct LiveIf2 {
        alias: String,
        description: String,
        status: String,
        link_speed: Option<String>,
    }
    let mut if2_by_guid: HashMap<String, LiveIf2> = HashMap::new();
    if rc == NO_ERROR && !table_ptr.is_null() {
        let count = unsafe { (*table_ptr).NumEntries } as usize;
        let rows_ptr = unsafe { (*table_ptr).Table.as_ptr() };
        for i in 0..count {
            let row: MIB_IF_ROW2 = unsafe { std::ptr::read_unaligned(rows_ptr.add(i)) };
            let g = row.InterfaceGuid;
            let guid = format!(
                "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
                g.data1,
                g.data2,
                g.data3,
                g.data4[0],
                g.data4[1],
                g.data4[2],
                g.data4[3],
                g.data4[4],
                g.data4[5],
                g.data4[6],
                g.data4[7],
            );
            let wide_str = |buf: &[u16]| -> String {
                let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                String::from_utf16_lossy(&buf[..end]).trim().to_string()
            };
            let alias = wide_str(&row.Alias);
            let description = wide_str(&row.Description);
            let is_up = row.OperStatus == IfOperStatusUp;
            let speed_bps = row.TransmitLinkSpeed.max(row.ReceiveLinkSpeed);
            let link_speed = if is_up {
                format_link_speed_bps(speed_bps)
            } else {
                Some("0 bps".to_string())
            };
            let entry = LiveIf2 {
                alias,
                description,
                status: if is_up {
                    "Up".to_string()
                } else {
                    "Disconnected".to_string()
                },
                link_speed,
            };
            // Prefer the non-filter / connected row if multiple rows share a GUID.
            if2_by_guid
                .entry(guid)
                .and_modify(|prev| {
                    if prev.status != "Up" && entry.status == "Up" {
                        *prev = LiveIf2 {
                            alias: entry.alias.clone(),
                            description: entry.description.clone(),
                            status: entry.status.clone(),
                            link_speed: entry.link_speed.clone(),
                        };
                    }
                })
                .or_insert(entry);
        }
    }

    let read_str = |path: &str, name: &str| match store.read_reg(RegHive::Hklm, path, name) {
        Ok(RegValue::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    };
    let read_u32 = |path: &str, name: &str| match store.read_reg(RegHive::Hklm, path, name) {
        Ok(RegValue::Dword(v)) => Some(v),
        _ => None,
    };

    let mut subkeys: Vec<String> = present_map.keys().cloned().collect();
    subkeys.sort();

    let mut nics = Vec::new();
    for sub in subkeys {
        let path = format!(r"{NET_CLASS_PATH}\{sub}");
        let characteristics = read_u32(&path, "Characteristics").unwrap_or(0);
        // NCF_PHYSICAL = 0x04
        if (characteristics & 0x04) == 0 {
            continue;
        }
        let comp = read_str(&path, "ComponentId")
            .or_else(|| read_str(&path, "MatchingDeviceId"))
            .unwrap_or_default();
        let comp_lc = comp.to_ascii_lowercase();
        if !comp_lc.starts_with("pci\\") && !comp_lc.starts_with("usb\\") {
            continue;
        }
        let Some(desc) = read_str(&path, "DriverDesc") else {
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

        let pnp_device_id = present_map
            .get(&sub)
            .filter(|s| !s.is_empty())
            .cloned()
            .or_else(|| read_str(&path, "DeviceInstanceID"))
            .unwrap_or_else(|| comp.clone());
        let driver_version = read_str(&path, "DriverVersion");
        let interface_guid = read_str(&path, "NetCfgInstanceId").map(|g| {
            let trimmed = g.trim().trim_matches('{').trim_matches('}');
            format!("{{{}}}", trimmed.to_ascii_uppercase())
        });

        let live = interface_guid.as_deref().and_then(|g| if2_by_guid.get(g));
        let name = live
            .map(|l| l.alias.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| desc.clone());
        let interface_description = Some(
            live.map(|l| l.description.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or(desc),
        );
        let status = live.map(|l| l.status.clone());
        let link_speed = live.and_then(|l| l.link_speed.clone());

        nics.push(NicInfo {
            name,
            pnp_device_id,
            interface_description,
            status,
            link_speed,
            driver_version,
            interface_guid,
        });
    }

    // Active (Up) adapters first
    nics.sort_by(|a, b| {
        let a_up = a.status.as_deref() == Some("Up");
        let b_up = b.status.as_deref() == Some("Up");
        b_up.cmp(&a_up).then_with(|| a.name.cmp(&b.name))
    });

    Some(nics)
}

/// Fast (<1 ms), locale-independent Win32 `iphlpapi::GetIfTable` map of
/// braced uppercase adapter GUID -> operational link-up boolean.
pub(crate) fn query_guid_link_up_map() -> HashMap<String, bool> {
    #[cfg(windows)]
    {
        iphlp::query_guid_interface_map()
            .into_iter()
            .map(|(k, v)| (k, v.link_up))
            .collect()
    }
    #[cfg(not(windows))]
    {
        HashMap::new()
    }
}

/// Native Windows DNS & DoH controller:
/// - Reads per-adapter DNS state from TCP/IP interface registry keys + `iphlpapi::GetIfTable`
///   (`InterfaceIndex`), 100% locale-independent.
/// - Applies IPv4 & IPv6 DNS via `netsh interface ipv4/ipv6 set/add dnsservers name=<ifIndex>`.
/// - Registers native Win11 DoH templates via `netsh dns add encryption ... autoupgrade=yes udpfallback=yes`
///   (with PowerShell `Set-DnsClientDohServerAddress` fallback) and NEVER touches undocumented `DohFlags` blobs.
/// - Flushes DNS via Win32 `dnsapi.dll::DnsFlushResolverCache` (with `ipconfig /flushdns` fallback).
#[derive(Default)]
pub struct WindowsDnsControl;

impl WindowsDnsControl {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(windows)]
mod dns_win_impl {
    use super::*;
    use mafius_core::store::{SystemStore, WindowsSystemStore};
    use mafius_core::tweaks::network::read_nic_state;
    use mafius_core::types::{RegHive, RegValue};
    use std::collections::HashSet;
    use std::ffi::{c_char, c_void, OsStr};
    use std::net::IpAddr;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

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

    fn normalize_braced_guid(raw: &str) -> String {
        let trimmed = raw.trim().trim_matches('{').trim_matches('}');
        format!("{{{}}}", trimmed.to_ascii_uppercase())
    }

    fn read_reg_str(store: &WindowsSystemStore, path: &str, name: &str) -> Option<String> {
        match store.read_reg(RegHive::Hklm, path, name) {
            Ok(RegValue::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
            _ => None,
        }
    }

    /// Reads registered DoH servers with AutoUpgrade enabled directly from Windows 11's
    /// `Dnscache\Parameters\DohWellKnownServers` registry keys (<1 ms, zero PowerShell spawn).
    /// Bit `0x08` in `Flags` (REG_QWORD or REG_DWORD) indicates AutoUpgrade is enabled.
    fn query_autoupgrade_doh_ips(store: &WindowsSystemStore) -> HashSet<String> {
        const DOH_SERVERS_PATH: &str =
            r"SYSTEM\CurrentControlSet\Services\Dnscache\Parameters\DohWellKnownServers";
        let mut set = HashSet::new();
        let Ok(subkeys) = store.list_subkeys(RegHive::Hklm, DOH_SERVERS_PATH) else {
            return set;
        };
        for ip in subkeys {
            let path = format!(r"{DOH_SERVERS_PATH}\{ip}");
            let flags = match store.read_reg(RegHive::Hklm, &path, "Flags") {
                Ok(RegValue::Qword(q)) => Some(q),
                Ok(RegValue::Dword(d)) => Some(d as u64),
                _ => None,
            };
            if let Some(f) = flags {
                if doh_flags_has_autoupgrade(f) {
                    set.insert(ip.trim().to_ascii_lowercase());
                }
            }
        }
        set
    }

    fn run_netsh(args: &[String]) -> Result<(), String> {
        let out = Command::new(crate::system32_exe("netsh.exe"))
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to invoke netsh.exe: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            let stderr = crate::decode_oem_output(&out.stderr).trim().to_string();
            let stdout = crate::decode_oem_output(&out.stdout).trim().to_string();
            let detail = if !stderr.is_empty() {
                stderr
            } else if !stdout.is_empty() {
                stdout
            } else {
                format!("netsh exited with status {}", out.status)
            };
            Err(detail)
        }
    }

    fn is_safe_doh_template(url: &str) -> bool {
        let trimmed = url.trim();
        trimmed.starts_with("https://")
            && trimmed.len() <= 256
            && trimmed
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '/' | '.' | '-' | '_'))
    }

    fn configure_doh_server(ip: &str, template: &str, auto_upgrade: bool) -> Result<(), String> {
        let parsed_ip: IpAddr = ip
            .trim()
            .parse()
            .map_err(|_| format!("Invalid DoH server IP address: '{ip}'"))?;
        let ip_clean = parsed_ip.to_string();
        if !is_safe_doh_template(template) {
            return Err(format!("Invalid DoH template URL: {template}"));
        }
        let auto_str = if auto_upgrade { "yes" } else { "no" };

        // 1. Try adding a new DoH entry (ALWAYS udpfallback=yes so strict firewalls / captive
        // portals never break internet). Never pre-delete, because Win11 pre-registered well-known
        // servers (1.1.1.1, 8.8.8.8, 9.9.9.9, etc.) cannot be deleted and must be updated in place.
        let add_res = run_netsh(&[
            "dns".to_string(),
            "add".to_string(),
            "encryption".to_string(),
            format!("server={ip_clean}"),
            format!("dohtemplate={template}"),
            format!("autoupgrade={auto_str}"),
            "udpfallback=yes".to_string(),
        ]);
        if add_res.is_ok() {
            return Ok(());
        }

        // 2. If add failed because the server already exists (e.g. Win11 well-known IPs),
        // update in place via `netsh dns set encryption` with autoupgrade + udpfallback=yes.
        let set_with_tmpl = run_netsh(&[
            "dns".to_string(),
            "set".to_string(),
            "encryption".to_string(),
            format!("server={ip_clean}"),
            format!("dohtemplate={template}"),
            format!("autoupgrade={auto_str}"),
            "udpfallback=yes".to_string(),
        ]);
        if set_with_tmpl.is_ok() {
            return Ok(());
        }
        let set_flags_only = run_netsh(&[
            "dns".to_string(),
            "set".to_string(),
            "encryption".to_string(),
            format!("server={ip_clean}"),
            format!("autoupgrade={auto_str}"),
            "udpfallback=yes".to_string(),
        ]);
        if set_flags_only.is_ok() {
            return Ok(());
        }

        // 3. Fallback to documented Windows 11 DnsClient PowerShell cmdlets when `netsh dns`
        // helper is unavailable or rejects updating built-in well-known servers.
        let auto_ps = if auto_upgrade { "$true" } else { "$false" };
        let ps = format!(
            "$ErrorActionPreference='Stop'; \
             $existing = Get-DnsClientDohServerAddress -ServerAddress '{}' -ErrorAction SilentlyContinue; \
             if ($existing) {{ \
               try {{ \
                 Set-DnsClientDohServerAddress -ServerAddress '{}' -DohTemplate '{}' -AutoUpgrade {auto_ps} -AllowFallbackToUdp $true | Out-Null \
               }} catch {{ \
                 Set-DnsClientDohServerAddress -ServerAddress '{}' -AutoUpgrade {auto_ps} -AllowFallbackToUdp $true | Out-Null \
               }} \
             }} else {{ \
               Add-DnsClientDohServerAddress -ServerAddress '{}' -DohTemplate '{}' -AutoUpgrade {auto_ps} -AllowFallbackToUdp $true | Out-Null \
             }}",
            ps_escape(&ip_clean),
            ps_escape(&ip_clean),
            ps_escape(template),
            ps_escape(&ip_clean),
            ps_escape(&ip_clean),
            ps_escape(template),
        );
        let out = Command::new(super::powershell_exe())
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to configure DoH via DnsClient cmdlet: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            let stderr = crate::decode_oem_output(&out.stderr).trim().to_string();
            Err(if stderr.is_empty() {
                add_res.unwrap_err()
            } else {
                stderr
            })
        }
    }

    pub(super) fn list_adapters() -> Result<Vec<AdapterDnsSnapshot>, String> {
        let store = WindowsSystemStore::new();
        let mut nics = read_nic_state(&store).map_err(|e| e.to_string())?;
        if let Some(present_map) = enumerate_present_net_class_map() {
            let present_subkeys: HashSet<String> = present_map.into_keys().collect();
            retain_present_nics(&mut nics, &present_subkeys);
        }
        let if_map = iphlp::query_guid_interface_map();

        let mut raw_adapters = Vec::new();
        let mut any_static = false;

        for nic in nics {
            let Some(ref raw_guid) = nic.net_cfg_instance_id else {
                continue;
            };
            let guid = normalize_braced_guid(raw_guid);
            let Some(summary) = if_map.get(&guid) else {
                continue;
            };
            if summary.interface_index == 0 {
                continue;
            }

            let v4_path = format!(
                r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\{guid}"
            );
            let static_v4 = read_reg_str(&store, &v4_path, "NameServer")
                .map(|s| parse_registry_dns_list(&s))
                .unwrap_or_default();
            let ipv4_dhcp = static_v4.is_empty();
            let ipv4_servers = if ipv4_dhcp {
                read_reg_str(&store, &v4_path, "DhcpNameServer")
                    .map(|s| parse_registry_dns_list(&s))
                    .unwrap_or_default()
            } else {
                any_static = true;
                static_v4
            };

            let v6_path = format!(
                r"SYSTEM\CurrentControlSet\Services\Tcpip6\Parameters\Interfaces\{guid}"
            );
            let static_v6 = read_reg_str(&store, &v6_path, "NameServer")
                .map(|s| parse_registry_dns_list(&s))
                .unwrap_or_default();
            let ipv6_dhcp = static_v6.is_empty();
            let ipv6_servers = if ipv6_dhcp {
                Vec::new()
            } else {
                any_static = true;
                static_v6
            };

            raw_adapters.push(AdapterDnsSnapshot {
                interface_index: summary.interface_index,
                interface_guid: guid,
                adapter_name: nic.name,
                ipv4_servers,
                ipv6_servers,
                ipv4_dhcp,
                ipv6_dhcp,
                doh_enabled: false,
                link_up: Some(summary.link_up),
            });
        }

        if any_static {
            let doh_ips = query_autoupgrade_doh_ips(&store);
            if !doh_ips.is_empty() {
                for adapter in &mut raw_adapters {
                    if !adapter.ipv4_dhcp {
                        if let Some(primary) = adapter.ipv4_servers.first() {
                            if doh_ips.contains(&primary.to_ascii_lowercase()) {
                                adapter.doh_enabled = true;
                            }
                        }
                    }
                }
            }
        }

        // Prefer active (Up) adapters first, then deterministic by interface index.
        raw_adapters.sort_by(|a, b| {
            b.link_up
                .unwrap_or(false)
                .cmp(&a.link_up.unwrap_or(false))
                .then_with(|| a.interface_index.cmp(&b.interface_index))
        });

        Ok(raw_adapters)
    }

    pub(super) fn apply_adapter(
        interface_index: u32,
        ipv4_servers: &[String],
        ipv6_servers: &[String],
        doh_template: Option<&str>,
    ) -> Result<Option<String>, String> {
        if interface_index == 0 {
            return Err("Invalid network interface index 0.".to_string());
        }
        for ip in ipv4_servers.iter().chain(ipv6_servers.iter()) {
            if ip.parse::<IpAddr>().is_err() {
                return Err(format!("Invalid DNS server IP address: '{ip}'."));
            }
        }

        let name_arg = format!("name={interface_index}");
        let mut warnings = Vec::new();

        // 1. Apply IPv4 DNS (static or DHCP) via locale-independent numeric interface index.
        if ipv4_servers.is_empty() {
            run_netsh(&[
                "interface".to_string(),
                "ipv4".to_string(),
                "set".to_string(),
                "dnsservers".to_string(),
                name_arg.clone(),
                "source=dhcp".to_string(),
            ])?;
        } else {
            run_netsh(&[
                "interface".to_string(),
                "ipv4".to_string(),
                "set".to_string(),
                "dnsservers".to_string(),
                name_arg.clone(),
                "source=static".to_string(),
                format!("address={}", ipv4_servers[0]),
                "validate=no".to_string(),
            ])?;
            for (idx, ip) in ipv4_servers.iter().enumerate().skip(1) {
                run_netsh(&[
                    "interface".to_string(),
                    "ipv4".to_string(),
                    "add".to_string(),
                    "dnsservers".to_string(),
                    name_arg.clone(),
                    format!("address={ip}"),
                    format!("index={}", idx + 1),
                    "validate=no".to_string(),
                ])?;
            }
        }

        // 2. Apply IPv6 DNS (non-fatal if IPv6 is disabled on this adapter).
        let v6_res: Result<(), String> = if ipv6_servers.is_empty() {
            run_netsh(&[
                "interface".to_string(),
                "ipv6".to_string(),
                "set".to_string(),
                "dnsservers".to_string(),
                name_arg.clone(),
                "source=dhcp".to_string(),
            ])
        } else {
            let first = run_netsh(&[
                "interface".to_string(),
                "ipv6".to_string(),
                "set".to_string(),
                "dnsservers".to_string(),
                name_arg.clone(),
                "source=static".to_string(),
                format!("address={}", ipv6_servers[0]),
                "validate=no".to_string(),
            ]);
            if first.is_ok() {
                for (idx, ip) in ipv6_servers.iter().enumerate().skip(1) {
                    let _ = run_netsh(&[
                        "interface".to_string(),
                        "ipv6".to_string(),
                        "add".to_string(),
                        "dnsservers".to_string(),
                        name_arg.clone(),
                        format!("address={ip}"),
                        format!("index={}", idx + 1),
                        "validate=no".to_string(),
                    ]);
                }
            }
            first
        };
        let v6_ok = v6_res.is_ok();
        if let Err(e) = v6_res {
            warnings.push(format!("IPv6 DNS skipped (adapter may have IPv6 disabled): {e}"));
        }

        // 3. Configure native Win11 DoH templates (ALWAYS udpfallback=yes).
        // Skip IPv6 DoH registration when IPv6 is disabled on the adapter.
        let doh_v6: &[String] = if v6_ok { ipv6_servers } else { &[] };
        if let Some(url) = doh_template {
            let mut doh_errors = Vec::new();
            for ip in ipv4_servers.iter().chain(doh_v6.iter()) {
                if let Err(e) = configure_doh_server(ip, url, true) {
                    doh_errors.push(format!("{ip}: {e}"));
                }
            }
            if !doh_errors.is_empty() {
                warnings.push(format!(
                    "DNS applied, but Win11 DoH registration reported: {}",
                    doh_errors.join("; ")
                ));
            }
        } else if !ipv4_servers.is_empty() {
            // Static DNS with DoH explicitly disabled: set autoupgrade=no on known preset IPs.
            for ip in ipv4_servers.iter().chain(doh_v6.iter()) {
                if let Some(tmpl) = lookup_preset_doh_template_for_ip(ip) {
                    let _ = configure_doh_server(ip, &tmpl, false);
                }
            }
        }

        if warnings.is_empty() {
            Ok(None)
        } else {
            Ok(Some(warnings.join(" | ")))
        }
    }

    pub(super) fn flush_cache() -> Result<FlushDnsResult, String> {
        let wide_dll: Vec<u16> = OsStr::new("dnsapi.dll")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let flushed_native = unsafe {
            let hmod = LoadLibraryExW(
                wide_dll.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if hmod.is_null() {
                false
            } else {
                let proc_ptr =
                    GetProcAddress(hmod, c"DnsFlushResolverCache".as_ptr() as *const c_char);
                let ok = if proc_ptr.is_null() {
                    false
                } else {
                    let func: unsafe extern "system" fn() -> i32 = std::mem::transmute(proc_ptr);
                    func() != 0
                };
                FreeLibrary(hmod);
                ok
            }
        };

        if flushed_native {
            return Ok(FlushDnsResult {
                ok: true,
                message: "Windows DNS resolver cache flushed.".to_string(),
            });
        }

        let out = Command::new(crate::system32_exe("ipconfig.exe"))
            .arg("/flushdns")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to invoke ipconfig /flushdns: {e}"))?;
        if out.status.success() {
            Ok(FlushDnsResult {
                ok: true,
                message: "Windows DNS resolver cache flushed.".to_string(),
            })
        } else {
            Err(format!("ipconfig /flushdns failed with status {}", out.status))
        }
    }

    pub(super) fn is_doh_supported() -> bool {
        let store = WindowsSystemStore::new();
        let build = read_reg_str(
            &store,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "CurrentBuildNumber",
        )
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
        build >= 22000
    }
}

impl DnsControl for WindowsDnsControl {
    #[cfg(windows)]
    fn list_adapters_dns(&self) -> Result<Vec<AdapterDnsSnapshot>, String> {
        dns_win_impl::list_adapters()
    }

    #[cfg(not(windows))]
    fn list_adapters_dns(&self) -> Result<Vec<AdapterDnsSnapshot>, String> {
        Err("WindowsDnsControl is only supported on Windows.".to_string())
    }

    #[cfg(windows)]
    fn read_adapter_dns(&self, interface_index: u32) -> Result<AdapterDnsSnapshot, String> {
        dns_win_impl::list_adapters()?
            .into_iter()
            .find(|a| a.interface_index == interface_index)
            .ok_or_else(|| format!("Physical network adapter ifIndex={interface_index} not found."))
    }

    #[cfg(not(windows))]
    fn read_adapter_dns(&self, _interface_index: u32) -> Result<AdapterDnsSnapshot, String> {
        Err("WindowsDnsControl is only supported on Windows.".to_string())
    }

    #[cfg(windows)]
    fn apply_adapter_dns(
        &self,
        interface_index: u32,
        ipv4_servers: &[String],
        ipv6_servers: &[String],
        doh_template: Option<&str>,
    ) -> Result<Option<String>, String> {
        dns_win_impl::apply_adapter(interface_index, ipv4_servers, ipv6_servers, doh_template)
    }

    #[cfg(not(windows))]
    fn apply_adapter_dns(
        &self,
        _interface_index: u32,
        _ipv4_servers: &[String],
        _ipv6_servers: &[String],
        _doh_template: Option<&str>,
    ) -> Result<Option<String>, String> {
        Err("WindowsDnsControl is only supported on Windows.".to_string())
    }

    #[cfg(windows)]
    fn flush_dns_cache(&self) -> Result<FlushDnsResult, String> {
        dns_win_impl::flush_cache()
    }

    #[cfg(not(windows))]
    fn flush_dns_cache(&self) -> Result<FlushDnsResult, String> {
        Err("WindowsDnsControl is only supported on Windows.".to_string())
    }

    #[cfg(windows)]
    fn doh_supported(&self) -> bool {
        dns_win_impl::is_doh_supported()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mafius_core::tweaks::network::extract_braced_guid;

    #[test]
    fn extract_braced_guid_parses_tcpip_device_names() {
        assert_eq!(
            extract_braced_guid(r"\DEVICE\TCPIP_{11111111-2222-3333-4444-555555555555}").as_deref(),
            Some("{11111111-2222-3333-4444-555555555555}")
        );
        assert_eq!(
            extract_braced_guid(r"\DEVICE\TCPIP_{abcdef01-2345-6789-abcd-ef0123456789}").as_deref(),
            Some("{ABCDEF01-2345-6789-ABCD-EF0123456789}")
        );
        assert_eq!(extract_braced_guid(r"\DEVICE\TCPIP_{short}"), None);
        assert_eq!(extract_braced_guid("no-guid-here"), None);
    }

    #[test]
    fn extract_driver_class_subkey_parses_spdrp_driver_strings() {
        assert_eq!(
            extract_driver_class_subkey(r"{4d36e972-e325-11ce-bfc1-08002be10318}\0000").as_deref(),
            Some("0000")
        );
        assert_eq!(
            extract_driver_class_subkey(r"{4D36E972-E325-11CE-BFC1-08002BE10318}\0012").as_deref(),
            Some("0012")
        );
        assert_eq!(extract_driver_class_subkey("invalid"), None);
        assert_eq!(extract_driver_class_subkey(r"{guid}\abc"), None);
    }

    #[test]
    fn retain_present_nics_excludes_bios_disabled_phantom_wifi_adapter() {
        let mut nics = vec![
            PhysicalNicInfo {
                class_subkey: "0000".to_string(),
                reg_path: r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}\0000".to_string(),
                name: "Realtek PCIe 2.5GbE Family Controller".to_string(),
                driver_version: "10.68.815.2023".to_string(),
                net_cfg_instance_id: Some("{314A379A-DB46-4CEB-B41F-5C08A9D9EDED}".to_string()),
                component_id: r"PCI\VEN_10EC&DEV_8125".to_string(),
                link_up: Some(true),
                params: Vec::new(),
            },
            PhysicalNicInfo {
                class_subkey: "0001".to_string(),
                reg_path: r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}\0001".to_string(),
                name: "MediaTek Wi-Fi 6E MT7922 (RZ616) 160MHz Wireless LAN Card".to_string(),
                driver_version: "3.4.0.1063".to_string(),
                net_cfg_instance_id: Some("{4135A488-D044-497F-ABD6-E387D260D7E3}".to_string()),
                component_id: r"PCI\VEN_14C3&DEV_0616".to_string(),
                link_up: None,
                params: Vec::new(),
            },
        ];

        let present: HashSet<String> = ["0000".to_string()].into_iter().collect();
        retain_present_nics(&mut nics, &present);

        assert_eq!(nics.len(), 1);
        assert_eq!(nics[0].class_subkey, "0000");
        assert!(nics[0].name.contains("Realtek"));
    }

    #[test]
    fn format_link_speed_and_doh_flags_work_as_expected() {
        assert_eq!(format_link_speed_bps(2_500_000_000).as_deref(), Some("2.5 Gbps"));
        assert_eq!(format_link_speed_bps(1_000_000_000).as_deref(), Some("1 Gbps"));
        assert_eq!(format_link_speed_bps(100_000_000).as_deref(), Some("100 Mbps"));
        assert_eq!(format_link_speed_bps(0), None);
        assert!(doh_flags_has_autoupgrade(8));
        assert!(doh_flags_has_autoupgrade(12));
        assert!(!doh_flags_has_autoupgrade(0));
        assert!(!doh_flags_has_autoupgrade(4));
    }
}
