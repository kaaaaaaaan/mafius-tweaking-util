//! Platform-independent core, parsers, fingerprinting, cross-app collision
//! guard, hard safety blocklists, confidence scoring, and native `.reg` backup
//! serialization for the **App Uninstaller** module (Pass 1).
//!
//! All Win32 registry enumeration, process/file-lock detection, Recycle Bin
//! deletion, `MoveFileExW`, SCM, Task Scheduler, and AppX execution lives in
//! `src-tauri/` (Pass 2).

use crate::tweaks::services::ensure_service_not_protected;
use crate::types::RegHive;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Maximum recursion depth accepted by the Valve KeyValues (VDF/ACF) parser.
const MAX_VDF_DEPTH: usize = 16;

/// Generic, non-distinctive words stripped during tokenization so fuzzy/token
/// matching can never target shared or generic folders/keys.
pub const GENERIC_STOP_WORDS: &[&str] = &[
    "app",
    "apps",
    "game",
    "games",
    "client",
    "tool",
    "tools",
    "setup",
    "installer",
    "update",
    "updater",
    "runtime",
    "runtimes",
    "driver",
    "drivers",
    "windows",
    "microsoft",
    "system",
    "common",
    "files",
    "program",
    "programs",
    "data",
    "local",
    "roaming",
    "pro",
    "free",
    "lite",
    "studio",
    "edition",
    "helper",
    "service",
    "services",
    "launcher",
    "software",
    "redistributable",
    "sdk",
    "addon",
    "core",
    "base",
    "desktop",
    "player",
    "bridge",
    "capture",
    "control",
    "manager",
    "security",
    "utility",
    "suite",
    "framework",
    "package",
    "packages",
    "plugin",
    "plugins",
    "audio",
    "ethernet",
    "graphics",
    "display",
    "chipset",
    "master",
];

/// Shared multi-product vendor brand stems that must NEVER be promoted as a
/// standalone leading brand stem in `exact_names` or `exe_stems`.
pub const SHARED_VENDOR_BRAND_STEMS: &[&str] = &[
    "microsoft",
    "nvidia",
    "amd",
    "intel",
    "google",
    "mozilla",
    "riot",
    "valve",
    "adobe",
    "logitech",
    "realtek",
    "asus",
    "asustek",
    "ubisoft",
    "blizzard",
    "electronic",
    "oracle",
    "apple",
    "corsair",
    "razer",
    "steelseries",
    "epic",
    "steam",
    "windows",
    "java",
    "python",
    "open",
    "better",
    "hyperx",
    "gigabyte",
    "msi",
    "hp",
    "dell",
    "lenovo",
    "samsung",
    "sony",
    "meta",
    "amazon",
    "autodesk",
    "jetbrains",
    "blackmagic",
    "elgato",
    "creative",
    "broadcom",
    "qualcomm",
    "mediatek",
    "acer",
    "toshiba",
    "brother",
    "epson",
    "canon",
];

/// Generic executable stems excluded from `AppFingerprints.exe_stems` and
/// trace/Prefetch/shortcut stem matching.
pub const GENERIC_EXE_STEMS: &[&str] = &[
    "msiexec",
    "steam",
    "setup",
    "installer",
    "install",
    "uninstall",
    "unins000",
    "unins001",
    "unins002",
    "uninst",
    "updater",
    "update",
    "helper",
    "crashhandler",
    "vc_redist",
    "dxsetup",
    "cmd",
    "powershell",
    "pwsh",
    "rundll32",
    "regsvr32",
    "explorer",
    "dotnet",
    "launcher",
    "bootstrapper",
    "winget",
    "squirrel",
    "electron",
    "service",
    "daemon",
    "agent",
    "client",
    "server",
    "console",
    "app",
    "main",
    "run",
    "start",
    "config",
    "settings",
    "patch",
    "patcher",
    "repair",
    "modify",
    "remove",
];

/// Shared vendor registry root names that must NEVER be deleted as a whole
/// `RegistryKey` (only specific product leaf subkeys or individual values may
/// be targeted beneath them).
pub const PROTECTED_REGISTRY_VENDOR_ROOTS: &[&str] = &[
    "microsoft",
    "windows",
    "valve",
    "riot games",
    "nvidia corporation",
    "amd",
    "intel",
    "google",
    "mozilla",
    "logitech",
    "realtek",
    "asus",
    "asustek",
    "electronic arts",
    "ubisoft",
    "blizzard entertainment",
];

// ---------------------------------------------------------------------------
// 1. Data Models
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppSource {
    Win32Machine,
    Win32User,
    Steam,
    WindowsApp,
}

impl AppSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            AppSource::Win32Machine => "win32_machine",
            AppSource::Win32User => "win32_user",
            AppSource::Steam => "steam",
            AppSource::WindowsApp => "windows_app",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledApp {
    pub id: String,
    pub display_name: String,
    pub publisher: Option<String>,
    pub display_version: Option<String>,
    pub install_date: Option<String>,
    pub estimated_size_kb: Option<u64>,
    pub install_location: Option<String>,
    pub uninstall_string: Option<String>,
    pub quiet_uninstall_string: Option<String>,
    pub display_icon: Option<String>,
    pub source: AppSource,
    pub registry_hive: Option<RegHive>,
    pub registry_key_path: Option<String>,
    pub msi_product_code: Option<String>,
    pub steam_app_id: Option<u32>,
    pub appx_package_full_name: Option<String>,
    pub risk_warning: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ScanDepth {
    Safe,
    Moderate,
    Advanced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LeftoverKind {
    File,
    Directory,
    RegistryKey,
    RegistryValue,
    Shortcut,
    Service,
    ScheduledTask,
    StartupEntry,
}

impl LeftoverKind {
    fn sort_rank(self) -> u8 {
        match self {
            LeftoverKind::Directory => 0,
            LeftoverKind::File => 1,
            LeftoverKind::Shortcut => 2,
            LeftoverKind::Service => 3,
            LeftoverKind::ScheduledTask => 4,
            LeftoverKind::StartupEntry => 5,
            LeftoverKind::RegistryKey => 6,
            LeftoverKind::RegistryValue => 7,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Confidence {
    High,
    Medium,
    Low,
}

impl Confidence {
    fn sort_rank(self) -> u8 {
        match self {
            Confidence::High => 0,
            Confidence::Medium => 1,
            Confidence::Low => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftoverItem {
    pub id: String,
    pub kind: LeftoverKind,
    pub hive: Option<RegHive>,
    pub path: String,
    pub value_name: Option<String>,
    pub size_bytes: Option<u64>,
    pub file_count: Option<u64>,
    pub confidence: Confidence,
    pub reason: String,
    pub default_selected: bool,
    pub locked_by: Vec<String>,
    pub risk_note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftoverScanResult {
    pub app_id: String,
    pub app_name: String,
    pub depth: ScanDepth,
    pub scan_duration_ms: u64,
    pub items: Vec<LeftoverItem>,
    pub total_size_bytes: u64,
    pub blocked_count: usize,
    pub scan_truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanupOptions {
    pub move_to_recycle_bin: bool,
    pub schedule_reboot_for_locked: bool,
    pub create_registry_backup: bool,
}

impl Default for CleanupOptions {
    fn default() -> Self {
        Self {
            move_to_recycle_bin: true,
            schedule_reboot_for_locked: true,
            create_registry_backup: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanupFailure {
    pub path: String,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanupReport {
    pub backup_dir: Option<String>,
    pub deleted_count: usize,
    pub recycled_count: usize,
    pub scheduled_on_reboot: Vec<String>,
    pub failed: Vec<CleanupFailure>,
    pub reclaimed_bytes: u64,
    pub blocked_paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UninstallerBackupSummary {
    pub id: String,
    pub app_name: String,
    pub timestamp_utc: String,
    pub backup_dir: String,
    pub reg_file_path: Option<String>,
    pub registry_entry_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParsedUninstallCommand {
    SteamUri {
        app_id: u32,
    },
    AppX {
        package_full_name: String,
    },
    MsiExec {
        product_code: String,
        extra_args: Vec<String>,
    },
    Executable {
        program: String,
        args: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SteamAppManifest {
    pub app_id: u32,
    pub name: String,
    pub install_dir: String,
    pub size_on_disk: u64,
    pub last_updated: Option<u64>,
}

/// Builds a stable, deterministic app identifier from source and normalized key,
/// AppID, or PackageFullName.
pub fn build_app_id(source: AppSource, key_or_id: &str) -> String {
    let norm = key_or_id
        .trim()
        .replace('/', "\\")
        .trim_matches('\\')
        .to_ascii_lowercase();
    format!("{}:{norm}", source.as_str())
}

/// Classifies apps whose removal can break games, Windows features, hardware,
/// or development toolchains. Normal user applications return `None`.
pub fn classify_app_risk(app: &InstalledApp) -> Option<String> {
    let name = app.display_name.trim().to_ascii_lowercase();
    let publisher = app
        .publisher
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    // Kernel anti-cheats
    if name.contains("riot vanguard") || (name == "vanguard" && publisher.contains("riot")) {
        return Some(
            "Kernel anti-cheat driver (Riot Vanguard). Removing it prevents VALORANT and other Riot games from launching until reinstalled and rebooted."
                .to_string(),
        );
    }
    if name.contains("easyanticheat") || name.contains("easy anti-cheat") {
        return Some(
            "Kernel anti-cheat (Easy Anti-Cheat). Removing it prevents protected multiplayer games from launching until repaired."
                .to_string(),
        );
    }
    if name.contains("battleye") {
        return Some(
            "Kernel anti-cheat (BattlEye). Removing it prevents protected multiplayer games from launching until reinstalled."
                .to_string(),
        );
    }
    if name.contains("faceit anti-cheat") || name.contains("faceit ac") {
        return Some(
            "Kernel anti-cheat (FACEIT AC). Removing it blocks FACEIT matchmaking until reinstalled and rebooted."
                .to_string(),
        );
    }

    // VC++ and Universal CRT runtimes
    if (name.contains("visual c++")
        && (name.contains("redistributable")
            || name.contains("runtime")
            || name.contains("minimum")
            || name.contains("additional")
            || publisher.contains("microsoft")))
        || (name.contains("vc++") && (name.contains("redist") || name.contains("runtime")))
        || name.contains("universal crt")
    {
        return Some(
            "Shared Visual C++ runtime library. Removing it can break games and desktop apps that depend on this exact runtime version."
                .to_string(),
        );
    }

    // .NET runtimes & frameworks
    if name.contains(".net runtime")
        || name.contains(".net desktop runtime")
        || name.contains(".net framework")
        || name.contains(".net core")
        || name.contains(".net sdk")
        || name.contains("asp.net core")
        || name.contains("windows desktop runtime")
    {
        return Some(
            "Shared .NET runtime or SDK. Removing it can prevent applications built on this .NET version from starting."
                .to_string(),
        );
    }

    // Windows SDK / Build Tools / MSVC
    if name.contains("windows sdk")
        || name.contains("windows software development kit")
        || name.contains("windows driver kit")
        || name.contains("visual studio build tools")
        || (name.contains("build tools") && publisher.contains("microsoft"))
        || name.contains("msvc ")
        || name.ends_with(" msvc")
        || name == "msvc"
        || name.contains("visual studio installer")
    {
        return Some(
            "Windows SDK or C++ build toolchain component. Removing it may break native builds and dependent developer tools."
                .to_string(),
        );
    }

    // Microsoft Edge WebView2 Runtime
    if name.contains("webview2") || name.contains("edge webview") {
        return Some(
            "Core runtime required by Mafius Tweaking Util and many Windows 11 apps. Removing it will break apps that depend on WebView2."
                .to_string(),
        );
    }

    // Microsoft Edge (main desktop browser package, distinct from WebView2)
    if name == "microsoft edge" || name == "microsoft edge browser" {
        return Some(
            "Caution: Windows 11 system links, widgets, and some dialogs depend on Microsoft Edge."
                .to_string(),
        );
    }

    // Windows Application Compatibility Fix Database
    if name.contains("application compatibility fix database")
        || name.contains("compatibility fix database")
    {
        return Some(
            "Windows application compatibility shim database. Removing it can break application and game compatibility fixes."
                .to_string(),
        );
    }

    // Shared game runtime dependencies
    if name.contains("steamworks common redistributables")
        || (name.contains("steamworks") && name.contains("redistribut"))
        || name.contains("directx")
        || name.contains("xna framework")
        || (name.contains("redistributable")
            && (name.contains("microsoft") || publisher.contains("microsoft")))
        || name.contains("vulkan runtime")
        || name.contains("vulkanrt")
        || (name.contains("vulkan")
            && (name.contains("runtime") || name.contains("loader") || name.contains("sdk")))
        || name == "openal"
        || name.starts_with("openal ")
        || name.contains(" openal")
        || name.contains("physx")
    {
        return Some(
            "Shared game runtime dependency. Removing it can break games that rely on this graphics, audio, or physics runtime."
                .to_string(),
        );
    }

    // Hardware control panels
    if name.contains("nvidia control panel")
        || name.contains("amd software")
        || name.contains("radeon software")
        || name.contains("adrenalin")
        || name.contains("intel graphics command center")
        || name.contains("intel graphics software")
        || name.contains("intel arc control")
        || name.contains("realtek audio console")
        || name.contains("realtek audio control")
        || name.contains("realtek hd audio manager")
    {
        return Some(
            "Hardware control panel for GPU or audio settings. Removing it removes access to vendor display, driver, or audio controls."
                .to_string(),
        );
    }

    // GPU, chipset, audio, and NIC drivers
    let is_nvidia_driver = name.contains("nvidia")
        && (name.contains("graphics driver")
            || name.contains("display driver")
            || name.contains("hd audio driver")
            || name.contains("usb-c driver")
            || name.contains("physx system software")
            || name.contains("cuda toolkit"));
    let is_amd_driver = (name.contains("amd") || name.contains("radeon"))
        && (name.contains("chipset")
            || name.contains("graphics driver")
            || name.contains("display driver")
            || name.contains("catalyst")
            || (name.contains("adrenalin") && (name.contains("driver") || name.contains("software")))
            || name.contains("amd gpio")
            || name.contains("amd psp")
            || name.contains("amd smbus"));
    let is_intel_driver = name.contains("intel")
        && (name.contains("graphics driver")
            || name.contains("display driver")
            || name.contains("chipset")
            || name.contains("management engine")
            || name.contains("network connections")
            || name.contains("ethernet")
            || name.contains("wi-fi")
            || name.contains("wireless")
            || name.contains("bluetooth")
            || name.contains("proset"));
    let is_audio_or_nic_driver = (name.contains("realtek")
        && (name.contains("audio")
            || name.contains("ethernet")
            || name.contains("lan")
            || name.contains("pcie")
            || name.contains("wireless")
            || name.contains("wifi")
            || name.contains("wi-fi")
            || name.contains("bluetooth")
            || name.contains("driver")))
        || name.contains("audio driver")
        || name.contains("sound driver")
        || name.contains("network driver")
        || name.contains("lan driver")
        || name.contains("wi-fi driver")
        || name.contains("wifi driver")
        || name.contains("wireless driver")
        || name.contains("bluetooth driver")
        || name.contains("ethernet driver")
        || name.contains("chipset software")
        || name.contains("chipset driver")
        || name.contains("chipset device software")
        || name.contains("windows driver package");

    if is_nvidia_driver || is_amd_driver || is_intel_driver || is_audio_or_nic_driver {
        return Some(
            "Core hardware driver package (GPU, chipset, audio, or network). Removing it can cause loss of display, audio, or network connectivity."
                .to_string(),
        );
    }

    None
}

// ---------------------------------------------------------------------------
// 2. Parsers (Pure Rust, Locale-Safe, Zero Panics)
// ---------------------------------------------------------------------------

fn has_control_chars(s: &str) -> bool {
    s.chars().any(char::is_control)
}

/// Extracts an MSI product code GUID (`{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`)
/// in uppercase if present anywhere in `input`.
pub fn extract_msi_product_code(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    if bytes.len() < 38 {
        return None;
    }
    for i in 0..=(bytes.len() - 38) {
        if bytes[i] == b'{' && bytes[i + 37] == b'}' && is_guid_body(&bytes[i + 1..i + 37]) {
            if let Ok(guid) = std::str::from_utf8(&bytes[i..i + 38]) {
                return Some(guid.to_ascii_uppercase());
            }
        }
    }
    None
}

/// Validates that `input` (after trimming whitespace) is STRICTLY a standalone
/// `{8-4-4-4-12}` hex MSI product code GUID with no extra prefix or suffix.
pub fn is_strict_msi_product_code(input: &str) -> bool {
    let trimmed = input.trim();
    let bytes = trimmed.as_bytes();
    bytes.len() == 38 && bytes[0] == b'{' && bytes[37] == b'}' && is_guid_body(&bytes[1..37])
}

fn is_guid_body(body: &[u8]) -> bool {
    if body.len() != 36 {
        return false;
    }
    for (idx, &b) in body.iter().enumerate() {
        if matches!(idx, 8 | 13 | 18 | 23) {
            if b != b'-' {
                return false;
            }
        } else if !b.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

fn extract_steam_uninstall_app_id(input: &str) -> Option<u32> {
    const PREFIX: &str = "steam://uninstall/";
    let lower = input.to_ascii_lowercase();
    let pos = lower.find(PREFIX)?;
    let rest = input.get(pos + PREFIX.len()..)?;
    let digits_len = rest
        .bytes()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if digits_len == 0 {
        return None;
    }
    let after = rest.get(digits_len..)?;
    if let Some(ch) = after.chars().next() {
        if !matches!(ch, '"' | '\'' | '/' | '?' | '&' | ' ' | '\t') {
            return None;
        }
    }
    let id: u32 = rest.get(..digits_len)?.parse().ok()?;
    if id == 0 {
        return None;
    }
    Some(id)
}

fn tokenize_windows_args(input: &str) -> Option<Vec<String>> {
    let mut args = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_ascii_whitespace() {
            chars.next();
            continue;
        }
        let mut token = String::new();
        let mut in_quotes = false;
        for c in chars.by_ref() {
            if c == '"' {
                in_quotes = !in_quotes;
            } else if c.is_ascii_whitespace() && !in_quotes {
                break;
            } else {
                token.push(c);
            }
        }
        if in_quotes {
            return None;
        }
        if !token.is_empty() {
            args.push(token);
        }
    }
    Some(args)
}

fn find_unquoted_program_end(s: &str) -> Option<usize> {
    const EXTS: &[&str] = &[".exe", ".msi", ".bat", ".cmd"];
    let lower = s.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut best: Option<usize> = None;

    for ext in EXTS {
        let mut search_from = 0usize;
        while let Some(rel) = lower.get(search_from..).and_then(|sub| sub.find(ext)) {
            let end = search_from + rel + ext.len();
            let valid_boundary = match bytes.get(end) {
                None => true,
                Some(b) => b.is_ascii_whitespace(),
            };
            if valid_boundary {
                best = Some(match best {
                    Some(prev) => prev.min(end),
                    None => end,
                });
                break;
            }
            search_from += rel + ext.len();
        }
    }
    best
}

fn split_program_and_args(trimmed: &str) -> Option<(String, Vec<String>)> {
    if let Some(after_open) = trimmed.strip_prefix('"') {
        let close_idx = after_open.find('"')?;
        let program = after_open.get(..close_idx)?.trim().to_string();
        if program.is_empty() {
            return None;
        }
        let rest = after_open.get(close_idx + 1..).unwrap_or("").trim();
        let args = tokenize_windows_args(rest)?;
        return Some((program, args));
    }

    if let Some(end_idx) = find_unquoted_program_end(trimmed) {
        let program = trimmed.get(..end_idx)?.trim().to_string();
        if program.is_empty() {
            return None;
        }
        let rest = trimmed.get(end_idx..).unwrap_or("").trim();
        let args = tokenize_windows_args(rest)?;
        return Some((program, args));
    }

    let mut parts = tokenize_windows_args(trimmed)?;
    if parts.is_empty() {
        return None;
    }
    let program = parts.remove(0);
    if program.is_empty() {
        return None;
    }
    Some((program, parts))
}

fn is_msiexec_program(program: &str) -> bool {
    let base = program
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(program)
        .trim();
    base.eq_ignore_ascii_case("msiexec.exe") || base.eq_ignore_ascii_case("msiexec")
}

/// Parses a Windows `UninstallString` / `QuietUninstallString` into a structured
/// command. Normalizes `MsiExec /I{GUID}` to `/X` semantics by extracting the
/// product code and stripping `/I`/`/X` flags from `extra_args`.
pub fn parse_uninstall_command(raw: &str) -> Option<ParsedUninstallCommand> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || has_control_chars(trimmed) {
        return None;
    }

    if trimmed.to_ascii_lowercase().contains("steam://uninstall/") {
        return extract_steam_uninstall_app_id(trimmed)
            .map(|app_id| ParsedUninstallCommand::SteamUri { app_id });
    }

    let (program, args) = split_program_and_args(trimmed)?;

    if is_msiexec_program(&program) {
        let mut product_code: Option<String> = None;
        let mut extra_args = Vec::new();
        let mut idx = 0usize;
        while idx < args.len() {
            let arg = &args[idx];
            let lower = arg.to_ascii_lowercase();
            let is_ix_flag = matches!(lower.as_str(), "/i" | "/x" | "-i" | "-x");
            if is_ix_flag {
                if let Some(next) = args.get(idx + 1) {
                    if let Some(guid) = extract_msi_product_code(next) {
                        product_code = Some(guid);
                        idx += 2;
                        continue;
                    }
                }
                idx += 1;
                continue;
            }
            if (lower.starts_with("/i")
                || lower.starts_with("/x")
                || lower.starts_with("-i")
                || lower.starts_with("-x"))
                && arg.len() > 2
            {
                if let Some(guid) = arg.get(2..).and_then(extract_msi_product_code) {
                    product_code = Some(guid);
                    idx += 1;
                    continue;
                }
            }
            if product_code.is_none() {
                if let Some(guid) = extract_msi_product_code(arg) {
                    product_code = Some(guid);
                    idx += 1;
                    continue;
                }
            }
            extra_args.push(arg.clone());
            idx += 1;
        }
        let code = product_code?;
        return Some(ParsedUninstallCommand::MsiExec {
            product_code: code,
            extra_args,
        });
    }

    Some(ParsedUninstallCommand::Executable { program, args })
}

/// Parses a Windows `DisplayIcon` string such as `"C:\Path\app.exe",0`,
/// `C:\Path\app.exe,-101`, or bare `"C:\Path\icon.ico"` into `(clean_path, icon_index)`.
pub fn parse_display_icon_spec(raw: &str) -> Option<(String, i32)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || has_control_chars(trimmed) {
        return None;
    }

    let (path_part, icon_index) = if let Some((left, right)) = trimmed.rsplit_once(',') {
        let right_trimmed = right.trim();
        if let Ok(idx) = right_trimmed.parse::<i32>() {
            (left.trim(), idx)
        } else {
            (trimmed, 0)
        }
    } else {
        (trimmed, 0)
    };

    let unquoted = path_part
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(path_part)
        .trim();

    if unquoted.is_empty() {
        return None;
    }

    Some((unquoted.to_string(), icon_index))
}

#[derive(Debug)]
enum VdfValue {
    Str(String),
    Block(Vec<(String, VdfValue)>),
}

enum VdfToken {
    Str(String),
    LBrace,
    RBrace,
}

fn tokenize_vdf(input: &str) -> Option<Vec<VdfToken>> {
    let mut tokens = Vec::new();
    let mut chars = input.chars().peekable();

    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        if ch == '/' {
            chars.next();
            if chars.peek() == Some(&'/') {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
                continue;
            }
            let mut bare = String::from("/");
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() || matches!(c, '{' | '}' | '"') {
                    break;
                }
                bare.push(c);
                chars.next();
            }
            tokens.push(VdfToken::Str(bare));
            continue;
        }
        if ch == '{' {
            chars.next();
            tokens.push(VdfToken::LBrace);
            continue;
        }
        if ch == '}' {
            chars.next();
            tokens.push(VdfToken::RBrace);
            continue;
        }
        if ch == '"' {
            chars.next();
            let mut s = String::new();
            let mut closed = false;
            while let Some(c) = chars.next() {
                if c == '\\' {
                    match chars.next() {
                        Some('\\') => s.push('\\'),
                        Some('"') => s.push('"'),
                        Some('n') => s.push('\n'),
                        Some('t') => s.push('\t'),
                        Some('r') => s.push('\r'),
                        Some(other) => {
                            s.push('\\');
                            s.push(other);
                        }
                        None => return None,
                    }
                } else if c == '"' {
                    closed = true;
                    break;
                } else {
                    s.push(c);
                }
            }
            if !closed {
                return None;
            }
            tokens.push(VdfToken::Str(s));
            continue;
        }

        let mut bare = String::new();
        while let Some(&c) = chars.peek() {
            if c.is_whitespace() || matches!(c, '{' | '}' | '"') {
                break;
            }
            bare.push(c);
            chars.next();
        }
        tokens.push(VdfToken::Str(bare));
    }

    Some(tokens)
}

fn parse_vdf_block(tokens: &[VdfToken], pos: &mut usize, depth: usize) -> Option<Vec<(String, VdfValue)>> {
    if depth > MAX_VDF_DEPTH {
        return None;
    }
    let mut entries = Vec::new();
    while *pos < tokens.len() {
        match tokens.get(*pos)? {
            VdfToken::RBrace => {
                *pos += 1;
                return Some(entries);
            }
            VdfToken::Str(key) => {
                let key = key.clone();
                *pos += 1;
                match tokens.get(*pos)? {
                    VdfToken::Str(val) => {
                        entries.push((key, VdfValue::Str(val.clone())));
                        *pos += 1;
                    }
                    VdfToken::LBrace => {
                        *pos += 1;
                        let block = parse_vdf_block(tokens, pos, depth + 1)?;
                        entries.push((key, VdfValue::Block(block)));
                    }
                    VdfToken::RBrace => return None,
                }
            }
            VdfToken::LBrace => return None,
        }
    }
    if depth == 0 {
        Some(entries)
    } else {
        None
    }
}

fn vdf_find_block<'a>(entries: &'a [(String, VdfValue)], name: &str) -> Option<&'a [(String, VdfValue)]> {
    for (k, v) in entries {
        if k.eq_ignore_ascii_case(name) {
            if let VdfValue::Block(inner) = v {
                return Some(inner.as_slice());
            }
        }
    }
    None
}

fn vdf_find_str<'a>(entries: &'a [(String, VdfValue)], name: &str) -> Option<&'a str> {
    for (k, v) in entries {
        if k.eq_ignore_ascii_case(name) {
            if let VdfValue::Str(s) = v {
                return Some(s.as_str());
            }
        }
    }
    None
}

/// Parses Steam's `libraryfolders.vdf`, supporting both modern `"path"` sub-blocks
/// and legacy numeric `"1" "D:\\SteamLibrary"` string entries.
pub fn parse_steam_library_folders_vdf(contents: &str) -> Vec<String> {
    let Some(tokens) = tokenize_vdf(contents) else {
        return Vec::new();
    };
    let mut pos = 0usize;
    let Some(root) = parse_vdf_block(&tokens, &mut pos, 0) else {
        return Vec::new();
    };
    let Some(folders) = vdf_find_block(&root, "libraryfolders") else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for (key, val) in folders {
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let raw_path = match val {
            VdfValue::Str(p) => Some(p.as_str()),
            VdfValue::Block(fields) => vdf_find_str(fields, "path"),
        };
        if let Some(p) = raw_path {
            let trimmed = p.trim();
            if trimmed.is_empty() || has_control_chars(trimmed) {
                continue;
            }
            let dedup_key = trimmed
                .replace('/', "\\")
                .trim_end_matches('\\')
                .to_ascii_lowercase();
            if seen.insert(dedup_key) {
                out.push(trimmed.to_string());
            }
        }
    }

    out
}

/// Parses a Steam `appmanifest_<id>.acf` file and extracts core metadata.
pub fn parse_steam_app_manifest_acf(contents: &str) -> Option<SteamAppManifest> {
    let tokens = tokenize_vdf(contents)?;
    let mut pos = 0usize;
    let root = parse_vdf_block(&tokens, &mut pos, 0)?;
    let state = vdf_find_block(&root, "AppState")?;

    let app_id: u32 = vdf_find_str(state, "appid")?.trim().parse().ok()?;
    if app_id == 0 {
        return None;
    }
    let name = vdf_find_str(state, "name")?.trim().to_string();
    let install_dir = vdf_find_str(state, "installdir")?.trim().to_string();
    if name.is_empty() || install_dir.is_empty() || has_control_chars(&name) || has_control_chars(&install_dir) {
        return None;
    }
    let size_on_disk: u64 = vdf_find_str(state, "SizeOnDisk")
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    let last_updated: Option<u64> = vdf_find_str(state, "LastUpdated")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&v| v > 0);

    Some(SteamAppManifest {
        app_id,
        name,
        install_dir,
        size_on_disk,
        last_updated,
    })
}

/// Normalizes `YYYYMMDD` (e.g. `"20260702"`) or valid `YYYY-MM-DD` / ISO-8601
/// date prefixes to `"YYYY-MM-DD"`. Returns `None` on invalid dates or garbage.
pub fn normalize_install_date(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if !trimmed.is_ascii() {
        return None;
    }
    let bytes = trimmed.as_bytes();

    let (y, m, d) = if bytes.len() == 8 && bytes.iter().all(|b| b.is_ascii_digit()) {
        let y: i32 = trimmed.get(0..4)?.parse().ok()?;
        let m: u32 = trimmed.get(4..6)?.parse().ok()?;
        let d: u32 = trimmed.get(6..8)?.parse().ok()?;
        (y, m, d)
    } else if bytes.len() >= 10 && bytes.get(4) == Some(&b'-') && bytes.get(7) == Some(&b'-') {
        if let Some(&sep) = bytes.get(10) {
            if !matches!(sep, b'T' | b't' | b' ') {
                return None;
            }
        }
        let y_str = trimmed.get(0..4)?;
        let m_str = trimmed.get(5..7)?;
        let d_str = trimmed.get(8..10)?;
        if !y_str.bytes().all(|b| b.is_ascii_digit())
            || !m_str.bytes().all(|b| b.is_ascii_digit())
            || !d_str.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let y: i32 = y_str.parse().ok()?;
        let m: u32 = m_str.parse().ok()?;
        let d: u32 = d_str.parse().ok()?;
        (y, m, d)
    } else {
        return None;
    };

    if !(1970..=2100).contains(&y) {
        return None;
    }
    let date = NaiveDate::from_ymd_opt(y, m, d)?;
    Some(date.format("%Y-%m-%d").to_string())
}

// ---------------------------------------------------------------------------
// 3. Normalization, Fingerprinting & Cross-App Collision Guard
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
struct NormalizedFsPath {
    drive: char,
    segments: Vec<String>,
    canonical: String,
}

fn normalize_fs_path_internal(raw: &str) -> Option<NormalizedFsPath> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || has_control_chars(trimmed) {
        return None;
    }

    let mut s = trimmed.replace('/', "\\");

    // Strip Windows verbatim drive prefix (`\\?\C:\...`), but reject `\\?\UNC\...` and raw UNC paths.
    if let Some(rest) = s.strip_prefix("\\\\?\\") {
        let rest_bytes = rest.as_bytes();
        if rest_bytes.len() >= 2 && rest_bytes[0].is_ascii_alphabetic() && rest_bytes[1] == b':' {
            s = rest.to_string();
        } else {
            return None;
        }
    } else if s.starts_with("\\\\") {
        return None;
    }

    let bytes = s.as_bytes();
    if bytes.len() < 2 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
        return None;
    }
    // Reject drive-relative paths like `C:folder\file`.
    if bytes.len() >= 3 && bytes[2] != b'\\' {
        return None;
    }

    let drive = (bytes[0] as char).to_ascii_lowercase();
    let tail = s.get(2..).unwrap_or("");
    let mut segments = Vec::new();
    for seg in tail.split('\\') {
        if seg.is_empty() {
            continue;
        }
        if seg == "." || seg == ".." {
            return None;
        }
        // Reject NTFS alternate data streams (`file:stream`).
        if seg.contains(':') {
            return None;
        }
        segments.push(seg.to_ascii_lowercase());
    }

    let canonical = if segments.is_empty() {
        format!("{drive}:\\")
    } else {
        format!("{drive}:\\{}", segments.join("\\"))
    };

    Some(NormalizedFsPath {
        drive,
        segments,
        canonical,
    })
}

fn segments_are_prefix(prefix: &[String], full: &[String]) -> bool {
    prefix.len() <= full.len() && full.get(..prefix.len()) == Some(prefix)
}

fn segments_are_strict_prefix(prefix: &[String], full: &[String]) -> bool {
    prefix.len() < full.len() && full.get(..prefix.len()) == Some(prefix)
}

fn normalize_registry_path_segments(raw: &str) -> Option<Vec<String>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || has_control_chars(trimmed) {
        return None;
    }
    let normalized = trimmed.replace('/', "\\");
    let mut segments: Vec<String> = Vec::new();
    for seg in normalized.split('\\') {
        if seg.is_empty() {
            continue;
        }
        if seg == ".." {
            return None;
        }
        segments.push(seg.to_ascii_lowercase());
    }
    if segments.is_empty() {
        return None;
    }
    if matches!(
        segments[0].as_str(),
        "hklm"
            | "hkey_local_machine"
            | "hkcu"
            | "hkey_current_user"
            | "hkcr"
            | "hkey_classes_root"
            | "hku"
            | "hkey_users"
            | "hkcc"
            | "hkey_current_config"
    ) {
        segments.remove(0);
    }
    if segments.is_empty() {
        return None;
    }
    Some(segments)
}

fn is_generic_stop_word(word: &str) -> bool {
    GENERIC_STOP_WORDS.contains(&word)
}

fn is_shared_vendor_brand_stem(stem: &str) -> bool {
    SHARED_VENDOR_BRAND_STEMS.contains(&stem)
}

/// Returns `true` if a lowercased executable filename stem (without `.exe`) is
/// specific enough for `Prefetch`, `MuiCache`, `AppCompatFlags`, and `.lnk`
/// matching.
pub fn is_valid_exe_stem(stem: &str) -> bool {
    let lower = stem.trim().to_ascii_lowercase();
    lower.len() >= 4
        && lower
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b' '))
        && !lower.bytes().all(|b| b.is_ascii_digit())
        && !GENERIC_EXE_STEMS.contains(&lower.as_str())
        && !is_generic_stop_word(&lower)
        && !is_shared_vendor_brand_stem(&lower)
        && !lower.starts_with("unins")
        && !lower.ends_with("uninstaller")
        && !lower.ends_with("uninstall")
}

fn extract_clean_exe_stem(raw_path: &str) -> Option<String> {
    let trimmed = raw_path.trim().trim_matches('"');
    let file_name = trimmed.rsplit(['\\', '/']).next()?.trim();
    let (stem, ext) = file_name.rsplit_once('.')?;
    if !ext.eq_ignore_ascii_case("exe") {
        return None;
    }
    let lower = stem.trim().to_ascii_lowercase();
    is_valid_exe_stem(&lower).then_some(lower)
}

fn extract_raw_exe_stems(app: &InstalledApp) -> Vec<String> {
    let mut stems = Vec::new();
    let mut push_path = |p: &str| {
        if let Some(stem) = extract_clean_exe_stem(p) {
            if !stems.contains(&stem) {
                stems.push(stem);
            }
        }
    };

    if let Some(icon) = app.display_icon.as_deref() {
        if let Some((path, _)) = parse_display_icon_spec(icon) {
            if !is_msiexec_program(&path) {
                push_path(&path);
            }
        }
    }
    for cmd_raw in [
        app.uninstall_string.as_deref(),
        app.quiet_uninstall_string.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(ParsedUninstallCommand::Executable { program, .. }) =
            parse_uninstall_command(cmd_raw)
        {
            if !is_msiexec_program(&program) {
                push_path(&program);
            }
        }
    }

    stems
}

fn parent_dir_str(raw_path: &str) -> Option<String> {
    let trimmed = raw_path.trim().trim_matches('"');
    if trimmed.is_empty() || has_control_chars(trimmed) {
        return None;
    }
    let normalized = trimmed.replace('/', "\\");
    let stripped = normalized.trim_end_matches('\\');
    let (parent, leaf) = stripped.rsplit_once('\\')?;
    if parent.is_empty() || leaf.is_empty() {
        return None;
    }
    if parent.len() == 2 && parent.as_bytes()[1] == b':' {
        return Some(format!("{parent}\\"));
    }
    Some(parent.to_string())
}

fn is_protected_effective_install_dir(raw_path: &str) -> bool {
    if is_protected_fs_path(raw_path) {
        return true;
    }
    let Some(norm) = normalize_fs_path_internal(raw_path) else {
        return true;
    };
    if (norm.segments.len() >= 2
        && matches!(
            norm.segments[0].as_str(),
            "program files" | "program files (x86)"
        )
        && norm.segments[1] == "windowsapps")
        || norm.segments.first().map(String::as_str) == Some("windowsapps")
    {
        return true;
    }
    if norm.segments.windows(3).any(|w| {
        w[0] == "appdata"
            && matches!(w[1].as_str(), "roaming" | "local")
            && w[2] == "mafiustweakingutil"
    }) {
        return true;
    }
    if norm.segments.len() >= 5
        && norm.segments[0] == "users"
        && norm.segments[2] == "appdata"
        && norm.segments[3] == "local"
        && norm.segments[4] == "temp"
    {
        return true;
    }
    if norm.segments.ends_with(&[
        "steam".to_string(),
        "steam".to_string(),
        "games".to_string(),
    ]) {
        return true;
    }
    false
}

fn leading_brand_stem(words: &[String]) -> Option<&str> {
    let first = words.first()?;
    if first.chars().count() < 5 {
        return None;
    }
    if !first.chars().all(char::is_alphanumeric) {
        return None;
    }
    if first.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if is_generic_stop_word(first) || is_shared_vendor_brand_stem(first) {
        return None;
    }
    Some(first.as_str())
}

fn insert_unique_owner(map: &mut HashMap<String, Option<String>>, key: String, app_id: &str) {
    match map.get_mut(&key) {
        None => {
            map.insert(key, Some(app_id.to_string()));
        }
        Some(Some(owner)) if owner == app_id => {}
        Some(slot) => {
            *slot = None;
        }
    }
}

fn is_unique_owner(map: &HashMap<String, Option<String>>, key: &str, app_id: &str) -> bool {
    match map.get(key) {
        None => true,
        Some(Some(owner)) => owner == app_id,
        Some(None) => false,
    }
}

struct AppIndex {
    brand_owners: HashMap<String, Option<String>>,
    exe_stem_owners: HashMap<String, Option<String>>,
}

impl AppIndex {
    fn build(all_apps: &[InstalledApp]) -> Self {
        let mut brand_owners = HashMap::new();
        let mut exe_stem_owners = HashMap::new();
        for other in all_apps {
            let norm = normalize_app_name(&other.display_name);
            let words: Vec<String> = norm.split_whitespace().map(str::to_string).collect();
            if let Some(brand) = leading_brand_stem(&words) {
                insert_unique_owner(&mut brand_owners, brand.to_string(), &other.id);
            }
            for stem in extract_raw_exe_stems(other) {
                insert_unique_owner(&mut exe_stem_owners, stem, &other.id);
            }
        }
        Self {
            brand_owners,
            exe_stem_owners,
        }
    }
}

fn candidate_dir_collides_with_other_apps(
    cand: &NormalizedFsPath,
    target_app: &InstalledApp,
    all_apps: &[InstalledApp],
) -> bool {
    let target_norm = normalize_app_name(&target_app.display_name);
    let target_words: Vec<String> = target_norm.split_whitespace().map(str::to_string).collect();
    let target_compact = target_words.concat();
    let leaf_words = cand.segments.last().map(|l| collapse_alnum_words(l)).unwrap_or_default();
    let leaf_norm = leaf_words.join(" ");
    let leaf_compact = leaf_words.concat();
    let leaf_matches_target = !leaf_words.is_empty()
        && (leaf_norm == target_norm
            || leaf_compact == target_compact
            || leading_brand_stem(&target_words)
                .is_some_and(|b| leaf_norm == b || leaf_compact == b));

    for other in all_apps {
        if other.id == target_app.id {
            continue;
        }
        if let Some(other_raw) = other.install_location.as_deref() {
            if let Some(other_loc) = normalize_fs_path_internal(other_raw) {
                if cand.drive == other_loc.drive {
                    if cand.segments == other_loc.segments {
                        return true;
                    }
                    if segments_are_strict_prefix(&cand.segments, &other_loc.segments) {
                        return true;
                    }
                    if is_valid_specific_install_root(&other_loc)
                        && segments_are_strict_prefix(&other_loc.segments, &cand.segments)
                    {
                        return true;
                    }
                }
            }
        }
        if !leaf_words.is_empty() && !leaf_matches_target {
            let other_norm = normalize_app_name(&other.display_name);
            let other_words: Vec<String> =
                other_norm.split_whitespace().map(str::to_string).collect();
            let other_compact = other_words.concat();
            if (!other_norm.is_empty() && (leaf_norm == other_norm || leaf_compact == other_compact))
                || leading_brand_stem(&other_words)
                    .is_some_and(|b| leaf_norm == b || leaf_compact == b)
            {
                return true;
            }
        }
    }
    false
}

fn try_candidate_install_dir(
    raw_dir: &str,
    app: &InstalledApp,
    all_apps: &[InstalledApp],
) -> Option<String> {
    let clean = raw_dir
        .trim()
        .trim_matches('"')
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_string();
    if clean.is_empty() || is_protected_effective_install_dir(&clean) {
        return None;
    }
    let norm = normalize_fs_path_internal(&clean)?;
    if !is_valid_specific_install_root(&norm) {
        return None;
    }
    if candidate_dir_collides_with_other_apps(&norm, app, all_apps) {
        return None;
    }
    Some(clean)
}

/// Safely derives the effective install directory for `app`.
///
/// Prefers `app.install_location` when valid and non-protected; otherwise falls
/// back to the parent directory of `DisplayIcon`, then `UninstallString` /
/// `QuietUninstallString` executables while strictly rejecting protected roots
/// (`\Windows`, `\ProgramData\Package Cache`, `\Program Files`,
/// `%LOCALAPPDATA%\Programs`, `Steam` root, `msiexec.exe`, etc.) and any path
/// colliding with another installed app.
pub fn derive_effective_install_location(
    app: &InstalledApp,
    all_apps: &[InstalledApp],
) -> Option<String> {
    if let Some(raw) = app.install_location.as_deref() {
        if let Some(dir) = try_candidate_install_dir(raw, app, all_apps) {
            return Some(dir);
        }
    }

    if let Some(icon_raw) = app.display_icon.as_deref() {
        if let Some((icon_path, _)) = parse_display_icon_spec(icon_raw) {
            if !is_msiexec_program(&icon_path) {
                if let Some(parent) = parent_dir_str(&icon_path) {
                    if let Some(dir) = try_candidate_install_dir(&parent, app, all_apps) {
                        return Some(dir);
                    }
                }
            }
        }
    }

    for cmd_raw in [
        app.uninstall_string.as_deref(),
        app.quiet_uninstall_string.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(ParsedUninstallCommand::Executable { program, .. }) =
            parse_uninstall_command(cmd_raw)
        {
            if !is_msiexec_program(&program) {
                if let Some(parent) = parent_dir_str(&program) {
                    if let Some(dir) = try_candidate_install_dir(&parent, app, all_apps) {
                        return Some(dir);
                    }
                }
            }
        }
    }

    None
}

fn is_arch_or_tag_token(tok: &str) -> bool {
    if matches!(
        tok,
        "x64" | "x86" | "64bit" | "32bit" | "64-bit" | "32-bit" | "arm64" | "amd64" | "win64"
            | "win32" | "user" | "machine" | "system" | "current user" | "all users"
    ) {
        return true;
    }
    // Locale tags like `en-us`, `fr-fr`, `zh-cn`.
    let b = tok.as_bytes();
    b.len() == 5
        && b[0].is_ascii_alphabetic()
        && b[1].is_ascii_alphabetic()
        && b[2] == b'-'
        && b[3].is_ascii_alphabetic()
        && b[4].is_ascii_alphabetic()
}

fn is_dotted_version(tok: &str) -> bool {
    if !tok.contains('.') {
        return false;
    }
    let trimmed = tok.strip_prefix('v').unwrap_or(tok);
    !trimmed.is_empty()
        && trimmed.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && !trimmed.starts_with('.')
        && !trimmed.ends_with('.')
}

fn is_v_prefixed_version(tok: &str) -> bool {
    if let Some(rest) = tok.strip_prefix('v') {
        !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit() || b == b'.')
    } else {
        false
    }
}

fn strip_parenthesized_noise(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '(' {
            if let Some(rel_close) = chars[i + 1..].iter().position(|&c| c == ')') {
                let inner: String = chars[i + 1..i + 1 + rel_close].iter().collect();
                let inner_norm = inner.trim().to_ascii_lowercase();
                if is_arch_or_tag_token(&inner_norm)
                    || is_dotted_version(&inner_norm)
                    || is_v_prefixed_version(&inner_norm)
                {
                    out.push(' ');
                    i += rel_close + 2;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn collapse_alnum_words(input: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    for ch in input.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            words.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

/// Normalizes an application display name by removing architecture/locale tags,
/// trailing version numbers, and punctuation.
pub fn normalize_app_name(name: &str) -> String {
    let stripped = strip_parenthesized_noise(name.trim());
    let mut parts: Vec<&str> = stripped
        .split_whitespace()
        .map(|p| p.trim_matches(['-', '–', '—', '_', ',', ';', ':']))
        .filter(|p| !p.is_empty())
        .collect();

    while let Some(&last) = parts.last() {
        let lower = last.to_ascii_lowercase();
        if is_arch_or_tag_token(&lower)
            || is_dotted_version(&lower)
            || is_v_prefixed_version(&lower)
        {
            parts.pop();
            if let Some(&prev) = parts.last() {
                let prev_lower = prev.to_ascii_lowercase();
                if matches!(prev_lower.as_str(), "version" | "ver" | "ver.") {
                    parts.pop();
                }
            }
            continue;
        }
        if matches!(lower.as_str(), "version" | "ver" | "ver.") {
            parts.pop();
            continue;
        }
        // Handle split `64 bit` / `32 bit` at the end.
        if lower == "bit" && parts.len() >= 2 {
            let prev = parts[parts.len() - 2];
            if prev == "64" || prev == "32" {
                parts.pop();
                parts.pop();
                continue;
            }
        }
        break;
    }

    let joined = parts.join(" ");
    collapse_alnum_words(&joined).join(" ")
}

fn is_appx_publisher_id(segment: &str) -> bool {
    segment.len() == 13 && segment.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn strip_appx_package_suffix(raw: &str) -> &str {
    let trimmed = raw.trim();
    // PackageFullName form: `<PkgName>_<ver>_<arch>_<resource>__<13-char-pub-id>`
    if let Some((before_double, pub_id)) = trimmed.rsplit_once("__") {
        if is_appx_publisher_id(pub_id) {
            if let Some((pkg_name, rest)) = before_double.split_once('_') {
                if !pkg_name.is_empty() && !rest.is_empty() {
                    return pkg_name;
                }
            }
        }
    }
    // PackageFamilyName form: `<PkgName>_<13-char-pub-id>`
    if let Some((before, pub_id)) = trimmed.rsplit_once('_') {
        if !before.is_empty() && is_appx_publisher_id(pub_id) {
            return before;
        }
    }
    trimmed
}

fn split_camel_case_token(token: &str) -> String {
    let chars: Vec<char> = token.chars().collect();
    if chars.len() <= 1 {
        return token.to_string();
    }
    let mut out = String::with_capacity(token.len() + 8);
    for (i, &curr) in chars.iter().enumerate() {
        if i > 0 && curr.is_ascii_uppercase() {
            let prev = chars[i - 1];
            let next_is_lower = chars.get(i + 1).is_some_and(|n| n.is_ascii_lowercase());
            let split_here = prev.is_ascii_lowercase()
                || (prev.is_ascii_uppercase() && next_is_lower)
                || (prev.is_ascii_digit() && next_is_lower);
            if split_here && !out.ends_with(' ') {
                out.push(' ');
            }
        }
        out.push(curr);
    }
    out
}

/// Formats a raw AppX PackageFamilyName / PackageName / PackageFullName into a
/// clean human-readable fallback display name when `SHLoadIndirectString` and
/// `AppxManifest.xml` cannot resolve a localized title.
pub fn format_appx_fallback_display_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let stripped = strip_appx_package_suffix(trimmed);

    let mut segments: Vec<&str> = stripped
        .split('.')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();

    // Strip leading `Microsoft.` when followed by a product segment.
    while segments.len() > 1 && segments[0].eq_ignore_ascii_case("microsoft") {
        segments.remove(0);
    }

    // Collapse consecutive duplicate segments (e.g., `Clipchamp.Clipchamp` -> `Clipchamp`).
    let mut deduped: Vec<&str> = Vec::with_capacity(segments.len());
    for seg in segments {
        if deduped
            .last()
            .is_some_and(|prev| prev.eq_ignore_ascii_case(seg))
        {
            continue;
        }
        deduped.push(seg);
    }

    let mut words: Vec<String> = Vec::new();
    for seg in deduped {
        for sub in seg.split(['_', ' ']).filter(|s| !s.is_empty()) {
            let expanded = split_camel_case_token(sub);
            for w in expanded.split_whitespace() {
                if !w.is_empty() {
                    words.push(w.to_string());
                }
            }
        }
    }

    if words.is_empty() {
        stripped.to_string()
    } else {
        words.join(" ")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppFingerprints {
    pub target_app_id: String,
    pub normalized_name: String,
    /// Full normalized product names (and compact form without spaces when multi-word)
    /// matched strictly by equality — never by arbitrary substring.
    pub exact_names: Vec<String>,
    /// Normalized publisher string, kept strictly separate so publisher names are
    /// NEVER treated as standalone folder/key deletion targets.
    pub publisher_normalized: Option<String>,
    /// Non-stopword tokens of length >= 4 suitable only for word-boundary checks.
    /// Empty for short names (< 4 chars) or names made solely of short/generic words.
    pub safe_tokens: Vec<String>,
    /// `true` when the app name is too short or generic for token matching; callers
    /// must require exact normalized product-name matches or `InstallLocation`.
    pub short_exact_only: bool,
    /// Non-generic executable stems (len >= 4) derived from `DisplayIcon` /
    /// `UninstallString` / `QuietUninstallString` for `Prefetch`, `MuiCache`,
    /// `AppCompatFlags`, `FeatureUsage`, and `.lnk` matching.
    pub exe_stems: Vec<String>,
    pub target_install_location: Option<String>,
    pub target_registry_key: Option<(RegHive, String)>,
    pub target_msi_product_code: Option<String>,
    pub target_steam_app_id: Option<u32>,
    pub target_appx_package_full_name: Option<String>,
}

impl AppFingerprints {
    /// Returns `true` if a filesystem folder name or registry key leaf equals
    /// the target app's full normalized product name (never a partial substring).
    pub fn matches_leaf_exact(&self, leaf: &str) -> bool {
        let words = collapse_alnum_words(leaf);
        if words.is_empty() {
            return false;
        }
        let norm = words.join(" ");
        let compact = words.concat();
        self.exact_names
            .iter()
            .any(|exact| exact == &norm || exact == &compact)
    }

    /// Returns `true` if a leaf matches one of `safe_tokens` on a whole-word boundary.
    /// Always returns `false` when `short_exact_only` is `true` or `safe_tokens` is empty.
    pub fn matches_leaf_token(&self, leaf: &str) -> bool {
        if self.short_exact_only || self.safe_tokens.is_empty() {
            return false;
        }
        let words = collapse_alnum_words(leaf);
        words
            .iter()
            .any(|w| w.chars().count() >= 4 && self.safe_tokens.contains(w))
    }
}

/// Builds strict, collision-aware matching fingerprints for `app`.
/// Publisher names are never added to `safe_tokens` or `exact_names`.
pub fn build_match_fingerprints(app: &InstalledApp, all_apps: &[InstalledApp]) -> AppFingerprints {
    let index = AppIndex::build(all_apps);
    let derived_install = derive_effective_install_location(app, all_apps);
    build_match_fingerprints_with_index(app, &index, derived_install)
}

fn build_match_fingerprints_with_index(
    app: &InstalledApp,
    index: &AppIndex,
    derived_install: Option<String>,
) -> AppFingerprints {
    let normalized_name = normalize_app_name(&app.display_name);
    let words: Vec<String> = normalized_name
        .split_whitespace()
        .map(str::to_string)
        .collect();

    let mut exact_names = Vec::new();
    let push_exact = |list: &mut Vec<String>, candidate: String| {
        if !candidate.is_empty() && !list.contains(&candidate) {
            list.push(candidate);
        }
    };

    if !normalized_name.is_empty() && !(words.len() == 1 && is_generic_stop_word(&words[0])) {
        push_exact(&mut exact_names, normalized_name.clone());
        if words.len() > 1 {
            let any_non_generic = words.iter().any(|w| !is_generic_stop_word(w));
            let compact = words.concat();
            if any_non_generic && compact.chars().count() >= 6 && compact != normalized_name {
                push_exact(&mut exact_names, compact);
            }
        }
    }

    // Leading unique brand stem (len >= 5, alphanumeric, not generic/shared vendor,
    // and unique among all installed apps).
    if let Some(brand) = leading_brand_stem(&words) {
        if is_unique_owner(&index.brand_owners, brand, &app.id) {
            push_exact(&mut exact_names, brand.to_string());
        }
    }

    // Clean non-generic executable stems from DisplayIcon / UninstallString / QuietUninstallString.
    let exe_stems = extract_raw_exe_stems(app);
    for stem in &exe_stems {
        if stem.chars().count() >= 5
            && stem.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
            && is_unique_owner(&index.exe_stem_owners, stem, &app.id)
            && is_unique_owner(&index.brand_owners, stem, &app.id)
        {
            let stem_words = collapse_alnum_words(stem);
            if !stem_words.is_empty() {
                let norm_stem = stem_words.join(" ");
                if !(stem_words.len() == 1
                    && (is_generic_stop_word(&stem_words[0])
                        || is_shared_vendor_brand_stem(&stem_words[0])))
                {
                    push_exact(&mut exact_names, norm_stem);
                }
            }
        }
    }

    let is_short_name = normalized_name.chars().count() < 4;
    let mut safe_tokens = Vec::new();
    if !is_short_name {
        for word in &words {
            if word.chars().count() < 4 {
                continue;
            }
            if is_generic_stop_word(word) || is_shared_vendor_brand_stem(word) {
                continue;
            }
            if word.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            if !safe_tokens.contains(word) {
                safe_tokens.push(word.clone());
            }
        }
    }

    let short_exact_only = is_short_name || safe_tokens.is_empty();

    let publisher_normalized = app
        .publisher
        .as_deref()
        .map(normalize_app_name)
        .filter(|s| !s.is_empty());

    let target_install_location = derived_install
        .as_deref()
        .and_then(normalize_fs_path_internal)
        .map(|p| p.canonical);

    let target_registry_key = match (app.registry_hive, app.registry_key_path.as_deref()) {
        (Some(hive), Some(path)) => {
            normalize_registry_path_segments(path).map(|segs| (hive, segs.join("\\")))
        }
        _ => None,
    };

    let target_msi_product_code = app
        .msi_product_code
        .as_deref()
        .and_then(extract_msi_product_code);

    AppFingerprints {
        target_app_id: app.id.clone(),
        normalized_name,
        exact_names,
        publisher_normalized,
        safe_tokens,
        short_exact_only,
        exe_stems,
        target_install_location,
        target_registry_key,
        target_msi_product_code,
        target_steam_app_id: app.steam_app_id,
        target_appx_package_full_name: app.appx_package_full_name.clone(),
    }
}

fn is_valid_specific_install_root(norm: &NormalizedFsPath) -> bool {
    norm.segments.len() >= 2
        && !is_protected_container_or_launcher_root(&norm.segments)
        && !is_os_root_descendant(&norm.segments)
}

fn leaf_matches_other_app(leaf: &str, other_fp: &AppFingerprints) -> bool {
    if other_fp.matches_leaf_exact(leaf) {
        return true;
    }
    if other_fp.matches_leaf_token(leaf) {
        // Avoid false collision solely from a shared generic token already filtered out.
        return true;
    }
    false
}

fn collision_reason(
    item: &LeftoverItem,
    target_app: &InstalledApp,
    all_apps: &[InstalledApp],
) -> Option<String> {
    let index = AppIndex::build(all_apps);
    collision_reason_with_index(item, target_app, all_apps, &index)
}

fn collision_reason_with_index(
    item: &LeftoverItem,
    target_app: &InstalledApp,
    all_apps: &[InstalledApp],
    index: &AppIndex,
) -> Option<String> {
    match item.kind {
        LeftoverKind::File | LeftoverKind::Directory | LeftoverKind::Shortcut => {
            let cand = normalize_fs_path_internal(&item.path)?;
            let target_install = target_app
                .install_location
                .as_deref()
                .and_then(normalize_fs_path_internal)
                .filter(is_valid_specific_install_root);

            let matches_target_install = target_install.as_ref().is_some_and(|t| {
                cand.drive == t.drive && segments_are_prefix(&t.segments, &cand.segments)
            });

            let target_fp = build_match_fingerprints_with_index(target_app, index, None);

            for other in all_apps {
                if other.id == target_app.id {
                    continue;
                }
                if let Some(other_raw) = other.install_location.as_deref() {
                    if let Some(other_loc) = normalize_fs_path_internal(other_raw) {
                        if cand.drive == other_loc.drive {
                            if cand.segments == other_loc.segments {
                                return Some(format!(
                                    "Path equals install location of '{}'",
                                    other.display_name
                                ));
                            }
                            if segments_are_strict_prefix(&cand.segments, &other_loc.segments) {
                                return Some(format!(
                                    "Path is an ancestor directory of '{}'",
                                    other.display_name
                                ));
                            }
                            if is_valid_specific_install_root(&other_loc)
                                && segments_are_strict_prefix(&other_loc.segments, &cand.segments)
                            {
                                return Some(format!(
                                    "Path lies inside install location of '{}'",
                                    other.display_name
                                ));
                            }
                        }
                    }
                }

                if !matches_target_install {
                    if let Some(leaf) = cand.segments.last() {
                        // Do not compare file extensions verbatim; strip extension for files/shortcuts.
                        let leaf_stem =
                            if matches!(item.kind, LeftoverKind::File | LeftoverKind::Shortcut) {
                                leaf.rsplit_once('.')
                                    .map(|(stem, _)| stem)
                                    .unwrap_or(leaf.as_str())
                            } else {
                                leaf.as_str()
                            };
                        let other_fp = build_match_fingerprints_with_index(other, index, None);
                        if other_fp.matches_leaf_exact(leaf_stem) {
                            return Some(format!(
                                "Leaf name matches installed app '{}'",
                                other.display_name
                            ));
                        }
                        if !target_fp.matches_leaf_exact(leaf_stem)
                            && leaf_matches_other_app(leaf_stem, &other_fp)
                            && !target_fp.matches_leaf_token(leaf_stem)
                        {
                            return Some(format!(
                                "Leaf name matches token of installed app '{}'",
                                other.display_name
                            ));
                        }
                    }
                }
            }
            None
        }
        LeftoverKind::StartupEntry => {
            if item.hive.is_none() {
                let as_file = LeftoverItem {
                    kind: LeftoverKind::File,
                    ..item.clone()
                };
                return collision_reason_with_index(&as_file, target_app, all_apps, index);
            }
            None
        }
        LeftoverKind::RegistryKey => {
            let hive = item.hive?;
            let cand_segs = normalize_registry_path_segments(&item.path)?;
            let target_reg =
                match (target_app.registry_hive, target_app.registry_key_path.as_deref()) {
                    (Some(th), Some(tp)) => normalize_registry_path_segments(tp).map(|s| (th, s)),
                    _ => None,
                };
            let is_target_uninstall_key = target_reg
                .as_ref()
                .is_some_and(|(th, ts)| *th == hive && &cand_segs == ts);

            for other in all_apps {
                if other.id == target_app.id {
                    continue;
                }
                if let (Some(oh), Some(op)) =
                    (other.registry_hive, other.registry_key_path.as_deref())
                {
                    if oh == hive {
                        if let Some(other_segs) = normalize_registry_path_segments(op) {
                            if cand_segs == other_segs {
                                return Some(format!(
                                    "Registry key belongs to installed app '{}'",
                                    other.display_name
                                ));
                            }
                            if segments_are_strict_prefix(&cand_segs, &other_segs) {
                                return Some(format!(
                                    "Registry key is an ancestor of '{}' key",
                                    other.display_name
                                ));
                            }
                            if !is_protected_registry_container_segments(&other_segs)
                                && segments_are_strict_prefix(&other_segs, &cand_segs)
                            {
                                return Some(format!(
                                    "Registry key lies inside '{}' key",
                                    other.display_name
                                ));
                            }
                        }
                    }
                }
                if !is_target_uninstall_key {
                    if let Some(leaf) = cand_segs.last() {
                        let other_fp = build_match_fingerprints_with_index(other, index, None);
                        if other_fp.matches_leaf_exact(leaf) {
                            return Some(format!(
                                "Registry key leaf matches installed app '{}'",
                                other.display_name
                            ));
                        }
                    }
                }
            }
            None
        }
        LeftoverKind::RegistryValue | LeftoverKind::Service | LeftoverKind::ScheduledTask => None,
    }
}

/// Returns `true` if deleting `item` would collide with any other installed app
/// in `all_apps` (excluding `target_app.id`).
pub fn collides_with_other_app(
    item: &LeftoverItem,
    target_app: &InstalledApp,
    all_apps: &[InstalledApp],
) -> bool {
    collision_reason(item, target_app, all_apps).is_some()
}

// ---------------------------------------------------------------------------
// 4. Non-Overridable Hard Blocklists (Scan Time + Delete Time)
// ---------------------------------------------------------------------------

fn is_os_root_descendant(segments: &[String]) -> bool {
    matches!(
        segments.first().map(String::as_str),
        Some(
            "windows"
                | "$recycle.bin"
                | "system volume information"
                | "recovery"
                | "boot"
                | "efi"
                | "perflogs"
        )
    )
}

fn is_protected_start_menu_exact(segments: &[String]) -> bool {
    if segments == ["programdata", "microsoft", "windows", "start menu"]
        || segments == ["programdata", "microsoft", "windows", "start menu", "programs"]
    {
        return true;
    }
    if segments.len() >= 7 && segments[0] == "users" && segments[2] == "appdata" && segments[3] == "roaming" {
        let rest = &segments[4..];
        if rest == ["microsoft", "windows", "start menu"]
            || rest == ["microsoft", "windows", "start menu", "programs"]
        {
            return true;
        }
    }
    false
}

fn is_protected_container_exact_or_ancestor(segments: &[String]) -> bool {
    let exact_roots: &[&[&str]] = &[
        &["windows"],
        &["program files"],
        &["program files (x86)"],
        &["program files", "common files"],
        &["program files (x86)", "common files"],
        &["programdata"],
        &["programdata", "microsoft"],
        &["programdata", "microsoft", "windows"],
        &["programdata", "microsoft", "windows", "start menu"],
        &["programdata", "microsoft", "windows", "start menu", "programs"],
        &[
            "programdata",
            "microsoft",
            "windows",
            "start menu",
            "programs",
            "startup",
        ],
        &["programdata", "package cache"],
        &["users"],
    ];

    for root in exact_roots {
        if segments.len() <= root.len()
            && segments
                .iter()
                .zip(root.iter())
                .all(|(s, r)| s.as_str() == *r)
        {
            return true;
        }
    }

    if segments[0] == "users" {
        // `C:\Users\<any>`
        if segments.len() == 2 {
            return true;
        }
        // Standard per-user folders under `C:\Users\<any>\...`
        let user_rel = &segments[2..];
        let user_protected: &[&[&str]] = &[
            &["appdata"],
            &["appdata", "local"],
            &["appdata", "local", "packages"],
            &["appdata", "local", "programs"],
            &["appdata", "local", "temp"],
            &["appdata", "locallow"],
            &["appdata", "roaming"],
            &["appdata", "roaming", "microsoft"],
            &["appdata", "roaming", "microsoft", "windows"],
            &["appdata", "roaming", "microsoft", "windows", "start menu"],
            &[
                "appdata",
                "roaming",
                "microsoft",
                "windows",
                "start menu",
                "programs",
            ],
            &[
                "appdata",
                "roaming",
                "microsoft",
                "windows",
                "start menu",
                "programs",
                "startup",
            ],
            &["desktop"],
            &["documents"],
            &["downloads"],
            &["pictures"],
            &["videos"],
            &["music"],
            &["favorites"],
            &["saved games"],
            &["contacts"],
            &["links"],
            &["searches"],
            &["onedrive"],
        ];
        for root in user_protected {
            if user_rel.len() <= root.len()
                && user_rel
                    .iter()
                    .zip(root.iter())
                    .all(|(s, r)| s.as_str() == *r)
            {
                return true;
            }
        }
    }

    false
}

fn is_launcher_root_exact_or_ancestor(segments: &[String]) -> bool {
    let launcher_names = [
        "steam",
        "steamlibrary",
        "epic games",
        "battle.net",
        "riot games",
        "xboxgames",
    ];

    // Protect launcher container roots on ANY drive letter and at ANY nesting depth
    // (`*\Steam`, `*\SteamLibrary`, `*\Epic Games`, `*\Riot Games`, `*\Battle.net`, `*\XboxGames`).
    if segments
        .last()
        .is_some_and(|leaf| launcher_names.contains(&leaf.as_str()))
    {
        return true;
    }

    // Any Steam library container on arbitrary drives/paths (`*\steamapps`, `*\steamapps\common`).
    if segments.ends_with(&["steamapps".to_string()])
        || segments.ends_with(&["steamapps".to_string(), "common".to_string()])
    {
        return true;
    }

    false
}

fn is_protected_container_or_launcher_root(segments: &[String]) -> bool {
    is_protected_container_exact_or_ancestor(segments)
        || is_launcher_root_exact_or_ancestor(segments)
        || is_protected_start_menu_exact(segments)
}

fn is_windows_safe_exception(segments: &[String], kind: LeftoverKind) -> bool {
    if segments.first().map(String::as_str) != Some("windows") {
        return false;
    }
    // Explicit narrow exception 1: single `.pf` file directly inside `C:\Windows\Prefetch\`.
    if kind == LeftoverKind::File
        && segments.len() == 3
        && segments[1] == "prefetch"
        && segments[2].ends_with(".pf")
        && segments[2].len() > 3
    {
        return true;
    }
    // Explicit narrow exception 2: third-party orphan task XML inside `C:\Windows\System32\Tasks\...`
    // (never under `\Microsoft\`).
    if kind == LeftoverKind::ScheduledTask
        && segments.len() >= 4
        && segments[1] == "system32"
        && segments[2] == "tasks"
        && segments[3] != "microsoft"
    {
        return true;
    }
    false
}

fn segment_matches_exact_or_stem(seg: &str, token: &str) -> bool {
    seg == token
        || seg
            .strip_prefix(token)
            .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('_') || rest.starts_with('-'))
}

fn check_anti_cheat_or_core_driver_fs(
    norm: &NormalizedFsPath,
    target_app: Option<&InstalledApp>,
) -> Result<(), String> {
    let target_name = target_app
        .map(|a| a.display_name.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let target_pub = target_app
        .and_then(|a| a.publisher.as_deref())
        .map(|p| p.trim().to_ascii_lowercase())
        .unwrap_or_default();

    let canonical = &norm.canonical;

    if canonical.contains("riot vanguard")
        || norm
            .segments
            .iter()
            .any(|s| segment_matches_exact_or_stem(s, "vgk") || segment_matches_exact_or_stem(s, "vgc"))
    {
        let allowed = target_name.contains("riot vanguard")
            || (target_name == "vanguard" && target_pub.contains("riot"));
        if !allowed {
            return Err("Blocked: protected kernel anti-cheat path (Riot Vanguard / vgk / vgc).".to_string());
        }
    }

    if canonical.contains("easyanticheat") || canonical.contains("easy anti-cheat") {
        let allowed = target_name.contains("easyanticheat") || target_name.contains("easy anti-cheat");
        if !allowed {
            return Err("Blocked: protected kernel anti-cheat path (EasyAntiCheat).".to_string());
        }
    }

    if (canonical.contains("battleye")
        || norm
            .segments
            .iter()
            .any(|s| segment_matches_exact_or_stem(s, "bedaisy") || segment_matches_exact_or_stem(s, "beservice")))
        && !target_name.contains("battleye")
    {
        return Err("Blocked: protected kernel anti-cheat path (BattlEye).".to_string());
    }

    if canonical.contains("faceit") && !target_name.contains("faceit") {
        return Err("Blocked: protected anti-cheat path (FACEIT).".to_string());
    }

    if canonical.contains("nvdisplay.containerlocalsystem")
        || canonical.contains("nvidia corporation\\display")
    {
        let allowed = target_name.contains("nvidia")
            && (target_name.contains("graphics driver") || target_name.contains("display driver"));
        if !allowed {
            return Err("Blocked: protected NVIDIA display driver path.".to_string());
        }
    }

    if canonical.contains("amd\\chipset") {
        let allowed = target_name.contains("amd") && target_name.contains("chipset");
        if !allowed {
            return Err("Blocked: protected AMD chipset driver path.".to_string());
        }
    }

    Ok(())
}

fn validate_fs_path_with_context(
    raw_path: &str,
    kind: LeftoverKind,
    target_app: Option<&InstalledApp>,
) -> Result<(), String> {
    let Some(norm) = normalize_fs_path_internal(raw_path) else {
        return Err(format!("Blocked: invalid, relative, UNC, or traversal filesystem path '{raw_path}'."));
    };

    // Drive roots (`C:\`) and single-component roots (`C:\Users`, `C:\Games`, `C:\Riot Games`) are never deletable.
    if norm.segments.len() < 2 {
        return Err(format!(
            "Blocked: path '{}' is shallower than 2 components below the drive root.",
            norm.canonical
        ));
    }

    // `\Windows` and all subdirectories are permanently protected except narrow leaf exceptions.
    if norm.segments[0] == "windows" && !is_windows_safe_exception(&norm.segments, kind) {
        return Err(format!("Blocked: protected Windows OS path '{}'.", norm.canonical));
    }

    // Other OS-reserved roots.
    if norm.segments[0] != "windows" && is_os_root_descendant(&norm.segments) {
        return Err(format!("Blocked: protected OS system directory '{}'.", norm.canonical));
    }

    // `ProgramData\Package Cache` must never be deleted directly.
    if norm.segments.len() >= 2
        && norm.segments[0] == "programdata"
        && norm.segments[1] == "package cache"
    {
        return Err(format!("Blocked: protected Package Cache path '{}'.", norm.canonical));
    }

    // `Program Files\WindowsApps`, `Program Files (x86)\WindowsApps`, and `<Drive>:\WindowsApps`
    // (plus every file/subdirectory beneath them) are TrustedInstaller-managed Store package storage.
    if (norm.segments.len() >= 2
        && matches!(
            norm.segments[0].as_str(),
            "program files" | "program files (x86)"
        )
        && norm.segments[1] == "windowsapps")
        || norm.segments[0] == "windowsapps"
    {
        return Err(format!(
            "Blocked: protected WindowsApps package store path '{}'.",
            norm.canonical
        ));
    }

    // Mafius's own `%APPDATA%\MafiusTweakingUtil` (snapshots, .reg backups, diagnostics) must never be deleted.
    if norm.segments.windows(3).any(|w| {
        w[0] == "appdata"
            && matches!(w[1].as_str(), "roaming" | "local")
            && w[2] == "mafiustweakingutil"
    }) {
        return Err(format!(
            "Blocked: protected Mafius Tweaking Util state/backup path '{}'.",
            norm.canonical
        ));
    }

    // Standard container roots, Start Menu roots, and launcher roots (exact or ancestor).
    if is_protected_container_or_launcher_root(&norm.segments) {
        return Err(format!(
            "Blocked: protected container or launcher root '{}'.",
            norm.canonical
        ));
    }

    // Kernel anti-cheat & core driver protection.
    check_anti_cheat_or_core_driver_fs(&norm, target_app)?;

    Ok(())
}

/// Strict, context-free filesystem blocklist check. Returns `true` if `path` is
/// protected or malformed and must NEVER be deleted.
pub fn is_protected_fs_path(path: &str) -> bool {
    validate_fs_path_with_context(path, LeftoverKind::Directory, None).is_err()
}

/// Kind-aware filesystem blocklist check (honors narrow `Prefetch\*.pf` file
/// exception while rejecting every other OS/protected path).
pub fn is_protected_fs_path_for_kind(path: &str, kind: LeftoverKind) -> bool {
    validate_fs_path_with_context(path, kind, None).is_err()
}

fn is_protected_registry_container_segments(segments: &[String]) -> bool {
    let protected_roots: &[&[&str]] = &[
        &["software"],
        &["software", "microsoft"],
        &["software", "policies"],
        &["software", "policies", "microsoft"],
        &["software", "classes"],
        &["software", "classes", "clsid"],
        &["software", "classes", "interface"],
        &["software", "classes", "typelib"],
        &["software", "classes", "appid"],
        &["software", "wow6432node"],
        &["software", "wow6432node", "microsoft"],
        &["software", "wow6432node", "policies"],
        &["software", "wow6432node", "policies", "microsoft"],
        &["software", "wow6432node", "classes"],
        &["software", "microsoft", "windows"],
        &["software", "microsoft", "windows", "currentversion"],
        &["software", "microsoft", "windows", "currentversion", "uninstall"],
        &["software", "microsoft", "windows", "currentversion", "run"],
        &["software", "microsoft", "windows", "currentversion", "runonce"],
        &["software", "microsoft", "windows", "currentversion", "app paths"],
        &["software", "microsoft", "windows", "currentversion", "explorer"],
        &[
            "software",
            "microsoft",
            "windows",
            "currentversion",
            "explorer",
            "featureusage",
        ],
        &[
            "software",
            "microsoft",
            "windows",
            "currentversion",
            "explorer",
            "featureusage",
            "appswitched",
        ],
        &[
            "software",
            "microsoft",
            "windows",
            "currentversion",
            "explorer",
            "startupapproved",
        ],
        &[
            "software",
            "microsoft",
            "windows",
            "currentversion",
            "explorer",
            "startupapproved",
            "run",
        ],
        &[
            "software",
            "microsoft",
            "windows",
            "currentversion",
            "explorer",
            "startupapproved",
            "run32",
        ],
        &[
            "software",
            "microsoft",
            "windows",
            "currentversion",
            "explorer",
            "startupapproved",
            "startupfolder",
        ],
        &["software", "microsoft", "windows", "currentversion", "installer"],
        &[
            "software",
            "microsoft",
            "windows",
            "currentversion",
            "installer",
            "products",
        ],
        &["software", "microsoft", "windows nt"],
        &["software", "microsoft", "windows nt", "currentversion"],
        &[
            "software",
            "microsoft",
            "windows nt",
            "currentversion",
            "appcompatflags",
        ],
        &[
            "software",
            "microsoft",
            "windows nt",
            "currentversion",
            "appcompatflags",
            "compatibility assistant",
        ],
        &[
            "software",
            "microsoft",
            "windows nt",
            "currentversion",
            "appcompatflags",
            "compatibility assistant",
            "store",
        ],
        &[
            "software",
            "classes",
            "local settings",
            "software",
            "microsoft",
            "windows",
            "shell",
            "muicache",
        ],
        &[
            "software",
            "classes",
            "local settings",
            "software",
            "microsoft",
            "windows",
            "currentversion",
            "appmodel",
            "repository",
            "packages",
        ],
        &["software", "valve", "steam"],
        &["software", "valve", "steam", "apps"],
        &["software", "wow6432node", "valve", "steam"],
        &["software", "wow6432node", "valve", "steam", "apps"],
        &["software", "wow6432node", "microsoft", "windows"],
        &[
            "software",
            "wow6432node",
            "microsoft",
            "windows",
            "currentversion",
        ],
        &[
            "software",
            "wow6432node",
            "microsoft",
            "windows",
            "currentversion",
            "uninstall",
        ],
        &[
            "software",
            "wow6432node",
            "microsoft",
            "windows",
            "currentversion",
            "run",
        ],
        &[
            "software",
            "wow6432node",
            "microsoft",
            "windows",
            "currentversion",
            "runonce",
        ],
        &[
            "software",
            "wow6432node",
            "microsoft",
            "windows",
            "currentversion",
            "app paths",
        ],
        &["system"],
        &["system", "currentcontrolset"],
        &["system", "currentcontrolset", "services"],
        &[
            "system",
            "currentcontrolset",
            "services",
            "sharedaccess",
            "parameters",
            "firewallpolicy",
            "firewallrules",
        ],
        &["system", "currentcontrolset", "control"],
        &["system", "controlset001", "services"],
        &["system", "controlset001", "control"],
        &["system", "controlset002", "services"],
        &["system", "controlset002", "control"],
        &["hardware"],
        &["sam"],
        &["security"],
        &["clsid"],
        &["interface"],
        &["typelib"],
        &["appid"],
        &["installer"],
        &["installer", "products"],
    ];

    for root in protected_roots {
        if segments.len() <= root.len()
            && segments
                .iter()
                .zip(root.iter())
                .all(|(s, r)| s.as_str() == *r)
        {
            return true;
        }
    }

    // Protect `AppModel\Repository\Packages` AND every package child key beneath it
    // (AppX registrations are owned by Windows StateRepository / Remove-AppxPackage).
    let appmodel_packages_prefix: &[&str] = &[
        "software",
        "classes",
        "local settings",
        "software",
        "microsoft",
        "windows",
        "currentversion",
        "appmodel",
        "repository",
        "packages",
    ];
    if segments.len() >= appmodel_packages_prefix.len()
        && segments
            .iter()
            .zip(appmodel_packages_prefix.iter())
            .all(|(s, r)| s.as_str() == *r)
    {
        return true;
    }

    // Protect core Windows shell / executable file-association classes from ever being deleted.
    const PROTECTED_SHELL_CLASSES: &[&str] = &[
        "*",
        "exefile",
        "lnkfile",
        "batfile",
        "cmdfile",
        "comfile",
        "piffile",
        "scrfile",
        "regfile",
        "msi.package",
        "directory",
        "folder",
        "drive",
        "allfilesystemobjects",
        "unknown",
    ];
    let class_head = if segments.len() >= 3 && segments[0] == "software" && segments[1] == "classes"
    {
        Some(segments[2].as_str())
    } else if segments.len() >= 4
        && segments[0] == "software"
        && segments[1] == "wow6432node"
        && segments[2] == "classes"
    {
        Some(segments[3].as_str())
    } else {
        segments.first().map(String::as_str)
    };
    if let Some(cls) = class_head {
        if PROTECTED_SHELL_CLASSES.contains(&cls) {
            return true;
        }
    }

    // Protect top-level OS/vendor containers under `SOFTWARE` or `SOFTWARE\WOW6432Node`.
    if segments.len() == 2
        && segments[0] == "software"
        && matches!(
            segments[1].as_str(),
            "microsoft" | "windows" | "policies" | "classes"
        )
    {
        return true;
    }
    if segments.len() == 3
        && segments[0] == "software"
        && segments[1] == "wow6432node"
        && matches!(
            segments[2].as_str(),
            "microsoft" | "windows" | "policies" | "classes"
        )
    {
        return true;
    }

    false
}

fn is_protected_registry_value_container(segments: &[String]) -> bool {
    let hard_roots: &[&[&str]] = &[
        &["software"],
        &["software", "wow6432node"],
        &["system"],
        &["system", "currentcontrolset"],
        &["system", "currentcontrolset", "services"],
        &["system", "currentcontrolset", "control"],
        &["system", "controlset001", "services"],
        &["system", "controlset001", "control"],
        &["system", "controlset002", "services"],
        &["system", "controlset002", "control"],
        &["hardware"],
        &["sam"],
        &["security"],
    ];
    hard_roots
        .iter()
        .any(|root| segments.len() <= root.len() && segments.iter().zip(root.iter()).all(|(s, r)| s.as_str() == *r))
}

/// Returns `true` if `path` is malformed or a hard-protected root registry container
/// from which individual values must never be deleted.
pub fn is_protected_registry_value_path(path: &str) -> bool {
    match normalize_registry_path_segments(path) {
        Some(segments) => is_protected_registry_value_container(&segments),
        None => true,
    }
}

/// Strict registry key blocklist check. Returns `true` if `path` is malformed,
/// a protected OS/system container (or ancestor of one), or a shared vendor root.
pub fn is_protected_registry_path(path: &str) -> bool {
    let Some(segments) = normalize_registry_path_segments(path) else {
        return true;
    };
    if is_protected_registry_container_segments(&segments) {
        return true;
    }
    if let Some(leaf) = segments.last() {
        if PROTECTED_REGISTRY_VENDOR_ROOTS.contains(&leaf.as_str()) {
            return true;
        }
    }
    false
}

fn validate_scheduled_task_path(raw: &str, target_app: &InstalledApp) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || has_control_chars(trimmed) {
        return Err("Blocked: empty or malformed scheduled task path.".to_string());
    }
    // Filesystem task XML path (e.g. `C:\Windows\System32\Tasks\...`).
    if normalize_fs_path_internal(trimmed).is_some()
        || trimmed.starts_with("\\\\")
        || (trimmed.len() >= 2 && trimmed.as_bytes()[0].is_ascii_alphabetic() && trimmed.as_bytes()[1] == b':')
    {
        return validate_fs_path_with_context(trimmed, LeftoverKind::ScheduledTask, Some(target_app));
    }

    // Logical Task Scheduler path (e.g. `\MyApp\Updater`).
    let normalized = trimmed.replace('/', "\\");
    let segments: Vec<&str> = normalized
        .split('\\')
        .filter(|s| !s.is_empty())
        .collect();
    if segments.is_empty() || segments.contains(&"..") || segments.contains(&".") {
        return Err(format!("Blocked: invalid scheduled task path '{trimmed}'."));
    }
    if segments[0].eq_ignore_ascii_case("microsoft") {
        return Err(format!(
            "Blocked: Microsoft OS scheduled task '{trimmed}' cannot be deleted."
        ));
    }
    Ok(())
}

/// Non-overridable safety gate enforced at BOTH scan time and delete time.
/// Returns `Ok(())` only if `item` is safe to delete for `target_app` given `all_apps`.
pub fn validate_leftover_safe_to_delete(
    item: &LeftoverItem,
    target_app: &InstalledApp,
    all_apps: &[InstalledApp],
) -> Result<(), String> {
    let index = AppIndex::build(all_apps);
    validate_leftover_safe_to_delete_with_index(item, target_app, all_apps, &index)
}

fn validate_leftover_safe_to_delete_with_index(
    item: &LeftoverItem,
    target_app: &InstalledApp,
    all_apps: &[InstalledApp],
    index: &AppIndex,
) -> Result<(), String> {
    match item.kind {
        LeftoverKind::File | LeftoverKind::Directory | LeftoverKind::Shortcut => {
            validate_fs_path_with_context(&item.path, item.kind, Some(target_app))?;
        }
        LeftoverKind::RegistryKey => {
            if item.hive.is_none() {
                return Err("Blocked: RegistryKey leftover is missing its hive.".to_string());
            }
            let segments = normalize_registry_path_segments(&item.path)
                .ok_or_else(|| format!("Blocked: invalid registry path '{}'.", item.path))?;
            if is_protected_registry_path(&item.path) {
                return Err(format!(
                    "Blocked: protected registry container or shared vendor root '{}'.",
                    item.path
                ));
            }
            // If targeting a service registry key directly, enforce protected-service blocklist.
            if segments.len() >= 4
                && segments[0] == "system"
                && matches!(
                    segments[1].as_str(),
                    "currentcontrolset" | "controlset001" | "controlset002"
                )
                && segments[2] == "services"
            {
                ensure_service_not_protected(&segments[3])?;
            }
        }
        LeftoverKind::RegistryValue => {
            if item.hive.is_none() {
                return Err("Blocked: RegistryValue leftover is missing its hive.".to_string());
            }
            let value_name = item
                .value_name
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .ok_or_else(|| "Blocked: RegistryValue leftover is missing value_name.".to_string())?;
            if has_control_chars(value_name) {
                return Err("Blocked: RegistryValue name contains control characters.".to_string());
            }
            let segments = normalize_registry_path_segments(&item.path)
                .ok_or_else(|| format!("Blocked: invalid registry path '{}'.", item.path))?;
            if is_protected_registry_value_container(&segments) {
                return Err(format!(
                    "Blocked: protected root registry container '{}' cannot have values deleted.",
                    item.path
                ));
            }
        }
        LeftoverKind::StartupEntry => {
            if item.hive.is_some() {
                let value_name = item
                    .value_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| {
                        "Blocked: registry StartupEntry is missing value_name.".to_string()
                    })?;
                if has_control_chars(value_name) {
                    return Err("Blocked: StartupEntry value_name contains control characters.".to_string());
                }
                let segments = normalize_registry_path_segments(&item.path)
                    .ok_or_else(|| format!("Blocked: invalid startup registry path '{}'.", item.path))?;
                if is_protected_registry_value_container(&segments) {
                    return Err(format!(
                        "Blocked: protected startup registry root '{}'.",
                        item.path
                    ));
                }
            } else {
                validate_fs_path_with_context(&item.path, LeftoverKind::File, Some(target_app))?;
            }
        }
        LeftoverKind::Service => {
            let name = item.path.trim();
            if name.is_empty()
                || has_control_chars(name)
                || name.contains('\\')
                || name.contains('/')
                || name.contains("..")
            {
                return Err(format!("Blocked: invalid service name '{name}'."));
            }
            ensure_service_not_protected(name)?;
        }
        LeftoverKind::ScheduledTask => {
            validate_scheduled_task_path(&item.path, target_app)?;
        }
    }

    if let Some(reason) = collision_reason_with_index(item, target_app, all_apps, index) {
        return Err(format!("Blocked (cross-app collision): {reason}."));
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// 5. Confidence Scoring, Filtering & Deterministic Sorting
// ---------------------------------------------------------------------------

fn leftover_dedup_key(item: &LeftoverItem) -> String {
    match item.kind {
        LeftoverKind::File | LeftoverKind::Directory | LeftoverKind::Shortcut => {
            let norm = normalize_fs_path_internal(&item.path)
                .map(|p| p.canonical)
                .unwrap_or_else(|| item.path.trim().to_ascii_lowercase());
            format!("fs:{norm}")
        }
        LeftoverKind::StartupEntry if item.hive.is_none() => {
            let norm = normalize_fs_path_internal(&item.path)
                .map(|p| p.canonical)
                .unwrap_or_else(|| item.path.trim().to_ascii_lowercase());
            format!("fs:{norm}")
        }
        LeftoverKind::RegistryKey => {
            let hive = item.hive.map(|h| h.as_str()).unwrap_or("");
            let segs = normalize_registry_path_segments(&item.path)
                .map(|s| s.join("\\"))
                .unwrap_or_else(|| item.path.trim().to_ascii_lowercase());
            format!("regk:{hive}\\{segs}")
        }
        LeftoverKind::RegistryValue | LeftoverKind::StartupEntry => {
            let hive = item.hive.map(|h| h.as_str()).unwrap_or("");
            let segs = normalize_registry_path_segments(&item.path)
                .map(|s| s.join("\\"))
                .unwrap_or_else(|| item.path.trim().to_ascii_lowercase());
            let val = item
                .value_name
                .as_deref()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            format!("regv:{hive}\\{segs}::{val}")
        }
        LeftoverKind::Service => {
            format!("svc:{}", item.path.trim().to_ascii_lowercase())
        }
        LeftoverKind::ScheduledTask => {
            let norm = normalize_fs_path_internal(&item.path)
                .map(|p| p.canonical)
                .unwrap_or_else(|| {
                    item.path
                        .trim()
                        .replace('/', "\\")
                        .trim_matches('\\')
                        .to_ascii_lowercase()
                });
            format!("task:{norm}")
        }
    }
}

fn should_replace_duplicate(existing: &LeftoverItem, candidate: &LeftoverItem) -> bool {
    let existing_rank = existing.confidence.sort_rank();
    let candidate_rank = candidate.confidence.sort_rank();
    if candidate_rank != existing_rank {
        return candidate_rank < existing_rank;
    }
    // At equal confidence, prefer the item with populated byte size (or larger info).
    candidate.size_bytes.unwrap_or(0) > existing.size_bytes.unwrap_or(0)
}

fn merge_locked_by(dst: &mut Vec<String>, src: &[String]) {
    if src.is_empty() {
        return;
    }
    let mut seen: HashSet<String> = dst
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    for proc_name in src {
        let trimmed = proc_name.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_ascii_lowercase()) {
            dst.push(trimmed.to_string());
        }
    }
}

fn is_fs_sized_kind(item: &LeftoverItem) -> bool {
    matches!(
        item.kind,
        LeftoverKind::Directory | LeftoverKind::File | LeftoverKind::Shortcut
    ) || (item.kind == LeftoverKind::StartupEntry && item.hive.is_none())
}

/// Validates every candidate through `validate_leftover_safe_to_delete`,
/// deduplicates normalized paths/keys (retaining highest confidence), collapses
/// child files/shortcuts/subdirs strictly inside surviving parent directories
/// (merging their `locked_by` process names onto the parent), enforces
/// `default_selected` policy, sorts deterministically, and computes
/// `total_size_bytes` without double-counting nested files or subdirectories.
pub fn finalize_leftover_scan(
    target_app: &InstalledApp,
    all_apps: &[InstalledApp],
    raw_candidates: Vec<LeftoverItem>,
    depth: ScanDepth,
    duration_ms: u64,
    truncated: bool,
) -> LeftoverScanResult {
    let mut blocked_count = 0usize;
    let mut deduped: HashMap<String, LeftoverItem> = HashMap::new();
    let index = AppIndex::build(all_apps);

    for mut item in raw_candidates {
        if validate_leftover_safe_to_delete_with_index(&item, target_app, all_apps, &index).is_err()
        {
            blocked_count += 1;
            continue;
        }

        // Enforce strict default_selected invariants regardless of caller input.
        item.default_selected = match item.confidence {
            Confidence::High | Confidence::Medium => item.risk_note.is_none(),
            Confidence::Low => false,
        };

        let key = leftover_dedup_key(&item);
        match deduped.get_mut(&key) {
            Some(existing) => {
                if should_replace_duplicate(existing, &item) {
                    merge_locked_by(&mut item.locked_by, &existing.locked_by);
                    *existing = item;
                } else {
                    merge_locked_by(&mut existing.locked_by, &item.locked_by);
                }
            }
            None => {
                deduped.insert(key, item);
            }
        }
    }

    let mut items: Vec<LeftoverItem> = deduped.into_values().collect();
    items.sort_by(|a, b| {
        a.confidence
            .sort_rank()
            .cmp(&b.confidence.sort_rank())
            .then_with(|| a.kind.sort_rank().cmp(&b.kind.sort_rank()))
            .then_with(|| {
                a.path
                    .to_ascii_lowercase()
                    .cmp(&b.path.to_ascii_lowercase())
            })
            .then_with(|| {
                a.value_name
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .cmp(
                        &b.value_name
                            .as_deref()
                            .unwrap_or("")
                            .to_ascii_lowercase(),
                    )
            })
            .then_with(|| a.id.cmp(&b.id))
    });

    // Collapse redundant File / Shortcut / nested Directory (and FS StartupEntry)
    // items strictly inside any surviving top-level Directory, merging their
    // Restart Manager `locked_by` process names onto the parent Directory so lock
    // badges are never lost.
    let all_dirs: Vec<(usize, NormalizedFsPath)> = items
        .iter()
        .enumerate()
        .filter(|(_, it)| it.kind == LeftoverKind::Directory)
        .filter_map(|(idx, it)| normalize_fs_path_internal(&it.path).map(|norm| (idx, norm)))
        .collect();

    let top_level_dirs: Vec<(usize, NormalizedFsPath)> = all_dirs
        .iter()
        .filter(|(idx, norm)| {
            !all_dirs.iter().any(|(other_idx, other_norm)| {
                *other_idx != *idx
                    && other_norm.drive == norm.drive
                    && segments_are_strict_prefix(&other_norm.segments, &norm.segments)
            })
        })
        .cloned()
        .collect();

    if !top_level_dirs.is_empty() {
        let mut drop_flags = vec![false; items.len()];
        let mut inherited_locks: Vec<(usize, Vec<String>)> = Vec::new();

        for (idx, item) in items.iter().enumerate() {
            if !is_fs_sized_kind(item) {
                continue;
            }
            let Some(cand_norm) = normalize_fs_path_internal(&item.path) else {
                continue;
            };
            if let Some((parent_idx, _)) = top_level_dirs.iter().find(|(dir_idx, dir_norm)| {
                *dir_idx != idx
                    && dir_norm.drive == cand_norm.drive
                    && segments_are_strict_prefix(&dir_norm.segments, &cand_norm.segments)
            }) {
                drop_flags[idx] = true;
                if !item.locked_by.is_empty() {
                    inherited_locks.push((*parent_idx, item.locked_by.clone()));
                }
            }
        }

        for (parent_idx, locks) in inherited_locks {
            merge_locked_by(&mut items[parent_idx].locked_by, &locks);
        }

        let mut keep_iter = drop_flags.into_iter();
        items.retain(|_| !keep_iter.next().unwrap_or(false));
    }

    // Collect surviving Directory paths to ensure total_size_bytes never double-counts.
    let dir_paths: Vec<NormalizedFsPath> = items
        .iter()
        .filter(|i| i.kind == LeftoverKind::Directory)
        .filter_map(|i| normalize_fs_path_internal(&i.path))
        .collect();

    let mut total_size_bytes = 0u64;
    for item in &items {
        if !is_fs_sized_kind(item) {
            continue;
        }
        let Some(bytes) = item.size_bytes else {
            continue;
        };
        if let Some(cand_norm) = normalize_fs_path_internal(&item.path) {
            let nested_under_dir = dir_paths.iter().any(|dir| {
                dir.drive == cand_norm.drive
                    && segments_are_strict_prefix(&dir.segments, &cand_norm.segments)
            });
            if nested_under_dir {
                continue;
            }
        }
        total_size_bytes = total_size_bytes.saturating_add(bytes);
    }

    LeftoverScanResult {
        app_id: target_app.id.clone(),
        app_name: target_app.display_name.clone(),
        depth,
        scan_duration_ms: duration_ms,
        items,
        total_size_bytes,
        blocked_count,
        scan_truncated: truncated,
    }
}

// ---------------------------------------------------------------------------
// 6. Native Windows `.reg` Backup Serializer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegBackupValue {
    String(String),
    ExpandString(String),
    MultiString(Vec<String>),
    Dword(u32),
    Qword(u64),
    Binary(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegBackupKey {
    pub hive: RegHive,
    pub path: String,
    pub values: Vec<(Option<String>, RegBackupValue)>,
}

fn full_hive_name(hive: RegHive) -> &'static str {
    match hive {
        RegHive::Hklm => "HKEY_LOCAL_MACHINE",
        RegHive::Hkcu => "HKEY_CURRENT_USER",
        RegHive::Hkcr => "HKEY_CLASSES_ROOT",
        RegHive::Hku => "HKEY_USERS",
    }
}

fn escape_reg_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            other => out.push(other),
        }
    }
    out
}

fn format_hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(3));
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn encode_utf16le_nul(s: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity((s.len() + 1).saturating_mul(2));
    for unit in s.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes.extend_from_slice(&[0x00, 0x00]);
    bytes
}

fn encode_multi_sz_utf16le(items: &[String]) -> Vec<u8> {
    if items.is_empty() {
        return vec![0x00, 0x00];
    }
    let mut bytes = Vec::new();
    for item in items {
        bytes.extend_from_slice(&encode_utf16le_nul(item));
    }
    bytes.extend_from_slice(&[0x00, 0x00]);
    bytes
}

/// Renders a Windows Registry Editor Version 5.00 `.reg` script ready to be
/// encoded with [`encode_utf16le_with_bom`] and saved to disk.
pub fn render_windows_reg_backup(keys: &[RegBackupKey]) -> String {
    let mut out = String::from("Windows Registry Editor Version 5.00\r\n\r\n");

    for key in keys {
        let hive_name = full_hive_name(key.hive);
        let clean_path = key.path.trim().replace('/', "\\");
        let clean_path = clean_path.trim_matches('\\');
        if clean_path.is_empty() {
            out.push_str(&format!("[{hive_name}]\r\n"));
        } else {
            out.push_str(&format!("[{hive_name}\\{clean_path}]\r\n"));
        }

        for (name_opt, value) in &key.values {
            let name_prefix = match name_opt.as_deref() {
                None | Some("") => "@".to_string(),
                Some(name) => format!("\"{}\"", escape_reg_string(name)),
            };
            let formatted_value = match value {
                RegBackupValue::String(s) => {
                    if s.contains('\r') || s.contains('\n') || s.contains('\0') {
                        format!("hex(1):{}", format_hex_bytes(&encode_utf16le_nul(s)))
                    } else {
                        format!("\"{}\"", escape_reg_string(s))
                    }
                }
                RegBackupValue::Dword(v) => format!("dword:{v:08x}"),
                RegBackupValue::Qword(v) => {
                    format!("hex(b):{}", format_hex_bytes(&v.to_le_bytes()))
                }
                RegBackupValue::Binary(bytes) => format!("hex:{}", format_hex_bytes(bytes)),
                RegBackupValue::ExpandString(s) => {
                    format!("hex(2):{}", format_hex_bytes(&encode_utf16le_nul(s)))
                }
                RegBackupValue::MultiString(items) => {
                    format!("hex(7):{}", format_hex_bytes(&encode_multi_sz_utf16le(items)))
                }
            };
            out.push_str(&format!("{name_prefix}={formatted_value}\r\n"));
        }

        out.push_str("\r\n");
    }

    out
}

/// Encodes UTF-8 text as UTF-16LE prefixed with the standard `0xFF 0xFE` BOM,
/// matching native Windows `.reg` exports.
pub fn encode_utf16le_with_bom(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + text.len().saturating_mul(2));
    out.extend_from_slice(&[0xFF, 0xFE]);
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

// ---------------------------------------------------------------------------
// 7. Pure-Rust MS-SHLLINK (.lnk) Target Path Extractor (Zero COM, Zero Panics)
// ---------------------------------------------------------------------------

/// Expected `LinkCLSID` bytes in little-endian wire layout for
/// `{00021401-0000-0000-C000-000000000046}`.
const SHLLINK_CLSID_BYTES: [u8; 16] = [
    0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x46,
];

fn read_u16_le(bytes: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let slice = bytes.get(offset..end)?;
    let arr: [u8; 2] = slice.try_into().ok()?;
    Some(u16::from_le_bytes(arr))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = bytes.get(offset..end)?;
    let arr: [u8; 4] = slice.try_into().ok()?;
    Some(u32::from_le_bytes(arr))
}

fn decode_c_ansi(slice: &[u8], offset: usize) -> Option<String> {
    let tail = slice.get(offset..)?;
    let nul_pos = tail.iter().position(|&b| b == 0).unwrap_or(tail.len());
    let raw = tail.get(..nul_pos)?;
    if raw.is_empty() {
        return None;
    }
    let decoded = match std::str::from_utf8(raw) {
        Ok(s) => s.to_string(),
        Err(_) => raw.iter().map(|&b| b as char).collect(),
    };
    let trimmed = decoded.trim();
    if trimmed.is_empty() || has_control_chars(trimmed) {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn decode_c_utf16le(slice: &[u8], offset: usize) -> Option<String> {
    let tail = slice.get(offset..)?;
    let mut units = Vec::new();
    let mut pos = 0usize;
    while let Some(pair) = tail.get(pos..pos.saturating_add(2)) {
        if pair.len() < 2 {
            break;
        }
        let unit = u16::from_le_bytes([pair[0], pair[1]]);
        if unit == 0 {
            break;
        }
        units.push(unit);
        pos = pos.saturating_add(2);
    }
    if units.is_empty() {
        return None;
    }
    let decoded = String::from_utf16_lossy(&units);
    let trimmed = decoded.trim();
    if trimmed.is_empty() || has_control_chars(trimmed) {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn read_lnk_string_data(bytes: &[u8], offset: &mut usize, is_unicode: bool) -> Option<String> {
    let count_chars = read_u16_le(bytes, *offset)? as usize;
    let start = offset.checked_add(2)?;
    let byte_len = if is_unicode {
        count_chars.checked_mul(2)?
    } else {
        count_chars
    };
    let end = start.checked_add(byte_len)?;
    let raw = bytes.get(start..end)?;
    *offset = end;

    if raw.is_empty() {
        return None;
    }
    let decoded = if is_unicode {
        let mut units = Vec::with_capacity(count_chars);
        let mut i = 0usize;
        while i + 1 < raw.len() {
            let unit = u16::from_le_bytes([raw[i], raw[i + 1]]);
            if unit == 0 {
                break;
            }
            units.push(unit);
            i += 2;
        }
        String::from_utf16_lossy(&units)
    } else {
        let nul_pos = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        let trimmed_bytes = raw.get(..nul_pos).unwrap_or(&[]);
        match std::str::from_utf8(trimmed_bytes) {
            Ok(s) => s.to_string(),
            Err(_) => trimmed_bytes.iter().map(|&b| b as char).collect(),
        }
    };
    let trimmed = decoded.trim();
    if trimmed.is_empty() || has_control_chars(trimmed) {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn join_lnk_base_and_suffix(base: &str, suffix: Option<&str>) -> String {
    let Some(suf) = suffix.map(str::trim).filter(|s| !s.is_empty()) else {
        return base.to_string();
    };
    if base.ends_with('\\') || base.ends_with('/') {
        let suf_clean = suf.trim_start_matches(['\\', '/']);
        format!("{base}{suf_clean}")
    } else if suf.starts_with('\\') || suf.starts_with('/') {
        format!("{base}{suf}")
    } else {
        format!("{base}\\{suf}")
    }
}

fn resolve_lnk_relative(base_dir: &str, relative: &str) -> Option<String> {
    let rel = relative.trim();
    if rel.is_empty() || has_control_chars(rel) {
        return None;
    }
    // Already absolute drive or UNC path.
    let rb = rel.as_bytes();
    if rel.starts_with("\\\\")
        || (rb.len() >= 3 && rb[0].is_ascii_alphabetic() && rb[1] == b':' && matches!(rb[2], b'\\' | b'/'))
    {
        return Some(rel.replace('/', "\\"));
    }

    let norm_base = normalize_fs_path_internal(base_dir)?;
    let mut segments = norm_base.segments;
    for part in rel.replace('/', "\\").split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            other => {
                if other.contains(':') {
                    return None;
                }
                segments.push(other.to_string());
            }
        }
    }
    if segments.is_empty() {
        return None;
    }
    // Preserve uppercase drive letter convention for readable Windows paths.
    let drive = norm_base.drive.to_ascii_uppercase();
    // Reconstruct using original base_dir casing for prefix where possible.
    let base_clean = base_dir.trim().replace('/', "\\");
    let base_trimmed = base_clean.trim_end_matches('\\');
    if !rel.starts_with("..") && !rel.starts_with(r"..\") {
        let rel_clean = rel.replace('/', "\\");
        let rel_clean = rel_clean.trim_start_matches(r".\").trim_start_matches('\\');
        if !rel_clean.is_empty() {
            return Some(format!("{base_trimmed}\\{rel_clean}"));
        }
    }
    Some(format!("{drive}:\\{}", segments.join("\\")))
}

/// Pure-Rust, zero-COM, zero-panic MS-SHLLINK (`.lnk`) target path extractor.
///
/// Validates the 76-byte `ShellLinkHeader` (`HeaderSize == 0x4C` and ShellLink
/// CLSID), skips an optional `LinkTargetIDList`, extracts `LinkInfo`
/// (`LocalBasePathUnicode` / `LocalBasePath` + `CommonPathSuffix`), and safely
/// falls back to `StringData` (`RELATIVE_PATH` / `WORKING_DIR`) when needed.
pub fn parse_lnk_target_path(bytes: &[u8]) -> Option<String> {
    parse_lnk_target_path_with_lnk_dir(bytes, None)
}

/// Same as [`parse_lnk_target_path`], additionally accepting the `.lnk` file's
/// parent directory (`lnk_dir`) so `StringData::RELATIVE_PATH` entries (which
/// MS-SHLLINK §2.4 defines relative to the `.lnk` file itself, common in
/// `LinkInfo`-less MSI shortcuts) resolve accurately to their absolute target.
pub fn parse_lnk_target_path_with_lnk_dir(bytes: &[u8], lnk_dir: Option<&str>) -> Option<String> {
    const HEADER_SIZE: u32 = 0x4C;
    const FLAG_HAS_LINK_TARGET_ID_LIST: u32 = 0x0000_0001;
    const FLAG_HAS_LINK_INFO: u32 = 0x0000_0002;
    const FLAG_HAS_NAME: u32 = 0x0000_0004;
    const FLAG_HAS_RELATIVE_PATH: u32 = 0x0000_0008;
    const FLAG_HAS_WORKING_DIR: u32 = 0x0000_0010;
    const FLAG_IS_UNICODE: u32 = 0x0000_0080;
    const LINK_INFO_VOLUME_ID_AND_LOCAL_BASE_PATH: u32 = 0x0000_0001;

    if bytes.len() < HEADER_SIZE as usize {
        return None;
    }
    if read_u32_le(bytes, 0)? != HEADER_SIZE {
        return None;
    }
    if bytes.get(4..20)? != SHLLINK_CLSID_BYTES {
        return None;
    }

    let link_flags = read_u32_le(bytes, 20)?;
    let is_unicode = (link_flags & FLAG_IS_UNICODE) != 0;
    let mut offset = HEADER_SIZE as usize;

    // Optional LinkTargetIDList
    if (link_flags & FLAG_HAS_LINK_TARGET_ID_LIST) != 0 {
        let id_list_size = read_u16_le(bytes, offset)? as usize;
        offset = offset.checked_add(2)?.checked_add(id_list_size)?;
        if offset > bytes.len() {
            return None;
        }
    }

    // Optional LinkInfo
    if (link_flags & FLAG_HAS_LINK_INFO) != 0 {
        let li_size = read_u32_le(bytes, offset)? as usize;
        if li_size < 0x1C {
            return None;
        }
        let li_end = offset.checked_add(li_size)?;
        let li = bytes.get(offset..li_end)?;
        let li_header_size = read_u32_le(li, 4)? as usize;
        let li_flags = read_u32_le(li, 8)?;

        if (li_flags & LINK_INFO_VOLUME_ID_AND_LOCAL_BASE_PATH) != 0 {
            let mut base_path: Option<String> = None;
            let mut common_suffix: Option<String> = None;

            if li_header_size >= 0x24 && li.len() >= 0x24 {
                let uni_base_off = read_u32_le(li, 0x1C)? as usize;
                let uni_suf_off = read_u32_le(li, 0x20)? as usize;
                if uni_base_off > 0 && uni_base_off < li.len() {
                    base_path = decode_c_utf16le(li, uni_base_off);
                }
                if uni_suf_off > 0 && uni_suf_off < li.len() {
                    common_suffix = decode_c_utf16le(li, uni_suf_off);
                }
            }

            if base_path.is_none() {
                let ansi_base_off = read_u32_le(li, 0x10)? as usize;
                if ansi_base_off > 0 && ansi_base_off < li.len() {
                    base_path = decode_c_ansi(li, ansi_base_off);
                }
            }
            if common_suffix.is_none() {
                let ansi_suf_off = read_u32_le(li, 0x14)? as usize;
                if ansi_suf_off > 0 && ansi_suf_off < li.len() {
                    common_suffix = decode_c_ansi(li, ansi_suf_off);
                }
            }

            if let Some(base) = base_path {
                let full = join_lnk_base_and_suffix(&base, common_suffix.as_deref());
                if !full.is_empty() && !has_control_chars(&full) {
                    return Some(full);
                }
            }
        }

        offset = li_end;
    }

    // Fallback to StringData: NAME, RELATIVE_PATH, WORKING_DIR (in MS-SHLLINK order)
    if (link_flags & FLAG_HAS_NAME) != 0 {
        let _ = read_lnk_string_data(bytes, &mut offset, is_unicode);
    }
    let relative_path = if (link_flags & FLAG_HAS_RELATIVE_PATH) != 0 {
        read_lnk_string_data(bytes, &mut offset, is_unicode)
    } else {
        None
    };
    let working_dir = if (link_flags & FLAG_HAS_WORKING_DIR) != 0 {
        read_lnk_string_data(bytes, &mut offset, is_unicode)
    } else {
        None
    };

    match (lnk_dir, working_dir.as_deref(), relative_path.as_deref()) {
        (Some(dir), wd_opt, Some(rel)) => resolve_lnk_relative(dir, rel)
            .or_else(|| wd_opt.and_then(|wd| resolve_lnk_relative(wd, rel)))
            .or_else(|| Some(rel.to_string())),
        (None, Some(wd), Some(rel)) => resolve_lnk_relative(wd, rel).or_else(|| Some(rel.to_string())),
        (None, None, Some(rel)) => Some(rel.to_string()),
        (_, Some(wd), None) => Some(wd.to_string()),
        (_, None, None) => None,
    }
}

// ---------------------------------------------------------------------------
// 8. Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn make_app(
        id: &str,
        name: &str,
        publisher: Option<&str>,
        install_location: Option<&str>,
        hive: Option<RegHive>,
        reg_key: Option<&str>,
        source: AppSource,
    ) -> InstalledApp {
        InstalledApp {
            id: id.to_string(),
            display_name: name.to_string(),
            publisher: publisher.map(str::to_string),
            display_version: None,
            install_date: None,
            estimated_size_kb: None,
            install_location: install_location.map(str::to_string),
            uninstall_string: None,
            quiet_uninstall_string: None,
            display_icon: None,
            source,
            registry_hive: hive,
            registry_key_path: reg_key.map(str::to_string),
            msi_product_code: None,
            steam_app_id: None,
            appx_package_full_name: None,
            risk_warning: None,
        }
    }

    fn make_leftover(
        id: &str,
        kind: LeftoverKind,
        hive: Option<RegHive>,
        path: &str,
        value_name: Option<&str>,
        size_bytes: Option<u64>,
        confidence: Confidence,
    ) -> LeftoverItem {
        LeftoverItem {
            id: id.to_string(),
            kind,
            hive,
            path: path.to_string(),
            value_name: value_name.map(str::to_string),
            size_bytes,
            file_count: None,
            confidence,
            reason: "test reason".to_string(),
            default_selected: true,
            locked_by: Vec::new(),
            risk_note: None,
        }
    }

    // --- 1. Uninstall command parser ---

    #[test]
    fn parse_uninstall_command_msi_normalizes_repair_to_uninstall() {
        let cmd = parse_uninstall_command(
            r"MsiExec.exe /I{89F4137D-6C26-4A84-BDB8-2E5A4BB71E00} /qn /norestart",
        );
        assert_eq!(
            cmd,
            Some(ParsedUninstallCommand::MsiExec {
                product_code: "{89F4137D-6C26-4A84-BDB8-2E5A4BB71E00}".to_string(),
                extra_args: vec!["/qn".to_string(), "/norestart".to_string()],
            })
        );

        let spaced_lower = parse_uninstall_command(
            r"msiexec /x {89f4137d-6c26-4a84-bdb8-2e5a4bb71e00}",
        );
        assert_eq!(
            spaced_lower,
            Some(ParsedUninstallCommand::MsiExec {
                product_code: "{89F4137D-6C26-4A84-BDB8-2E5A4BB71E00}".to_string(),
                extra_args: vec![],
            })
        );

        let full_path = parse_uninstall_command(
            r#""C:\Windows\System32\msiexec.exe" /i {12345678-ABCD-EF01-2345-6789ABCDEF01} REBOOT=ReallySuppress"#,
        );
        assert_eq!(
            full_path,
            Some(ParsedUninstallCommand::MsiExec {
                product_code: "{12345678-ABCD-EF01-2345-6789ABCDEF01}".to_string(),
                extra_args: vec!["REBOOT=ReallySuppress".to_string()],
            })
        );
    }

    #[test]
    fn parse_uninstall_command_quoted_and_unquoted_with_spaces() {
        let quoted = parse_uninstall_command(
            r#""C:\Program Files (x86)\My App\unins000.exe" /SILENT /LOG="C:\Temp\my log.txt""#,
        );
        assert_eq!(
            quoted,
            Some(ParsedUninstallCommand::Executable {
                program: r"C:\Program Files (x86)\My App\unins000.exe".to_string(),
                args: vec![
                    "/SILENT".to_string(),
                    r"/LOG=C:\Temp\my log.txt".to_string(),
                ],
            })
        );

        let unquoted =
            parse_uninstall_command(r"C:\Program Files\Some App\uninstall.exe /S /allusers");
        assert_eq!(
            unquoted,
            Some(ParsedUninstallCommand::Executable {
                program: r"C:\Program Files\Some App\uninstall.exe".to_string(),
                args: vec!["/S".to_string(), "/allusers".to_string()],
            })
        );
    }

    #[test]
    fn parse_uninstall_command_steam_and_rejects_malformed() {
        assert_eq!(
            parse_uninstall_command("steam://uninstall/993090"),
            Some(ParsedUninstallCommand::SteamUri { app_id: 993090 })
        );
        assert_eq!(
            parse_uninstall_command(
                r#""C:\Program Files (x86)\Steam\steam.exe" steam://uninstall/993090"#
            ),
            Some(ParsedUninstallCommand::SteamUri { app_id: 993090 })
        );

        assert_eq!(parse_uninstall_command(""), None);
        assert_eq!(parse_uninstall_command("   "), None);
        assert_eq!(parse_uninstall_command("C:\\app\\unins.exe\0 /S"), None);
        assert_eq!(parse_uninstall_command("C:\\app\\unins.exe\n/S"), None);
        assert_eq!(parse_uninstall_command(r#""C:\unterminated.exe"#), None);
        assert_eq!(parse_uninstall_command("msiexec.exe /X"), None);
        assert_eq!(parse_uninstall_command("steam://uninstall/993090abc"), None);
    }

    // --- 2. DisplayIcon parser ---

    #[test]
    fn parse_display_icon_spec_variants() {
        assert_eq!(
            parse_display_icon_spec(r#""C:\Path\app.exe",0"#),
            Some((r"C:\Path\app.exe".to_string(), 0))
        );
        assert_eq!(
            parse_display_icon_spec(r"C:\Path\app.exe,-101"),
            Some((r"C:\Path\app.exe".to_string(), -101))
        );
        assert_eq!(
            parse_display_icon_spec(r#""C:\Path\icon.ico""#),
            Some((r"C:\Path\icon.ico".to_string(), 0))
        );
        assert_eq!(
            parse_display_icon_spec(r"C:\Games\Foo, Bar\game.exe"),
            Some((r"C:\Games\Foo, Bar\game.exe".to_string(), 0))
        );
        assert_eq!(parse_display_icon_spec(""), None);
        assert_eq!(parse_display_icon_spec(r#""""#), None);
        assert_eq!(parse_display_icon_spec("C:\\app.exe\r\n,0"), None);
    }

    // --- 3. Steam VDF/ACF parsers ---

    #[test]
    fn parse_steam_library_folders_modern_and_legacy() {
        let modern = r#"
        "libraryfolders"
        {
            "0"
            {
                "path"      "C:\\Program Files (x86)\\Steam"
                "label"     ""
                "apps"
                {
                    "993090"    "123456"
                }
            }
            "1"
            {
                "path"      "D:\\SteamLibrary"
            }
            "2"
            {
                "path"      "c:/Program Files (x86)/Steam/"
            }
        }
        "#;
        assert_eq!(
            parse_steam_library_folders_vdf(modern),
            vec![
                r"C:\Program Files (x86)\Steam".to_string(),
                r"D:\SteamLibrary".to_string(),
            ]
        );

        let legacy = r#"
        "LibraryFolders"
        {
            "TimeNextStatsReport"   "1700000000"
            "1"     "E:\\Games\\SteamLibrary"
            "2"     "F:\\SteamLib"
        }
        "#;
        assert_eq!(
            parse_steam_library_folders_vdf(legacy),
            vec![
                r"E:\Games\SteamLibrary".to_string(),
                r"F:\SteamLib".to_string(),
            ]
        );
    }

    #[test]
    fn parse_steam_app_manifest_lossless_scaling() {
        let acf = r#"
        "AppState"
        {
            "appid"         "993090"
            "Universe"      "1"
            "name"          "Lossless Scaling"
            "StateFlags"    "4"
            "installdir"    "Lossless Scaling"
            "LastUpdated"   "1735000000"
            "SizeOnDisk"    "41943040"
        }
        "#;
        let parsed = parse_steam_app_manifest_acf(acf);
        assert_eq!(
            parsed,
            Some(SteamAppManifest {
                app_id: 993090,
                name: "Lossless Scaling".to_string(),
                install_dir: "Lossless Scaling".to_string(),
                size_on_disk: 41_943_040,
                last_updated: Some(1_735_000_000),
            })
        );
        assert_eq!(parse_steam_app_manifest_acf("not valid vdf {"), None);
    }

    // --- 4. Install date normalizer ---

    #[test]
    fn normalize_install_date_handles_valid_and_invalid() {
        assert_eq!(
            normalize_install_date("20260702"),
            Some("2026-07-02".to_string())
        );
        assert_eq!(
            normalize_install_date("2026-07-02"),
            Some("2026-07-02".to_string())
        );
        assert_eq!(
            normalize_install_date("2026-07-02T14:22:01Z"),
            Some("2026-07-02".to_string())
        );
        assert_eq!(normalize_install_date("20260230"), None);
        assert_eq!(normalize_install_date("00000000"), None);
        assert_eq!(normalize_install_date("garbage"), None);
        assert_eq!(normalize_install_date(""), None);
        assert_eq!(normalize_install_date("éééééééé"), None);
    }

    // --- 5. Fingerprinting & short/generic name safety ---

    #[test]
    fn short_and_generic_names_emit_no_dangerous_wildcards() {
        for short_name in ["Git", "Go", "Arc", "OBS"] {
            let app = make_app("id", short_name, Some("Vendor"), None, None, None, AppSource::Win32Machine);
            let fp = build_match_fingerprints(&app, &[]);
            assert!(fp.short_exact_only, "{short_name} must be short_exact_only");
            assert!(fp.safe_tokens.is_empty(), "{short_name} must have empty safe_tokens");
            assert!(fp.matches_leaf_exact(short_name));
            assert!(!fp.matches_leaf_token(&format!("{short_name}Service")));
            assert!(!fp.matches_leaf_exact("Archive"));
            assert!(!fp.matches_leaf_exact("Obsidian"));
            assert!(!fp.matches_leaf_exact("Vendor"));
        }

        let obs_studio = make_app(
            "obs-studio",
            "OBS Studio (x64) v30.2.3",
            Some("OBS Project"),
            None,
            None,
            None,
            AppSource::Win32Machine,
        );
        let fp = build_match_fingerprints(&obs_studio, &[]);
        assert_eq!(fp.normalized_name, "obs studio");
        assert!(fp.safe_tokens.is_empty());
        assert!(fp.short_exact_only);
        assert!(fp.matches_leaf_exact("obs-studio"));
        assert!(!fp.matches_leaf_exact("OBS"));
        assert!(!fp.matches_leaf_exact("OBS Project"));

        let medal = make_app(
            "medal",
            "Medal",
            Some("Medal B.V."),
            None,
            None,
            None,
            AppSource::Win32User,
        );
        let medal_fp = build_match_fingerprints(&medal, &[]);
        assert!(!medal_fp.safe_tokens.iter().any(|t| t.len() < 4));
        assert!(medal_fp.matches_leaf_exact("Medal"));
        assert!(!medal_fp.matches_leaf_token("medallion"));
        assert!(!medal_fp.matches_leaf_token("medical"));
    }

    // --- 6. Cross-app collision guard ---

    #[test]
    fn collision_guard_valorant_protects_riot_ecosystem() {
        let valorant = make_app(
            "win32:valorant",
            "VALORANT",
            Some("Riot Games"),
            Some(r"C:\Riot Games\VALORANT"),
            Some(RegHive::Hkcu),
            Some(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Riot Game valorant.live"),
            AppSource::Win32User,
        );
        let riot_client = make_app(
            "win32:riot-client",
            "Riot Client",
            Some("Riot Games"),
            Some(r"C:\Riot Games\Riot Client"),
            Some(RegHive::Hkcu),
            Some(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Riot Game Riot_Client."),
            AppSource::Win32User,
        );
        let vanguard = make_app(
            "win32:vanguard",
            "Riot Vanguard",
            Some("Riot Games"),
            Some(r"C:\Program Files\Riot Vanguard"),
            Some(RegHive::Hklm),
            Some(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Riot Vanguard"),
            AppSource::Win32Machine,
        );
        let all = vec![valorant.clone(), riot_client, vanguard];

        let blocked = [
            (LeftoverKind::Directory, None, r"C:\Riot Games"),
            (LeftoverKind::Directory, None, r"C:\Riot Games\Riot Client"),
            (LeftoverKind::Directory, None, r"C:\Program Files\Riot Vanguard"),
            (LeftoverKind::RegistryKey, Some(RegHive::Hkcu), r"Software\Riot Games"),
        ];
        for (kind, hive, path) in blocked {
            let item = make_leftover("b", kind, hive, path, None, None, Confidence::High);
            assert!(
                validate_leftover_safe_to_delete(&item, &valorant, &all).is_err(),
                "expected BLOCKED for {path}"
            );
        }

        let allowed = [
            (LeftoverKind::Directory, None, r"C:\Riot Games\VALORANT\live"),
            (
                LeftoverKind::Directory,
                None,
                r"C:\Users\Player\AppData\Local\VALORANT",
            ),
        ];
        for (kind, hive, path) in allowed {
            let item = make_leftover("a", kind, hive, path, None, None, Confidence::High);
            assert!(
                validate_leftover_safe_to_delete(&item, &valorant, &all).is_ok(),
                "expected ALLOWED for {path}"
            );
        }
    }

    #[test]
    fn collision_guard_lossless_scaling_protects_steam_and_siblings() {
        let steam = make_app(
            "win32:steam",
            "Steam",
            Some("Valve Corporation"),
            Some(r"C:\Program Files (x86)\Steam"),
            Some(RegHive::Hklm),
            Some(r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Steam"),
            AppSource::Win32Machine,
        );
        let lossless = make_app(
            "steam:993090",
            "Lossless Scaling",
            Some("THS"),
            Some(r"C:\Program Files (x86)\Steam\steamapps\common\Lossless Scaling"),
            Some(RegHive::Hklm),
            Some(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 993090"),
            AppSource::Steam,
        );
        let deadlock = make_app(
            "steam:1422450",
            "Deadlock",
            Some("Valve"),
            Some(r"C:\Program Files (x86)\Steam\steamapps\common\Deadlock"),
            Some(RegHive::Hklm),
            Some(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 1422450"),
            AppSource::Steam,
        );
        let all = vec![steam, lossless.clone(), deadlock];

        let blocked = [
            r"C:\Program Files (x86)\Steam",
            r"C:\Program Files (x86)\Steam\steamapps",
            r"C:\Program Files (x86)\Steam\steamapps\common",
            r"C:\Program Files (x86)\Steam\steamapps\common\Deadlock",
        ];
        for path in blocked {
            let item = make_leftover(
                "b",
                LeftoverKind::Directory,
                None,
                path,
                None,
                None,
                Confidence::High,
            );
            assert!(
                validate_leftover_safe_to_delete(&item, &lossless, &all).is_err(),
                "expected BLOCKED for {path}"
            );
        }

        let allowed = [
            r"C:\Program Files (x86)\Steam\steamapps\common\Lossless Scaling",
            r"C:\Users\Player\AppData\Local\Lossless Scaling",
        ];
        for path in allowed {
            let item = make_leftover(
                "a",
                LeftoverKind::Directory,
                None,
                path,
                None,
                None,
                Confidence::High,
            );
            assert!(
                validate_leftover_safe_to_delete(&item, &lossless, &all).is_ok(),
                "expected ALLOWED for {path}"
            );
        }
    }

    // --- 7. Hard filesystem, registry, and service blocklists ---

    #[test]
    fn hard_blocklists_reject_critical_paths_keys_and_services() {
        let protected_fs = [
            r"C:\",
            r"D:\",
            r"C:\Users",
            r"C:\Games",
            r"C:\Windows",
            r"C:\Windows\System32",
            r"C:\Windows\System32\drivers\vgk.sys",
            r"C:\Program Files",
            r"C:\Program Files (x86)",
            r"C:\Program Files\Common Files",
            r"C:\ProgramData",
            r"C:\ProgramData\Package Cache",
            r"C:\ProgramData\Package Cache\{ABC}",
            r"C:\Users\Alice\AppData\Roaming",
            r"C:\Users\Alice\AppData\Local",
            r"C:\Users\Alice\Desktop",
            r"C:\Users\Alice\Documents",
            r"C:\Users\Alice\Downloads",
            r"\\?\C:\Program Files",
            r"\\server\share\folder",
            r"C:\Program Files\MyApp\..\..\Windows",
            r"relative\path\foo",
        ];
        for path in protected_fs {
            assert!(
                is_protected_fs_path(path),
                "expected is_protected_fs_path = true for {path}"
            );
        }

        let protected_reg = [
            "",
            "HKLM",
            "SOFTWARE",
            r"SOFTWARE\Microsoft",
            r"HKLM\SOFTWARE\Microsoft",
            r"SOFTWARE\Policies",
            r"SOFTWARE\Classes",
            r"SOFTWARE\WOW6432Node",
            r"SOFTWARE\WOW6432Node\Microsoft",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
            r"HKLM\SYSTEM\CurrentControlSet\Services",
            r"SYSTEM\CurrentControlSet\Control",
            "SAM",
            "SECURITY",
            "HARDWARE",
            r"SOFTWARE\Valve",
            r"SOFTWARE\NVIDIA Corporation",
            r"HKCU\Software\Riot Games",
            r"SOFTWARE\MyApp\..\Microsoft",
        ];
        for key in protected_reg {
            assert!(
                is_protected_registry_path(key),
                "expected is_protected_registry_path = true for {key}"
            );
        }
        assert!(!is_protected_registry_path(r"SOFTWARE\Valve\Steam\Apps\993090"));

        let app = make_app("a", "SomeGame", None, None, None, None, AppSource::Win32Machine);
        for svc in ["vgk", "vgc", "NvDisplay.ContainerLocalSystem", "WinDefend"] {
            let item = make_leftover(
                "s",
                LeftoverKind::Service,
                None,
                svc,
                None,
                None,
                Confidence::High,
            );
            assert!(
                validate_leftover_safe_to_delete(&item, &app, &[]).is_err(),
                "expected protected service BLOCKED: {svc}"
            );
        }

        // Narrow Windows Prefetch & third-party Tasks exceptions work while Microsoft tasks stay blocked.
        let pf = make_leftover(
            "pf",
            LeftoverKind::File,
            None,
            r"C:\Windows\Prefetch\SOMEGAME.EXE-1234ABCD.pf",
            None,
            Some(4096),
            Confidence::Low,
        );
        assert!(validate_leftover_safe_to_delete(&pf, &app, &[]).is_ok());

        let third_party_task = make_leftover(
            "t1",
            LeftoverKind::ScheduledTask,
            None,
            r"C:\Windows\System32\Tasks\SomeGame\AutoUpdate",
            None,
            None,
            Confidence::Medium,
        );
        assert!(validate_leftover_safe_to_delete(&third_party_task, &app, &[]).is_ok());

        let ms_task = make_leftover(
            "t2",
            LeftoverKind::ScheduledTask,
            None,
            r"C:\Windows\System32\Tasks\Microsoft\Windows\Defrag\ScheduledDefrag",
            None,
            None,
            Confidence::Low,
        );
        assert!(validate_leftover_safe_to_delete(&ms_task, &app, &[]).is_err());

        // StartupEntry registry value inside Run is allowed while deleting the Run key itself is blocked.
        let run_val = make_leftover(
            "st",
            LeftoverKind::StartupEntry,
            Some(RegHive::Hkcu),
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
            Some("SomeGame"),
            None,
            Confidence::High,
        );
        assert!(validate_leftover_safe_to_delete(&run_val, &app, &[]).is_ok());
        let run_key = make_leftover(
            "rk",
            LeftoverKind::RegistryKey,
            Some(RegHive::Hkcu),
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
            None,
            None,
            Confidence::High,
        );
        assert!(validate_leftover_safe_to_delete(&run_key, &app, &[]).is_err());
    }

    // --- 8. finalize_leftover_scan ---

    #[test]
    fn finalize_leftover_scan_filters_dedups_sorts_and_avoids_double_counting() {
        let app = make_app(
            "app:demo",
            "DemoApp",
            None,
            Some(r"C:\Program Files\DemoApp"),
            None,
            None,
            AppSource::Win32Machine,
        );

        let mut risky_high = make_leftover(
            "r",
            LeftoverKind::RegistryKey,
            Some(RegHive::Hkcu),
            r"SOFTWARE\DemoApp",
            None,
            None,
            Confidence::High,
        );
        risky_high.risk_note = Some("Shared profile".to_string());

        let raw = vec![
            // Blocked item
            make_leftover(
                "blocked",
                LeftoverKind::Directory,
                None,
                r"C:\Program Files",
                None,
                Some(9_999_999),
                Confidence::High,
            ),
            // Duplicate dir (lower confidence)
            make_leftover(
                "dir_low",
                LeftoverKind::Directory,
                None,
                r"C:\Users\Alice\AppData\Local\DemoApp\",
                None,
                Some(1000),
                Confidence::Low,
            ),
            // Same dir (higher confidence, verbatim prefix)
            make_leftover(
                "dir_high",
                LeftoverKind::Directory,
                None,
                r"\\?\c:\users\alice\appdata\local\demoapp",
                None,
                Some(1000),
                Confidence::High,
            ),
            // File strictly inside that directory — must NOT double-count bytes!
            make_leftover(
                "nested_file",
                LeftoverKind::File,
                None,
                r"C:\Users\Alice\AppData\Local\DemoApp\cache.bin",
                None,
                Some(400),
                Confidence::High,
            ),
            // Separate standalone file — MUST count bytes!
            make_leftover(
                "other_file",
                LeftoverKind::File,
                None,
                r"C:\Users\Alice\AppData\Roaming\DemoApp.ini",
                None,
                Some(250),
                Confidence::Medium,
            ),
            // Low confidence item — must NEVER be default_selected!
            make_leftover(
                "low_val",
                LeftoverKind::RegistryValue,
                Some(RegHive::Hkcu),
                r"SOFTWARE\DemoApp\Prefs",
                Some("LastOpen"),
                None,
                Confidence::Low,
            ),
            // High confidence with risk_note — must NOT be default_selected!
            risky_high,
        ];

        let result = finalize_leftover_scan(
            &app,
            std::slice::from_ref(&app),
            raw,
            ScanDepth::Advanced,
            42,
            false,
        );
        assert_eq!(result.blocked_count, 1);
        assert_eq!(result.scan_duration_ms, 42);
        assert_eq!(result.total_size_bytes, 1250);
        assert_eq!(result.items.len(), 4);

        // Order: High (Dir, RegKey), Medium (File), Low (RegValue); nested_file collapsed into dir_high.
        let order: Vec<&str> = result.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(order, vec!["dir_high", "r", "other_file", "low_val"]);
        assert!(result.items[0].default_selected);
        assert!(!result.items[1].default_selected);
        assert!(result.items[2].default_selected);
        assert!(!result.items[3].default_selected);
    }

    #[test]
    fn finalize_leftover_scan_collapses_nested_children_preserves_locks_and_never_double_counts() {
        let app = make_app(
            "app:npp",
            "Notepad++",
            None,
            Some(r"C:\Program Files\Notepad++"),
            None,
            None,
            AppSource::Win32Machine,
        );

        let mut parent_dir = make_leftover(
            "parent_dir",
            LeftoverKind::Directory,
            None,
            r"C:\Program Files\Notepad++",
            None,
            Some(12_000),
            Confidence::High,
        );
        parent_dir.locked_by = vec!["notepad++.exe".to_string()];

        let mut nested_subdir = make_leftover(
            "nested_subdir",
            LeftoverKind::Directory,
            None,
            r"C:\Program Files\Notepad++\autoCompletion",
            None,
            Some(4_000),
            Confidence::High,
        );
        nested_subdir.locked_by = vec!["SubLock.exe".to_string()];

        let mut nested_file = make_leftover(
            "nested_xml",
            LeftoverKind::File,
            None,
            r"C:\Program Files\Notepad++\autoCompletion\rust.xml",
            None,
            Some(1_500),
            Confidence::High,
        );
        nested_file.locked_by = vec![
            "NOTEPAD++.EXE".to_string(), // duplicate differing only in case
            "ShellExt.exe".to_string(),
        ];

        let mut nested_shortcut = make_leftover(
            "nested_lnk",
            LeftoverKind::Shortcut,
            None,
            r"\\?\c:\program files\notepad++\Notepad++.lnk",
            None,
            Some(900),
            Confidence::High,
        );
        nested_shortcut.locked_by = vec!["Explorer.exe".to_string()];

        // Sibling path sharing a string prefix must NOT be collapsed!
        let sibling_dir = make_leftover(
            "sibling_dir",
            LeftoverKind::Directory,
            None,
            r"C:\Program Files\Notepad++ Portable",
            None,
            Some(3_000),
            Confidence::Medium,
        );

        // External shortcut outside parent_dir must remain separate.
        let external_shortcut = make_leftover(
            "desktop_lnk",
            LeftoverKind::Shortcut,
            None,
            r"C:\Users\Public\Desktop\Notepad++.lnk",
            None,
            Some(500),
            Confidence::High,
        );

        let result = finalize_leftover_scan(
            &app,
            std::slice::from_ref(&app),
            vec![
                parent_dir,
                nested_subdir,
                nested_file,
                nested_shortcut,
                sibling_dir,
                external_shortcut,
            ],
            ScanDepth::Moderate,
            15,
            false,
        );

        let ids: Vec<&str> = result.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["parent_dir", "desktop_lnk", "sibling_dir"]);

        // Total bytes = 12_000 (parent) + 500 (desktop_lnk) + 3_000 (sibling_dir) = 15_500 (no double counting!)
        assert_eq!(result.total_size_bytes, 15_500);

        // Parent directory inherited unique locked_by entries from all collapsed descendants.
        let parent = &result.items[0];
        assert_eq!(parent.id, "parent_dir");
        assert!(parent.locked_by.iter().any(|p| p == "notepad++.exe"));
        assert!(parent.locked_by.iter().any(|p| p == "SubLock.exe"));
        assert!(parent.locked_by.iter().any(|p| p == "ShellExt.exe"));
        assert!(parent.locked_by.iter().any(|p| p == "Explorer.exe"));
        assert_eq!(parent.locked_by.len(), 4);
    }

    #[test]
    fn format_appx_fallback_display_name_cleans_hashes_prefixes_and_camelcase() {
        assert_eq!(
            format_appx_fallback_display_name("Microsoft.Paint_8wekyb3d8bbwe"),
            "Paint"
        );
        assert_eq!(
            format_appx_fallback_display_name("Microsoft.Paint_11.2609.441.0_x64__8wekyb3d8bbwe"),
            "Paint"
        );
        assert_eq!(
            format_appx_fallback_display_name("Clipchamp.Clipchamp_yxz26nhyzhsrt"),
            "Clipchamp"
        );
        assert_eq!(
            format_appx_fallback_display_name("Microsoft.AV1VideoExtension_8wekyb3d8bbwe"),
            "AV1 Video Extension"
        );
        assert_eq!(
            format_appx_fallback_display_name("Microsoft.HEVCVideoExtension_8wekyb3d8bbwe"),
            "HEVC Video Extension"
        );
        assert_eq!(
            format_appx_fallback_display_name("Microsoft.WindowsNotepad_8wekyb3d8bbwe"),
            "Windows Notepad"
        );
        assert_eq!(
            format_appx_fallback_display_name("Microsoft.Windows.Photos_8wekyb3d8bbwe"),
            "Windows Photos"
        );
        assert_eq!(
            format_appx_fallback_display_name("Microsoft.3DViewer_8wekyb3d8bbwe"),
            "3D Viewer"
        );
        assert_eq!(
            format_appx_fallback_display_name("61954lingguang.10202F78DD1FD_5b5h4n7n89bzm"),
            "61954lingguang 10202F78DD1FD"
        );
        assert_eq!(format_appx_fallback_display_name("   "), "");
    }

    // --- 9. classify_app_risk ---

    #[test]
    fn classify_app_risk_flags_critical_packages_and_ignores_normal_apps() {
        let risky = [
            (
                "Microsoft Visual C++ 2015-2022 Redistributable (x64) - 14.40.33816",
                Some("Microsoft Corporation"),
            ),
            (
                "Microsoft Windows Desktop Runtime - 8.0.8 (x64)",
                Some("Microsoft Corporation"),
            ),
            ("Microsoft Edge WebView2 Runtime", Some("Microsoft Corporation")),
            ("Steamworks Common Redistributables", Some("Valve")),
            ("DirectX End-User Runtime", Some("Microsoft Corporation")),
            ("Vulkan Runtime Libraries 1.3.290.0", Some("LunarG, Inc.")),
            ("OpenAL", Some("Creative Labs")),
            ("NVIDIA PhysX", Some("NVIDIA Corporation")),
            ("NVIDIA Control Panel", Some("NVIDIA Corporation")),
            ("AMD Software: Adrenalin Edition", Some("Advanced Micro Devices, Inc.")),
            ("Intel Graphics Command Center", Some("Intel Corporation")),
            ("Realtek Audio Console", Some("Realtek Semiconductor Corp.")),
            ("NVIDIA Graphics Driver 560.94", Some("NVIDIA Corporation")),
            ("AMD Chipset Software", Some("Advanced Micro Devices, Inc.")),
            ("Riot Vanguard", Some("Riot Games, Inc.")),
            ("Realtek High Definition Audio Driver", Some("Realtek")),
            ("Windows Software Development Kit", Some("Microsoft Corporation")),
            ("Visual Studio Build Tools 2022", Some("Microsoft Corporation")),
            (
                "Microsoft Windows Application Compatibility Fix Database",
                Some("Microsoft Corporation"),
            ),
            (
                "Microsoft XNA Framework Redistributable 4.0 Refresh",
                Some("Microsoft Corporation"),
            ),
            (
                "Microsoft Games for Windows - LIVE Redistributable",
                Some("Microsoft Corporation"),
            ),
            ("Microsoft Edge", Some("Microsoft Corporation")),
        ];
        for (name, pub_name) in risky {
            let app = make_app("r", name, pub_name, None, None, None, AppSource::Win32Machine);
            let warn = classify_app_risk(&app);
            assert!(
                warn.is_some(),
                "expected risk_warning for '{name}'"
            );
            if name.contains("WebView2") {
                assert_eq!(
                    warn.as_deref(),
                    Some("Core runtime required by Mafius Tweaking Util and many Windows 11 apps. Removing it will break apps that depend on WebView2.")
                );
            } else if name == "Microsoft Edge" {
                let msg = warn.as_deref().unwrap_or("");
                assert!(
                    msg.contains("Windows 11") && msg.contains("Microsoft Edge"),
                    "unexpected Edge warning: {msg}"
                );
            } else if name.contains("Compatibility Fix Database") {
                let msg = warn.as_deref().unwrap_or("");
                assert!(
                    msg.contains("compatibility shim database"),
                    "unexpected compatibility database warning: {msg}"
                );
            } else if name.contains("XNA Framework") {
                let msg = warn.as_deref().unwrap_or("");
                assert!(
                    msg.contains("Shared game runtime dependency"),
                    "unexpected XNA warning: {msg}"
                );
            }
        }

        let safe = [
            "Lossless Scaling",
            "Discord",
            "CapFrameX",
            "OBS Studio",
            "Brave",
            "Mozilla Firefox",
            "Process Lasso",
            "Steam",
            "Notepad++",
            "Counter-Strike 2",
            "AMD Ryzen Master",
            "Visual Studio Code",
            "VALORANT",
            "Riot Client",
            "Revo Uninstaller",
            "Git",
            "Node.js",
        ];
        for name in safe {
            let app = make_app("s", name, None, None, None, None, AppSource::Win32User);
            assert!(
                classify_app_risk(&app).is_none(),
                "expected NO risk_warning for '{name}'"
            );
        }
    }

    // --- 10. Windows `.reg` backup serializer & UTF-16LE BOM ---

    #[test]
    fn render_windows_reg_backup_and_utf16le_bom_format() {
        let keys = vec![RegBackupKey {
            hive: RegHive::Hkcu,
            path: r"Software\Demo\Test".to_string(),
            values: vec![
                (
                    None,
                    RegBackupValue::String(r#"C:\Path\"Quoted""#.to_string()),
                ),
                ("Count".to_string().into(), RegBackupValue::Dword(0x1a)),
                (
                    "Stamp".to_string().into(),
                    RegBackupValue::Qword(0x0102_0304_0506_0708),
                ),
                (
                    "Raw".to_string().into(),
                    RegBackupValue::Binary(vec![0xde, 0xad, 0xbe, 0xef]),
                ),
                (
                    "Expand".to_string().into(),
                    RegBackupValue::ExpandString("A".to_string()),
                ),
                (
                    "Multi".to_string().into(),
                    RegBackupValue::MultiString(vec!["a".to_string(), "b".to_string()]),
                ),
            ],
        }];

        let rendered = render_windows_reg_backup(&keys);
        let expected = concat!(
            "Windows Registry Editor Version 5.00\r\n",
            "\r\n",
            "[HKEY_CURRENT_USER\\Software\\Demo\\Test]\r\n",
            "@=\"C:\\\\Path\\\\\\\"Quoted\\\"\"\r\n",
            "\"Count\"=dword:0000001a\r\n",
            "\"Stamp\"=hex(b):08,07,06,05,04,03,02,01\r\n",
            "\"Raw\"=hex:de,ad,be,ef\r\n",
            "\"Expand\"=hex(2):41,00,00,00\r\n",
            "\"Multi\"=hex(7):61,00,00,00,62,00,00,00,00,00\r\n",
            "\r\n",
        );
        assert_eq!(rendered, expected);

        let bytes = encode_utf16le_with_bom("AB");
        assert_eq!(bytes, vec![0xFF, 0xFE, 0x41, 0x00, 0x42, 0x00]);
    }

    // --- 11. MS-SHLLINK (.lnk) target path parser ---

    fn build_lnk_header(flags: u32) -> Vec<u8> {
        let mut h = vec![0u8; 0x4C];
        h[0..4].copy_from_slice(&0x4Cu32.to_le_bytes());
        h[4..20].copy_from_slice(&SHLLINK_CLSID_BYTES);
        h[20..24].copy_from_slice(&flags.to_le_bytes());
        h
    }

    fn push_str_data_utf16(out: &mut Vec<u8>, s: &str) {
        let units: Vec<u16> = s.encode_utf16().collect();
        out.extend_from_slice(&(units.len() as u16).to_le_bytes());
        for u in units {
            out.extend_from_slice(&u.to_le_bytes());
        }
    }

    #[test]
    fn parse_lnk_ansi_link_info_with_id_list_and_suffix() {
        let mut buf = build_lnk_header(0x01 | 0x02);
        // LinkTargetIDList: 4 dummy bytes
        buf.extend_from_slice(&4u16.to_le_bytes());
        buf.extend_from_slice(&[0xAA, 0xBB, 0x00, 0x00]);

        // LinkInfo (header size 0x1C)
        let base = b"C:\\Program Files\\Demo\0";
        let suffix = b"bin\\demo.exe\0";
        let base_off = 0x1Cu32;
        let suffix_off = base_off + base.len() as u32;
        let li_size = suffix_off + suffix.len() as u32;
        let mut li = vec![0u8; 0x1C];
        li[0..4].copy_from_slice(&li_size.to_le_bytes());
        li[4..8].copy_from_slice(&0x1Cu32.to_le_bytes());
        li[8..12].copy_from_slice(&1u32.to_le_bytes()); // VolumeIDAndLocalBasePath
        li[0x10..0x14].copy_from_slice(&base_off.to_le_bytes());
        li[0x14..0x18].copy_from_slice(&suffix_off.to_le_bytes());
        li.extend_from_slice(base);
        li.extend_from_slice(suffix);
        buf.extend_from_slice(&li);

        assert_eq!(
            parse_lnk_target_path(&buf),
            Some(r"C:\Program Files\Demo\bin\demo.exe".to_string())
        );
    }

    #[test]
    fn parse_lnk_unicode_link_info_prefers_unicode() {
        let mut buf = build_lnk_header(0x02);
        let ansi_base = b"C:\\Fallback\\bad.exe\0";
        let ansi_suf = b"\0";
        let uni_base = encode_utf16le_nul(r"C:\Games\CaféApp");
        let uni_suf = encode_utf16le_nul(r"Launch\Café.exe");

        let ansi_base_off = 0x24u32;
        let ansi_suf_off = ansi_base_off + ansi_base.len() as u32;
        let uni_base_off = ansi_suf_off + ansi_suf.len() as u32;
        let uni_suf_off = uni_base_off + uni_base.len() as u32;
        let li_size = uni_suf_off + uni_suf.len() as u32;

        let mut li = vec![0u8; 0x24];
        li[0..4].copy_from_slice(&li_size.to_le_bytes());
        li[4..8].copy_from_slice(&0x24u32.to_le_bytes());
        li[8..12].copy_from_slice(&1u32.to_le_bytes());
        li[0x10..0x14].copy_from_slice(&ansi_base_off.to_le_bytes());
        li[0x14..0x18].copy_from_slice(&ansi_suf_off.to_le_bytes());
        li[0x1C..0x20].copy_from_slice(&uni_base_off.to_le_bytes());
        li[0x20..0x24].copy_from_slice(&uni_suf_off.to_le_bytes());
        li.extend_from_slice(ansi_base);
        li.extend_from_slice(ansi_suf);
        li.extend_from_slice(&uni_base);
        li.extend_from_slice(&uni_suf);
        buf.extend_from_slice(&li);

        assert_eq!(
            parse_lnk_target_path(&buf),
            Some(r"C:\Games\CaféApp\Launch\Café.exe".to_string())
        );
    }

    #[test]
    fn parse_lnk_string_data_fallback_and_corrupt_buffers() {
        // StringData fallback: NAME + RELATIVE_PATH + WORKING_DIR (Unicode)
        let mut buf = build_lnk_header(0x04 | 0x08 | 0x10 | 0x80);
        push_str_data_utf16(&mut buf, "Demo App Shortcut");
        push_str_data_utf16(&mut buf, r".\bin\demo.exe");
        push_str_data_utf16(&mut buf, r"C:\Tools\DemoApp");
        assert_eq!(
            parse_lnk_target_path(&buf),
            Some(r"C:\Tools\DemoApp\bin\demo.exe".to_string())
        );

        // Working dir fallback only
        let mut wd_only = build_lnk_header(0x10 | 0x80);
        push_str_data_utf16(&mut wd_only, r"C:\Tools\DemoApp");
        assert_eq!(
            parse_lnk_target_path(&wd_only),
            Some(r"C:\Tools\DemoApp".to_string())
        );

        // Empty / truncated / bad header size / bad CLSID / overflow sizes
        assert_eq!(parse_lnk_target_path(&[]), None);
        assert_eq!(parse_lnk_target_path(&[0u8; 75]), None);

        let mut bad_size = build_lnk_header(0);
        bad_size[0..4].copy_from_slice(&0x40u32.to_le_bytes());
        assert_eq!(parse_lnk_target_path(&bad_size), None);

        let mut bad_clsid = build_lnk_header(0);
        bad_clsid[4] ^= 0xFF;
        assert_eq!(parse_lnk_target_path(&bad_clsid), None);

        let mut trunc_idlist = build_lnk_header(0x01);
        trunc_idlist.extend_from_slice(&0x1000u16.to_le_bytes());
        assert_eq!(parse_lnk_target_path(&trunc_idlist), None);

        let mut trunc_li = build_lnk_header(0x02);
        trunc_li.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        trunc_li.extend_from_slice(&[0u8; 24]);
        assert_eq!(parse_lnk_target_path(&trunc_li), None);
    }

    // --- 12. Pass 2.5: Effective InstallLocation, brand stems & Documents Low confidence ---

    #[test]
    fn derive_effective_install_location_extracts_valid_and_rejects_protected() {
        // Extracts from DisplayIcon when InstallLocation is None.
        let mut from_icon = make_app(
            "capframex-icon",
            "CapFrameX Capture and Analysis Tool",
            Some("DevTechProfile"),
            None,
            Some(RegHive::Hklm),
            None,
            AppSource::Win32Machine,
        );
        from_icon.display_icon = Some(r#""C:\Program Files (x86)\CapFrameX\CapFrameX.exe",0"#.to_string());
        from_icon.uninstall_string = Some(
            r#""C:\ProgramData\Package Cache\{41ECF12F-12F9-4A18-8C3F-F7F0FDB9BCB8}\CapFrameXBootstrapper.exe" /uninstall"#
                .to_string(),
        );
        assert_eq!(
            derive_effective_install_location(&from_icon, std::slice::from_ref(&from_icon)),
            Some(r"C:\Program Files (x86)\CapFrameX".to_string())
        );

        // Falls back to UninstallString when DisplayIcon is in Package Cache.
        let mut from_uninst = make_app(
            "capframex-uninst",
            "CapFrameX Capture and Analysis Tool",
            Some("DevTechProfile"),
            None,
            Some(RegHive::Hklm),
            None,
            AppSource::Win32Machine,
        );
        from_uninst.display_icon = Some(
            r"C:\ProgramData\Package Cache\{41ECF12F-12F9-4A18-8C3F-F7F0FDB9BCB8}\CapFrameXBootstrapper.exe,0"
                .to_string(),
        );
        from_uninst.uninstall_string =
            Some(r#""C:\Program Files (x86)\CapFrameX\unins000.exe" /SILENT"#.to_string());
        assert_eq!(
            derive_effective_install_location(&from_uninst, std::slice::from_ref(&from_uninst)),
            Some(r"C:\Program Files (x86)\CapFrameX".to_string())
        );

        // Rejects Package Cache, msiexec.exe, Program Files root, %LOCALAPPDATA%\Programs, and Steam root.
        for (icon, uninst) in [
            (
                Some(
                    r"C:\ProgramData\Package Cache\{41ECF12F-12F9-4A18-8C3F-F7F0FDB9BCB8}\CapFrameXBootstrapper.exe,0",
                ),
                Some(
                    r#""C:\ProgramData\Package Cache\{41ECF12F-12F9-4A18-8C3F-F7F0FDB9BCB8}\CapFrameXBootstrapper.exe" /uninstall"#,
                ),
            ),
            (
                None,
                Some(r"C:\Windows\System32\msiexec.exe /X{A0288BC8-637C-44F7-B859-F968479529D4}"),
            ),
            (Some(r"C:\Program Files\app.exe,0"), None),
            (
                Some(r"C:\Users\Alice\AppData\Local\Programs\app.exe,0"),
                None,
            ),
            (Some(r"C:\Program Files (x86)\Steam\steam.exe,0"), None),
            (
                Some(r"C:\Program Files (x86)\Steam\steam\games\abcdef.ico"),
                None,
            ),
        ] {
            let mut app = make_app(
                "rej",
                "SomeApp",
                None,
                None,
                None,
                None,
                AppSource::Win32Machine,
            );
            app.display_icon = icon.map(str::to_string);
            app.uninstall_string = uninst.map(str::to_string);
            assert_eq!(
                derive_effective_install_location(&app, std::slice::from_ref(&app)),
                None,
                "expected None for icon={icon:?}, uninst={uninst:?}"
            );
        }

        // Rejects another app's directory (e.g., CurseForge's Overwolf uninstaller).
        let overwolf = make_app(
            "win32:overwolf",
            "Overwolf",
            Some("Overwolf Ltd"),
            Some(r"C:\Program Files (x86)\Overwolf"),
            None,
            None,
            AppSource::Win32Machine,
        );
        let mut curseforge = make_app(
            "win32:curseforge",
            "CurseForge",
            Some("Overwolf app"),
            None,
            None,
            None,
            AppSource::Win32User,
        );
        curseforge.uninstall_string =
            Some(r"C:\Program Files (x86)\Overwolf\OWUninstaller.exe --uninstall-app=abc".to_string());
        let all = vec![overwolf, curseforge.clone()];
        assert_eq!(derive_effective_install_location(&curseforge, &all), None);
    }

    #[test]
    fn build_match_fingerprints_brand_stems_space_collapsed_and_safety() {
        let mut capframex = make_app(
            "capframex",
            "CapFrameX Capture and Analysis Tool",
            Some("DevTechProfile"),
            None,
            None,
            None,
            AppSource::Win32Machine,
        );
        capframex.display_icon = Some(r#""C:\Program Files (x86)\CapFrameX\CapFrameX.exe",0"#.to_string());
        capframex.uninstall_string =
            Some(r#""C:\Program Files (x86)\CapFrameX\unins000.exe" /SILENT"#.to_string());

        let arc_raiders = make_app(
            "steam:1808500",
            "ARC Raiders",
            Some("Embark"),
            Some(r"C:\Program Files (x86)\Steam\steamapps\common\Arc Raiders"),
            None,
            None,
            AppSource::Steam,
        );
        let latencymon = make_app(
            "latencymon",
            "LatencyMon 7.31",
            None,
            None,
            None,
            None,
            AppSource::Win32Machine,
        );
        let pingplotter = make_app(
            "pingplotter",
            "PingPlotter 5",
            None,
            None,
            None,
            None,
            AppSource::Win32Machine,
        );
        let exitlag = make_app(
            "exitlag",
            "ExitLag version 5.25.0",
            None,
            None,
            None,
            None,
            AppSource::Win32Machine,
        );
        let ms_app = make_app(
            "ms",
            "Microsoft Edge",
            Some("Microsoft Corporation"),
            None,
            None,
            None,
            AppSource::Win32Machine,
        );
        let riot_app = make_app(
            "riot",
            "Riot Client",
            Some("Riot Games"),
            None,
            None,
            None,
            AppSource::Win32User,
        );
        let nvidia_app = make_app(
            "nvidia",
            "NVIDIA App",
            Some("NVIDIA Corporation"),
            None,
            None,
            None,
            AppSource::Win32Machine,
        );
        let git_app = make_app("git", "Git", None, None, None, None, AppSource::Win32Machine);
        let obs_app = make_app("obs", "OBS", None, None, None, None, AppSource::Win32Machine);
        let ag1 = make_app("ag1", "Antigravity Pro", None, None, None, None, AppSource::Win32User);
        let ag2 = make_app("ag2", "Antigravity IDE (User)", None, None, None, None, AppSource::Win32User);

        let all = vec![
            capframex.clone(),
            arc_raiders.clone(),
            latencymon.clone(),
            pingplotter.clone(),
            exitlag.clone(),
            ms_app.clone(),
            riot_app.clone(),
            nvidia_app.clone(),
            git_app.clone(),
            obs_app.clone(),
            ag1.clone(),
            ag2.clone(),
        ];

        let cf_fp = build_match_fingerprints(&capframex, &all);
        assert!(cf_fp.exact_names.contains(&"capframex".to_string()));
        assert!(cf_fp.matches_leaf_exact("CapFrameX"));
        assert!(cf_fp.exe_stems.contains(&"capframex".to_string()));
        assert!(!cf_fp.exe_stems.contains(&"unins000".to_string()));

        let arc_fp = build_match_fingerprints(&arc_raiders, &all);
        assert!(arc_fp.exact_names.contains(&"arcraiders".to_string()));
        assert!(arc_fp.matches_leaf_exact("ArcRaiders"));
        assert!(!arc_fp.exact_names.contains(&"arc".to_string()));
        assert!(!arc_fp.matches_leaf_exact("ArcBrowser"));

        assert!(build_match_fingerprints(&latencymon, &all)
            .exact_names
            .contains(&"latencymon".to_string()));
        assert!(build_match_fingerprints(&pingplotter, &all)
            .exact_names
            .contains(&"pingplotter".to_string()));
        assert!(build_match_fingerprints(&exitlag, &all)
            .exact_names
            .contains(&"exitlag".to_string()));

        for (app, forbidden) in [
            (&ms_app, "microsoft"),
            (&riot_app, "riot"),
            (&nvidia_app, "nvidia"),
            (&git_app, "git"),
            (&obs_app, "obs"),
        ] {
            let fp = build_match_fingerprints(app, &all);
            assert!(
                !fp.safe_tokens.contains(&forbidden.to_string()),
                "{forbidden} must never appear in safe_tokens"
            );
            if matches!(forbidden, "microsoft" | "riot" | "nvidia") {
                assert!(
                    !fp.exact_names.contains(&forbidden.to_string()),
                    "{forbidden} must never appear as standalone brand stem"
                );
            } else {
                assert!(fp.short_exact_only);
            }
        }

        // Colliding brand stem across two distinct apps must NOT be promoted.
        assert!(!build_match_fingerprints(&ag1, &all)
            .exact_names
            .contains(&"antigravity".to_string()));
        assert!(!build_match_fingerprints(&ag2, &all)
            .exact_names
            .contains(&"antigravity".to_string()));

        // Generic executable stems must never appear in exe_stems.
        let mut generic_exes = make_app(
            "gen",
            "MyCustomTool",
            None,
            None,
            None,
            None,
            AppSource::Win32Machine,
        );
        for stem in [
            "uninstall",
            "unins000",
            "setup",
            "update",
            "updater",
            "msiexec",
            "steam",
            "launcher",
            "helper",
            "bootstrapper",
            "installer",
        ] {
            generic_exes.display_icon = Some(format!(r"C:\MyCustomTool\{stem}.exe,0"));
            generic_exes.uninstall_string = Some(format!(r"C:\MyCustomTool\{stem}.exe /S"));
            let fp = build_match_fingerprints(&generic_exes, std::slice::from_ref(&generic_exes));
            assert!(
                fp.exe_stems.is_empty(),
                "generic stem '{stem}' must be excluded from exe_stems"
            );
        }
    }

    #[test]
    fn documents_leftovers_are_always_low_confidence_and_unselected() {
        let app = make_app(
            "capframex",
            "CapFrameX Capture and Analysis Tool",
            Some("DevTechProfile"),
            Some(r"C:\Program Files (x86)\CapFrameX"),
            None,
            None,
            AppSource::Win32Machine,
        );
        let mut docs_item = make_leftover(
            "docs-0",
            LeftoverKind::Directory,
            None,
            r"C:\Users\Alice\Documents\CapFrameX",
            None,
            Some(4096),
            Confidence::Low,
        );
        docs_item.default_selected = true; // Must be overridden to false by finalize_leftover_scan!
        docs_item.risk_note =
            Some("Inside Documents — may contain user saves, configs, or captures.".to_string());

        let result = finalize_leftover_scan(
            &app,
            std::slice::from_ref(&app),
            vec![docs_item],
            ScanDepth::Moderate,
            10,
            false,
        );
        assert_eq!(result.items.len(), 1);
        assert_eq!(result.items[0].confidence, Confidence::Low);
        assert!(!result.items[0].default_selected);
        assert!(result.items[0].risk_note.is_some());
    }

    // --- 13. Pass 4: Red-team blocklist hardening, strict MSI GUIDs & multiline .reg ---

    #[test]
    fn pass4_hardened_registry_and_fs_blocklists_reject_container_escapes() {
        let blocked_reg_keys = [
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths",
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths",
            r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules",
            r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store",
            r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache",
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\FeatureUsage\AppSwitched",
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
            r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages",
            r"Software\Valve\Steam",
            r"Software\Valve\Steam\Apps",
            r"SYSTEM\ControlSet001\Services",
            r"SYSTEM\ControlSet002\Control",
            r"SOFTWARE\Classes\exefile\shell\open\command",
            r"Software\Classes\lnkfile\DefaultIcon",
            r"Software\Classes\*\shell\open\command",
            r"Software\Classes\Directory\shell\open\command",
        ];
        for key in blocked_reg_keys {
            assert!(
                is_protected_registry_path(key),
                "expected protected registry key BLOCKED: {key}"
            );
        }

        // Leaf keys under App Paths, Steam\Apps, and third-party ProgIDs remain deletable.
        assert!(!is_protected_registry_path(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\CapFrameX.exe"
        ));
        assert!(!is_protected_registry_path(
            r"Software\Valve\Steam\Apps\993090"
        ));
        assert!(!is_protected_registry_path(
            r"Software\Classes\CapFrameX.Capture\shell\open\command"
        ));

        // Protected services under ControlSet001/002 are blocked too.
        let app = make_app("a", "DemoApp", None, None, None, None, AppSource::Win32Machine);
        let cs1_vgk = make_leftover(
            "cs1",
            LeftoverKind::RegistryKey,
            Some(RegHive::Hklm),
            r"SYSTEM\ControlSet001\Services\vgk",
            None,
            None,
            Confidence::High,
        );
        assert!(validate_leftover_safe_to_delete(&cs1_vgk, &app, &[]).is_err());

        // WindowsApps, Mafius own state/backups, multi-drive launcher & public containers are blocked.
        let blocked_fs = [
            r"C:\Program Files\WindowsApps",
            r"C:\Program Files\WindowsApps\SomePkg_1.0_x64__abc",
            r"C:\Program Files\WindowsApps\SomeApp\app.exe",
            r"D:\Program Files\WindowsApps\SomeApp\app.exe",
            r"D:\WindowsApps\SomeApp\app.exe",
            r"C:\Program Files (x86)\WindowsApps\SomePkg",
            r"C:\Users\Alice\AppData\Roaming\MafiusTweakingUtil",
            r"C:\Users\Alice\AppData\Roaming\MafiusTweakingUtil\snapshots",
            r"D:\Users\Bob\AppData\Roaming\MafiusTweakingUtil\uninstaller-backups\test.reg",
            r"D:\Steam",
            r"D:\MyGames\Steam",
            r"D:\MyGames\Steam\steamapps",
            r"D:\MyGames\Steam\steamapps\common",
            r"D:\SteamLibrary",
            r"D:\SteamLibrary\steamapps",
            r"D:\SteamLibrary\steamapps\common",
            r"E:\Epic Games",
            r"E:\Custom\Epic Games",
            r"F:\Riot Games",
            r"F:\Custom\Riot Games",
            r"D:\Battle.net",
            r"E:\Launchers\Battle.net",
            r"F:\XboxGames",
            r"E:\Games",
            r"C:\Users\Public",
            r"C:\Users\Public\Desktop",
            r"D:\Users\Public\Documents",
            r"C:\Users\Default",
            r"C:\Users\Alice\AppData\Local\Packages",
            r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Startup",
            r"C:\Users\Alice\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup",
        ];
        for path in blocked_fs {
            assert!(
                is_protected_fs_path(path),
                "expected protected FS path BLOCKED (Directory): {path}"
            );
            assert!(
                is_protected_fs_path_for_kind(path, LeftoverKind::File),
                "expected protected FS path BLOCKED (File): {path}"
            );
        }
        // Specific game under SteamLibrary\steamapps\common and specific AppX user data remain allowed.
        assert!(!is_protected_fs_path(
            r"D:\SteamLibrary\steamapps\common\Counter-Strike Global Offensive"
        ));
        assert!(!is_protected_fs_path(
            r"C:\Users\Alice\AppData\Local\Packages\Microsoft.Paint_8wekyb3d8bbwe"
        ));
        // Individual shortcut inside Startup remains allowed.
        assert!(!is_protected_fs_path_for_kind(
            r"C:\Users\Alice\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup\DemoApp.lnk",
            LeftoverKind::Shortcut
        ));
        // Prefetch .pf file allowed for File kind, blocked for Directory kind.
        assert!(!is_protected_fs_path_for_kind(
            r"C:\Windows\Prefetch\DEMOAPP.EXE-1234ABCD.pf",
            LeftoverKind::File
        ));
        assert!(is_protected_fs_path_for_kind(
            r"C:\Windows\Prefetch\DEMOAPP.EXE-1234ABCD.pf",
            LeftoverKind::Directory
        ));
    }

    #[test]
    fn pass4_strict_msi_guid_and_multiline_reg_serialization() {
        assert!(is_strict_msi_product_code(
            "{89F4137D-6C26-4A84-BDB8-2E5A4BB71E00}"
        ));
        assert!(is_strict_msi_product_code(
            "  {89f4137d-6c26-4a84-bdb8-2e5a4bb71e00}  "
        ));
        assert!(!is_strict_msi_product_code(
            "prefix{89F4137D-6C26-4A84-BDB8-2E5A4BB71E00}"
        ));
        assert!(!is_strict_msi_product_code(
            "{89F4137D-6C26-4A84-BDB8-2E5A4BB71E00} /i evil.msi"
        ));
        assert!(!is_strict_msi_product_code(""));
        assert!(!is_strict_msi_product_code("{ZZZZZZZZ-6C26-4A84-BDB8-2E5A4BB71E00}"));

        let keys = vec![RegBackupKey {
            hive: RegHive::Hkcu,
            path: r"Software\Demo\Multiline".to_string(),
            values: vec![
                (
                    Some("Lines".to_string()),
                    RegBackupValue::String("A\r\nB".to_string()),
                ),
                (
                    Some("EmptyMulti".to_string()),
                    RegBackupValue::MultiString(vec![]),
                ),
            ],
        }];
        let rendered = render_windows_reg_backup(&keys);
        assert!(
            rendered.contains("\"Lines\"=hex(1):41,00,0d,00,0a,00,42,00,00,00\r\n"),
            "multiline REG_SZ must use hex(1) to preserve reg.exe import fidelity, got:\n{rendered}"
        );
        assert!(
            rendered.contains("\"EmptyMulti\"=hex(7):00,00\r\n"),
            "empty REG_MULTI_SZ must encode as hex(7):00,00, got:\n{rendered}"
        );
    }

    #[test]
    fn pass4_reg_backup_utf16le_bom_roundtrips_all_value_types_cleanly() {
        let keys = vec![
            RegBackupKey {
                hive: RegHive::Hkcu,
                path: r"Software\MafiusTest\Root".to_string(),
                values: vec![
                    (None, RegBackupValue::String(r#"Default "Path""#.to_string())),
                    (Some("Path".to_string()), RegBackupValue::String(r"C:\Apps\Demo".to_string())),
                    (Some("MultiLine".to_string()), RegBackupValue::String("L1\r\nL2".to_string())),
                    (Some("Env".to_string()), RegBackupValue::ExpandString(r"%APPDATA%\Demo".to_string())),
                    (Some("List".to_string()), RegBackupValue::MultiString(vec!["one".to_string(), "two".to_string()])),
                    (Some("Flag".to_string()), RegBackupValue::Dword(1)),
                    (Some("Big".to_string()), RegBackupValue::Qword(0x0102_0304_0506_0708)),
                    (Some("Bytes".to_string()), RegBackupValue::Binary(vec![0x01, 0xFE])),
                ],
            },
            RegBackupKey {
                hive: RegHive::Hkcu,
                path: r"Software\MafiusTest\Root\Sub".to_string(),
                values: vec![(Some("Nested".to_string()), RegBackupValue::Dword(7))],
            },
        ];
        let text = render_windows_reg_backup(&keys);
        let bytes = encode_utf16le_with_bom(&text);
        assert!(bytes.starts_with(&[0xFF, 0xFE]));
        assert_eq!((bytes.len() - 2) % 2, 0);
        let decoded_units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let decoded = String::from_utf16(&decoded_units).expect("valid UTF-16LE");
        assert_eq!(decoded, text);
        assert!(decoded.starts_with("Windows Registry Editor Version 5.00\r\n\r\n"));
        assert!(decoded.contains("[HKEY_CURRENT_USER\\Software\\MafiusTest\\Root]\r\n"));
        assert!(decoded.contains("[HKEY_CURRENT_USER\\Software\\MafiusTest\\Root\\Sub]\r\n"));
        // Ensure zero trailing NUL chars leak into quoted string values.
        assert!(!decoded.contains('\0'));
    }

    #[test]
    fn pass4_parse_lnk_relative_path_resolves_against_lnk_parent_dir() {
        // Real-world MSI non-advertised shortcut layout (LinkInfo absent, RELATIVE_PATH + WORKING_DIR set).
        let mut start_menu_lnk = build_lnk_header(0x04 | 0x08 | 0x10 | 0x80);
        push_str_data_utf16(&mut start_menu_lnk, "CapFrameX");
        push_str_data_utf16(
            &mut start_menu_lnk,
            r"..\..\..\..\..\..\Program Files\CapFrameX\CapFrameX.exe",
        );
        push_str_data_utf16(&mut start_menu_lnk, r"C:\Program Files\CapFrameX\");

        assert_eq!(
            parse_lnk_target_path_with_lnk_dir(
                &start_menu_lnk,
                Some(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\CapFrameX")
            ),
            Some(r"C:\Program Files\CapFrameX\CapFrameX.exe".to_string())
        );

        let mut desktop_lnk = build_lnk_header(0x04 | 0x08 | 0x10 | 0x80);
        push_str_data_utf16(&mut desktop_lnk, "CapFrameX");
        push_str_data_utf16(&mut desktop_lnk, r"..\..\..\Program Files\CapFrameX\CapFrameX.exe");
        push_str_data_utf16(&mut desktop_lnk, r"C:\Program Files\CapFrameX\");

        assert_eq!(
            parse_lnk_target_path_with_lnk_dir(&desktop_lnk, Some(r"C:\Users\Public\Desktop")),
            Some(r"C:\Program Files\CapFrameX\CapFrameX.exe".to_string())
        );
    }
}
