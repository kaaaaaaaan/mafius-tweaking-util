use mafius_core::tweaks::gpu_security::is_nvidia_telemetry_task_name;
use mafius_core::tweaks::network::PhysicalNicInfo;
use mafius_core::tweaks::services::{parse_task_xml_enabled, TaskControl};
use std::collections::HashMap;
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
fn task_xml_fs_path(full_path: &str) -> PathBuf {
    let rel = full_path
        .trim()
        .replace('/', "\\")
        .trim_start_matches('\\')
        .to_string();
    let mut p = tasks_root_dir();
    for seg in rel.split('\\').filter(|s| !s.is_empty()) {
        p.push(seg);
    }
    p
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
    found.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()));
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
    s.replace('\'', "''")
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
            let fs_path = task_xml_fs_path(full);
            let enabled = match std::fs::read(&fs_path) {
                Ok(bytes) => parse_task_xml_enabled(&bytes),
                Err(_) => None,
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

        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps_script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to invoke {cmdlet}: {e}"))?;

        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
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

    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &ps_script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed to invoke Restart-NetAdapter: {e}"))?;

    if output.status.success() {
        Ok(true)
    } else if output.status.code() == Some(3) {
        Ok(false)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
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

    pub(super) fn query_guid_link_up_map() -> HashMap<String, bool> {
        let mut map = HashMap::new();
        let mut size: u32 = 0;
        let first_rc = unsafe { GetIfTable(std::ptr::null_mut(), &mut size, 0) };
        if first_rc != ERROR_INSUFFICIENT_BUFFER || size < 4 || size > 16 * 1024 * 1024 {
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
            let row = unsafe { std::ptr::read_unaligned(base_ptr.add(i * row_size) as *const MibIfRow) };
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
                    .and_modify(|prev| *prev = *prev || is_up)
                    .or_insert(is_up);
            }
        }
        map
    }

    pub(super) fn enrich(nics: &mut [PhysicalNicInfo]) {
        if nics.is_empty() {
            return;
        }
        let map = query_guid_link_up_map();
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
                        raw_guid.trim_matches('{').trim_matches('}').to_ascii_uppercase()
                    )
                };
                if let Some(&up) = map.get(&key) {
                    nic.link_up = Some(up);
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

/// Fast (<1 ms), locale-independent Win32 `iphlpapi::GetIfTable` enrichment that sets
/// `PhysicalNicInfo::link_up` by matching each adapter's `NetCfgInstanceId` GUID.
pub fn enrich_nic_link_status(nics: &mut [PhysicalNicInfo]) {
    #[cfg(windows)]
    {
        iphlp::enrich(nics);
    }
    #[cfg(not(windows))]
    {
        let _ = nics;
    }
}

#[cfg(test)]
mod tests {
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
}
