use crate::drivers::{detect_active_adapter, GpuVendor};
use crate::snapshot::SnapshotManager;
use crate::store::SystemStore;
use crate::tweaks::services::{ensure_service_not_protected, TaskControl};
use crate::types::{ApplyItemResult, RegHive, RegValue, RevertOperation, TweakDiffItem};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;

/// NVIDIA Driver Settings (NVAPI DRS) setting IDs (verified x64 ABI constants).
pub const NVDRS_SETTING_POWER_MGMT: u32 = 0x1057_EB71;
pub const NVDRS_SETTING_SHADER_CACHE_ENABLE: u32 = 0x0019_8FFF;
pub const NVDRS_SETTING_SHADER_CACHE_SIZE: u32 = 0x00AC_8497;

/// Power Management Mode values for `0x1057EB71`.
pub const NVDRS_POWER_ADAPTIVE: u32 = 0;
pub const NVDRS_POWER_PREFER_MAX_PERF: u32 = 1;
pub const NVDRS_POWER_NORMAL: u32 = 5;

/// Shader Disk Cache Size values for `0x00AC8497` (in MB; `0xFFFFFFFF` = unlimited).
pub const NVDRS_SHADER_CACHE_DEFAULT: u32 = 0;
pub const NVDRS_SHADER_CACHE_10GB: u32 = 10240;
pub const NVDRS_SHADER_CACHE_UNLIMITED: u32 = 0xFFFF_FFFF;

/// AMD Radeon native registry controls (all live under the active display-adapter class instance).
/// SAFETY: `EnableUlps` is only ever modified when it ALREADY exists as a DWORD on that adapter;
/// `EnableUlps_NA` is never read or written; `UMD\ShaderCache` is only touched when `UMD` exists.
pub const AMD_ULPS_VALUE: &str = "EnableUlps";
pub const AMD_UMD_SUBKEY: &str = "UMD";
pub const AMD_SHADER_CACHE_VALUE: &str = "ShaderCache";
/// `UMD\ShaderCache` REG_BINARY modes: `30 00` Off, `31 00` AMD Optimized, `32 00` Always On.
pub const AMD_SHADER_CACHE_OFF: u32 = 0;
pub const AMD_SHADER_CACHE_OPTIMIZED: u32 = 1;
pub const AMD_SHADER_CACHE_ALWAYS_ON: u32 = 2;

pub fn amd_shader_cache_bytes(mode: u32) -> Option<Vec<u8>> {
    if mode <= AMD_SHADER_CACHE_ALWAYS_ON {
        Some(vec![b'0' + mode as u8, 0x00])
    } else {
        None
    }
}

pub fn decode_amd_shader_cache(bytes: &[u8]) -> Option<u32> {
    let first = *bytes.first()?;
    let tail_ok = bytes.len() == 1 || (bytes.len() == 2 && bytes[1] == 0);
    if tail_ok && (b'0'..=b'2').contains(&first) {
        Some((first - b'0') as u32)
    } else {
        None
    }
}

fn format_amd_shader_cache(mode: u32) -> &'static str {
    match mode {
        AMD_SHADER_CACHE_OFF => "Off",
        AMD_SHADER_CACHE_OPTIMIZED => "AMD Optimized",
        AMD_SHADER_CACHE_ALWAYS_ON => "Always On",
        _ => "Custom",
    }
}

/// VBS / HVCI (Memory Integrity) registry paths.
pub const VBS_REG_PATH: &str = r"SYSTEM\CurrentControlSet\Control\DeviceGuard";
pub const VBS_REG_VALUE: &str = "EnableVirtualizationBasedSecurity";
pub const HVCI_REG_PATH: &str =
    r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity";
pub const HVCI_REG_VALUE: &str = "Enabled";

/// Windows Update driver overwrite policy guardrail.
pub const WU_POLICY_PATH: &str = r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate";
pub const WU_EXCLUDE_DRIVERS_VALUE: &str = "ExcludeWUDriversInQualityUpdate";
pub const WIN_CURRENT_VERSION_PATH: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

/// Pure locale-safe Windows Home edition check using `ProductName` and invariant `EditionID`.
pub fn is_windows_home_edition(product_name: &str, edition_id: &str) -> bool {
    let ed = edition_id.trim().to_ascii_lowercase();
    if matches!(
        ed.as_str(),
        "core"
            | "coren"
            | "coresinglelanguage"
            | "corecountryspecific"
            | "coreconnected"
            | "coreconnectedsinglelanguage"
            | "coreconnectedn"
            | "coreconnectedcountryspecific"
    ) {
        return true;
    }
    product_name
        .trim()
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w == "home")
}

/// Reads normalized Windows edition display name and whether it is a Home SKU.
pub fn read_windows_edition(store: &dyn SystemStore) -> (Option<String>, bool) {
    let read_str = |name: &str| match store.read_reg(RegHive::Hklm, WIN_CURRENT_VERSION_PATH, name) {
        Ok(RegValue::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    };
    let mut product_name = read_str("ProductName");
    let edition_id = read_str("EditionID");
    let build_number = read_str("CurrentBuildNumber")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    if build_number >= 22000 {
        if let Some(ref p) = product_name {
            if p.starts_with("Windows 10") {
                product_name = Some(p.replacen("Windows 10", "Windows 11", 1));
            }
        }
    }
    let is_home = is_windows_home_edition(
        product_name.as_deref().unwrap_or(""),
        edition_id.as_deref().unwrap_or(""),
    );
    (product_name.or(edition_id), is_home)
}

/// NVIDIA telemetry & optional service paths (`NvDisplay.ContainerLocalSystem` is strictly protected).
pub const NV_DISPLAY_CONTAINER_SVC_NAME: &str = "NvDisplay.ContainerLocalSystem";
pub const NV_DISPLAY_CONTAINER_SVC_PATH: &str =
    r"SYSTEM\CurrentControlSet\Services\NvDisplay.ContainerLocalSystem";
pub const NV_TELEMETRY_SVC_NAME: &str = "NvTelemetryContainer";
pub const NV_TELEMETRY_SVC_PATH: &str = r"SYSTEM\CurrentControlSet\Services\NvTelemetryContainer";
pub const NV_TELEMETRY_DEFAULT_ENABLED_START: u32 = 2;
pub const NV_FRAMEVIEW_SVC_NAME: &str = "FvSvc";
pub const NV_FRAMEVIEW_SVC_PATH: &str = r"SYSTEM\CurrentControlSet\Services\FvSvc";
pub const NV_FRAMEVIEW_DEFAULT_ENABLED_START: u32 = 3;

/// Hard-locked essential NVIDIA component IDs that must never be modified or removed.
pub const ESSENTIAL_NV_COMPONENT_IDS: &[&str] = &[
    "nv_display_driver",
    "nv_display_container",
    "nv_physx",
];

/// Enforces both the essential NVIDIA component locklist and the global protected-service allowlist.
pub fn ensure_nv_component_modifiable(id: &str) -> Result<(), String> {
    let lower = id.trim().to_ascii_lowercase();
    if ESSENTIAL_NV_COMPONENT_IDS.iter().any(|&locked| locked == lower) {
        return Err(format!(
            "Refused: '{id}' is an essential NVIDIA driver component and is permanently locked."
        ));
    }
    ensure_service_not_protected(id)
}

/// Root scheduled task name prefixes for optional NVIDIA telemetry/updater tasks.
pub const NV_TELEMETRY_TASK_PREFIXES: &[&str] = &[
    "nvtmrep_",
    "nvtmmon_",
    "nvprofileupdaterdaily_",
    "nvprofileupdateronlogon_",
    "nvnodelauncher_",
    "nvdriverupdatecheckdaily_",
];

/// Competitive preset executables for quick per-game Prefer Max Performance overrides.
pub const GAME_POWER_PRESETS: &[(&str, &str)] = &[
    ("VALORANT-Win64-Shipping.exe", "VALORANT"),
    ("cs2.exe", "Counter-Strike 2"),
    ("project8.exe", "Deadlock"),
    ("League of Legends.exe", "League of Legends"),
];

pub fn is_nvidia_telemetry_task_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    NV_TELEMETRY_TASK_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

pub fn validate_exe_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Executable name cannot be empty.".to_string());
    }
    if trimmed.len() > 128 {
        return Err("Executable name is too long (max 128 characters).".to_string());
    }
    if trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.contains("..")
        || trimmed
            .chars()
            .any(|c| c.is_control() || matches!(c, '*' | '?' | '"' | '<' | '>' | '|'))
    {
        return Err(
            "Executable name must be a bare filename (e.g. game.exe) with no path separators or invalid characters."
                .to_string(),
        );
    }
    if trimmed.len() <= 4 || !trimmed.to_ascii_lowercase().ends_with(".exe") {
        return Err("Executable name must be a filename ending with .exe.".to_string());
    }
    Ok(trimmed.to_string())
}

fn format_power_mode(val: u32) -> &'static str {
    match val {
        NVDRS_POWER_NORMAL => "Normal (5)",
        NVDRS_POWER_ADAPTIVE => "Adaptive (0)",
        NVDRS_POWER_PREFER_MAX_PERF => "Prefer Max Performance (1)",
        _ => "Custom",
    }
}

fn format_shader_cache(val: u32) -> &'static str {
    match val {
        NVDRS_SHADER_CACHE_DEFAULT => "Driver Default (0)",
        NVDRS_SHADER_CACHE_10GB => "10 GB (10240 MB)",
        NVDRS_SHADER_CACHE_UNLIMITED => "Unlimited (0xFFFFFFFF)",
        _ => "Custom",
    }
}

/// Result of reading multiple base and per-application DWORD settings in a single NVAPI DRS session.
#[derive(Debug, Clone, Default)]
pub struct NvDrsBatchRead {
    pub available: bool,
    pub base_dwords: HashMap<u32, Option<u32>>,
    pub app_dwords: HashMap<(String, u32), Option<u32>>,
}

/// Hardware/driver abstraction for NVIDIA DRS (`nvapi64.dll`), allowing 100% deterministic
/// unit tests without touching live driver profiles.
pub trait NvDrsControl: Send + Sync {
    fn is_available(&self) -> bool;
    fn read_base_dword(&self, setting_id: u32) -> Result<Option<u32>, String>;
    fn set_base_dword(&self, setting_id: u32, value: u32) -> Result<(), String>;
    fn delete_base_setting(&self, setting_id: u32) -> Result<(), String>;
    fn read_app_dword(&self, exe_name: &str, setting_id: u32) -> Result<Option<u32>, String>;
    fn set_app_dword(
        &self,
        exe_name: &str,
        profile_name: &str,
        setting_id: u32,
        value: u32,
    ) -> Result<(), String>;
    fn delete_app_setting(&self, exe_name: &str, setting_id: u32) -> Result<(), String>;

    /// Reads multiple base and per-app DWORD settings in one batch. Real driver backends
    /// override this to open `nvapi64.dll` and `NvAPI_DRS_LoadSettings` exactly once.
    fn read_batch_state(&self, base_ids: &[u32], app_exes: &[(&str, u32)]) -> NvDrsBatchRead {
        let available = self.is_available();
        let mut base_dwords = HashMap::with_capacity(base_ids.len());
        let mut app_dwords = HashMap::with_capacity(app_exes.len());
        if available {
            for &id in base_ids {
                base_dwords.insert(id, self.read_base_dword(id).ok().flatten());
            }
            for &(exe, id) in app_exes {
                app_dwords.insert(
                    (exe.to_ascii_lowercase(), id),
                    self.read_app_dword(exe, id).ok().flatten(),
                );
            }
        }
        NvDrsBatchRead {
            available,
            base_dwords,
            app_dwords,
        }
    }
}

#[derive(Default)]
struct MockNvDrsInner {
    available: bool,
    base: HashMap<u32, u32>,
    apps: HashMap<(String, u32), (String, u32)>,
}

/// In-memory deterministic `NvDrsControl` implementation used strictly in unit tests.
pub struct MockNvDrsControl {
    inner: Mutex<MockNvDrsInner>,
}

impl Default for MockNvDrsControl {
    fn default() -> Self {
        Self::new(true)
    }
}

impl MockNvDrsControl {
    pub fn new(available: bool) -> Self {
        Self {
            inner: Mutex::new(MockNvDrsInner {
                available,
                base: HashMap::new(),
                apps: HashMap::new(),
            }),
        }
    }

    pub fn seed_base(&self, setting_id: u32, value: u32) {
        let mut guard = self.inner.lock().expect("mock nvdrs mutex poisoned");
        guard.base.insert(setting_id, value);
    }

    pub fn seed_app(&self, exe_name: &str, profile_name: &str, setting_id: u32, value: u32) {
        let mut guard = self.inner.lock().expect("mock nvdrs mutex poisoned");
        guard.apps.insert(
            (exe_name.to_ascii_lowercase(), setting_id),
            (profile_name.to_string(), value),
        );
    }

    pub fn get_base(&self, setting_id: u32) -> Option<u32> {
        let guard = self.inner.lock().expect("mock nvdrs mutex poisoned");
        guard.base.get(&setting_id).copied()
    }

    pub fn get_app(&self, exe_name: &str, setting_id: u32) -> Option<u32> {
        let guard = self.inner.lock().expect("mock nvdrs mutex poisoned");
        guard
            .apps
            .get(&(exe_name.to_ascii_lowercase(), setting_id))
            .map(|(_, v)| *v)
    }
}

impl NvDrsControl for MockNvDrsControl {
    fn is_available(&self) -> bool {
        self.inner
            .lock()
            .expect("mock nvdrs mutex poisoned")
            .available
    }

    fn read_base_dword(&self, setting_id: u32) -> Result<Option<u32>, String> {
        let guard = self.inner.lock().expect("mock nvdrs mutex poisoned");
        if !guard.available {
            return Err("NVAPI DRS unavailable".to_string());
        }
        Ok(guard.base.get(&setting_id).copied())
    }

    fn set_base_dword(&self, setting_id: u32, value: u32) -> Result<(), String> {
        let mut guard = self.inner.lock().expect("mock nvdrs mutex poisoned");
        if !guard.available {
            return Err("NVAPI DRS unavailable".to_string());
        }
        guard.base.insert(setting_id, value);
        Ok(())
    }

    fn delete_base_setting(&self, setting_id: u32) -> Result<(), String> {
        let mut guard = self.inner.lock().expect("mock nvdrs mutex poisoned");
        if !guard.available {
            return Err("NVAPI DRS unavailable".to_string());
        }
        guard.base.remove(&setting_id);
        Ok(())
    }

    fn read_app_dword(&self, exe_name: &str, setting_id: u32) -> Result<Option<u32>, String> {
        let guard = self.inner.lock().expect("mock nvdrs mutex poisoned");
        if !guard.available {
            return Err("NVAPI DRS unavailable".to_string());
        }
        Ok(guard
            .apps
            .get(&(exe_name.to_ascii_lowercase(), setting_id))
            .map(|(_, v)| *v))
    }

    fn set_app_dword(
        &self,
        exe_name: &str,
        profile_name: &str,
        setting_id: u32,
        value: u32,
    ) -> Result<(), String> {
        let mut guard = self.inner.lock().expect("mock nvdrs mutex poisoned");
        if !guard.available {
            return Err("NVAPI DRS unavailable".to_string());
        }
        guard.apps.insert(
            (exe_name.to_ascii_lowercase(), setting_id),
            (profile_name.to_string(), value),
        );
        Ok(())
    }

    fn delete_app_setting(&self, exe_name: &str, setting_id: u32) -> Result<(), String> {
        let mut guard = self.inner.lock().expect("mock nvdrs mutex poisoned");
        if !guard.available {
            return Err("NVAPI DRS unavailable".to_string());
        }
        guard
            .apps
            .remove(&(exe_name.to_ascii_lowercase(), setting_id));
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GamePowerOverride {
    pub exe_name: String,
    pub profile_name: String,
    pub is_preset: bool,
    pub current_max_perf: bool,
    pub raw_value: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NvTelemetryTaskInfo {
    pub task_path: String,
    pub display_name: String,
    pub installed: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NvComponentEntry {
    pub id: String,
    pub name: String,
    /// `"Driver" | "Service" | "Task" | "Package"`
    pub category: String,
    pub essential: bool,
    pub locked: bool,
    pub installed: bool,
    pub enabled: Option<bool>,
    pub target: String,
    pub detail: String,
}

/// Live native AMD Radeon registry state of the active adapter (`None` on NVIDIA/Intel rigs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AmdGpuState {
    pub adapter_path: String,
    pub adapter_name: String,
    /// `EnableUlps` exists as a DWORD on this adapter (controls are hidden otherwise).
    pub ulps_present: bool,
    pub ulps_raw: Option<u32>,
    pub ulps_enabled: Option<bool>,
    /// The adapter has a `UMD` subkey.
    pub umd_present: bool,
    pub shader_cache_present: bool,
    /// 0 = Off (`30 00`), 1 = AMD Optimized (`31 00`), 2 = Always On (`32 00`).
    pub shader_cache_mode: Option<u32>,
    pub shader_cache_hex: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuSecurityState {
    #[serde(default)]
    pub gpu_vendor: GpuVendor,
    #[serde(default)]
    pub amd: Option<AmdGpuState>,
    pub nvapi_available: bool,
    pub gpu_name: Option<String>,
    pub global_power_mode: u32,
    pub global_power_mode_raw: Option<u32>,
    pub shader_cache_enabled_raw: Option<u32>,
    pub shader_cache_size: u32,
    pub shader_cache_size_raw: Option<u32>,
    pub game_overrides: Vec<GamePowerOverride>,
    pub nv_telemetry_service_installed: bool,
    pub nv_telemetry_service_start_raw: Option<u32>,
    pub nv_telemetry_service_enabled: bool,
    pub nv_telemetry_tasks: Vec<NvTelemetryTaskInfo>,
    pub nv_telemetry_any_installed: bool,
    pub nv_telemetry_all_disabled: bool,
    #[serde(default)]
    pub nv_components: Vec<NvComponentEntry>,
    pub vbs_enabled_reg: Option<bool>,
    pub hvci_enabled_reg: Option<bool>,
    pub vbs_running_cim: Option<bool>,
    pub hvci_running_cim: Option<bool>,
    pub vbs_hvci_enabled: bool,
    pub vbs_hvci_status_label: String,
    pub vanguard_detected: bool,
    pub vanguard_service_name: Option<String>,
    pub anti_cheat_names: Vec<String>,
    #[serde(default)]
    pub wu_exclude_drivers_raw: Option<u32>,
    #[serde(default)]
    pub wu_exclude_drivers_enabled: bool,
    #[serde(default)]
    pub windows_edition_name: Option<String>,
    #[serde(default)]
    pub windows_is_home: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GamePowerEdit {
    pub exe_name: String,
    pub profile_name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuSecurityDesired {
    pub global_power_mode: Option<u32>,
    pub shader_cache_size: Option<u32>,
    #[serde(default)]
    pub game_overrides: Vec<GamePowerEdit>,
    pub nv_telemetry_disabled: Option<bool>,
    pub vbs_hvci_enabled: Option<bool>,
    /// AMD only: `true` = ULPS enabled (`EnableUlps` = 1), `false` = disabled (0).
    #[serde(default)]
    pub amd_ulps_enabled: Option<bool>,
    /// AMD only: 0 = Off, 1 = AMD Optimized, 2 = Always On.
    #[serde(default)]
    pub amd_shader_cache_mode: Option<u32>,
    /// Exclude driver updates from Windows Update quality updates (`ExcludeWUDriversInQualityUpdate`).
    #[serde(default)]
    pub wu_exclude_drivers_enabled: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyGpuSecurityResult {
    pub snapshot_id: Option<String>,
    pub snapshot_label: String,
    pub results: Vec<ApplyItemResult>,
    pub all_verified: bool,
    pub reboot_required: bool,
    pub updated_state: GpuSecurityState,
}

#[derive(Debug, Clone, Default)]
pub struct VbsRuntimeHint {
    pub vbs_running_cim: Option<bool>,
    pub hvci_running_cim: Option<bool>,
    pub gpu_name: Option<String>,
    pub vanguard_detected: bool,
    pub vanguard_service_name: Option<String>,
    pub anti_cheat_names: Vec<String>,
}

fn read_dword_opt(store: &dyn SystemStore, path: &str, name: &str) -> Option<u32> {
    match store.read_reg(RegHive::Hklm, path, name) {
        Ok(RegValue::Dword(v)) => Some(v),
        _ => None,
    }
}

fn normalize_power_mode(raw: u32) -> u32 {
    match raw {
        NVDRS_POWER_ADAPTIVE => NVDRS_POWER_ADAPTIVE,
        NVDRS_POWER_PREFER_MAX_PERF => NVDRS_POWER_PREFER_MAX_PERF,
        _ => NVDRS_POWER_NORMAL,
    }
}

fn normalize_shader_cache(raw: u32) -> u32 {
    match raw {
        NVDRS_SHADER_CACHE_10GB => NVDRS_SHADER_CACHE_10GB,
        NVDRS_SHADER_CACHE_UNLIMITED => NVDRS_SHADER_CACHE_UNLIMITED,
        _ => NVDRS_SHADER_CACHE_DEFAULT,
    }
}

fn display_name_for_task(task_path: &str) -> String {
    task_path
        .rsplit('\\')
        .next()
        .unwrap_or(task_path)
        .to_string()
}

fn read_string_opt(store: &dyn SystemStore, path: &str, name: &str) -> Option<String> {
    match store.read_reg(RegHive::Hklm, path, name) {
        Ok(RegValue::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    }
}

fn find_nv_display_driver_info(store: &dyn SystemStore) -> Option<(String, String)> {
    let subkeys = store
        .list_subkeys(RegHive::Hklm, crate::drivers::DISPLAY_CLASS_PATH)
        .ok()?;
    for sub in subkeys {
        if sub.len() != 4 || !sub.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let path = format!(r"{}\{sub}", crate::drivers::DISPLAY_CLASS_PATH);
        let desc = read_string_opt(store, &path, "DriverDesc").unwrap_or_default();
        let match_id = read_string_opt(store, &path, "MatchingDeviceId").unwrap_or_default();
        let is_nv = match_id.to_ascii_uppercase().contains("VEN_10DE")
            || desc.to_ascii_lowercase().contains("nvidia");
        if !is_nv {
            continue;
        }
        let raw_ver = read_string_opt(store, &path, "DriverVersion")
            .unwrap_or_else(|| "Installed".to_string());
        let short = crate::types::format_nvidia_driver_version(
            &raw_ver,
            if match_id.is_empty() {
                None
            } else {
                Some(&match_id)
            },
            if desc.is_empty() { None } else { Some(&desc) },
        );
        let detail = match short {
            Some(s) => format!("GeForce {s} (WDDM {raw_ver})"),
            None => format!("WDDM {raw_ver}"),
        };
        return Some((format!(r"HKLM\{path}"), detail));
    }
    None
}

fn scan_nv_uninstall_packages(store: &dyn SystemStore) -> (Option<String>, Vec<(String, String, String)>) {
    let mut physx_version: Option<String> = None;
    let mut optional_pkgs: Vec<(String, String, String)> = Vec::new();
    let mut seen_labels: Vec<String> = Vec::new();

    const OPTIONAL_MATCHERS: &[(&str, &str)] = &[
        ("nvidia app", "NVIDIA App"),
        ("geforce experience", "NVIDIA GeForce Experience"),
        ("nvidia broadcast", "NVIDIA Broadcast"),
        ("frameview sdk", "NVIDIA FrameView SDK"),
    ];

    for root in crate::drivers::UNINSTALL_PATHS {
        let Ok(subkeys) = store.list_subkeys(RegHive::Hklm, root) else {
            continue;
        };
        for sub in subkeys {
            let path = format!(r"{root}\{sub}");
            let Some(display_name) = read_string_opt(store, &path, "DisplayName") else {
                continue;
            };
            let lower = display_name.to_ascii_lowercase();
            if !lower.contains("nvidia") {
                continue;
            }
            let version = read_string_opt(store, &path, "DisplayVersion")
                .unwrap_or_else(|| "Installed".to_string());

            if physx_version.is_none() && lower.contains("physx") {
                physx_version = Some(version);
                continue;
            }

            for &(needle, label) in OPTIONAL_MATCHERS {
                if lower.contains(needle) && !seen_labels.iter().any(|s| s == label) {
                    seen_labels.push(label.to_string());
                    optional_pkgs.push((
                        label.to_string(),
                        format!(r"HKLM\{path}"),
                        format!("v{version} · Optional Package · Uninstall in Windows Apps"),
                    ));
                    break;
                }
            }
        }
    }

    (physx_version, optional_pkgs)
}

fn format_svc_start_detail(start: Option<u32>) -> String {
    match start {
        Some(0) => "Boot (0) · Running".to_string(),
        Some(1) => "System (1) · Enabled".to_string(),
        Some(2) => "Automatic (2) · Enabled".to_string(),
        Some(3) => "Manual (3) · Enabled".to_string(),
        Some(4) => "Disabled (4)".to_string(),
        Some(other) => format!("Start={other}"),
        None => "Not installed".to_string(),
    }
}

fn discover_nv_components(
    store: &dyn SystemStore,
    gpu_vendor: GpuVendor,
    nvapi_available: bool,
    gpu_name: Option<&str>,
    nv_tel_start: Option<u32>,
    fv_svc_start: Option<u32>,
    nv_telemetry_tasks: &[NvTelemetryTaskInfo],
) -> Vec<NvComponentEntry> {
    let nv_name_hint = gpu_name
        .map(|n| n.to_ascii_lowercase().contains("nvidia"))
        .unwrap_or(false);
    let driver_info = find_nv_display_driver_info(store);
    let container_start = read_dword_opt(store, NV_DISPLAY_CONTAINER_SVC_PATH, "Start");
    let (physx_ver, optional_pkgs) = scan_nv_uninstall_packages(store);

    let has_any_nv = gpu_vendor == GpuVendor::Nvidia
        || nvapi_available
        || nv_name_hint
        || driver_info.is_some()
        || container_start.is_some()
        || nv_tel_start.is_some()
        || fv_svc_start.is_some()
        || !nv_telemetry_tasks.is_empty()
        || physx_ver.is_some()
        || !optional_pkgs.is_empty();

    if !has_any_nv {
        return Vec::new();
    }

    let mut out = Vec::new();

    // Essential (Hard-Locked) components
    if let Some((target, detail)) = driver_info {
        out.push(NvComponentEntry {
            id: "nv_display_driver".to_string(),
            name: "NVIDIA Graphics Driver".to_string(),
            category: "Driver".to_string(),
            essential: true,
            locked: true,
            installed: true,
            enabled: Some(true),
            target,
            detail,
        });
    } else if gpu_vendor == GpuVendor::Nvidia || nvapi_available || nv_name_hint {
        out.push(NvComponentEntry {
            id: "nv_display_driver".to_string(),
            name: "NVIDIA Graphics Driver".to_string(),
            category: "Driver".to_string(),
            essential: true,
            locked: true,
            installed: true,
            enabled: Some(true),
            target: format!(r"HKLM\{}", crate::drivers::DISPLAY_CLASS_PATH),
            detail: gpu_name.unwrap_or("Active NVIDIA Adapter").to_string(),
        });
    }

    if container_start.is_some() {
        out.push(NvComponentEntry {
            id: "nv_display_container".to_string(),
            name: "NVIDIA Display Container LS".to_string(),
            category: "Service".to_string(),
            essential: true,
            locked: true,
            installed: true,
            enabled: container_start.map(|v| v != 4),
            target: format!(r"HKLM\{NV_DISPLAY_CONTAINER_SVC_PATH}"),
            detail: format!("{} · Protected display service", format_svc_start_detail(container_start)),
        });
    }

    if let Some(ver) = physx_ver {
        out.push(NvComponentEntry {
            id: "nv_physx".to_string(),
            name: "NVIDIA PhysX System Software".to_string(),
            category: "Package".to_string(),
            essential: true,
            locked: true,
            installed: true,
            enabled: Some(true),
            target: "Uninstall Registry".to_string(),
            detail: format!("v{ver} · Required by many DirectX games"),
        });
    }

    // Optional inspectable services
    if let Some(start) = nv_tel_start {
        out.push(NvComponentEntry {
            id: "nv_telemetry_container".to_string(),
            name: "NVIDIA Telemetry Container".to_string(),
            category: "Service".to_string(),
            essential: false,
            locked: false,
            installed: true,
            enabled: Some(start != 4),
            target: format!(r"HKLM\{NV_TELEMETRY_SVC_PATH}"),
            detail: format!("{} · Controlled by toggle", format_svc_start_detail(Some(start))),
        });
    }

    if let Some(start) = fv_svc_start {
        out.push(NvComponentEntry {
            id: "nv_frameview_svc".to_string(),
            name: "NVIDIA FrameView SDK Service".to_string(),
            category: "Service".to_string(),
            essential: false,
            locked: false,
            installed: true,
            enabled: Some(start != 4),
            target: format!(r"HKLM\{NV_FRAMEVIEW_SVC_PATH}"),
            detail: format!("{} · Controlled by toggle", format_svc_start_detail(Some(start))),
        });
    }

    // Optional scheduled tasks
    for (idx, task) in nv_telemetry_tasks.iter().enumerate() {
        out.push(NvComponentEntry {
            id: format!("nv_task_{idx}"),
            name: task.display_name.clone(),
            category: "Task".to_string(),
            essential: false,
            locked: false,
            installed: task.installed,
            enabled: Some(task.enabled),
            target: format!("TASK::{}", task.task_path),
            detail: if task.enabled {
                "Enabled · Scheduled telemetry/updater task".to_string()
            } else {
                "Disabled · Scheduled telemetry/updater task".to_string()
            },
        });
    }

    // Optional user-space packages (read-only guidance, never deleted out of DriverStore)
    for (name, target, detail) in optional_pkgs {
        let slug = name
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect::<String>();
        out.push(NvComponentEntry {
            id: format!("nv_pkg_{slug}"),
            name,
            category: "Package".to_string(),
            essential: false,
            locked: false,
            installed: true,
            enabled: None,
            target,
            detail,
        });
    }

    out
}

/// Detects the active adapter vendor and, for AMD Radeon, its native ULPS / shader-cache state.
pub fn read_active_gpu(store: &dyn SystemStore) -> (GpuVendor, Option<AmdGpuState>) {
    let Some(adapter) = detect_active_adapter(store) else {
        return (GpuVendor::Unknown, None);
    };
    if adapter.vendor != GpuVendor::Amd {
        return (adapter.vendor, None);
    }
    let ulps_raw = read_dword_opt(store, &adapter.path, AMD_ULPS_VALUE);
    let umd_path = format!(r"{}\{}", adapter.path, AMD_UMD_SUBKEY);
    let umd_present = store.key_exists(RegHive::Hklm, &umd_path).unwrap_or(false);
    let (shader_cache_present, shader_cache_mode, shader_cache_hex) = if umd_present {
        match store.read_reg(RegHive::Hklm, &umd_path, AMD_SHADER_CACHE_VALUE) {
            Ok(RegValue::Binary(b)) => (
                true,
                decode_amd_shader_cache(&b),
                Some(b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ")),
            ),
            _ => (false, None, None),
        }
    } else {
        (false, None, None)
    };
    (
        GpuVendor::Amd,
        Some(AmdGpuState {
            adapter_path: adapter.path.clone(),
            adapter_name: adapter.name.clone(),
            ulps_present: ulps_raw.is_some(),
            ulps_raw,
            ulps_enabled: ulps_raw.map(|v| v != 0),
            umd_present,
            shader_cache_present,
            shader_cache_mode,
            shader_cache_hex,
        }),
    )
}

pub fn read_gpu_security_state(
    store: &dyn SystemStore,
    nv_drs: &dyn NvDrsControl,
    tasks: &dyn TaskControl,
    discovered_nv_tasks: &[String],
    extra_exes: &[(String, String)],
    runtime_hint: &VbsRuntimeHint,
) -> Result<GpuSecurityState, String> {
    let base_ids = [
        NVDRS_SETTING_POWER_MGMT,
        NVDRS_SETTING_SHADER_CACHE_ENABLE,
        NVDRS_SETTING_SHADER_CACHE_SIZE,
    ];
    let mut app_queries: Vec<(&str, u32)> = Vec::with_capacity(GAME_POWER_PRESETS.len() + extra_exes.len());
    for &(exe, _) in GAME_POWER_PRESETS {
        app_queries.push((exe, NVDRS_SETTING_POWER_MGMT));
    }
    for (exe, _) in extra_exes {
        if !app_queries.iter().any(|(e, _)| e.eq_ignore_ascii_case(exe)) {
            app_queries.push((exe.as_str(), NVDRS_SETTING_POWER_MGMT));
        }
    }

    let batch = nv_drs.read_batch_state(&base_ids, &app_queries);
    let nvapi_available = batch.available;
    let (global_power_raw, shader_en_raw, shader_sz_raw) = if nvapi_available {
        (
            batch.base_dwords.get(&NVDRS_SETTING_POWER_MGMT).copied().flatten(),
            batch
                .base_dwords
                .get(&NVDRS_SETTING_SHADER_CACHE_ENABLE)
                .copied()
                .flatten(),
            batch
                .base_dwords
                .get(&NVDRS_SETTING_SHADER_CACHE_SIZE)
                .copied()
                .flatten(),
        )
    } else {
        (None, None, None)
    };

    let global_power_mode = global_power_raw
        .map(normalize_power_mode)
        .unwrap_or(NVDRS_POWER_NORMAL);
    let shader_cache_size = shader_sz_raw
        .map(normalize_shader_cache)
        .unwrap_or(NVDRS_SHADER_CACHE_DEFAULT);

    let mut game_overrides = Vec::with_capacity(GAME_POWER_PRESETS.len() + extra_exes.len());
    for &(exe, prof) in GAME_POWER_PRESETS {
        let raw = if nvapi_available {
            batch
                .app_dwords
                .get(&(exe.to_ascii_lowercase(), NVDRS_SETTING_POWER_MGMT))
                .copied()
                .flatten()
        } else {
            None
        };
        game_overrides.push(GamePowerOverride {
            exe_name: exe.to_string(),
            profile_name: prof.to_string(),
            is_preset: true,
            current_max_perf: raw == Some(NVDRS_POWER_PREFER_MAX_PERF),
            raw_value: raw,
        });
    }

    for (exe, prof) in extra_exes {
        if game_overrides
            .iter()
            .any(|g| g.exe_name.eq_ignore_ascii_case(exe))
        {
            continue;
        }
        let raw = if nvapi_available {
            batch
                .app_dwords
                .get(&(exe.to_ascii_lowercase(), NVDRS_SETTING_POWER_MGMT))
                .copied()
                .flatten()
        } else {
            None
        };
        game_overrides.push(GamePowerOverride {
            exe_name: exe.clone(),
            profile_name: prof.clone(),
            is_preset: false,
            current_max_perf: raw == Some(NVDRS_POWER_PREFER_MAX_PERF),
            raw_value: raw,
        });
    }

    // NVIDIA telemetry & optional services (read-only discovery; NvDisplay.ContainerLocalSystem is protected)
    let nv_tel_start = read_dword_opt(store, NV_TELEMETRY_SVC_PATH, "Start");
    let nv_tel_installed = nv_tel_start.is_some();
    let nv_tel_enabled = nv_tel_start.map(|v| v != 4).unwrap_or(false);

    let fv_svc_start = read_dword_opt(store, NV_FRAMEVIEW_SVC_PATH, "Start");
    let fv_svc_installed = fv_svc_start.is_some();
    let fv_svc_enabled = fv_svc_start.map(|v| v != 4).unwrap_or(false);

    // Discovered NVIDIA telemetry tasks
    let task_refs: Vec<&str> = discovered_nv_tasks.iter().map(|s| s.as_str()).collect();
    let task_map = if task_refs.is_empty() {
        HashMap::new()
    } else {
        tasks.get_tasks_enabled(&task_refs).unwrap_or_default()
    };

    let mut nv_telemetry_tasks = Vec::new();
    for path in discovered_nv_tasks {
        let st = task_map.get(path).copied().flatten();
        if let Some(enabled) = st {
            nv_telemetry_tasks.push(NvTelemetryTaskInfo {
                task_path: path.clone(),
                display_name: display_name_for_task(path),
                installed: true,
                enabled,
            });
        }
    }

    let nv_telemetry_any_installed =
        nv_tel_installed || fv_svc_installed || !nv_telemetry_tasks.is_empty();
    let nv_telemetry_all_disabled = (!nv_tel_installed || !nv_tel_enabled)
        && (!fv_svc_installed || !fv_svc_enabled)
        && nv_telemetry_tasks.iter().all(|t| !t.enabled);

    let (gpu_vendor, amd) = read_active_gpu(store);
    let nv_components = discover_nv_components(
        store,
        gpu_vendor,
        nvapi_available,
        runtime_hint.gpu_name.as_deref(),
        nv_tel_start,
        fv_svc_start,
        &nv_telemetry_tasks,
    );

    // VBS / HVCI registry state
    let vbs_enabled_reg = read_dword_opt(store, VBS_REG_PATH, VBS_REG_VALUE).map(|v| v != 0);
    let hvci_enabled_reg = read_dword_opt(store, HVCI_REG_PATH, HVCI_REG_VALUE).map(|v| v != 0);
    let vbs_eff = vbs_enabled_reg
        .or(runtime_hint.vbs_running_cim)
        .unwrap_or(false);
    let hvci_eff = hvci_enabled_reg
        .or(runtime_hint.hvci_running_cim)
        .unwrap_or(false);
    let vbs_hvci_enabled = vbs_eff || hvci_eff;

    let vbs_hvci_status_label = match (vbs_eff, hvci_eff) {
        (true, true) => "VBS + HVCI ACTIVE".to_string(),
        (true, false) => "VBS ACTIVE / HVCI OFF".to_string(),
        (false, true) => "HVCI ACTIVE".to_string(),
        (false, false) => "VBS + HVCI OFF".to_string(),
    };

    let wu_exclude_drivers_raw =
        read_dword_opt(store, WU_POLICY_PATH, WU_EXCLUDE_DRIVERS_VALUE);
    let wu_exclude_drivers_enabled = wu_exclude_drivers_raw == Some(1);
    let (windows_edition_name, windows_is_home) = read_windows_edition(store);

    Ok(GpuSecurityState {
        gpu_vendor,
        amd,
        nvapi_available,
        gpu_name: runtime_hint.gpu_name.clone(),
        global_power_mode,
        global_power_mode_raw: global_power_raw,
        shader_cache_enabled_raw: shader_en_raw,
        shader_cache_size,
        shader_cache_size_raw: shader_sz_raw,
        game_overrides,
        nv_telemetry_service_installed: nv_tel_installed,
        nv_telemetry_service_start_raw: nv_tel_start,
        nv_telemetry_service_enabled: nv_tel_enabled,
        nv_telemetry_tasks,
        nv_telemetry_any_installed,
        nv_telemetry_all_disabled,
        nv_components,
        vbs_enabled_reg,
        hvci_enabled_reg,
        vbs_running_cim: runtime_hint.vbs_running_cim,
        hvci_running_cim: runtime_hint.hvci_running_cim,
        vbs_hvci_enabled,
        vbs_hvci_status_label,
        vanguard_detected: runtime_hint.vanguard_detected,
        vanguard_service_name: runtime_hint.vanguard_service_name.clone(),
        anti_cheat_names: runtime_hint.anti_cheat_names.clone(),
        wu_exclude_drivers_raw,
        wu_exclude_drivers_enabled,
        windows_edition_name,
        windows_is_home,
    })
}

/// `LOAD RECOMMENDED` builder for optimal gaming latency:
/// Global Power `Normal`, Shader Cache `10 GB`, NVIDIA Telemetry `OFF`, VBS/HVCI `OFF`
/// (always staged; `apply_gpu_security_tweaks` still requires explicit Vanguard acknowledgment
/// when Riot Vanguard is detected), and `ExcludeWUDriversInQualityUpdate = 1` on
/// Pro/Enterprise/Education (skipped on Home).
pub fn recommended_desired_from_state(state: &GpuSecurityState) -> GpuSecurityDesired {
    GpuSecurityDesired {
        global_power_mode: if state.nvapi_available {
            Some(NVDRS_POWER_NORMAL)
        } else {
            None
        },
        shader_cache_size: if state.nvapi_available {
            Some(NVDRS_SHADER_CACHE_10GB)
        } else {
            None
        },
        game_overrides: Vec::new(),
        nv_telemetry_disabled: if state.nv_telemetry_any_installed {
            Some(true)
        } else {
            None
        },
        vbs_hvci_enabled: Some(false),
        // Only an EnableUlps value that already exists and is currently enabled is ever staged.
        amd_ulps_enabled: match &state.amd {
            Some(a) if a.ulps_present && a.ulps_enabled == Some(true) => Some(false),
            _ => None,
        },
        // AMD Optimized is the driver default; Mafius never forces a shader-cache mode.
        amd_shader_cache_mode: None,
        // Policy key is respected on Pro/Enterprise/Education; Home may ignore it.
        wu_exclude_drivers_enabled: if state.windows_is_home {
            None
        } else {
            Some(true)
        },
    }
}

enum PlannedOp {
    /// Generic registry write (used for REG_BINARY `UMD\ShaderCache`).
    RegWrite {
        tweak_label: String,
        path: String,
        name: String,
        previous_raw: RegValue,
        desired: RegValue,
        requires_reboot: bool,
        diff: TweakDiffItem,
    },
    NvDrsBase {
        tweak_label: String,
        setting_id: u32,
        previous: Option<u32>,
        desired: u32,
        diff: TweakDiffItem,
    },
    NvDrsApp {
        tweak_label: String,
        exe_name: String,
        profile_name: String,
        setting_id: u32,
        previous: Option<u32>,
        desired: Option<u32>,
        diff: TweakDiffItem,
    },
    RegDword {
        tweak_label: String,
        path: String,
        name: String,
        previous_raw: RegValue,
        desired: u32,
        requires_reboot: bool,
        diff: TweakDiffItem,
    },
    TaskState {
        tweak_label: String,
        task_path: String,
        previous_enabled: bool,
        desired_enabled: bool,
        diff: TweakDiffItem,
    },
}

fn plan_ops(
    store: &dyn SystemStore,
    nv_drs: &dyn NvDrsControl,
    tasks: &dyn TaskControl,
    discovered_nv_tasks: &[String],
    desired: &GpuSecurityDesired,
) -> Result<Vec<PlannedOp>, String> {
    let mut ops = Vec::new();
    let nvapi_available = nv_drs.is_available();

    if nvapi_available {
        if let Some(target_power) = desired.global_power_mode {
            if !matches!(
                target_power,
                NVDRS_POWER_ADAPTIVE | NVDRS_POWER_PREFER_MAX_PERF | NVDRS_POWER_NORMAL
            ) {
                return Err(format!(
                    "Invalid NVIDIA Power Management Mode value: {target_power} (expected 0, 1, or 5)."
                ));
            }
            let prev = nv_drs.read_base_dword(NVDRS_SETTING_POWER_MGMT)?;
            if prev != Some(target_power) {
                let cur_disp = prev
                    .map(|v| format!("{} [0x{v:08X}]", format_power_mode(v)))
                    .unwrap_or_else(|| "<DRIVER_DEFAULT>".to_string());
                ops.push(PlannedOp::NvDrsBase {
                    tweak_label: "NVIDIA Global Power Management".to_string(),
                    setting_id: NVDRS_SETTING_POWER_MGMT,
                    previous: prev,
                    desired: target_power,
                    diff: TweakDiffItem {
                        tweak_label: "NVIDIA Global Power Management".to_string(),
                        hive: RegHive::Hklm,
                        path: "NVAPI DRS :: Base Profile".to_string(),
                        value_name: "0x1057EB71".to_string(),
                        target: "NVDRS_BASE::0x1057EB71".to_string(),
                        current_display: cur_disp,
                        proposed_display: format!(
                            "{} [0x{target_power:08X}]",
                            format_power_mode(target_power)
                        ),
                        requires_reboot: false,
                    },
                });
            }
        }

        if let Some(target_cache) = desired.shader_cache_size {
            if !matches!(
                target_cache,
                NVDRS_SHADER_CACHE_DEFAULT | NVDRS_SHADER_CACHE_10GB | NVDRS_SHADER_CACHE_UNLIMITED
            ) {
                return Err(format!(
                    "Invalid NVIDIA Shader Cache Size value: {target_cache}."
                ));
            }

            let prev_enable = nv_drs.read_base_dword(NVDRS_SETTING_SHADER_CACHE_ENABLE)?;
            if target_cache != NVDRS_SHADER_CACHE_DEFAULT && prev_enable != Some(1) {
                ops.push(PlannedOp::NvDrsBase {
                    tweak_label: "NVIDIA Shader Cache Enable".to_string(),
                    setting_id: NVDRS_SETTING_SHADER_CACHE_ENABLE,
                    previous: prev_enable,
                    desired: 1,
                    diff: TweakDiffItem {
                        tweak_label: "NVIDIA Shader Cache Enable".to_string(),
                        hive: RegHive::Hklm,
                        path: "NVAPI DRS :: Base Profile".to_string(),
                        value_name: "0x00198FFF".to_string(),
                        target: "NVDRS_BASE::0x00198FFF".to_string(),
                        current_display: prev_enable
                            .map(|v| format!("DWORD({v})"))
                            .unwrap_or_else(|| "<DRIVER_DEFAULT>".to_string()),
                        proposed_display: "Enabled (1)".to_string(),
                        requires_reboot: false,
                    },
                });
            }

            let prev_size = nv_drs.read_base_dword(NVDRS_SETTING_SHADER_CACHE_SIZE)?;
            if prev_size != Some(target_cache) {
                let cur_disp = prev_size
                    .map(|v| format!("{} [0x{v:08X}]", format_shader_cache(v)))
                    .unwrap_or_else(|| "<DRIVER_DEFAULT>".to_string());
                ops.push(PlannedOp::NvDrsBase {
                    tweak_label: "NVIDIA Shader Disk Cache Size".to_string(),
                    setting_id: NVDRS_SETTING_SHADER_CACHE_SIZE,
                    previous: prev_size,
                    desired: target_cache,
                    diff: TweakDiffItem {
                        tweak_label: "NVIDIA Shader Disk Cache Size".to_string(),
                        hive: RegHive::Hklm,
                        path: "NVAPI DRS :: Base Profile".to_string(),
                        value_name: "0x00AC8497".to_string(),
                        target: "NVDRS_BASE::0x00AC8497".to_string(),
                        current_display: cur_disp,
                        proposed_display: format!(
                            "{} [0x{target_cache:08X}]",
                            format_shader_cache(target_cache)
                        ),
                        requires_reboot: false,
                    },
                });
            }
        }

        let mut seen_exes: std::collections::HashSet<String> = std::collections::HashSet::new();
        for edit in &desired.game_overrides {
            let exe = validate_exe_name(&edit.exe_name)?;
            if !seen_exes.insert(exe.to_ascii_lowercase()) {
                continue;
            }
            let profile_name = if edit.profile_name.trim().is_empty() {
                exe.trim_end_matches(".exe").to_string()
            } else {
                edit.profile_name.trim().to_string()
            };
            let prev = nv_drs.read_app_dword(&exe, NVDRS_SETTING_POWER_MGMT)?;
            let desired_opt = if edit.enabled {
                Some(NVDRS_POWER_PREFER_MAX_PERF)
            } else {
                None
            };
            if prev != desired_opt {
                let cur_disp = prev
                    .map(|v| format_power_mode(v).to_string())
                    .unwrap_or_else(|| "Inherit Global".to_string());
                let prop_disp = if edit.enabled {
                    "Prefer Max Performance (1)".to_string()
                } else {
                    "Inherit Global (<DELETE OVERRIDE>)".to_string()
                };
                ops.push(PlannedOp::NvDrsApp {
                    tweak_label: format!("Per-Game Power: {exe}"),
                    exe_name: exe.clone(),
                    profile_name,
                    setting_id: NVDRS_SETTING_POWER_MGMT,
                    previous: prev,
                    desired: desired_opt,
                    diff: TweakDiffItem {
                        tweak_label: format!("Per-Game Power: {exe}"),
                        hive: RegHive::Hklm,
                        path: format!("NVAPI DRS :: App Profile ({exe})"),
                        value_name: "0x1057EB71".to_string(),
                        target: format!("NVDRS_APP::{exe}::0x1057EB71"),
                        current_display: cur_disp,
                        proposed_display: prop_disp,
                        requires_reboot: false,
                    },
                });
            }
        }
    }

    // NVIDIA Telemetry & optional services cleanup (NvTelemetryContainer + FvSvc + discovered tasks)
    if let Some(disable_tel) = desired.nv_telemetry_disabled {
        // Explicit safety assertion: essential components and NvDisplay.ContainerLocalSystem are hard-locked
        ensure_nv_component_modifiable(NV_TELEMETRY_SVC_NAME)?;
        ensure_nv_component_modifiable(NV_FRAMEVIEW_SVC_NAME)?;

        let optional_services: &[(&str, &str, &str, u32)] = &[
            (
                "NVIDIA Telemetry Service",
                NV_TELEMETRY_SVC_NAME,
                NV_TELEMETRY_SVC_PATH,
                NV_TELEMETRY_DEFAULT_ENABLED_START,
            ),
            (
                "NVIDIA FrameView SDK Service",
                NV_FRAMEVIEW_SVC_NAME,
                NV_FRAMEVIEW_SVC_PATH,
                NV_FRAMEVIEW_DEFAULT_ENABLED_START,
            ),
        ];

        for &(label, _svc_name, svc_path, default_start) in optional_services {
            let prev_raw = store
                .read_reg(RegHive::Hklm, svc_path, "Start")
                .map_err(|e| e.to_string())?;
            if let RegValue::Dword(current_start) = prev_raw {
                let currently_disabled = current_start == 4;
                if currently_disabled != disable_tel {
                    let target_start = if disable_tel { 4 } else { default_start };
                    let proposed_display = if disable_tel {
                        "Disabled (4)".to_string()
                    } else if target_start == 3 {
                        "Manual (3)".to_string()
                    } else {
                        format!("Automatic ({target_start})")
                    };
                    ops.push(PlannedOp::RegDword {
                        tweak_label: label.to_string(),
                        path: svc_path.to_string(),
                        name: "Start".to_string(),
                        previous_raw: prev_raw,
                        desired: target_start,
                        requires_reboot: false,
                        diff: TweakDiffItem {
                            tweak_label: label.to_string(),
                            hive: RegHive::Hklm,
                            path: svc_path.to_string(),
                            value_name: "Start".to_string(),
                            target: format!("HKLM\\{svc_path}::Start"),
                            current_display: format!("DWORD({current_start})"),
                            proposed_display,
                            requires_reboot: false,
                        },
                    });
                }
            }
        }

        if !discovered_nv_tasks.is_empty() {
            let refs: Vec<&str> = discovered_nv_tasks.iter().map(|s| s.as_str()).collect();
            let states = tasks.get_tasks_enabled(&refs)?;
            let desired_enabled = !disable_tel;
            for task_path in discovered_nv_tasks {
                let Some(current_enabled) = states.get(task_path).copied().flatten() else {
                    continue;
                };
                if current_enabled != desired_enabled {
                    let disp = display_name_for_task(task_path);
                    ops.push(PlannedOp::TaskState {
                        tweak_label: format!("NVIDIA Task: {disp}"),
                        task_path: task_path.clone(),
                        previous_enabled: current_enabled,
                        desired_enabled,
                        diff: TweakDiffItem {
                            tweak_label: format!("NVIDIA Task: {disp}"),
                            hive: RegHive::Hklm,
                            path: task_path.clone(),
                            value_name: "State".to_string(),
                            target: format!("TASK::{task_path}"),
                            current_display: if current_enabled {
                                "ENABLED".to_string()
                            } else {
                                "DISABLED".to_string()
                            },
                            proposed_display: if desired_enabled {
                                "ENABLED".to_string()
                            } else {
                                "DISABLED".to_string()
                            },
                            requires_reboot: false,
                        },
                    });
                }
            }
        }
    }

    // VBS / HVCI atomic pair
    if let Some(target_on) = desired.vbs_hvci_enabled {
        let target_dw = if target_on { 1u32 } else { 0u32 };

        let vbs_prev = store
            .read_reg(RegHive::Hklm, VBS_REG_PATH, VBS_REG_VALUE)
            .map_err(|e| e.to_string())?;
        let vbs_cur_dw = match &vbs_prev {
            RegValue::Dword(v) => Some(*v),
            _ => None,
        };
        if vbs_cur_dw != Some(target_dw) {
            ops.push(PlannedOp::RegDword {
                tweak_label: "VBS (Virtualization-Based Security)".to_string(),
                path: VBS_REG_PATH.to_string(),
                name: VBS_REG_VALUE.to_string(),
                previous_raw: vbs_prev.clone(),
                desired: target_dw,
                requires_reboot: true,
                diff: TweakDiffItem {
                    tweak_label: "VBS (Virtualization-Based Security)".to_string(),
                    hive: RegHive::Hklm,
                    path: VBS_REG_PATH.to_string(),
                    value_name: VBS_REG_VALUE.to_string(),
                    target: format!("HKLM\\{VBS_REG_PATH}::{VBS_REG_VALUE}"),
                    current_display: vbs_prev.display_value(),
                    proposed_display: format!(
                        "DWORD(0x{target_dw:08x} / {target_dw}) [{}]",
                        if target_on { "ON" } else { "OFF" }
                    ),
                    requires_reboot: true,
                },
            });
        }

        let hvci_prev = store
            .read_reg(RegHive::Hklm, HVCI_REG_PATH, HVCI_REG_VALUE)
            .map_err(|e| e.to_string())?;
        let hvci_cur_dw = match &hvci_prev {
            RegValue::Dword(v) => Some(*v),
            _ => None,
        };
        if hvci_cur_dw != Some(target_dw) {
            ops.push(PlannedOp::RegDword {
                tweak_label: "HVCI (Memory Integrity)".to_string(),
                path: HVCI_REG_PATH.to_string(),
                name: HVCI_REG_VALUE.to_string(),
                previous_raw: hvci_prev.clone(),
                desired: target_dw,
                requires_reboot: true,
                diff: TweakDiffItem {
                    tweak_label: "HVCI (Memory Integrity)".to_string(),
                    hive: RegHive::Hklm,
                    path: HVCI_REG_PATH.to_string(),
                    value_name: HVCI_REG_VALUE.to_string(),
                    target: format!("HKLM\\{HVCI_REG_PATH}::{HVCI_REG_VALUE}"),
                    current_display: hvci_prev.display_value(),
                    proposed_display: format!(
                        "DWORD(0x{target_dw:08x} / {target_dw}) [{}]",
                        if target_on { "ON" } else { "OFF" }
                    ),
                    requires_reboot: true,
                },
            });
        }
    }

    // Windows Update Driver Guardrail
    if let Some(exclude_drivers) = desired.wu_exclude_drivers_enabled {
        let prev = store
            .read_reg(RegHive::Hklm, WU_POLICY_PATH, WU_EXCLUDE_DRIVERS_VALUE)
            .map_err(|e| e.to_string())?;
        let cur_dw = match &prev {
            RegValue::Dword(v) => Some(*v),
            _ => None,
        };
        if exclude_drivers {
            if cur_dw != Some(1) {
                ops.push(PlannedOp::RegDword {
                    tweak_label: "Exclude WU Driver Updates".to_string(),
                    path: WU_POLICY_PATH.to_string(),
                    name: WU_EXCLUDE_DRIVERS_VALUE.to_string(),
                    previous_raw: prev.clone(),
                    desired: 1,
                    requires_reboot: false,
                    diff: TweakDiffItem {
                        tweak_label: "Exclude WU Driver Updates".to_string(),
                        hive: RegHive::Hklm,
                        path: WU_POLICY_PATH.to_string(),
                        value_name: WU_EXCLUDE_DRIVERS_VALUE.to_string(),
                        target: format!("HKLM\\{WU_POLICY_PATH}::{WU_EXCLUDE_DRIVERS_VALUE}"),
                        current_display: prev.display_value(),
                        proposed_display: "DWORD(0x00000001 / 1) [EXCLUDED]".to_string(),
                        requires_reboot: false,
                    },
                });
            }
        } else if matches!(cur_dw, Some(v) if v != 0) {
            ops.push(PlannedOp::RegWrite {
                tweak_label: "Exclude WU Driver Updates".to_string(),
                path: WU_POLICY_PATH.to_string(),
                name: WU_EXCLUDE_DRIVERS_VALUE.to_string(),
                previous_raw: prev.clone(),
                desired: RegValue::NotPresent,
                requires_reboot: false,
                diff: TweakDiffItem {
                    tweak_label: "Exclude WU Driver Updates".to_string(),
                    hive: RegHive::Hklm,
                    path: WU_POLICY_PATH.to_string(),
                    value_name: WU_EXCLUDE_DRIVERS_VALUE.to_string(),
                    target: format!("HKLM\\{WU_POLICY_PATH}::{WU_EXCLUDE_DRIVERS_VALUE}"),
                    current_display: prev.display_value(),
                    proposed_display: "<NOT_PRESENT> [WINDOWS DEFAULT]".to_string(),
                    requires_reboot: false,
                },
            });
        }
    }

    ops.extend(plan_amd_ops(store, desired)?);

    Ok(ops)
}

/// Plans native AMD Radeon registry edits (ULPS + UMD shader cache) on the active adapter.
///
/// Hard safety rules: `EnableUlps` is only modified if it already exists as a DWORD (never
/// created, `EnableUlps_NA` never touched); `ShaderCache` is only written below an existing `UMD`.
fn plan_amd_ops(
    store: &dyn SystemStore,
    desired: &GpuSecurityDesired,
) -> Result<Vec<PlannedOp>, String> {
    let mut ops = Vec::new();
    if desired.amd_ulps_enabled.is_none() && desired.amd_shader_cache_mode.is_none() {
        return Ok(ops);
    }
    let adapter = detect_active_adapter(store)
        .ok_or_else(|| "No display adapter was detected for AMD Radeon controls.".to_string())?;
    if adapter.vendor != GpuVendor::Amd {
        return Err(format!(
            "AMD Radeon controls were requested but the active GPU vendor is {}.",
            adapter.vendor.label()
        ));
    }

    if let Some(enable) = desired.amd_ulps_enabled {
        let prev = store
            .read_reg(RegHive::Hklm, &adapter.path, AMD_ULPS_VALUE)
            .map_err(|e| e.to_string())?;
        let RegValue::Dword(current) = prev else {
            return Err(format!(
                "{AMD_ULPS_VALUE} is not present as a DWORD on {} — Mafius never creates it, refusing to write.",
                adapter.name
            ));
        };
        let target = if enable { 1u32 } else { 0u32 };
        if current != target {
            ops.push(PlannedOp::RegDword {
                tweak_label: "AMD ULPS (Ultra Low Power State)".to_string(),
                path: adapter.path.clone(),
                name: AMD_ULPS_VALUE.to_string(),
                previous_raw: prev.clone(),
                desired: target,
                requires_reboot: true,
                diff: TweakDiffItem {
                    tweak_label: "AMD ULPS (Ultra Low Power State)".to_string(),
                    hive: RegHive::Hklm,
                    path: adapter.path.clone(),
                    value_name: AMD_ULPS_VALUE.to_string(),
                    target: format!("HKLM\\{}::{AMD_ULPS_VALUE}", adapter.path),
                    current_display: prev.display_value(),
                    proposed_display: format!(
                        "DWORD(0x{target:08x} / {target}) [{}]",
                        if enable { "ENABLED" } else { "DISABLED" }
                    ),
                    requires_reboot: true,
                },
            });
        }
    }

    if let Some(mode) = desired.amd_shader_cache_mode {
        let bytes = amd_shader_cache_bytes(mode)
            .ok_or_else(|| format!("Invalid AMD shader cache mode: {mode} (expected 0, 1, or 2)."))?;
        let umd_path = format!(r"{}\{}", adapter.path, AMD_UMD_SUBKEY);
        if !store.key_exists(RegHive::Hklm, &umd_path).map_err(|e| e.to_string())? {
            return Err(format!(
                "The {AMD_UMD_SUBKEY} subkey does not exist on {} — refusing to create it.",
                adapter.name
            ));
        }
        let prev = store
            .read_reg(RegHive::Hklm, &umd_path, AMD_SHADER_CACHE_VALUE)
            .map_err(|e| e.to_string())?;
        let cur_disp = match &prev {
            RegValue::Binary(b) => {
                let hex = b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ");
                match decode_amd_shader_cache(b) {
                    Some(m) => format!("{} [{hex}]", format_amd_shader_cache(m)),
                    None => format!("Custom [{hex}]"),
                }
            }
            RegValue::NotPresent => "<NOT_SET>".to_string(),
            other => {
                return Err(format!(
                    "{AMD_SHADER_CACHE_VALUE} has an unexpected registry type ({}) — refusing to overwrite.",
                    other.display_value()
                ));
            }
        };
        let new_val = RegValue::Binary(bytes.clone());
        if prev != new_val {
            let hex = bytes.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ");
            ops.push(PlannedOp::RegWrite {
                tweak_label: "AMD Shader Cache".to_string(),
                path: umd_path.clone(),
                name: AMD_SHADER_CACHE_VALUE.to_string(),
                previous_raw: prev,
                desired: new_val,
                requires_reboot: false,
                diff: TweakDiffItem {
                    tweak_label: "AMD Shader Cache".to_string(),
                    hive: RegHive::Hklm,
                    path: umd_path.clone(),
                    value_name: AMD_SHADER_CACHE_VALUE.to_string(),
                    target: format!("HKLM\\{umd_path}::{AMD_SHADER_CACHE_VALUE}"),
                    current_display: cur_disp,
                    proposed_display: format!("{} [{hex}]", format_amd_shader_cache(mode)),
                    requires_reboot: false,
                },
            });
        }
    }
    Ok(ops)
}

pub fn preview_gpu_security(
    store: &dyn SystemStore,
    nv_drs: &dyn NvDrsControl,
    tasks: &dyn TaskControl,
    discovered_nv_tasks: &[String],
    desired: &GpuSecurityDesired,
) -> Result<Vec<TweakDiffItem>, String> {
    let ops = plan_ops(store, nv_drs, tasks, discovered_nv_tasks, desired)?;
    Ok(ops.into_iter().map(|o| match o {
        PlannedOp::NvDrsBase { diff, .. }
        | PlannedOp::NvDrsApp { diff, .. }
        | PlannedOp::RegDword { diff, .. }
        | PlannedOp::RegWrite { diff, .. }
        | PlannedOp::TaskState { diff, .. } => diff,
    }).collect())
}

#[allow(clippy::too_many_arguments)]
pub fn apply_gpu_security_tweaks(
    store: &dyn SystemStore,
    nv_drs: &dyn NvDrsControl,
    tasks: &dyn TaskControl,
    snapshots: &SnapshotManager,
    discovered_nv_tasks: &[String],
    extra_exes: &[(String, String)],
    runtime_hint: &VbsRuntimeHint,
    vanguard_detected: bool,
    acknowledge_vanguard_hvci_risk: bool,
    label: &str,
    desired: &GpuSecurityDesired,
) -> Result<ApplyGpuSecurityResult, String> {
    if vanguard_detected
        && desired.vbs_hvci_enabled == Some(false)
        && !acknowledge_vanguard_hvci_risk
    {
        return Err(
            "Riot Vanguard is detected and may require HVCI (Memory Integrity) ON (VAN:RESTRICTION). Explicitly acknowledge the Vanguard HVCI risk before disabling VBS/HVCI."
                .to_string(),
        );
    }

    let ops = plan_ops(store, nv_drs, tasks, discovered_nv_tasks, desired)?;
    if ops.is_empty() {
        let updated_state = read_gpu_security_state(
            store,
            nv_drs,
            tasks,
            discovered_nv_tasks,
            extra_exes,
            runtime_hint,
        )?;
        return Ok(ApplyGpuSecurityResult {
            snapshot_id: None,
            snapshot_label: label.to_string(),
            results: Vec::new(),
            all_verified: true,
            reboot_required: false,
            updated_state,
        });
    }

    // Build atomic pre-write snapshot across NVAPI DRS, Registry, and Tasks
    let mut revert_ops = Vec::with_capacity(ops.len());
    for op in &ops {
        match op {
            PlannedOp::NvDrsBase {
                setting_id,
                previous,
                ..
            } => revert_ops.push(RevertOperation::NvDrsBaseDword {
                setting_id: *setting_id,
                previous_value: *previous,
            }),
            PlannedOp::NvDrsApp {
                exe_name,
                profile_name,
                setting_id,
                previous,
                ..
            } => revert_ops.push(RevertOperation::NvDrsAppDword {
                exe_name: exe_name.clone(),
                profile_name: profile_name.clone(),
                setting_id: *setting_id,
                previous_value: *previous,
            }),
            PlannedOp::RegDword {
                path,
                name,
                previous_raw,
                ..
            } => revert_ops.push(RevertOperation::RegistryRestore {
                hive: RegHive::Hklm,
                path: path.clone(),
                name: name.clone(),
                previous: previous_raw.clone(),
                created_keys: SnapshotManager::missing_key_ancestors(store, RegHive::Hklm, path),
            }),
            PlannedOp::RegWrite {
                path,
                name,
                previous_raw,
                ..
            } => revert_ops.push(RevertOperation::RegistryRestore {
                hive: RegHive::Hklm,
                path: path.clone(),
                name: name.clone(),
                previous: previous_raw.clone(),
                created_keys: SnapshotManager::missing_key_ancestors(store, RegHive::Hklm, path),
            }),
            PlannedOp::TaskState {
                task_path,
                previous_enabled,
                ..
            } => revert_ops.push(RevertOperation::ScheduledTaskState {
                task_path: task_path.clone(),
                previous_enabled: *previous_enabled,
            }),
        }
    }

    let snap = snapshots
        .record_snapshot(label, revert_ops)
        .map_err(|e| e.to_string())?;

    let mut results = Vec::with_capacity(ops.len());
    let mut reboot_required = false;

    for op in ops {
        match op {
            PlannedOp::NvDrsBase {
                tweak_label,
                setting_id,
                desired: val,
                diff,
                ..
            } => {
                let expected = format!("DWORD(0x{val:08X} / {val})");
                if let Err(err) = nv_drs.set_base_dword(setting_id, val) {
                    results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: "write_failed".to_string(),
                        expected,
                        verified: "<UNVERIFIED>".to_string(),
                        ok: false,
                        requires_reboot: false,
                        message: Some(err),
                    });
                    continue;
                }
                match nv_drs.read_base_dword(setting_id) {
                    Ok(Some(actual)) if actual == val => results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: "applied_verified".to_string(),
                        expected,
                        verified: format!("DWORD(0x{actual:08X} / {actual})"),
                        ok: true,
                        requires_reboot: false,
                        message: None,
                    }),
                    Ok(actual) => results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: "verify_mismatch".to_string(),
                        expected,
                        verified: actual
                            .map(|v| format!("DWORD(0x{v:08X} / {v})"))
                            .unwrap_or_else(|| "<NOT_SET>".to_string()),
                        ok: false,
                        requires_reboot: false,
                        message: Some("NVAPI base setting readback mismatch.".to_string()),
                    }),
                    Err(err) => results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: "verify_failed".to_string(),
                        expected,
                        verified: "<READ_ERROR>".to_string(),
                        ok: false,
                        requires_reboot: false,
                        message: Some(err),
                    }),
                }
            }
            PlannedOp::NvDrsApp {
                tweak_label,
                exe_name,
                profile_name,
                setting_id,
                desired: desired_opt,
                diff,
                ..
            } => {
                let write_res = match desired_opt {
                    Some(v) => nv_drs.set_app_dword(&exe_name, &profile_name, setting_id, v),
                    None => nv_drs.delete_app_setting(&exe_name, setting_id),
                };
                let expected = desired_opt
                    .map(|v| format!("DWORD(0x{v:08X} / {v})"))
                    .unwrap_or_else(|| "<INHERITED>".to_string());
                if let Err(err) = write_res {
                    results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: "write_failed".to_string(),
                        expected,
                        verified: "<UNVERIFIED>".to_string(),
                        ok: false,
                        requires_reboot: false,
                        message: Some(err),
                    });
                    continue;
                }
                match nv_drs.read_app_dword(&exe_name, setting_id) {
                    Ok(actual) if actual == desired_opt => results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: if desired_opt.is_none() {
                            "deleted_verified".to_string()
                        } else {
                            "applied_verified".to_string()
                        },
                        expected,
                        verified: actual
                            .map(|v| format!("DWORD(0x{v:08X} / {v})"))
                            .unwrap_or_else(|| "<INHERITED>".to_string()),
                        ok: true,
                        requires_reboot: false,
                        message: None,
                    }),
                    Ok(actual) => results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: "verify_mismatch".to_string(),
                        expected,
                        verified: actual
                            .map(|v| format!("DWORD(0x{v:08X} / {v})"))
                            .unwrap_or_else(|| "<INHERITED>".to_string()),
                        ok: false,
                        requires_reboot: false,
                        message: Some("NVAPI app setting readback mismatch.".to_string()),
                    }),
                    Err(err) => results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: "verify_failed".to_string(),
                        expected,
                        verified: "<READ_ERROR>".to_string(),
                        ok: false,
                        requires_reboot: false,
                        message: Some(err),
                    }),
                }
            }
            PlannedOp::RegDword {
                tweak_label,
                path,
                name,
                desired: val,
                requires_reboot,
                diff,
                ..
            } => {
                if requires_reboot {
                    reboot_required = true;
                }
                let new_val = RegValue::Dword(val);
                let expected = new_val.display_value();
                if let Err(err) = store.write_reg(RegHive::Hklm, &path, &name, &new_val) {
                    results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: "write_failed".to_string(),
                        expected,
                        verified: "<UNVERIFIED>".to_string(),
                        ok: false,
                        requires_reboot,
                        message: Some(err.to_string()),
                    });
                    continue;
                }
                match store.read_reg(RegHive::Hklm, &path, &name) {
                    Ok(actual) if actual == new_val => results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: "applied_verified".to_string(),
                        expected,
                        verified: actual.display_value(),
                        ok: true,
                        requires_reboot,
                        message: None,
                    }),
                    Ok(actual) => results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: "verify_mismatch".to_string(),
                        expected,
                        verified: actual.display_value(),
                        ok: false,
                        requires_reboot,
                        message: Some("Registry DWORD readback mismatch.".to_string()),
                    }),
                    Err(err) => results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: "verify_failed".to_string(),
                        expected,
                        verified: "<READ_ERROR>".to_string(),
                        ok: false,
                        requires_reboot,
                        message: Some(err.to_string()),
                    }),
                }
            }
            PlannedOp::RegWrite {
                tweak_label,
                path,
                name,
                desired: new_val,
                requires_reboot,
                diff,
                ..
            } => {
                if requires_reboot {
                    reboot_required = true;
                }
                let expected = new_val.display_value();
                if let Err(err) = store.write_reg(RegHive::Hklm, &path, &name, &new_val) {
                    results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: "write_failed".to_string(),
                        expected,
                        verified: "<UNVERIFIED>".to_string(),
                        ok: false,
                        requires_reboot,
                        message: Some(err.to_string()),
                    });
                    continue;
                }
                match store.read_reg(RegHive::Hklm, &path, &name) {
                    Ok(actual) if actual == new_val => results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: if new_val == RegValue::NotPresent {
                            "deleted_verified".to_string()
                        } else {
                            "applied_verified".to_string()
                        },
                        expected,
                        verified: actual.display_value(),
                        ok: true,
                        requires_reboot,
                        message: None,
                    }),
                    Ok(actual) => results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: "verify_mismatch".to_string(),
                        expected,
                        verified: actual.display_value(),
                        ok: false,
                        requires_reboot,
                        message: Some("Registry value readback mismatch.".to_string()),
                    }),
                    Err(err) => results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: "verify_failed".to_string(),
                        expected,
                        verified: "<READ_ERROR>".to_string(),
                        ok: false,
                        requires_reboot,
                        message: Some(err.to_string()),
                    }),
                }
            }
            PlannedOp::TaskState {
                tweak_label,
                task_path,
                desired_enabled,
                diff,
                ..
            } => {
                let expected = if desired_enabled {
                    "ENABLED".to_string()
                } else {
                    "DISABLED".to_string()
                };
                if let Err(err) = tasks.set_task_enabled(&task_path, desired_enabled) {
                    results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: "write_failed".to_string(),
                        expected,
                        verified: "<UNVERIFIED>".to_string(),
                        ok: false,
                        requires_reboot: false,
                        message: Some(err),
                    });
                    continue;
                }
                match tasks.get_tasks_enabled(&[task_path.as_str()]) {
                    Ok(map) => match map.get(&task_path).copied().flatten() {
                        Some(actual) if actual == desired_enabled => {
                            results.push(ApplyItemResult {
                                tweak_label,
                                target: diff.target,
                                status: "applied_verified".to_string(),
                                expected,
                                verified: if actual {
                                    "ENABLED".to_string()
                                } else {
                                    "DISABLED".to_string()
                                },
                                ok: true,
                                requires_reboot: false,
                                message: None,
                            })
                        }
                        Some(actual) => results.push(ApplyItemResult {
                            tweak_label,
                            target: diff.target,
                            status: "verify_mismatch".to_string(),
                            expected,
                            verified: if actual {
                                "ENABLED".to_string()
                            } else {
                                "DISABLED".to_string()
                            },
                            ok: false,
                            requires_reboot: false,
                            message: Some("Scheduled task state readback mismatch.".to_string()),
                        }),
                        None => results.push(ApplyItemResult {
                            tweak_label,
                            target: diff.target,
                            status: "verify_mismatch".to_string(),
                            expected,
                            verified: "<NOT_FOUND>".to_string(),
                            ok: false,
                            requires_reboot: false,
                            message: Some("Scheduled task missing during readback.".to_string()),
                        }),
                    },
                    Err(err) => results.push(ApplyItemResult {
                        tweak_label,
                        target: diff.target,
                        status: "verify_failed".to_string(),
                        expected,
                        verified: "<READ_ERROR>".to_string(),
                        ok: false,
                        requires_reboot: false,
                        message: Some(err),
                    }),
                }
            }
        }
    }

    let all_verified = results.iter().all(|r| r.ok);
    let updated_state = read_gpu_security_state(
        store,
        nv_drs,
        tasks,
        discovered_nv_tasks,
        extra_exes,
        runtime_hint,
    )?;

    Ok(ApplyGpuSecurityResult {
        snapshot_id: Some(snap.id),
        snapshot_label: snap.label,
        results,
        all_verified,
        reboot_required,
        updated_state,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MockSystemStore;
    use crate::tweaks::services::{parse_task_xml_enabled, MockTaskControl};

    #[test]
    fn task_xml_parser_handles_utf8_utf16le_bom_and_defaults() {
        let utf8_disabled =
            br#"<?xml version="1.0"?><Task><Settings><Enabled>false</Enabled></Settings></Task>"#;
        assert_eq!(parse_task_xml_enabled(utf8_disabled), Some(false));

        let utf8_enabled =
            br#"<?xml version="1.0"?><Task><Settings><Enabled>true</Enabled></Settings></Task>"#;
        assert_eq!(parse_task_xml_enabled(utf8_enabled), Some(true));

        let utf8_omitted =
            br#"<?xml version="1.0"?><Task><Settings><Hidden>false</Hidden></Settings></Task>"#;
        assert_eq!(parse_task_xml_enabled(utf8_omitted), Some(true));

        let utf8_no_settings = br#"<?xml version="1.0"?><Task></Task>"#;
        assert_eq!(parse_task_xml_enabled(utf8_no_settings), Some(true));

        // UTF-16LE with BOM
        let xml = r#"<?xml version="1.0" encoding="UTF-16"?><Task version="1.4"><Settings><enabled> FALSE </enabled></Settings></Task>"#;
        let mut utf16_bytes = vec![0xFF, 0xFE];
        for unit in xml.encode_utf16() {
            utf16_bytes.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(parse_task_xml_enabled(&utf16_bytes), Some(false));
    }

    #[test]
    fn vbs_hvci_disable_requires_vanguard_ack_and_reverts_cleanly() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        let drs = MockNvDrsControl::new(true);
        let tasks = MockTaskControl::new();

        store.seed(RegHive::Hklm, VBS_REG_PATH, VBS_REG_VALUE, RegValue::Dword(1));
        store.seed(RegHive::Hklm, HVCI_REG_PATH, HVCI_REG_VALUE, RegValue::Dword(1));

        let hint = VbsRuntimeHint {
            vanguard_detected: true,
            vanguard_service_name: Some("vgk".to_string()),
            ..Default::default()
        };

        let desired = GpuSecurityDesired {
            vbs_hvci_enabled: Some(false),
            ..Default::default()
        };

        // Without explicit acknowledgment, disabling VBS/HVCI while Vanguard is detected MUST fail with zero writes/snapshots.
        let blocked = apply_gpu_security_tweaks(
            &store,
            &drs,
            &tasks,
            &mgr,
            &[],
            &[],
            &hint,
            true,
            false,
            "Disable VBS/HVCI",
            &desired,
        );
        assert!(
            blocked.is_err(),
            "disabling VBS/HVCI with Vanguard detected and unacknowledged must be refused"
        );
        assert!(mgr.list_snapshots().unwrap().is_empty());
        assert_eq!(
            store.read_reg(RegHive::Hklm, VBS_REG_PATH, VBS_REG_VALUE).unwrap(),
            RegValue::Dword(1)
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, HVCI_REG_PATH, HVCI_REG_VALUE).unwrap(),
            RegValue::Dword(1)
        );

        // With explicit acknowledgment = true, disabling VBS/HVCI succeeds, verifies, and reverts cleanly.
        let res = apply_gpu_security_tweaks(
            &store,
            &drs,
            &tasks,
            &mgr,
            &[],
            &[],
            &hint,
            true,
            true,
            "Disable VBS/HVCI",
            &desired,
        )
        .expect("should apply VBS/HVCI OFF when explicitly acknowledged");
        assert!(res.all_verified);
        assert!(res.reboot_required);
        let snap_id = res.snapshot_id.expect("snapshot id");
        assert_eq!(
            store.read_reg(RegHive::Hklm, VBS_REG_PATH, VBS_REG_VALUE).unwrap(),
            RegValue::Dword(0)
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, HVCI_REG_PATH, HVCI_REG_VALUE).unwrap(),
            RegValue::Dword(0)
        );

        // Snapshot revert must restore VBS/HVCI back to ON (1)
        let report = mgr
            .revert_snapshot_full(&store, None, Some(&tasks), Some(&drs), &snap_id)
            .expect("revert");
        assert!(report.all_verified);
        assert_eq!(
            store.read_reg(RegHive::Hklm, VBS_REG_PATH, VBS_REG_VALUE).unwrap(),
            RegValue::Dword(1)
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, HVCI_REG_PATH, HVCI_REG_VALUE).unwrap(),
            RegValue::Dword(1)
        );
    }

    #[test]
    fn load_recommended_stages_hvci_off_and_apply_requires_vanguard_ack() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        let drs = MockNvDrsControl::new(true);
        let tasks = MockTaskControl::new();

        store.seed(RegHive::Hklm, VBS_REG_PATH, VBS_REG_VALUE, RegValue::Dword(1));
        store.seed(RegHive::Hklm, HVCI_REG_PATH, HVCI_REG_VALUE, RegValue::Dword(1));
        store.seed(
            RegHive::Hklm,
            NV_TELEMETRY_SVC_PATH,
            "Start",
            RegValue::Dword(2),
        );
        drs.seed_base(NVDRS_SETTING_POWER_MGMT, NVDRS_POWER_PREFER_MAX_PERF);

        let vanguard_hint = VbsRuntimeHint {
            vanguard_detected: true,
            vanguard_service_name: Some("vgk".to_string()),
            ..Default::default()
        };

        let vg_state =
            read_gpu_security_state(&store, &drs, &tasks, &[], &[], &vanguard_hint).unwrap();
        let vg_rec = recommended_desired_from_state(&vg_state);
        assert_eq!(vg_rec.global_power_mode, Some(NVDRS_POWER_NORMAL));
        assert_eq!(vg_rec.shader_cache_size, Some(NVDRS_SHADER_CACHE_10GB));
        assert_eq!(vg_rec.nv_telemetry_disabled, Some(true));
        assert_eq!(
            vg_rec.vbs_hvci_enabled,
            Some(false),
            "Load recommended should always stage HVCI OFF even when Riot Vanguard is detected"
        );

        // Applying recommended settings with Vanguard detected and unacknowledged must still be refused.
        let blocked = apply_gpu_security_tweaks(
            &store,
            &drs,
            &tasks,
            &mgr,
            &[],
            &[],
            &vanguard_hint,
            true,
            false,
            "Recommended with Vanguard unacknowledged",
            &vg_rec,
        );
        assert!(
            blocked.is_err(),
            "apply_gpu_security_tweaks must still require acknowledge_vanguard_hvci_risk = true"
        );
        assert!(mgr.list_snapshots().unwrap().is_empty());
        assert_eq!(
            store.read_reg(RegHive::Hklm, VBS_REG_PATH, VBS_REG_VALUE).unwrap(),
            RegValue::Dword(1)
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, HVCI_REG_PATH, HVCI_REG_VALUE).unwrap(),
            RegValue::Dword(1)
        );

        // With explicit acknowledgment = true, applying succeeds and verifies.
        let applied = apply_gpu_security_tweaks(
            &store,
            &drs,
            &tasks,
            &mgr,
            &[],
            &[],
            &vanguard_hint,
            true,
            true,
            "Recommended with Vanguard acknowledged",
            &vg_rec,
        )
        .expect("apply should succeed when acknowledge_vanguard_hvci_risk = true");
        assert!(applied.all_verified);
        assert!(applied.reboot_required);
        assert_eq!(
            store.read_reg(RegHive::Hklm, VBS_REG_PATH, VBS_REG_VALUE).unwrap(),
            RegValue::Dword(0)
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, HVCI_REG_PATH, HVCI_REG_VALUE).unwrap(),
            RegValue::Dword(0)
        );

        // Without Vanguard, Load recommended also stages VBS/HVCI OFF.
        let clean_hint = VbsRuntimeHint::default();
        let clean_state =
            read_gpu_security_state(&store, &drs, &tasks, &[], &[], &clean_hint).unwrap();
        let clean_rec = recommended_desired_from_state(&clean_state);
        assert_eq!(clean_rec.vbs_hvci_enabled, Some(false));
    }

    #[test]
    fn full_nvdrs_telemetry_and_vbs_preview_apply_verify_revert_roundtrip() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        let drs = MockNvDrsControl::new(true);
        let tasks = MockTaskControl::new();

        // Seed initial state
        drs.seed_base(NVDRS_SETTING_POWER_MGMT, NVDRS_POWER_ADAPTIVE);
        drs.seed_base(NVDRS_SETTING_SHADER_CACHE_SIZE, NVDRS_SHADER_CACHE_DEFAULT);
        store.seed(
            RegHive::Hklm,
            NV_TELEMETRY_SVC_PATH,
            "Start",
            RegValue::Dword(2),
        );
        let nv_task = r"\NvTmRep_CrashReport1_{TEST}".to_string();
        tasks.seed(&nv_task, true);
        store.seed(RegHive::Hklm, VBS_REG_PATH, VBS_REG_VALUE, RegValue::Dword(1));
        store.seed(RegHive::Hklm, HVCI_REG_PATH, HVCI_REG_VALUE, RegValue::Dword(1));

        let hint = VbsRuntimeHint::default();
        let desired = GpuSecurityDesired {
            global_power_mode: Some(NVDRS_POWER_NORMAL),
            shader_cache_size: Some(NVDRS_SHADER_CACHE_10GB),
            game_overrides: vec![GamePowerEdit {
                exe_name: "VALORANT-Win64-Shipping.exe".to_string(),
                profile_name: "VALORANT".to_string(),
                enabled: true,
            }],
            nv_telemetry_disabled: Some(true),
            vbs_hvci_enabled: Some(false),
            ..Default::default()
        };

        let diffs = preview_gpu_security(
            &store,
            &drs,
            &tasks,
            std::slice::from_ref(&nv_task),
            &desired,
        )
        .expect("preview");
        assert!(diffs.iter().any(|d| d.target == "NVDRS_BASE::0x1057EB71"));
        assert!(diffs.iter().any(|d| d.target == "NVDRS_BASE::0x00198FFF"));
        assert!(diffs.iter().any(|d| d.target == "NVDRS_BASE::0x00AC8497"));
        assert!(diffs
            .iter()
            .any(|d| d.target == "NVDRS_APP::VALORANT-Win64-Shipping.exe::0x1057EB71"));
        assert!(diffs.iter().any(|d| d.requires_reboot));

        let applied = apply_gpu_security_tweaks(
            &store,
            &drs,
            &tasks,
            &mgr,
            std::slice::from_ref(&nv_task),
            &[],
            &hint,
            false,
            false,
            "Slice 6 Full Roundtrip",
            &desired,
        )
        .expect("apply");
        assert!(applied.all_verified, "apply results: {:?}", applied.results);
        assert!(applied.reboot_required);
        let snap_id = applied.snapshot_id.expect("snapshot id");

        assert_eq!(drs.get_base(NVDRS_SETTING_POWER_MGMT), Some(NVDRS_POWER_NORMAL));
        assert_eq!(drs.get_base(NVDRS_SETTING_SHADER_CACHE_ENABLE), Some(1));
        assert_eq!(
            drs.get_base(NVDRS_SETTING_SHADER_CACHE_SIZE),
            Some(NVDRS_SHADER_CACHE_10GB)
        );
        assert_eq!(
            drs.get_app("VALORANT-Win64-Shipping.exe", NVDRS_SETTING_POWER_MGMT),
            Some(NVDRS_POWER_PREFER_MAX_PERF)
        );
        assert_eq!(
            store
                .read_reg(RegHive::Hklm, NV_TELEMETRY_SVC_PATH, "Start")
                .unwrap(),
            RegValue::Dword(4)
        );
        assert_eq!(tasks.get(&nv_task), Some(false));
        assert_eq!(
            store.read_reg(RegHive::Hklm, VBS_REG_PATH, VBS_REG_VALUE).unwrap(),
            RegValue::Dword(0)
        );

        // Full LIFO revert via revert_snapshot_full
        let report = mgr
            .revert_snapshot_full(&store, None, Some(&tasks), Some(&drs), &snap_id)
            .expect("revert");
        assert!(report.all_verified, "revert report: {report:?}");

        assert_eq!(
            drs.get_base(NVDRS_SETTING_POWER_MGMT),
            Some(NVDRS_POWER_ADAPTIVE)
        );
        assert_eq!(drs.get_base(NVDRS_SETTING_SHADER_CACHE_ENABLE), None);
        assert_eq!(
            drs.get_base(NVDRS_SETTING_SHADER_CACHE_SIZE),
            Some(NVDRS_SHADER_CACHE_DEFAULT)
        );
        assert_eq!(
            drs.get_app("VALORANT-Win64-Shipping.exe", NVDRS_SETTING_POWER_MGMT),
            None
        );
        assert_eq!(
            store
                .read_reg(RegHive::Hklm, NV_TELEMETRY_SVC_PATH, "Start")
                .unwrap(),
            RegValue::Dword(2)
        );
        assert_eq!(tasks.get(&nv_task), Some(true));
        assert_eq!(
            store.read_reg(RegHive::Hklm, VBS_REG_PATH, VBS_REG_VALUE).unwrap(),
            RegValue::Dword(1)
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, HVCI_REG_PATH, HVCI_REG_VALUE).unwrap(),
            RegValue::Dword(1)
        );
    }

    #[test]
    fn custom_exe_validation_rejects_paths_and_non_exe() {
        assert_eq!(validate_exe_name("cs2.exe").unwrap(), "cs2.exe");
        assert!(validate_exe_name("").is_err());
        assert!(validate_exe_name("game.bat").is_err());
        assert!(validate_exe_name(r"C:\Games\game.exe").is_err());
        assert!(validate_exe_name("../game.exe").is_err());
    }

    #[test]
    fn non_nvidia_rig_degrades_cleanly_for_read_preview_apply_and_revert() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        let drs = MockNvDrsControl::new(false); // AMD/Intel rig: nvapi64.dll unavailable
        let tasks = MockTaskControl::new();

        // Pre-existing DeviceGuard parent, HVCI scenario subkey absent before apply
        store.seed(RegHive::Hklm, VBS_REG_PATH, VBS_REG_VALUE, RegValue::Dword(1));

        let hint = VbsRuntimeHint {
            gpu_name: Some("AMD Radeon RX 7900 XTX".to_string()),
            vbs_running_cim: Some(true),
            hvci_running_cim: Some(false),
            ..Default::default()
        };

        let state = read_gpu_security_state(&store, &drs, &tasks, &[], &[], &hint)
            .expect("non-NVIDIA state read must succeed");
        assert!(!state.nvapi_available);
        assert_eq!(state.gpu_name.as_deref(), Some("AMD Radeon RX 7900 XTX"));
        assert!(!state.nv_telemetry_any_installed);

        let rec = recommended_desired_from_state(&state);
        assert_eq!(rec.global_power_mode, None);
        assert_eq!(rec.shader_cache_size, None);
        assert_eq!(rec.nv_telemetry_disabled, None);
        assert_eq!(rec.vbs_hvci_enabled, Some(false));

        // Even if a caller passes NVDRS edits alongside VBS/HVCI on an AMD rig, NVDRS is safely skipped.
        let desired_with_nv = GpuSecurityDesired {
            global_power_mode: Some(NVDRS_POWER_NORMAL),
            shader_cache_size: Some(NVDRS_SHADER_CACHE_10GB),
            game_overrides: vec![GamePowerEdit {
                exe_name: "cs2.exe".to_string(),
                profile_name: "CS2".to_string(),
                enabled: true,
            }],
            nv_telemetry_disabled: None,
            vbs_hvci_enabled: Some(false),
            ..Default::default()
        };
        let diffs = preview_gpu_security(&store, &drs, &tasks, &[], &desired_with_nv)
            .expect("preview must succeed on non-NVIDIA rig");
        assert!(!diffs.iter().any(|d| d.target.starts_with("NVDRS_")));
        assert_eq!(diffs.len(), 2);

        let applied = apply_gpu_security_tweaks(
            &store,
            &drs,
            &tasks,
            &mgr,
            &[],
            &[],
            &hint,
            false,
            false,
            "AMD Rig VBS Off",
            &desired_with_nv,
        )
        .expect("apply must succeed on non-NVIDIA rig");
        assert!(applied.all_verified);
        assert!(applied.reboot_required);
        let snap_id = applied.snapshot_id.expect("snapshot created");
        assert!(store.key_exists(RegHive::Hklm, HVCI_REG_PATH).unwrap());

        // Revert must restore VBS=1 AND cleanly delete newly created HVCI key/value
        let report = mgr
            .revert_snapshot_full(&store, None, Some(&tasks), Some(&drs), &snap_id)
            .expect("revert");
        assert!(report.all_verified, "report: {report:?}");
        assert_eq!(
            store.read_reg(RegHive::Hklm, VBS_REG_PATH, VBS_REG_VALUE).unwrap(),
            RegValue::Dword(1)
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, HVCI_REG_PATH, HVCI_REG_VALUE).unwrap(),
            RegValue::NotPresent
        );
        assert!(
            !store.key_exists(RegHive::Hklm, HVCI_REG_PATH).unwrap(),
            "newly created HVCI subkey must be cleanly deleted on revert"
        );
    }
}

#[cfg(test)]
mod amd_tests {
    use super::*;
    use crate::drivers::DISPLAY_CLASS_PATH;
    use crate::store::MockSystemStore;
    use crate::tweaks::services::MockTaskControl;

    fn seed_adapter(store: &MockSystemStore, sub: &str, name: &str, ven: &str) -> String {
        let path = format!(r"{DISPLAY_CLASS_PATH}\{sub}");
        store.seed(RegHive::Hklm, &path, "DriverDesc", RegValue::String(name.into()));
        store.seed(
            RegHive::Hklm,
            &path,
            "MatchingDeviceId",
            RegValue::String(format!(r"PCI\VEN_{ven}&DEV_744C")),
        );
        path
    }

    fn amd_rig() -> (MockSystemStore, String) {
        let store = MockSystemStore::new();
        let path = seed_adapter(&store, "0000", "AMD Radeon RX 7900 XTX", "1002");
        store.seed(RegHive::Hklm, &path, AMD_ULPS_VALUE, RegValue::Dword(1));
        store.seed(RegHive::Hklm, &path, "EnableUlps_NA", RegValue::String("1".into()));
        let umd = format!(r"{path}\UMD");
        store.seed(RegHive::Hklm, &umd, AMD_SHADER_CACHE_VALUE, RegValue::Binary(vec![0x31, 0x00]));
        (store, path)
    }

    fn state(store: &MockSystemStore) -> GpuSecurityState {
        read_gpu_security_state(
            store,
            &MockNvDrsControl::new(false),
            &MockTaskControl::new(),
            &[],
            &[],
            &VbsRuntimeHint::default(),
        )
        .expect("state")
    }

    #[test]
    fn shader_cache_byte_codec_roundtrips() {
        assert_eq!(amd_shader_cache_bytes(0), Some(vec![0x30, 0x00]));
        assert_eq!(amd_shader_cache_bytes(1), Some(vec![0x31, 0x00]));
        assert_eq!(amd_shader_cache_bytes(2), Some(vec![0x32, 0x00]));
        assert_eq!(amd_shader_cache_bytes(3), None);
        assert_eq!(decode_amd_shader_cache(&[0x32, 0x00]), Some(2));
        assert_eq!(decode_amd_shader_cache(&[0x30]), Some(0));
        assert_eq!(decode_amd_shader_cache(&[0x39, 0x00]), None);
        assert_eq!(decode_amd_shader_cache(&[0x31, 0x01]), None);
        assert_eq!(decode_amd_shader_cache(&[]), None);
    }

    #[test]
    fn vendor_detection_reports_amd_state_and_leaves_nvidia_rigs_untouched() {
        let (store, path) = amd_rig();
        let st = state(&store);
        assert_eq!(st.gpu_vendor, GpuVendor::Amd);
        let amd = st.amd.expect("amd state");
        assert_eq!(amd.adapter_path, path);
        assert!(amd.ulps_present);
        assert_eq!(amd.ulps_enabled, Some(true));
        assert!(amd.umd_present);
        assert_eq!(amd.shader_cache_mode, Some(AMD_SHADER_CACHE_OPTIMIZED));
        assert_eq!(amd.shader_cache_hex.as_deref(), Some("31 00"));

        let nv = MockSystemStore::new();
        seed_adapter(&nv, "0000", "NVIDIA GeForce RTX 4080", "10DE");
        seed_adapter(&nv, "0001", "AMD Radeon(TM) Graphics", "1002");
        let st = state(&nv);
        assert_eq!(st.gpu_vendor, GpuVendor::Nvidia);
        assert!(st.amd.is_none());

        let intel = MockSystemStore::new();
        seed_adapter(&intel, "0000", "Intel(R) UHD Graphics 770", "8086");
        let st = state(&intel);
        assert_eq!(st.gpu_vendor, GpuVendor::Intel);
        assert!(st.amd.is_none());
    }

    #[test]
    fn ulps_is_refused_when_enable_ulps_value_is_missing_and_never_created() {
        let store = MockSystemStore::new();
        let path = seed_adapter(&store, "0000", "AMD Radeon RX 7800 XT", "1002");
        // Only the *_NA flavour exists — must be left alone and must NOT enable EnableUlps writes.
        store.seed(RegHive::Hklm, &path, "EnableUlps_NA", RegValue::String("0".into()));

        let st = state(&store);
        let amd = st.amd.as_ref().unwrap();
        assert!(!amd.ulps_present);
        assert_eq!(amd.ulps_enabled, None);

        let desired = GpuSecurityDesired {
            amd_ulps_enabled: Some(false),
            ..Default::default()
        };
        let err = preview_gpu_security(&store, &MockNvDrsControl::new(false), &MockTaskControl::new(), &[], &desired)
            .expect_err("preview must refuse");
        assert!(err.contains("refusing"), "{err}");

        let tmp = tempfile::tempdir().unwrap();
        let mgr = SnapshotManager::new(tmp.path());
        let res = apply_gpu_security_tweaks(
            &store,
            &MockNvDrsControl::new(false),
            &MockTaskControl::new(),
            &mgr,
            &[],
            &[],
            &VbsRuntimeHint::default(),
            false,
            false,
            "ULPS missing",
            &desired,
        );
        assert!(res.is_err());
        assert_eq!(store.read_reg(RegHive::Hklm, &path, AMD_ULPS_VALUE).unwrap(), RegValue::NotPresent);
        assert_eq!(
            store.read_reg(RegHive::Hklm, &path, "EnableUlps_NA").unwrap(),
            RegValue::String("0".into())
        );
        assert!(mgr.list_snapshots().unwrap().is_empty(), "no snapshot for a refused write");

        // Recommended never stages ULPS when the value is absent.
        assert_eq!(recommended_desired_from_state(&st).amd_ulps_enabled, None);
    }

    #[test]
    fn shader_cache_is_refused_without_umd_subkey() {
        let store = MockSystemStore::new();
        let path = seed_adapter(&store, "0000", "AMD Radeon RX 6800", "1002");
        store.seed(RegHive::Hklm, &path, AMD_ULPS_VALUE, RegValue::Dword(1));
        let desired = GpuSecurityDesired {
            amd_shader_cache_mode: Some(AMD_SHADER_CACHE_ALWAYS_ON),
            ..Default::default()
        };
        let err = preview_gpu_security(&store, &MockNvDrsControl::new(false), &MockTaskControl::new(), &[], &desired)
            .expect_err("must refuse");
        assert!(err.contains("UMD"), "{err}");
        assert!(!store.key_exists(RegHive::Hklm, &format!(r"{path}\UMD")).unwrap());

        let (store, _) = amd_rig();
        let bad = GpuSecurityDesired {
            amd_shader_cache_mode: Some(9),
            ..Default::default()
        };
        assert!(preview_gpu_security(&store, &MockNvDrsControl::new(false), &MockTaskControl::new(), &[], &bad).is_err());
    }

    #[test]
    fn amd_controls_refuse_on_non_amd_rigs() {
        let store = MockSystemStore::new();
        seed_adapter(&store, "0000", "NVIDIA GeForce RTX 4090", "10DE");
        let desired = GpuSecurityDesired {
            amd_ulps_enabled: Some(false),
            ..Default::default()
        };
        assert!(preview_gpu_security(&store, &MockNvDrsControl::new(true), &MockTaskControl::new(), &[], &desired).is_err());
    }

    #[test]
    fn amd_ulps_and_shader_cache_preview_apply_verify_revert_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let mgr = SnapshotManager::new(tmp.path());
        let (store, path) = amd_rig();
        let drs = MockNvDrsControl::new(false);
        let tasks = MockTaskControl::new();
        let umd = format!(r"{path}\UMD");

        let desired = GpuSecurityDesired {
            amd_ulps_enabled: Some(false),
            amd_shader_cache_mode: Some(AMD_SHADER_CACHE_ALWAYS_ON),
            ..Default::default()
        };

        let diffs = preview_gpu_security(&store, &drs, &tasks, &[], &desired).expect("preview");
        assert_eq!(diffs.len(), 2);
        let ulps = diffs.iter().find(|d| d.value_name == "EnableUlps").expect("ulps diff");
        assert_eq!(ulps.target, format!("HKLM\\{path}::EnableUlps"));
        assert!(ulps.current_display.contains("1"));
        assert!(ulps.proposed_display.contains("DISABLED"));
        assert!(ulps.requires_reboot);
        let sc = diffs.iter().find(|d| d.value_name == "ShaderCache").expect("shader diff");
        assert!(sc.current_display.contains("AMD Optimized"));
        assert!(sc.proposed_display.contains("Always On") && sc.proposed_display.contains("32 00"));
        // Dry-run never writes.
        assert_eq!(store.read_reg(RegHive::Hklm, &path, AMD_ULPS_VALUE).unwrap(), RegValue::Dword(1));

        let applied = apply_gpu_security_tweaks(
            &store, &drs, &tasks, &mgr, &[], &[], &VbsRuntimeHint::default(), false, false, "AMD roundtrip", &desired,
        )
        .expect("apply");
        assert!(applied.all_verified, "{:?}", applied.results);
        assert!(applied.reboot_required);
        assert_eq!(applied.results.len(), 2);
        let snap_id = applied.snapshot_id.clone().expect("snapshot");
        assert_eq!(store.read_reg(RegHive::Hklm, &path, AMD_ULPS_VALUE).unwrap(), RegValue::Dword(0));
        assert_eq!(
            store.read_reg(RegHive::Hklm, &umd, AMD_SHADER_CACHE_VALUE).unwrap(),
            RegValue::Binary(vec![0x32, 0x00])
        );
        // EnableUlps_NA is never touched.
        assert_eq!(
            store.read_reg(RegHive::Hklm, &path, "EnableUlps_NA").unwrap(),
            RegValue::String("1".into())
        );
        let amd = applied.updated_state.amd.as_ref().unwrap();
        assert_eq!(amd.ulps_enabled, Some(false));
        assert_eq!(amd.shader_cache_mode, Some(AMD_SHADER_CACHE_ALWAYS_ON));

        // Idempotent: nothing left to do.
        let again = preview_gpu_security(&store, &drs, &tasks, &[], &desired).unwrap();
        assert!(again.is_empty());

        // JSON snapshot rollback restores the exact previous bytes/DWORD.
        let report = mgr
            .revert_snapshot_full(&store, None, Some(&tasks), Some(&drs), &snap_id)
            .expect("revert");
        assert!(report.all_verified, "{report:?}");
        assert_eq!(store.read_reg(RegHive::Hklm, &path, AMD_ULPS_VALUE).unwrap(), RegValue::Dword(1));
        assert_eq!(
            store.read_reg(RegHive::Hklm, &umd, AMD_SHADER_CACHE_VALUE).unwrap(),
            RegValue::Binary(vec![0x31, 0x00])
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, &path, "EnableUlps_NA").unwrap(),
            RegValue::String("1".into())
        );
    }

    #[test]
    fn missing_shader_cache_value_under_existing_umd_reverts_to_not_present() {
        let tmp = tempfile::tempdir().unwrap();
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        let path = seed_adapter(&store, "0000", "AMD Radeon RX 9070", "1002");
        let umd = format!(r"{path}\UMD");
        store.seed_key(RegHive::Hklm, &umd);
        let drs = MockNvDrsControl::new(false);
        let tasks = MockTaskControl::new();
        let desired = GpuSecurityDesired {
            amd_shader_cache_mode: Some(AMD_SHADER_CACHE_OFF),
            ..Default::default()
        };
        let applied = apply_gpu_security_tweaks(
            &store, &drs, &tasks, &mgr, &[], &[], &VbsRuntimeHint::default(), false, false, "AMD UMD new value", &desired,
        )
        .expect("apply");
        assert!(applied.all_verified);
        assert!(!applied.reboot_required);
        assert_eq!(
            store.read_reg(RegHive::Hklm, &umd, AMD_SHADER_CACHE_VALUE).unwrap(),
            RegValue::Binary(vec![0x30, 0x00])
        );
        let id = applied.snapshot_id.unwrap();
        let report = mgr
            .revert_snapshot_full(&store, None, Some(&tasks), Some(&drs), &id)
            .unwrap();
        assert!(report.all_verified, "{report:?}");
        assert_eq!(
            store.read_reg(RegHive::Hklm, &umd, AMD_SHADER_CACHE_VALUE).unwrap(),
            RegValue::NotPresent
        );
        assert!(store.key_exists(RegHive::Hklm, &umd).unwrap(), "pre-existing UMD key is kept");
    }

    #[test]
    fn load_recommended_stages_only_ulps_off_on_amd() {
        let (store, _) = amd_rig();
        let st = state(&store);
        let rec = recommended_desired_from_state(&st);
        assert_eq!(rec.amd_ulps_enabled, Some(false));
        assert_eq!(rec.amd_shader_cache_mode, None);
        assert_eq!(rec.global_power_mode, None, "NVAPI controls stay off on AMD");
    }

    #[test]
    fn windows_home_edition_detection_handles_locale_invariant_ids() {
        assert!(is_windows_home_edition("Windows 11 Home", "Core"));
        assert!(is_windows_home_edition("Windows 10 Home Single Language", "CoreSingleLanguage"));
        assert!(is_windows_home_edition("Windows 11 Ev", "Core"));
        assert!(is_windows_home_edition("Windows 11 Home", ""));
        assert!(!is_windows_home_edition("Windows 11 Pro", "Professional"));
        assert!(!is_windows_home_edition("Windows 11 Enterprise", "Enterprise"));
        assert!(!is_windows_home_edition("Windows 11 Education", "Education"));
        assert!(!is_windows_home_edition("", "Unknown"));
    }

    #[test]
    fn wu_exclude_drivers_apply_revert_and_home_recommended_behavior() {
        let tmp = tempfile::tempdir().unwrap();
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        let drs = MockNvDrsControl::new(false);
        let tasks = MockTaskControl::new();

        // Seed Windows 11 Pro
        store.seed(
            RegHive::Hklm,
            WIN_CURRENT_VERSION_PATH,
            "ProductName",
            RegValue::String("Windows 10 Pro".into()),
        );
        store.seed(
            RegHive::Hklm,
            WIN_CURRENT_VERSION_PATH,
            "EditionID",
            RegValue::String("Professional".into()),
        );
        store.seed(
            RegHive::Hklm,
            WIN_CURRENT_VERSION_PATH,
            "CurrentBuildNumber",
            RegValue::String("26200".into()),
        );

        let st_pro = state(&store);
        assert!(!st_pro.windows_is_home);
        assert_eq!(st_pro.windows_edition_name.as_deref(), Some("Windows 11 Pro"));
        assert!(!st_pro.wu_exclude_drivers_enabled);
        assert_eq!(recommended_desired_from_state(&st_pro).wu_exclude_drivers_enabled, Some(true));

        let desired_on = GpuSecurityDesired {
            wu_exclude_drivers_enabled: Some(true),
            ..Default::default()
        };
        let diffs = preview_gpu_security(&store, &drs, &tasks, &[], &desired_on).expect("preview");
        assert_eq!(diffs.len(), 1);
        assert_eq!(diffs[0].value_name, WU_EXCLUDE_DRIVERS_VALUE);
        assert!(!diffs[0].requires_reboot);

        let applied = apply_gpu_security_tweaks(
            &store,
            &drs,
            &tasks,
            &mgr,
            &[],
            &[],
            &VbsRuntimeHint::default(),
            false,
            false,
            "WU Guardrail ON",
            &desired_on,
        )
        .expect("apply");
        assert!(applied.all_verified);
        assert!(!applied.reboot_required);
        assert!(applied.updated_state.wu_exclude_drivers_enabled);
        assert_eq!(
            store.read_reg(RegHive::Hklm, WU_POLICY_PATH, WU_EXCLUDE_DRIVERS_VALUE).unwrap(),
            RegValue::Dword(1)
        );
        assert!(preview_gpu_security(&store, &drs, &tasks, &[], &desired_on).unwrap().is_empty());

        let snap_id = applied.snapshot_id.expect("snapshot id");
        let report = mgr
            .revert_snapshot_full(&store, None, Some(&tasks), Some(&drs), &snap_id)
            .expect("revert");
        assert!(report.all_verified, "{report:?}");
        assert_eq!(
            store.read_reg(RegHive::Hklm, WU_POLICY_PATH, WU_EXCLUDE_DRIVERS_VALUE).unwrap(),
            RegValue::NotPresent
        );
        assert!(
            !store.key_exists(RegHive::Hklm, WU_POLICY_PATH).unwrap(),
            "newly created WindowsUpdate policy key must be pruned on revert"
        );

        // Explicit OFF deletes existing DWORD(1) cleanly
        let _ = apply_gpu_security_tweaks(
            &store,
            &drs,
            &tasks,
            &mgr,
            &[],
            &[],
            &VbsRuntimeHint::default(),
            false,
            false,
            "WU Guardrail ON again",
            &desired_on,
        )
        .expect("apply");
        let desired_off = GpuSecurityDesired {
            wu_exclude_drivers_enabled: Some(false),
            ..Default::default()
        };
        let off = apply_gpu_security_tweaks(
            &store,
            &drs,
            &tasks,
            &mgr,
            &[],
            &[],
            &VbsRuntimeHint::default(),
            false,
            false,
            "WU Guardrail OFF",
            &desired_off,
        )
        .expect("apply off");
        assert!(off.all_verified);
        assert!(!off.updated_state.wu_exclude_drivers_enabled);
        assert_eq!(
            store.read_reg(RegHive::Hklm, WU_POLICY_PATH, WU_EXCLUDE_DRIVERS_VALUE).unwrap(),
            RegValue::NotPresent
        );

        // Home edition skips auto-staging in Load recommended
        store.seed(
            RegHive::Hklm,
            WIN_CURRENT_VERSION_PATH,
            "ProductName",
            RegValue::String("Windows 10 Home".into()),
        );
        store.seed(
            RegHive::Hklm,
            WIN_CURRENT_VERSION_PATH,
            "EditionID",
            RegValue::String("Core".into()),
        );
        let st_home = state(&store);
        assert!(st_home.windows_is_home);
        assert_eq!(st_home.windows_edition_name.as_deref(), Some("Windows 11 Home"));
        assert_eq!(recommended_desired_from_state(&st_home).wu_exclude_drivers_enabled, None);
    }

    #[test]
    fn nv_essential_locklist_and_optional_fvsvc_roundtrip() {
        // Hard locklist rejects all essential IDs and protected display container service
        assert!(ensure_nv_component_modifiable("nv_display_driver").is_err());
        assert!(ensure_nv_component_modifiable("nv_display_container").is_err());
        assert!(ensure_nv_component_modifiable("nv_physx").is_err());
        assert!(ensure_nv_component_modifiable("NvDisplay.ContainerLocalSystem").is_err());
        assert!(ensure_nv_component_modifiable(NV_TELEMETRY_SVC_NAME).is_ok());
        assert!(ensure_nv_component_modifiable(NV_FRAMEVIEW_SVC_NAME).is_ok());

        // Extended task prefixes
        assert!(is_nvidia_telemetry_task_name("NvNodeLauncher_{ABC}"));
        assert!(is_nvidia_telemetry_task_name("NvDriverUpdateCheckDaily_{XYZ}"));
        assert!(is_nvidia_telemetry_task_name("NvTmRep_CrashReport1"));
        assert!(!is_nvidia_telemetry_task_name("WindowsDefenderScan"));

        let tmp = tempfile::tempdir().unwrap();
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        let drs = MockNvDrsControl::new(true);
        let tasks = MockTaskControl::new();

        // Seed essential adapter, display container, PhysX, optional services, task, and package
        let disp = format!(r"{}\0000", crate::drivers::DISPLAY_CLASS_PATH);
        store.seed(RegHive::Hklm, &disp, "DriverDesc", RegValue::String("NVIDIA GeForce RTX 4080".into()));
        store.seed(RegHive::Hklm, &disp, "MatchingDeviceId", RegValue::String(r"PCI\VEN_10DE&DEV_2702".into()));
        store.seed(RegHive::Hklm, &disp, "DriverVersion", RegValue::String("32.0.16.1692".into()));
        store.seed(RegHive::Hklm, NV_DISPLAY_CONTAINER_SVC_PATH, "Start", RegValue::Dword(2));
        store.seed(RegHive::Hklm, NV_TELEMETRY_SVC_PATH, "Start", RegValue::Dword(2));
        store.seed(RegHive::Hklm, NV_FRAMEVIEW_SVC_PATH, "Start", RegValue::Dword(3));

        let physx_key = format!(r"{}\{{PHYSX}}", crate::drivers::UNINSTALL_PATHS[1]);
        store.seed(RegHive::Hklm, &physx_key, "DisplayName", RegValue::String("NVIDIA PhysX System Software 9.23.1019".into()));
        store.seed(RegHive::Hklm, &physx_key, "DisplayVersion", RegValue::String("9.23.1019".into()));

        let app_key = format!(r"{}\{{NVAPP}}", crate::drivers::UNINSTALL_PATHS[0]);
        store.seed(RegHive::Hklm, &app_key, "DisplayName", RegValue::String("NVIDIA App 11.0.1".into()));
        store.seed(RegHive::Hklm, &app_key, "DisplayVersion", RegValue::String("11.0.1".into()));

        let task_path = r"\NvNodeLauncher_{TEST}".to_string();
        tasks.seed(&task_path, true);

        let st = read_gpu_security_state(&store, &drs, &tasks, std::slice::from_ref(&task_path), &[], &VbsRuntimeHint::default())
            .expect("read state");
        assert!(st.nv_telemetry_any_installed);
        assert!(!st.nv_telemetry_all_disabled);
        assert!(st.nv_components.iter().any(|c| c.id == "nv_display_driver" && c.essential && c.locked && c.detail.contains("616.92")));
        assert!(st.nv_components.iter().any(|c| c.id == "nv_display_container" && c.essential && c.locked));
        assert!(st.nv_components.iter().any(|c| c.id == "nv_physx" && c.essential && c.locked));
        assert!(st.nv_components.iter().any(|c| c.id == "nv_telemetry_container" && !c.locked && c.enabled == Some(true)));
        assert!(st.nv_components.iter().any(|c| c.id == "nv_frameview_svc" && !c.locked && c.enabled == Some(true)));
        assert!(st.nv_components.iter().any(|c| c.category == "Task" && c.enabled == Some(true)));
        assert!(st.nv_components.iter().any(|c| c.category == "Package" && !c.essential && c.detail.contains("Uninstall in Windows Apps")));

        let desired = GpuSecurityDesired {
            nv_telemetry_disabled: Some(true),
            ..Default::default()
        };
        let diffs = preview_gpu_security(&store, &drs, &tasks, std::slice::from_ref(&task_path), &desired).expect("preview");
        assert_eq!(diffs.len(), 3); // NvTelemetryContainer + FvSvc + NvNodeLauncher task

        let applied = apply_gpu_security_tweaks(
            &store, &drs, &tasks, &mgr, std::slice::from_ref(&task_path), &[], &VbsRuntimeHint::default(), false, false, "NV Cleanup", &desired,
        )
        .expect("apply");
        assert!(applied.all_verified);
        assert!(applied.updated_state.nv_telemetry_all_disabled);
        assert_eq!(store.read_reg(RegHive::Hklm, NV_DISPLAY_CONTAINER_SVC_PATH, "Start").unwrap(), RegValue::Dword(2));
        assert_eq!(store.read_reg(RegHive::Hklm, NV_TELEMETRY_SVC_PATH, "Start").unwrap(), RegValue::Dword(4));
        assert_eq!(store.read_reg(RegHive::Hklm, NV_FRAMEVIEW_SVC_PATH, "Start").unwrap(), RegValue::Dword(4));
        assert_eq!(tasks.get(&task_path), Some(false));

        let snap_id = applied.snapshot_id.expect("snapshot id");
        let report = mgr.revert_snapshot_full(&store, None, Some(&tasks), Some(&drs), &snap_id).expect("revert");
        assert!(report.all_verified);
        assert_eq!(store.read_reg(RegHive::Hklm, NV_TELEMETRY_SVC_PATH, "Start").unwrap(), RegValue::Dword(2));
        assert_eq!(store.read_reg(RegHive::Hklm, NV_FRAMEVIEW_SVC_PATH, "Start").unwrap(), RegValue::Dword(3));
        assert_eq!(tasks.get(&task_path), Some(true));
    }

    #[test]
    fn fvsvc_only_rig_reports_state_and_roundtrips_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        let drs = MockNvDrsControl::new(true);
        let tasks = MockTaskControl::new();

        // ONLY FvSvc is installed — no NvTelemetryContainer and no scheduled tasks
        store.seed(RegHive::Hklm, NV_FRAMEVIEW_SVC_PATH, "Start", RegValue::Dword(3));
        let st = read_gpu_security_state(&store, &drs, &tasks, &[], &[], &VbsRuntimeHint::default())
            .expect("read state");
        assert!(st.nv_telemetry_any_installed);
        assert!(!st.nv_telemetry_all_disabled);
        assert_eq!(
            st.nv_components
                .iter()
                .filter(|c| !c.essential && c.category == "Service")
                .count(),
            1
        );

        let desired_off = GpuSecurityDesired {
            nv_telemetry_disabled: Some(true),
            ..Default::default()
        };
        let diffs = preview_gpu_security(&store, &drs, &tasks, &[], &desired_off).expect("preview");
        assert_eq!(diffs.len(), 1);
        assert_eq!(diffs[0].target, format!("HKLM\\{NV_FRAMEVIEW_SVC_PATH}::Start"));

        let applied = apply_gpu_security_tweaks(
            &store, &drs, &tasks, &mgr, &[], &[], &VbsRuntimeHint::default(), false, false, "FvSvc OFF", &desired_off,
        )
        .expect("apply");
        assert!(applied.all_verified);
        assert!(applied.updated_state.nv_telemetry_any_installed);
        assert!(applied.updated_state.nv_telemetry_all_disabled);
        assert_eq!(
            store.read_reg(RegHive::Hklm, NV_FRAMEVIEW_SVC_PATH, "Start").unwrap(),
            RegValue::Dword(4)
        );

        let snap_id = applied.snapshot_id.expect("snap id");
        let report = mgr
            .revert_snapshot_full(&store, None, Some(&tasks), Some(&drs), &snap_id)
            .expect("revert");
        assert!(report.all_verified);
        assert_eq!(
            store.read_reg(RegHive::Hklm, NV_FRAMEVIEW_SVC_PATH, "Start").unwrap(),
            RegValue::Dword(3)
        );

        // AMD/Intel rig with no NVIDIA entries produces empty nv_components
        let amd_store = MockSystemStore::new();
        let disp = format!(r"{}\0000", crate::drivers::DISPLAY_CLASS_PATH);
        amd_store.seed(RegHive::Hklm, &disp, "DriverDesc", RegValue::String("AMD Radeon RX 7900 XTX".into()));
        amd_store.seed(RegHive::Hklm, &disp, "MatchingDeviceId", RegValue::String(r"PCI\VEN_1002&DEV_744C".into()));
        let amd_st = read_gpu_security_state(
            &amd_store, &MockNvDrsControl::new(false), &tasks, &[], &[], &VbsRuntimeHint::default(),
        )
        .expect("amd read");
        assert!(amd_st.nv_components.is_empty());
        assert!(!amd_st.nv_telemetry_any_installed);
    }

    #[test]
    fn validate_exe_name_rejects_bare_ext_wildcards_and_deduplicates_game_overrides() {
        assert!(validate_exe_name(".exe").is_err());
        assert!(validate_exe_name("game*.exe").is_err());
        assert!(validate_exe_name("game?.exe").is_err());
        assert!(validate_exe_name("game<1>.exe").is_err());
        assert!(validate_exe_name(r"sub\game.exe").is_err());
        assert!(validate_exe_name("cs2.exe").is_ok());

        for locked in ESSENTIAL_NV_COMPONENT_IDS {
            assert!(ensure_nv_component_modifiable(locked).is_err());
        }
        assert!(ensure_nv_component_modifiable("NvDisplay.ContainerLocalSystem").is_err());

        let store = MockSystemStore::new();
        let nvdrs = MockNvDrsControl::new(true);
        let tasks = MockTaskControl::new();
        let desired = GpuSecurityDesired {
            game_overrides: vec![
                GamePowerEdit {
                    exe_name: "cs2.exe".into(),
                    profile_name: "CS2".into(),
                    enabled: true,
                },
                GamePowerEdit {
                    exe_name: "CS2.EXE".into(),
                    profile_name: "CS2".into(),
                    enabled: true,
                },
            ],
            ..Default::default()
        };
        let diffs = preview_gpu_security(&store, &nvdrs, &tasks, &[], &desired).expect("preview");
        assert_eq!(diffs.len(), 1, "duplicate game override must be deduplicated");
    }
}
