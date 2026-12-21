use mafius_core::tweaks::gpu_security::is_nvidia_telemetry_task_name;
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
