use mafius_core::tweaks::dns::{
    lookup_preset_doh_template_for_ip, parse_registry_dns_list, AdapterDnsSnapshot, DnsControl,
    FlushDnsResult,
};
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

    pub(super) struct IfRowSummary {
        pub interface_index: u32,
        pub link_up: bool,
    }

    pub(super) fn query_guid_interface_map() -> HashMap<String, IfRowSummary> {
        let mut map: HashMap<String, IfRowSummary> = HashMap::new();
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

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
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

    /// Reads registered DoH servers with AutoUpgrade enabled via documented Win11 cmdlet.
    /// Returns an empty set gracefully if unavailable or non-elevated.
    fn query_autoupgrade_doh_ips() -> HashSet<String> {
        let mut set = HashSet::new();
        let ps = "Get-DnsClientDohServerAddress -ErrorAction SilentlyContinue | Where-Object { $_.AutoUpgrade -eq $true } | Select-Object -ExpandProperty ServerAddress | ConvertTo-Json -Compress";
        let Ok(out) = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        else {
            return set;
        };
        if !out.status.success() {
            return set;
        }
        let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if raw.is_empty() {
            return set;
        }
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
            match val {
                serde_json::Value::String(s) => {
                    set.insert(s.trim().to_ascii_lowercase());
                }
                serde_json::Value::Array(arr) => {
                    for item in arr {
                        if let Some(s) = item.as_str() {
                            set.insert(s.trim().to_ascii_lowercase());
                        }
                    }
                }
                _ => {}
            }
        }
        set
    }

    fn run_netsh(args: &[String]) -> Result<(), String> {
        let out = Command::new("netsh.exe")
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to invoke netsh.exe: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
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
        let out = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to configure DoH via DnsClient cmdlet: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(if stderr.is_empty() {
                add_res.unwrap_err()
            } else {
                stderr
            })
        }
    }

    pub(super) fn list_adapters() -> Result<Vec<AdapterDnsSnapshot>, String> {
        let store = WindowsSystemStore::new();
        let nics = read_nic_state(&store).map_err(|e| e.to_string())?;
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
            let doh_ips = query_autoupgrade_doh_ips();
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
            let hmod = LoadLibraryW(wide_dll.as_ptr());
            if hmod.is_null() {
                false
            } else {
                let proc_ptr =
                    GetProcAddress(hmod, b"DnsFlushResolverCache\0".as_ptr() as *const c_char);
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

        let out = Command::new("ipconfig.exe")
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
