//! Platform-independent models, parsers, safety checks, and evaluators for the
//! **Repair & Cleanup** module.
//!
//! All Win32 SCM, `DISM.exe`, `sfc.exe`, `netsh.exe`, and `bcdedit.exe` execution
//! lives in `src-tauri/src/repair_win.rs`.

use crate::store::SystemStore;
use crate::types::{RegHive, RegValue};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Component, Path};

pub const CBS_REBOOT_PENDING_KEY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending";
pub const CBS_PACKAGES_PENDING_KEY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\PackagesPending";
pub const WU_REBOOT_REQUIRED_KEY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired";
pub const COMPUTER_NAME_PENDING_KEY: &str =
    r"SYSTEM\CurrentControlSet\Control\ComputerName\ComputerName";
pub const COMPUTER_NAME_ACTIVE_KEY: &str =
    r"SYSTEM\CurrentControlSet\Control\ComputerName\ActiveComputerName";
pub const SESSION_MANAGER_KEY: &str =
    r"SYSTEM\CurrentControlSet\Control\Session Manager";
pub const PENDING_FILE_RENAME_VALUE: &str = "PendingFileRenameOperations";

pub const SYSTEM_RESTORE_PATH: &str =
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore";
pub const SYSTEM_RESTORE_RP_INTERVAL: &str = "RPSessionInterval";
pub const SYSTEM_RESTORE_POLICY_PATH: &str =
    r"SOFTWARE\Policies\Microsoft\Windows NT\SystemRestore";
pub const SYSTEM_RESTORE_DISABLE_POLICY: &str = "DisableSR";

pub const ALLOWED_BCD_FLAGS: &[&str] = &[
    "useplatformclock",
    "useplatformtick",
    "disabledynamictick",
    "tscsyncpolicy",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingRebootAudit {
    pub reboot_pending: bool,
    pub cbs_reboot_pending: bool,
    pub cbs_packages_pending: bool,
    pub wu_reboot_required: bool,
    pub computer_rename_pending: bool,
    /// Informational only — NEVER sets `reboot_pending = true` on its own.
    pub pending_file_rename_count: usize,
    pub markers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemProtectionAudit {
    pub enabled: bool,
    pub disabled_by_policy: bool,
    pub rp_session_interval_raw: Option<u32>,
    pub disable_sr_policy_raw: Option<u32>,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BcdFlagState {
    pub name: String,
    pub raw_value: String,
    pub enabled: Option<bool>,
    pub impact: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BcdTimerAudit {
    pub read_ok: bool,
    pub source: String,
    /// `"stock" | "info" | "action"`
    pub status: String,
    pub headline: String,
    pub detail: String,
    pub useplatformclock: Option<bool>,
    pub useplatformtick: Option<bool>,
    pub disabledynamictick: Option<bool>,
    pub tscsyncpolicy: Option<String>,
    pub flags: Vec<BcdFlagState>,
    pub removable_flags: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupTargetId {
    WuCache,
    TempFiles,
    Winsxs,
}

impl CleanupTargetId {
    pub fn as_str(&self) -> &'static str {
        match self {
            CleanupTargetId::WuCache => "wu_cache",
            CleanupTargetId::TempFiles => "temp_files",
            CleanupTargetId::Winsxs => "winsxs",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanupTargetInfo {
    pub id: String,
    pub label: String,
    pub description: String,
    pub total_bytes: Option<u64>,
    pub file_count: Option<u64>,
    #[serde(default)]
    pub scan_truncated: bool,
    pub can_clean: bool,
    pub requires_confirm: bool,
    pub confirm_note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepairCleanupState {
    pub pending_reboot: PendingRebootAudit,
    pub system_protection: SystemProtectionAudit,
    pub bcd_timers: BcdTimerAudit,
    pub cleanup_targets: Vec<CleanupTargetInfo>,
    pub operation_running: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepairLogEvent {
    pub timestamp_utc: String,
    pub source: String,
    /// `"info" | "ok" | "warn" | "error"`
    pub level: String,
    pub line: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepairActionResult {
    pub action: String,
    pub ok: bool,
    pub exit_code: Option<i32>,
    pub reboot_required: bool,
    pub reclaimed_bytes: u64,
    pub deleted_files: u64,
    pub skipped_files: u64,
    pub summary: String,
    pub log_lines: Vec<String>,
}

fn read_dword_opt(store: &dyn SystemStore, path: &str, name: &str) -> Option<u32> {
    match store.read_reg(RegHive::Hklm, path, name) {
        Ok(RegValue::Dword(v)) => Some(v),
        _ => None,
    }
}

fn read_string_opt(store: &dyn SystemStore, path: &str, name: &str) -> Option<String> {
    match store.read_reg(RegHive::Hklm, path, name) {
        Ok(RegValue::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    }
}

/// Counts queued file rename/delete operations inside a raw `REG_MULTI_SZ` value
/// (`PendingFileRenameOperations`), where Windows stores `(src, dst)` string pairs.
pub fn count_pending_file_renames(val: &RegValue) -> usize {
    match val {
        RegValue::Binary(bytes) => {
            let mut units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            while units.last() == Some(&0) {
                units.pop();
            }
            if units.is_empty() {
                return 0;
            }
            units.split(|&u| u == 0).count().div_ceil(2)
        }
        RegValue::String(s) => {
            let trimmed = s.trim_end_matches(['\0', '\n', '\r']);
            if trimmed.is_empty() {
                return 0;
            }
            let sep = if trimmed.contains('\0') { '\0' } else { '\n' };
            trimmed.split(sep).count().div_ceil(2)
        }
        _ => 0,
    }
}

/// Audits authoritative Windows servicing reboot markers.
///
/// Explicitly does **NOT** trigger `reboot_pending = true` from
/// `Session Manager\PendingFileRenameOperations` (which browsers, updaters, and
/// antivirus engines populate routinely without requiring a reboot).
pub fn evaluate_pending_reboot(store: &dyn SystemStore) -> PendingRebootAudit {
    let cbs_reboot_pending = store
        .key_exists(RegHive::Hklm, CBS_REBOOT_PENDING_KEY)
        .unwrap_or(false);
    let cbs_packages_pending = store
        .key_exists(RegHive::Hklm, CBS_PACKAGES_PENDING_KEY)
        .unwrap_or(false);
    let wu_reboot_required = store
        .key_exists(RegHive::Hklm, WU_REBOOT_REQUIRED_KEY)
        .unwrap_or(false);

    let pending_name = read_string_opt(store, COMPUTER_NAME_PENDING_KEY, "ComputerName");
    let active_name = read_string_opt(store, COMPUTER_NAME_ACTIVE_KEY, "ComputerName");
    let computer_rename_pending = match (pending_name.as_deref(), active_name.as_deref()) {
        (Some(p), Some(a)) => !p.eq_ignore_ascii_case(a),
        _ => false,
    };

    let pending_file_rename_count = store
        .read_reg(RegHive::Hklm, SESSION_MANAGER_KEY, PENDING_FILE_RENAME_VALUE)
        .ok()
        .map(|v| count_pending_file_renames(&v))
        .unwrap_or(0);

    let mut markers = Vec::new();
    if cbs_reboot_pending {
        markers.push("CBS\\RebootPending".to_string());
    }
    if cbs_packages_pending {
        markers.push("CBS\\PackagesPending".to_string());
    }
    if wu_reboot_required {
        markers.push("WindowsUpdate\\RebootRequired".to_string());
    }
    if computer_rename_pending {
        markers.push("ComputerName rename pending".to_string());
    }

    let reboot_pending =
        cbs_reboot_pending || cbs_packages_pending || wu_reboot_required || computer_rename_pending;

    PendingRebootAudit {
        reboot_pending,
        cbs_reboot_pending,
        cbs_packages_pending,
        wu_reboot_required,
        computer_rename_pending,
        pending_file_rename_count,
        markers,
    }
}

/// Evaluates Windows System Restore / System Protection state from `RPSessionInterval`
/// and Group Policy `DisableSR`.
pub fn evaluate_system_protection(store: &dyn SystemStore) -> SystemProtectionAudit {
    let rp_session_interval_raw =
        read_dword_opt(store, SYSTEM_RESTORE_PATH, SYSTEM_RESTORE_RP_INTERVAL);
    let disable_sr_policy_raw =
        read_dword_opt(store, SYSTEM_RESTORE_POLICY_PATH, SYSTEM_RESTORE_DISABLE_POLICY);
    let disabled_by_policy = disable_sr_policy_raw == Some(1);
    let enabled = !disabled_by_policy && rp_session_interval_raw == Some(1);

    let detail = if disabled_by_policy {
        "Disabled by Group Policy (DisableSR=1). Restore Points cannot be created.".to_string()
    } else if rp_session_interval_raw == Some(1) {
        "System Restore is active (RPSessionInterval=1). Restore Points are available.".to_string()
    } else if rp_session_interval_raw == Some(0) {
        "System Restore is disabled (RPSessionInterval=0). Enable in sysdm.cpl for Restore Points."
            .to_string()
    } else {
        "RPSessionInterval not set. Verify System Protection status in sysdm.cpl.".to_string()
    };

    SystemProtectionAudit {
        enabled,
        disabled_by_policy,
        rp_session_interval_raw,
        disable_sr_policy_raw,
        detail,
    }
}

/// Locale-agnostic parser for boolean tokens emitted by `bcdedit.exe /enum {current}`.
pub fn parse_localized_bcd_bool(token: &str) -> Option<bool> {
    let lower = token.trim().to_lowercase();
    match lower.as_str() {
        "yes" | "ja" | "true" | "1" | "oui" | "sí" | "si" | "sì" | "sim" | "да" | "evet"
        | "tak" | "ano" | "はい" | "是" | "예" => Some(true),
        "no" | "nein" | "false" | "0" | "non" | "não" | "nao" | "нет" | "hayır" | "hayir"
        | "nie" | "nee" | "nej" | "ne" | "いいえ" | "否" | "아니요" => Some(false),
        _ => None,
    }
}

/// Classifies BCD timer overrides honestly without placebo FPS claims.
/// When a boolean override key is present with an unrecognized locale token, pass
/// `Some(raw_token)` via `classify_bcd_timers_with_raw` so it is never silently masked as Stock.
pub fn classify_bcd_timers(
    useplatformclock: Option<bool>,
    useplatformtick: Option<bool>,
    disabledynamictick: Option<bool>,
    tscsyncpolicy: Option<String>,
    source: &str,
    read_ok: bool,
) -> BcdTimerAudit {
    classify_bcd_timers_with_raw(
        useplatformclock.map(|v| (Some(v), if v { "Yes" } else { "No" }.to_string())),
        useplatformtick.map(|v| (Some(v), if v { "Yes" } else { "No" }.to_string())),
        disabledynamictick.map(|v| (Some(v), if v { "Yes" } else { "No" }.to_string())),
        tscsyncpolicy,
        source,
        read_ok,
    )
}

fn classify_bcd_timers_with_raw(
    useplatformclock: Option<(Option<bool>, String)>,
    useplatformtick: Option<(Option<bool>, String)>,
    disabledynamictick: Option<(Option<bool>, String)>,
    tscsyncpolicy: Option<String>,
    source: &str,
    read_ok: bool,
) -> BcdTimerAudit {
    if !read_ok {
        let is_admin_err = source == "requires_admin";
        return BcdTimerAudit {
            read_ok: false,
            source: source.to_string(),
            status: "info".to_string(),
            headline: if is_admin_err {
                "Admin Required".to_string()
            } else {
                "Unavailable".to_string()
            },
            detail: if is_admin_err {
                "Run Mafius as Administrator to inspect BCD boot timer overrides.".to_string()
            } else {
                "Could not query BCD boot timer overrides via bcdedit.exe.".to_string()
            },
            useplatformclock: None,
            useplatformtick: None,
            disabledynamictick: None,
            tscsyncpolicy: None,
            flags: Vec::new(),
            removable_flags: Vec::new(),
        };
    }

    let mut flags = Vec::new();
    let mut removable_flags = Vec::new();

    if let Some((parsed, raw)) = &useplatformclock {
        removable_flags.push("useplatformclock".to_string());
        let (raw_value, impact) = match parsed {
            Some(true) => (
                "Yes".to_string(),
                "Forces HPET clocksource; typically degrades gaming performance and frame pacing.",
            ),
            Some(false) => (
                "No".to_string(),
                "Explicitly set No (deleting restores stock absent default).",
            ),
            None => (
                raw.clone(),
                "Override present with an unrecognized localized value; deleting restores stock absent default.",
            ),
        };
        flags.push(BcdFlagState {
            name: "useplatformclock".to_string(),
            raw_value,
            enabled: *parsed,
            impact: impact.to_string(),
        });
    }
    if let Some((parsed, raw)) = &useplatformtick {
        removable_flags.push("useplatformtick".to_string());
        let (raw_value, impact) = match parsed {
            Some(true) => (
                "Yes".to_string(),
                "Forces legacy RTC platform tick; degrades frame pacing on modern Windows 11.",
            ),
            Some(false) => (
                "No".to_string(),
                "Explicitly set No (deleting restores stock absent default).",
            ),
            None => (
                raw.clone(),
                "Override present with an unrecognized localized value; deleting restores stock absent default.",
            ),
        };
        flags.push(BcdFlagState {
            name: "useplatformtick".to_string(),
            raw_value,
            enabled: *parsed,
            impact: impact.to_string(),
        });
    }
    if let Some((parsed, raw)) = &disabledynamictick {
        removable_flags.push("disabledynamictick".to_string());
        let (raw_value, impact) = match parsed {
            Some(true) => (
                "Yes".to_string(),
                "Keeps idle timer ticks firing, raising idle power and potentially reducing deep C-state boost clocks on modern invariant-TSC CPUs with no universal FPS gain.",
            ),
            Some(false) => (
                "No".to_string(),
                "Explicitly set No (deleting restores stock absent default).",
            ),
            None => (
                raw.clone(),
                "Override present with an unrecognized localized value; deleting restores stock absent default.",
            ),
        };
        flags.push(BcdFlagState {
            name: "disabledynamictick".to_string(),
            raw_value,
            enabled: *parsed,
            impact: impact.to_string(),
        });
    }
    if let Some(ref val) = tscsyncpolicy {
        removable_flags.push("tscsyncpolicy".to_string());
        flags.push(BcdFlagState {
            name: "tscsyncpolicy".to_string(),
            raw_value: val.clone(),
            enabled: None,
            impact: "Non-default TSC sync override present; stock Windows leaves this unset."
                .to_string(),
        });
    }

    let upc_bool = useplatformclock.as_ref().and_then(|(b, _)| *b);
    let upt_bool = useplatformtick.as_ref().and_then(|(b, _)| *b);
    let ddt_bool = disabledynamictick.as_ref().and_then(|(b, _)| *b);

    let harmful_hpet_or_rtc = upc_bool == Some(true) || upt_bool == Some(true);
    let unknown_override = matches!(useplatformclock, Some((None, _)))
        || matches!(useplatformtick, Some((None, _)))
        || matches!(disabledynamictick, Some((None, _)));
    let has_ddt_true = ddt_bool == Some(true);
    let has_tsc = tscsyncpolicy.is_some();

    let (status, headline, detail) = if harmful_hpet_or_rtc {
        (
            "action",
            "Action",
            "Forced HPET (useplatformclock) or legacy RTC (useplatformtick) is enabled. Removing these overrides restores modern invariant-TSC timing and smoother frame pacing.",
        )
    } else if has_ddt_true && has_tsc {
        (
            "info",
            "Non-Default",
            "disabledynamictick keeps idle timer ticks firing (raising idle power and potentially reducing deep C-state boost clocks), and tscsyncpolicy is set to a non-default override.",
        )
    } else if has_ddt_true {
        (
            "info",
            "Non-Default",
            "disabledynamictick keeps idle timer ticks firing, raising idle power and potentially reducing deep C-state boost clocks on modern invariant-TSC CPUs with no universal FPS gain.",
        )
    } else if has_tsc {
        (
            "info",
            "Non-Default",
            "A non-default tscsyncpolicy override is configured. Stock Windows leaves tscsyncpolicy unset.",
        )
    } else if unknown_override {
        (
            "info",
            "Non-Default",
            "One or more BCD timer override keys are present with an unrecognized localized value. Inspect the listed flags before resetting to stock.",
        )
    } else {
        (
            "stock",
            "Stock",
            "No forced HPET, legacy RTC, or dynamic-tick overrides are active. Windows is using its stock invariant-TSC timer configuration.",
        )
    };

    BcdTimerAudit {
        read_ok: true,
        source: source.to_string(),
        status: status.to_string(),
        headline: headline.to_string(),
        detail: detail.to_string(),
        useplatformclock: upc_bool,
        useplatformtick: upt_bool,
        disabledynamictick: ddt_bool,
        tscsyncpolicy,
        flags,
        removable_flags,
    }
}

/// Parses `bcdedit.exe /enum {current}` stdout across localized Windows installations.
pub fn parse_bcdedit_enum_output(stdout: &str) -> BcdTimerAudit {
    let mut useplatformclock: Option<(Option<bool>, String)> = None;
    let mut useplatformtick: Option<(Option<bool>, String)> = None;
    let mut disabledynamictick: Option<(Option<bool>, String)> = None;
    let mut tscsyncpolicy: Option<String> = None;

    for raw_line in stdout.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(key) = parts.next() else {
            continue;
        };
        let rest: String = parts.collect::<Vec<_>>().join(" ");
        if rest.is_empty() {
            continue;
        }
        match key.to_ascii_lowercase().as_str() {
            "useplatformclock" => {
                useplatformclock = Some((parse_localized_bcd_bool(&rest), rest));
            }
            "useplatformtick" => {
                useplatformtick = Some((parse_localized_bcd_bool(&rest), rest));
            }
            "disabledynamictick" => {
                disabledynamictick = Some((parse_localized_bcd_bool(&rest), rest));
            }
            "tscsyncpolicy" => {
                tscsyncpolicy = Some(rest);
            }
            _ => {}
        }
    }

    classify_bcd_timers_with_raw(
        useplatformclock,
        useplatformtick,
        disabledynamictick,
        tscsyncpolicy,
        "bcdedit",
        true,
    )
}

/// Decodes raw little-endian UTF-16 bytes directly, ignoring any odd trailing byte.
pub fn decode_utf16le_bytes(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&units)
        .replace('\0', "")
        .trim_end_matches('\u{feff}')
        .to_string()
}

/// Decodes piped Windows CLI output cleanly across UTF-8, UTF-16LE with BOM,
/// and raw BOM-less UTF-16LE (emitted by `sfc.exe /scannow`).
pub fn decode_windows_cli_output(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units)
            .replace('\0', "")
            .trim_end_matches('\u{feff}')
            .to_string();
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..])
            .replace('\0', "")
            .to_string();
    }
    if bytes.len() >= 4 {
        let pairs = bytes.len() / 2;
        let odd_zeros = bytes
            .iter()
            .skip(1)
            .step_by(2)
            .filter(|&&b| b == 0)
            .count();
        // Raw UTF-16LE ASCII/Latin text places 0x00 at almost every odd byte index.
        if odd_zeros.saturating_mul(5) >= pairs.saturating_mul(2) {
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            return String::from_utf16_lossy(&units).replace('\0', "");
        }
    }
    String::from_utf8_lossy(bytes).replace('\0', "")
}

#[cfg(windows)]
fn has_reparse_point_attr(file_attributes: u32) -> bool {
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    (file_attributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

fn is_reparse_point(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if has_reparse_point_attr(meta.file_attributes()) {
            return true;
        }
    }
    false
}

fn normalize_win_verbatim_path(path: &Path) -> std::path::PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        return std::path::PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        return std::path::PathBuf::from(rest);
    }
    path.to_path_buf()
}

/// Pure, non-overridable validator that guards `%TEMP%` / `C:\Windows\Temp` cleanup
/// against wiping drive roots, OS directories, user profile roots, or non-temp folders
/// when `%TEMP%` is misconfigured.
///
/// Enforces:
/// - Absolute local path with no `..` traversal, no drive root (`C:\`), and no symlink/reparse point.
/// - Never a protected OS or user root (`\Windows`, `\Program Files`, `\Program Files (x86)`,
///   `\ProgramData`, `\Users`, `\Users\<any>`, `\Users\<any>\Desktop|Documents|Downloads|AppData|AppData\Local|AppData\Roaming`).
/// - Under `\Windows`, only `\Windows\Temp` is permitted.
/// - Leaf directory name MUST be case-insensitive `temp` or `tmp`, OR be strictly nested
///   beneath `\AppData\Local\Temp\`.
pub fn is_safe_temp_root(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    if raw.trim().is_empty() || raw.chars().any(char::is_control) {
        return false;
    }
    // Reject UNC network paths and raw `..` traversal before normalization.
    if raw.starts_with(r"\\?\UNC\")
        || raw.starts_with(r"\\?\unc\")
        || (raw.starts_with(r"\\") && !raw.starts_with(r"\\?\"))
        || raw.starts_with("//")
    {
        return false;
    }
    if raw
        .split(['\\', '/'])
        .any(|seg| seg == "..")
    {
        return false;
    }

    let norm = normalize_win_verbatim_path(path);
    if !norm.is_absolute() {
        return false;
    }

    let mut segments: Vec<String> = Vec::new();
    for comp in norm.components() {
        match comp {
            Component::Prefix(prefix) => {
                use std::path::Prefix;
                match prefix.kind() {
                    Prefix::Disk(_) | Prefix::VerbatimDisk(_) => {}
                    _ => return false,
                }
            }
            Component::RootDir => {}
            Component::CurDir => {}
            Component::ParentDir => return false,
            Component::Normal(os) => {
                let s = os.to_string_lossy().trim().to_ascii_lowercase();
                if s.is_empty() || s == "." || s == ".." {
                    return false;
                }
                segments.push(s);
            }
        }
    }

    // Drive root (`C:\`, `D:\`) is strictly forbidden.
    if segments.is_empty() {
        return false;
    }

    // Reject protected top-level OS / user roots and protected user profile folders.
    let protected_exact: &[&[&str]] = &[
        &["windows"],
        &["program files"],
        &["program files (x86)"],
        &["programdata"],
        &["users"],
    ];
    if protected_exact.iter().any(|root| {
        segments.len() == root.len()
            && segments
                .iter()
                .zip(root.iter())
                .all(|(s, r)| s.as_str() == *r)
    }) {
        return false;
    }

    // Under `\Windows`, ONLY `\Windows\Temp` (exact) is permitted as a temp root.
    if segments[0] == "windows" && segments.as_slice() != ["windows", "temp"] {
        return false;
    }

    // Under `\Users\...`, reject `\Users\<any>` (even if username is "Temp") and
    // standard user folders (`Desktop`, `Documents`, `Downloads`, `AppData`, `AppData\Local`, `AppData\Roaming`).
    if segments[0] == "users" {
        if segments.len() == 2 {
            return false;
        }
        let user_rel = &segments[2..];
        let protected_user_rel: &[&[&str]] = &[
            &["desktop"],
            &["documents"],
            &["downloads"],
            &["appdata"],
            &["appdata", "local"],
            &["appdata", "roaming"],
            &["appdata", "locallow"],
            &["pictures"],
            &["videos"],
            &["music"],
            &["onedrive"],
        ];
        if protected_user_rel.iter().any(|root| {
            user_rel.len() == root.len()
                && user_rel
                    .iter()
                    .zip(root.iter())
                    .all(|(s, r)| s.as_str() == *r)
        }) {
            return false;
        }
    }

    // Leaf directory name must look like a temp directory (`temp` / `tmp`),
    // OR be strictly nested beneath `\AppData\Local\Temp\`.
    let Some(leaf) = segments.last() else {
        return false;
    };
    let leaf_is_temp = matches!(leaf.as_str(), "temp" | "tmp");
    let under_appdata_local_temp = segments
        .windows(3)
        .enumerate()
        .any(|(idx, w)| {
            w[0] == "appdata"
                && w[1] == "local"
                && w[2] == "temp"
                && idx + 3 < segments.len()
        });
    if !leaf_is_temp && !under_appdata_local_temp {
        return false;
    }

    // If the path exists on disk, verify it is a real directory and NOT a symlink/reparse point.
    if let Ok(meta) = fs::symlink_metadata(&norm) {
        if is_reparse_point(&meta) || !meta.is_dir() {
            return false;
        }
    }

    true
}

/// Validates that `candidate` is a strict, non-symlink/non-reparse descendant of `root`.
/// Rejects parent traversal (`..`), `root` itself, symlinks/junctions, and out-of-root paths.
/// Normalizes Windows `\\?\` verbatim prefixes consistently before checking ancestry.
pub fn is_safe_cleanup_child(root: &Path, candidate: &Path) -> bool {
    let norm_root = normalize_win_verbatim_path(root);
    let norm_cand = normalize_win_verbatim_path(candidate);
    if norm_cand
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return false;
    }
    if !norm_root.is_absolute() || !norm_cand.is_absolute() {
        return false;
    }
    let Ok(root_meta) = fs::symlink_metadata(&norm_root) else {
        return false;
    };
    if !root_meta.is_dir() || is_reparse_point(&root_meta) {
        return false;
    }
    let Ok(cand_meta) = fs::symlink_metadata(&norm_cand) else {
        return false;
    };
    if is_reparse_point(&cand_meta) {
        return false;
    }
    let Ok(canon_root) = fs::canonicalize(&norm_root) else {
        return false;
    };
    let Ok(canon_cand) = fs::canonicalize(&norm_cand) else {
        return false;
    };
    if canon_cand == canon_root || !canon_cand.starts_with(&canon_root) {
        return false;
    }
    // Check every intermediate directory between `norm_root` and `norm_cand` for reparse points.
    let Ok(rel) = norm_cand.strip_prefix(&norm_root) else {
        // Handle case differences on Windows by stripping via canonicalized paths.
        let Ok(canon_rel) = canon_cand.strip_prefix(&canon_root) else {
            return false;
        };
        let mut cur = norm_root;
        for comp in canon_rel.components() {
            cur.push(comp);
            let Ok(m) = fs::symlink_metadata(&cur) else {
                return false;
            };
            if is_reparse_point(&m) {
                return false;
            }
        }
        return true;
    };
    let mut cur = norm_root;
    for comp in rel.components() {
        cur.push(comp);
        let Ok(m) = fs::symlink_metadata(&cur) else {
            return false;
        };
        if is_reparse_point(&m) {
            return false;
        }
    }
    true
}

/// Validates and deduplicates requested BCD deletevalue targets against the strict allowlist.
pub fn validate_bcd_delete_flags(flags: &[String]) -> Result<Vec<String>, String> {
    if flags.is_empty() {
        return Err("No BCD timer flags were provided.".to_string());
    }
    let mut clean = Vec::new();
    for raw in flags {
        let lower = raw.trim().to_ascii_lowercase();
        if !ALLOWED_BCD_FLAGS.contains(&lower.as_str()) {
            return Err(format!(
                "Refused: '{raw}' is not on the allowed BCD timer flag allowlist."
            ));
        }
        if !clean.iter().any(|existing: &String| existing == &lower) {
            clean.push(lower);
        }
    }
    Ok(clean)
}

/// Validates integrity repair mode against `"dism_sfc"` / `"sfc_only"`.
pub fn validate_integrity_mode(mode: &str) -> Result<&'static str, String> {
    match mode.trim().to_ascii_lowercase().as_str() {
        "dism_sfc" => Ok("dism_sfc"),
        "sfc_only" => Ok("sfc_only"),
        other => Err(format!(
            "Invalid integrity repair mode '{other}' (expected 'dism_sfc' or 'sfc_only')."
        )),
    }
}

/// Validates cleanup target ID against `"wu_cache"` / `"temp_files"` / `"winsxs"`.
pub fn validate_cleanup_target(target_id: &str) -> Result<CleanupTargetId, String> {
    match target_id.trim().to_ascii_lowercase().as_str() {
        "wu_cache" => Ok(CleanupTargetId::WuCache),
        "temp_files" => Ok(CleanupTargetId::TempFiles),
        "winsxs" => Ok(CleanupTargetId::Winsxs),
        other => Err(format!("Invalid cleanup target '{other}'.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MockSystemStore;

    fn encode_utf16le(text: &str) -> Vec<u8> {
        text.encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect()
    }

    fn encode_multi_sz(entries: &[&str]) -> Vec<u8> {
        let mut units = Vec::new();
        for s in entries {
            units.extend(s.encode_utf16());
            units.push(0);
        }
        units.push(0);
        units.into_iter().flat_map(|u| u.to_le_bytes()).collect()
    }

    #[test]
    fn pending_reboot_ignores_pending_file_rename_operations_alone() {
        let store = MockSystemStore::new();
        store.seed(
            RegHive::Hklm,
            COMPUTER_NAME_PENDING_KEY,
            "ComputerName",
            RegValue::String("RIG-ONE".into()),
        );
        store.seed(
            RegHive::Hklm,
            COMPUTER_NAME_ACTIVE_KEY,
            "ComputerName",
            RegValue::String("RIG-ONE".into()),
        );
        store.seed(
            RegHive::Hklm,
            SESSION_MANAGER_KEY,
            PENDING_FILE_RENAME_VALUE,
            RegValue::Binary(encode_multi_sz(&[
                r"\??\C:\Temp\a.dll",
                "",
                r"\??\C:\Temp\b.dll",
                r"\??\C:\Temp\c.dll",
            ])),
        );

        let audit = evaluate_pending_reboot(&store);
        assert!(
            !audit.reboot_pending,
            "PendingFileRenameOperations alone must NOT set reboot_pending"
        );
        assert_eq!(audit.pending_file_rename_count, 2);
        assert!(audit.markers.is_empty());

        // CBS\RebootPending triggers authoritative reboot_pending
        store.seed_key(RegHive::Hklm, CBS_REBOOT_PENDING_KEY);
        let cbs = evaluate_pending_reboot(&store);
        assert!(cbs.reboot_pending);
        assert!(cbs.cbs_reboot_pending);
        assert!(cbs.markers.iter().any(|m| m.contains("CBS\\RebootPending")));

        // WindowsUpdate\RebootRequired triggers authoritative reboot_pending
        let store_wu = MockSystemStore::new();
        store_wu.seed_key(RegHive::Hklm, WU_REBOOT_REQUIRED_KEY);
        let wu = evaluate_pending_reboot(&store_wu);
        assert!(wu.reboot_pending);
        assert!(wu.wu_reboot_required);

        // ComputerName mismatch triggers authoritative reboot_pending
        let store_rn = MockSystemStore::new();
        store_rn.seed(
            RegHive::Hklm,
            COMPUTER_NAME_PENDING_KEY,
            "ComputerName",
            RegValue::String("GAMING-PC-NEW".into()),
        );
        store_rn.seed(
            RegHive::Hklm,
            COMPUTER_NAME_ACTIVE_KEY,
            "ComputerName",
            RegValue::String("GAMING-PC".into()),
        );
        let rn = evaluate_pending_reboot(&store_rn);
        assert!(rn.reboot_pending);
        assert!(rn.computer_rename_pending);
    }

    #[test]
    fn system_protection_evaluates_interval_and_policy() {
        let store = MockSystemStore::new();
        assert!(!evaluate_system_protection(&store).enabled);

        store.seed(
            RegHive::Hklm,
            SYSTEM_RESTORE_PATH,
            SYSTEM_RESTORE_RP_INTERVAL,
            RegValue::Dword(1),
        );
        let on = evaluate_system_protection(&store);
        assert!(on.enabled);
        assert!(!on.disabled_by_policy);

        // Policy DisableSR=1 overrides RPSessionInterval=1
        store.seed(
            RegHive::Hklm,
            SYSTEM_RESTORE_POLICY_PATH,
            SYSTEM_RESTORE_DISABLE_POLICY,
            RegValue::Dword(1),
        );
        let pol = evaluate_system_protection(&store);
        assert!(!pol.enabled);
        assert!(pol.disabled_by_policy);
    }

    #[test]
    fn bcd_parser_is_locale_agnostic_and_classifies_honestly() {
        let stock_en = r#"
Windows Boot Loader
-------------------
identifier              {current}
device                  partition=C:
osdevice                partition=C:
nx                      OptIn
"#;
        let stock = parse_bcdedit_enum_output(stock_en);
        assert!(stock.read_ok);
        assert_eq!(stock.status, "stock");
        assert!(stock.removable_flags.is_empty());

        let action_en = r#"
Windows Boot Loader
identifier              {current}
useplatformclock        Yes
disabledynamictick      Yes
"#;
        let en = parse_bcdedit_enum_output(action_en);
        assert_eq!(en.status, "action");
        assert_eq!(en.useplatformclock, Some(true));
        assert_eq!(en.disabledynamictick, Some(true));
        assert_eq!(
            en.removable_flags,
            vec!["useplatformclock", "disabledynamictick"]
        );

        let action_de = r#"
Windows-Startladeprogramm
Bezeichner              {current}
useplatformtick         Ja
useplatformclock        Nein
"#;
        let de = parse_bcdedit_enum_output(action_de);
        assert_eq!(de.status, "action");
        assert_eq!(de.useplatformtick, Some(true));
        assert_eq!(de.useplatformclock, Some(false));

        let info_only = r#"
identifier              {current}
disabledynamictick      Ja
"#;
        let info = parse_bcdedit_enum_output(info_only);
        assert_eq!(info.status, "info");
        assert_eq!(info.headline, "Non-Default");
        assert!(info.detail.contains("C-state"));
        assert_eq!(info.removable_flags, vec!["disabledynamictick"]);

        assert!(validate_bcd_delete_flags(&["useplatformclock".into()]).is_ok());
        assert!(validate_bcd_delete_flags(&["USEPLATFORMCLOCK".into()]).is_ok());
        assert!(validate_bcd_delete_flags(&["bootstatuspolicy".into()]).is_err());

        // German Windows bcdedit /enum {current} with mixed case, extra whitespace & tscsyncpolicy
        let full_de = "
Windows-Startladeprogramm
-------------------------
Bezeichner              {current}
device                  partition=C:
  USEPLATFORMCLOCK        Ja
  disabledynamictick      Ja
  tscsyncpolicy           Erweitert
";
        let parsed_de = parse_bcdedit_enum_output(full_de);
        assert!(parsed_de.read_ok);
        assert_eq!(parsed_de.status, "action");
        assert_eq!(parsed_de.useplatformclock, Some(true));
        assert_eq!(parsed_de.disabledynamictick, Some(true));
        assert_eq!(parsed_de.tscsyncpolicy.as_deref(), Some("Erweitert"));
        assert_eq!(
            parsed_de.removable_flags,
            vec!["useplatformclock", "disabledynamictick", "tscsyncpolicy"]
        );

        let stock_de = "
Windows-Startladeprogramm
-------------------------
Bezeichner              {current}
device                  partition=C:
nx                      OptIn
";
        let parsed_stock_de = parse_bcdedit_enum_output(stock_de);
        assert_eq!(parsed_stock_de.status, "stock");
        assert!(parsed_stock_de.removable_flags.is_empty());
    }

    #[test]
    fn decode_windows_cli_output_handles_utf8_and_utf16le_with_or_without_bom() {
        let utf8 = b"Operation completed successfully.\r\n";
        assert_eq!(decode_windows_cli_output(utf8), "Operation completed successfully.\r\n");

        let mut with_bom = vec![0xFF, 0xFE];
        with_bom.extend(encode_utf16le("Verification 100% complete."));
        assert_eq!(decode_windows_cli_output(&with_bom), "Verification 100% complete.");

        // Raw BOM-less UTF-16LE (simulated sfc.exe /scannow piped stdout)
        let raw_sfc = encode_utf16le("Beginning system scan. This process will take some time.");
        assert_eq!(
            decode_windows_cli_output(&raw_sfc),
            "Beginning system scan. This process will take some time."
        );
    }

    #[test]
    fn is_safe_cleanup_child_blocks_root_traversal_and_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("cleanup_root");
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();

        let real_file = root.join("temp.dat");
        fs::write(&real_file, b"ok").unwrap();
        let outside_file = outside.join("keep.dat");
        fs::write(&outside_file, b"keep").unwrap();

        assert!(is_safe_cleanup_child(&root, &real_file));
        assert!(!is_safe_cleanup_child(&root, &root));
        assert!(!is_safe_cleanup_child(&root, &outside_file));
        assert!(!is_safe_cleanup_child(
            &root,
            &root.join("..").join("outside").join("keep.dat")
        ));

        let link_path = root.join("evil_link");
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_dir(&outside, &link_path).is_ok();
        #[cfg(not(windows))]
        let linked = std::os::unix::fs::symlink(&outside, &link_path).is_ok();
        if linked {
            assert!(!is_safe_cleanup_child(&root, &link_path));
            assert!(!is_safe_cleanup_child(&root, &link_path.join("keep.dat")));
        }

        #[cfg(windows)]
        {
            let verb_root = std::path::PathBuf::from(format!(r"\\?\{}", root.display()));
            let verb_file = std::path::PathBuf::from(format!(r"\\?\{}", real_file.display()));
            let verb_outside = std::path::PathBuf::from(format!(r"\\?\{}", outside_file.display()));
            assert!(is_safe_cleanup_child(&verb_root, &real_file));
            assert!(is_safe_cleanup_child(&root, &verb_file));
            assert!(is_safe_cleanup_child(&verb_root, &verb_file));
            assert!(!is_safe_cleanup_child(&verb_root, &verb_root));
            assert!(!is_safe_cleanup_child(&verb_root, &verb_outside));
        }
    }

    #[test]
    fn count_pending_file_renames_preserves_empty_delete_pairs_in_string() {
        // Two delete-on-reboot entries represented as (src, "") pairs separated by NUL
        let val = RegValue::String("\\??\\C:\\Temp\\a.dll\0\0\\??\\C:\\Temp\\b.dll\0\0".into());
        assert_eq!(count_pending_file_renames(&val), 2);
        assert_eq!(count_pending_file_renames(&RegValue::String("\0\0".into())), 0);
    }

    #[test]
    fn bcd_parser_surfaces_unknown_locale_tokens_and_tscsyncpolicy_message() {
        // Unrecognized localized token must NOT silently disappear as Stock
        let unknown_loc = "identifier {current}\nuseplatformclock ZZZ_LOCALIZED\n";
        let audit = parse_bcdedit_enum_output(unknown_loc);
        assert_eq!(audit.status, "info");
        assert_eq!(audit.removable_flags, vec!["useplatformclock"]);
        assert_eq!(audit.flags[0].raw_value, "ZZZ_LOCALIZED");
        assert_eq!(audit.flags[0].enabled, None);

        // Additional covered locales (IT / NL / JA / ZH / KO / SV / CS)
        assert_eq!(parse_localized_bcd_bool("sì"), Some(true));
        assert_eq!(parse_localized_bcd_bool("nee"), Some(false));
        assert_eq!(parse_localized_bcd_bool("はい"), Some(true));
        assert_eq!(parse_localized_bcd_bool("否"), Some(false));
        assert_eq!(parse_localized_bcd_bool("아니요"), Some(false));
        assert_eq!(parse_localized_bcd_bool("ano"), Some(true));

        // tscsyncpolicy alone must NOT report disabledynamictick text
        let tsc_only = parse_bcdedit_enum_output("identifier {current}\ntscsyncpolicy Enhanced\n");
        assert_eq!(tsc_only.status, "info");
        assert!(tsc_only.detail.contains("tscsyncpolicy"));
        assert!(!tsc_only.detail.contains("disabledynamictick"));

        // Non-admin vs elevated failure headline
        let elevated_err = classify_bcd_timers(None, None, None, None, "bcdedit_failed", false);
        assert_eq!(elevated_err.headline, "Unavailable");

        // BCD allowlist rejects hostile inputs
        assert!(validate_bcd_delete_flags(&["useplatformclock; whoami".into()]).is_err());
        assert!(validate_bcd_delete_flags(&["../bootmgr".into()]).is_err());
        assert!(validate_bcd_delete_flags(&[]).is_err());

        // UTF-16LE short line direct helper + trailing whitespace + embedded NULs
        let single_umlaut = encode_utf16le("ü\0  ");
        assert_eq!(decode_utf16le_bytes(&single_umlaut), "ü  ");
    }

    #[test]
    fn is_safe_temp_root_blocks_drive_os_user_and_non_temp_roots() {
        for bad in [
            r"C:\",
            r"D:\",
            r"C:\Users",
            r"C:\Users\Alice",
            r"C:\Users\Temp",
            r"C:\Users\Alice\Desktop",
            r"C:\Users\Alice\Documents",
            r"C:\Users\Alice\Downloads",
            r"C:\Users\Alice\AppData",
            r"C:\Users\Alice\AppData\Local",
            r"C:\Users\Alice\AppData\Roaming",
            r"C:\Windows",
            r"C:\Windows\System32",
            r"C:\Windows\System32\Temp",
            r"C:\Program Files",
            r"C:\Program Files (x86)",
            r"C:\ProgramData",
            r"D:\Games",
            r"C:\Users\Alice\AppData\Local\Temp\..\Desktop",
            r"Temp",
            r"\\server\share\Temp",
            "",
        ] {
            assert!(
                !is_safe_temp_root(Path::new(bad)),
                "is_safe_temp_root MUST reject '{bad}'"
            );
        }

        for good in [
            r"C:\Users\Alice\AppData\Local\Temp",
            r"C:\Users\Alice\AppData\Local\Temp\session-01",
            r"C:\Windows\Temp",
            r"D:\Temp",
            r"E:\work\tmp",
        ] {
            assert!(
                is_safe_temp_root(Path::new(good)),
                "is_safe_temp_root MUST accept '{good}'"
            );
        }

        // Verify real symlink / non-directory on disk is rejected even if named "Temp"
        let tmp = tempfile::tempdir().unwrap();
        let real_temp = tmp.path().join("Temp");
        fs::create_dir_all(&real_temp).unwrap();
        assert!(is_safe_temp_root(&real_temp));

        let file_named_tmp = tmp.path().join("tmp");
        fs::write(&file_named_tmp, b"not a dir").unwrap();
        assert!(!is_safe_temp_root(&file_named_tmp));

        let outside = tmp.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        let sym_temp = tmp.path().join("sub").join("Temp");
        fs::create_dir_all(sym_temp.parent().unwrap()).unwrap();
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_dir(&outside, &sym_temp).is_ok();
        #[cfg(not(windows))]
        let linked = std::os::unix::fs::symlink(&outside, &sym_temp).is_ok();
        if linked {
            assert!(!is_safe_temp_root(&sym_temp));
        }
    }
}
