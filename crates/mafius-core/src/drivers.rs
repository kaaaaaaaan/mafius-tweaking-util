//! Drivers & Firmware critical-stack health model.
//!
//! Everything in this module is **pure** (no Win32 calls): registry readers go through the
//! [`SystemStore`] abstraction and every evaluation takes an explicit `today` date so the
//! age/health logic is 100 % deterministic and unit-testable.
//!
//! Locale independence: nothing here parses localized OS output. Dates come from registry
//! `REG_SZ` values written by Windows/OEM firmware in a fixed numeric format, versions are plain
//! strings, and hardware is identified by PCI/USB vendor IDs and registry value names.

use crate::store::SystemStore;
use crate::tweaks::irq::{clean_device_name, PeripheralKind};
use crate::types::{format_nvidia_driver_version, read_motherboard_info, RegHive, RegValue};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

// ───────────────────────────── Registry paths / thresholds ─────────────────────────────

pub const DISPLAY_CLASS_PATH: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
pub const NET_CLASS_PATH: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}";
pub const MEDIA_CLASS_PATH: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4d36e96c-e325-11ce-bfc1-08002be10318}";
pub const SYSTEM_CLASS_PATH: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4d36e97d-e325-11ce-bfc1-08002be10318}";
pub const CPU0_PATH: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";
pub const UNINSTALL_PATHS: [&str; 2] = [
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
];

/// Service short name of "AMD 3D V-Cache Performance Optimizer".
pub const AMD_3D_VCACHE_SERVICE: &str = "amd3dvcacheSvc";
pub const AMD_3D_VCACHE_SERVICE_REG_PATH: &str =
    r"SYSTEM\CurrentControlSet\Services\amd3dvcacheSvc";
/// Topology hint emitted by the scanner for dual-CCD X3D parts (7900X3D/7950X3D/9900X3D/9950X3D).
pub const DUAL_CCD_X3D_HINT: &str = "likely_dual_ccd_x3d";

pub const GPU_AGING_DAYS: i64 = 180;
pub const GPU_OUTDATED_DAYS: i64 = 365;
pub const BIOS_AGING_DAYS: i64 = 540;
pub const NIC_AUDIO_ANCIENT_DAYS: i64 = 730;
/// Vendor USB headset / audio INFs rarely get updated driver dates once stable.
pub const AUDIO_OLD_DAYS: i64 = 1460;
pub const CHIPSET_AGING_DAYS: i64 = 365;
pub const CHIPSET_OUTDATED_DAYS: i64 = 730;
pub const DRIVER_STORE_MAX_PACKAGES: usize = 1;
pub const DRIVER_STORE_OUTDATED_PACKAGES: usize = 4;
pub const DRIVER_STORE_OUTDATED_BYTES: u64 = 6 * 1024 * 1024 * 1024;

// ───────────────────────────── Shared enums ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthStatus {
    Ok,
    Aging,
    Outdated,
    Warning,
    Info,
    NotApplicable,
    #[default]
    Unknown,
}

impl HealthStatus {
    /// Higher = needs more attention.
    pub fn severity(self) -> u8 {
        match self {
            HealthStatus::Ok | HealthStatus::NotApplicable | HealthStatus::Info => 0,
            HealthStatus::Unknown => 1,
            HealthStatus::Aging => 2,
            HealthStatus::Warning => 3,
            HealthStatus::Outdated => 4,
        }
    }

    pub fn worst(self, other: HealthStatus) -> HealthStatus {
        if other.severity() > self.severity() {
            other
        } else {
            self
        }
    }

    /// `true` when the item should count towards the "needs attention" tally.
    pub fn needs_attention(self) -> bool {
        self.severity() >= 2
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    #[default]
    Unknown,
}

impl GpuVendor {
    pub fn label(self) -> &'static str {
        match self {
            GpuVendor::Nvidia => "NVIDIA",
            GpuVendor::Amd => "AMD",
            GpuVendor::Intel => "Intel",
            GpuVendor::Unknown => "Unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CpuVendor {
    Amd,
    Intel,
    #[default]
    Unknown,
}

// ───────────────────────────── Date parsing & age ─────────────────────────────

/// Locale-independent date parser for driver/BIOS date strings.
///
/// Accepted shapes: `YYYYMMDD[...]` (also CIM-style `20240315000000.000000+000`),
/// `YYYY-MM-DD` / `YYYY/MM/DD` / `YYYY.MM.DD`, and `M/D/YYYY`, `M-D-YYYY`, `M.D.YYYY`, `M/D/YY`.
/// Windows writes registry `DriverDate` as `M-D-YYYY` and SMBIOS BIOS dates are `MM/DD/YYYY`, so
/// an ambiguous `a/b/YYYY` (both ≤ 12) is read as month/day; if the first number is > 12 and the
/// second ≤ 12 it is unambiguously day/month.
pub fn parse_driver_date(raw: &str) -> Option<NaiveDate> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let token = s
        .split(|c: char| c.is_whitespace() || c == 'T')
        .find(|t| !t.is_empty())?;

    let digit_prefix_len = token.chars().take_while(|c| c.is_ascii_digit()).count();
    if digit_prefix_len >= 8 {
        let y: i32 = token.get(0..4)?.parse().ok()?;
        let m: u32 = token.get(4..6)?.parse().ok()?;
        let d: u32 = token.get(6..8)?.parse().ok()?;
        return plausible(y, m, d);
    }

    let parts: Vec<&str> = token
        .split(['/', '-', '.'])
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() != 3 || !parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }

    if parts[0].len() == 4 {
        let y: i32 = parts[0].parse().ok()?;
        let m: u32 = parts[1].parse().ok()?;
        let d: u32 = parts[2].parse().ok()?;
        return plausible(y, m, d);
    }

    let year: i32 = match parts[2].len() {
        4 => parts[2].parse().ok()?,
        2 => {
            let yy: i32 = parts[2].parse().ok()?;
            if yy < 70 {
                2000 + yy
            } else {
                1900 + yy
            }
        }
        _ => return None,
    };
    let a: u32 = parts[0].parse().ok()?;
    let b: u32 = parts[1].parse().ok()?;
    // Dot-separated numeric dates (DD.MM.YYYY) follow European/DE/TR day-first convention;
    // dash/slash formats follow Windows registry (M-D-YYYY) and SMBIOS (MM/DD/YYYY) month-first
    // unless the first field is unambiguously a day (> 12).
    let dot_delimited = token.contains('.') && !token.contains('/') && !token.contains('-');
    let (month, day) = if dot_delimited {
        if b <= 12 {
            (b, a)
        } else {
            (a, b)
        }
    } else if a > 12 && b <= 12 {
        (b, a)
    } else {
        (a, b)
    };
    plausible(year, month, day)
}

fn plausible(y: i32, m: u32, d: u32) -> Option<NaiveDate> {
    if !(1980..=2100).contains(&y) {
        return None;
    }
    NaiveDate::from_ymd_opt(y, m, d)
}

pub fn age_in_days(date: NaiveDate, today: NaiveDate) -> i64 {
    (today - date).num_days()
}

/// `age > aging_after` → Aging; `age > outdated_after` → Outdated (strictly greater-than).
pub fn classify_age(age_days: i64, aging_after: i64, outdated_after: Option<i64>) -> HealthStatus {
    if let Some(limit) = outdated_after {
        if age_days > limit {
            return HealthStatus::Outdated;
        }
    }
    if age_days > aging_after {
        HealthStatus::Aging
    } else {
        HealthStatus::Ok
    }
}

fn iso(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

// ───────────────────────────── Registry helpers ─────────────────────────────

fn read_str(store: &dyn SystemStore, path: &str, name: &str) -> Option<String> {
    match store.read_reg(RegHive::Hklm, path, name) {
        Ok(RegValue::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    }
}

fn read_u32(store: &dyn SystemStore, path: &str, name: &str) -> Option<u32> {
    match store.read_reg(RegHive::Hklm, path, name) {
        Ok(RegValue::Dword(v)) => Some(v),
        _ => None,
    }
}

/// Extracts the 16-bit PCI/HDAUDIO vendor id from `...VEN_10DE&DEV_...`.
pub fn extract_ven_id(id: &str) -> Option<u16> {
    let upper = id.to_ascii_uppercase();
    let pos = upper.find("VEN_")?;
    let hex = upper.get(pos + 4..pos + 8)?;
    u16::from_str_radix(hex, 16).ok()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassDriverEntry {
    pub subkey: String,
    pub path: String,
    pub desc: String,
    pub provider: Option<String>,
    pub version: Option<String>,
    pub date_raw: Option<String>,
    pub matching_id: String,
    pub component_id: String,
    pub characteristics: Option<u32>,
    pub net_cfg_instance_id: Option<String>,
}

/// Reads every `0000..9999` driver instance below a device-class key.
pub fn read_class_entries(store: &dyn SystemStore, class_path: &str) -> Vec<ClassDriverEntry> {
    let Ok(mut subs) = store.list_subkeys(RegHive::Hklm, class_path) else {
        return Vec::new();
    };
    subs.sort();
    let mut out = Vec::new();
    for sub in subs {
        if sub.len() != 4 || !sub.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let path = format!(r"{class_path}\{sub}");
        let desc = read_str(store, &path, "DriverDesc")
            .or_else(|| read_str(store, &path, "HardwareInformation.AdapterString"));
        let Some(desc) = desc else {
            continue;
        };
        out.push(ClassDriverEntry {
            subkey: sub,
            desc: clean_device_name(&desc),
            provider: read_str(store, &path, "ProviderName").map(|p| clean_device_name(&p)),
            version: read_str(store, &path, "DriverVersion"),
            date_raw: read_str(store, &path, "DriverDate"),
            matching_id: read_str(store, &path, "MatchingDeviceId").unwrap_or_default(),
            component_id: read_str(store, &path, "ComponentId").unwrap_or_default(),
            characteristics: read_u32(store, &path, "Characteristics"),
            net_cfg_instance_id: read_str(store, &path, "NetCfgInstanceId"),
            path,
        });
    }
    out
}

// ───────────────────────────── Display adapters (shared with GPU & Security) ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayAdapterReg {
    pub subkey: String,
    /// Full registry path (below HKLM) of the adapter instance, e.g. `...\Class\{4d36e968-...}\0000`.
    pub path: String,
    pub name: String,
    pub vendor: GpuVendor,
    pub driver_version: String,
    pub driver_date_raw: Option<String>,
    pub matching_device_id: Option<String>,
    pub is_discrete: bool,
}

pub fn vendor_from_ids(matching_id: &str, name: &str) -> GpuVendor {
    match extract_ven_id(matching_id) {
        Some(0x10DE) => return GpuVendor::Nvidia,
        Some(0x1002) | Some(0x1022) => return GpuVendor::Amd,
        Some(0x8086) => return GpuVendor::Intel,
        _ => {}
    }
    let lower = name.to_ascii_lowercase();
    if lower.contains("nvidia") || lower.contains("geforce") {
        GpuVendor::Nvidia
    } else if lower.contains("radeon") || lower.starts_with("amd") {
        GpuVendor::Amd
    } else if lower.contains("intel") {
        GpuVendor::Intel
    } else {
        GpuVendor::Unknown
    }
}

fn is_discrete_adapter(vendor: GpuVendor, name: &str) -> bool {
    let norm = crate::bios::normalize_brand_text(name);
    match vendor {
        GpuVendor::Nvidia => true,
        GpuVendor::Amd => crate::bios::is_discrete_amd_gpu_name(&norm),
        GpuVendor::Intel => crate::bios::is_discrete_intel_gpu_name(&norm),
        GpuVendor::Unknown => false,
    }
}

fn is_basic_display_entry(matching_id: &str, name: &str) -> bool {
    // Microsoft Basic Display / Hyper-V synthetic video use VEN_1414; ROOT\BASICDISPLAY has no PCI id.
    if extract_ven_id(matching_id) == Some(0x1414) {
        return true;
    }
    let id = matching_id.to_ascii_lowercase();
    if id.contains("basicdisplay") || id.contains("basicrender") {
        return true;
    }
    let lower = name.to_lowercase().replace('\u{0307}', "").replace('ı', "i");
    lower.contains("basic display")
        || lower.contains("basic render")
        || lower.contains("basis-anzeigetreiber")
        || lower.contains("temel görüntü")
        || lower.contains("temel goruntu")
        || lower.contains("carte vidéo de base")
        || lower.contains("adaptador de pantalla básico")
}

/// Reads every display-class adapter instance (`...{4d36e968-...}\00xx`).
pub fn read_display_adapters(store: &dyn SystemStore) -> Vec<DisplayAdapterReg> {
    read_class_entries(store, DISPLAY_CLASS_PATH)
        .into_iter()
        .filter(|e| !is_basic_display_entry(&e.matching_id, &e.desc))
        .map(|e| {
            let vendor = vendor_from_ids(&e.matching_id, &e.desc);
            DisplayAdapterReg {
                is_discrete: is_discrete_adapter(vendor, &e.desc),
                subkey: e.subkey,
                path: e.path,
                name: e.desc,
                vendor,
                driver_version: e.version.unwrap_or_else(|| "Unknown".to_string()),
                driver_date_raw: e.date_raw,
                matching_device_id: if e.matching_id.is_empty() {
                    None
                } else {
                    Some(e.matching_id)
                },
            }
        })
        .collect()
}

fn adapter_score(a: &DisplayAdapterReg) -> u32 {
    match (a.vendor, a.is_discrete) {
        (GpuVendor::Nvidia, _) => 100,
        (GpuVendor::Amd, true) => 90,
        (GpuVendor::Intel, true) => 80,
        (GpuVendor::Amd, false) => 20,
        (GpuVendor::Intel, false) => 10,
        (GpuVendor::Unknown, _) => 1,
    }
}

/// Picks the "active" adapter: a discrete GPU always wins over an iGPU (e.g. Ryzen iGPU + RTX).
pub fn pick_active_adapter(adapters: &[DisplayAdapterReg]) -> Option<&DisplayAdapterReg> {
    let mut best: Option<&DisplayAdapterReg> = None;
    for a in adapters {
        match best {
            Some(b) if adapter_score(b) >= adapter_score(a) => {}
            _ => best = Some(a),
        }
    }
    best
}

pub fn detect_active_adapter(store: &dyn SystemStore) -> Option<DisplayAdapterReg> {
    let adapters = read_display_adapters(store);
    pick_active_adapter(&adapters).cloned()
}

// ───────────────────────────── 1. GPU driver audit ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GpuDriverAudit {
    pub detected: bool,
    pub vendor: GpuVendor,
    pub adapter_name: String,
    pub driver_version_raw: String,
    /// NVIDIA is normalised to `XXX.XX`; AMD/Intel keep the cleaned registry string.
    pub driver_version: String,
    pub driver_date: Option<String>,
    pub driver_date_raw: Option<String>,
    pub age_days: Option<i64>,
    pub status: HealthStatus,
    pub note: String,
    pub official_url: Option<String>,
    pub official_label: Option<String>,
}

pub fn gpu_official_driver_page(vendor: GpuVendor) -> Option<(&'static str, &'static str)> {
    match vendor {
        GpuVendor::Nvidia => Some(("NVIDIA drivers", "https://www.nvidia.com/en-us/drivers/")),
        GpuVendor::Amd => Some((
            "AMD drivers",
            "https://www.amd.com/en/support/download/drivers.html",
        )),
        GpuVendor::Intel => Some((
            "Intel drivers",
            "https://www.intel.com/content/www/us/en/download-center/home.html",
        )),
        GpuVendor::Unknown => None,
    }
}

pub fn normalize_gpu_driver_version(
    vendor: GpuVendor,
    raw: &str,
    matching_id: Option<&str>,
    name: &str,
) -> String {
    let trimmed = raw.trim();
    if vendor == GpuVendor::Nvidia {
        if let Some(short) = format_nvidia_driver_version(trimmed, matching_id, Some(name)) {
            return short;
        }
    }
    trimmed.to_string()
}

pub fn evaluate_gpu_driver(adapter: Option<&DisplayAdapterReg>, today: NaiveDate) -> GpuDriverAudit {
    let Some(a) = adapter else {
        return GpuDriverAudit {
            note: "No display adapter driver found in the registry.".to_string(),
            ..Default::default()
        };
    };
    let date = a.driver_date_raw.as_deref().and_then(parse_driver_date);
    let age = date.map(|d| age_in_days(d, today));
    let status = match age {
        Some(days) => classify_age(days, GPU_AGING_DAYS, Some(GPU_OUTDATED_DAYS)),
        None => HealthStatus::Unknown,
    };
    let note = match (status, age) {
        (HealthStatus::Ok, Some(d)) => format!("Driver is {d} days old — within the 6-month window."),
        (HealthStatus::Aging, Some(d)) => {
            format!("Driver is {d} days old (> {GPU_AGING_DAYS}) — a newer release is likely available.")
        }
        (HealthStatus::Outdated, Some(d)) => {
            format!("Driver is {d} days old (> {GPU_OUTDATED_DAYS}) — update recommended.")
        }
        _ => "Driver date unavailable — cannot compute age.".to_string(),
    };
    let link = gpu_official_driver_page(a.vendor);
    GpuDriverAudit {
        detected: true,
        vendor: a.vendor,
        adapter_name: a.name.clone(),
        driver_version_raw: a.driver_version.clone(),
        driver_version: normalize_gpu_driver_version(
            a.vendor,
            &a.driver_version,
            a.matching_device_id.as_deref(),
            &a.name,
        ),
        driver_date: date.map(iso),
        driver_date_raw: a.driver_date_raw.clone(),
        age_days: age,
        status,
        note,
        official_url: link.map(|(_, u)| u.to_string()),
        official_label: link.map(|(l, _)| l.to_string()),
    }
}

// ───────────────────────────── 2. Chipset & X3D stack ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ServiceProbe {
    pub installed: bool,
    pub running: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct X3dGuard {
    pub is_x3d: bool,
    pub dual_ccd: bool,
    pub service_required: bool,
    pub service_installed: bool,
    pub service_running: bool,
    pub status: HealthStatus,
    pub label: String,
    pub note: String,
}

/// Dual-CCD X3D Guard. Warns ONLY on dual-CCD X3D chips when `amd3dvcacheSvc` is missing/stopped;
/// single-CCD parts (e.g. 7800X3D / 9800X3D) explicitly report `Single-CCD · Not required`.
pub fn evaluate_x3d_guard(cpu_name: &str, topology_hint: &str, svc: ServiceProbe) -> X3dGuard {
    let is_x3d = cpu_name.to_ascii_lowercase().contains("x3d");
    if !is_x3d {
        return X3dGuard {
            status: HealthStatus::NotApplicable,
            label: "Not an X3D CPU".to_string(),
            note: "The 3D V-Cache Optimizer service only matters on dual-CCD X3D processors."
                .to_string(),
            ..Default::default()
        };
    }
    let dual_ccd = topology_hint == DUAL_CCD_X3D_HINT;
    if !dual_ccd {
        return X3dGuard {
            is_x3d: true,
            dual_ccd: false,
            service_required: false,
            service_installed: svc.installed,
            service_running: svc.running,
            status: HealthStatus::Ok,
            label: "Single-CCD · Not required".to_string(),
            note: "Single-CCD X3D (all cores share the V-Cache) — no cache-affinity driver required."
                .to_string(),
        };
    }
    let (status, label, note) = if svc.installed && svc.running {
        (
            HealthStatus::Ok,
            "V-Cache Optimizer running".to_string(),
            "AMD 3D V-Cache Performance Optimizer is active and steering games to the V-Cache CCD."
                .to_string(),
        )
    } else if svc.installed {
        (
            HealthStatus::Warning,
            "Installed · Stopped".to_string(),
            "amd3dvcacheSvc is installed but not running — games may land on the frequency CCD. Start the service or reinstall AMD Chipset Software."
                .to_string(),
        )
    } else {
        (
            HealthStatus::Warning,
            "Missing".to_string(),
            "Dual-CCD X3D detected but amd3dvcacheSvc is not installed — install the latest AMD Chipset Software so games prefer the V-Cache CCD."
                .to_string(),
        )
    };
    X3dGuard {
        is_x3d: true,
        dual_ccd: true,
        service_required: true,
        service_installed: svc.installed,
        service_running: svc.running,
        status,
        label,
        note,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledProgram {
    pub name: String,
    pub version: Option<String>,
    pub install_date_raw: Option<String>,
}

/// Converts a Windows `FILETIME` (100-ns intervals since 1601-01-01 UTC) to ISO `YYYY-MM-DD`.
pub fn filetime_to_iso_date(ft_100ns: u64) -> Option<String> {
    // Seconds between 1601-01-01 and 1970-01-01.
    const EPOCH_DIFF_SECS: i64 = 11_644_473_600;
    if ft_100ns == 0 {
        return None;
    }
    let total_secs = (ft_100ns / 10_000_000) as i64;
    let unix_secs = total_secs.checked_sub(EPOCH_DIFF_SECS)?;
    let dt = chrono::DateTime::from_timestamp(unix_secs, 0)?.date_naive();
    plausible(chrono::Datelike::year(&dt), chrono::Datelike::month(&dt), chrono::Datelike::day(&dt))
        .map(iso)
}

/// Known AMD chipset component INF/driver base names used when falling back to Class `DriverDate`.
pub const AMD_CHIPSET_INFS: [&str; 4] = ["amdppm", "amdgpio2", "amdpsp", "amdsfhkmdf"];

/// Finds the newest valid `DriverDate` (as ISO `YYYY-MM-DD`) among AMD chipset component drivers
/// in the System device class registry (`amdppm`, `amdgpio2`, `amdpsp`, `amdsfhkmdf`, and AMD
/// GPIO/PSP/PPM/SFH entries whose `InfPath` on Windows may be renamed to `oem*.inf`).
pub fn find_newest_amd_chipset_driver_date(store: &dyn SystemStore) -> Option<String> {
    let mut newest: Option<NaiveDate> = None;
    for e in read_class_entries(store, SYSTEM_CLASS_PATH) {
        let inf = read_str(store, &e.path, "InfPath")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let desc = e.desc.to_ascii_lowercase();
        let prov = e.provider.as_deref().unwrap_or_default().to_ascii_lowercase();
        let is_amd_chipset_inf = AMD_CHIPSET_INFS.iter().any(|stem| inf.contains(stem))
            || (prov.contains("amd")
                && (desc.contains("amd ppm")
                    || desc.contains("amd gpio")
                    || desc.contains("amd psp")
                    || desc.contains("amd sensor fusion")
                    || desc.contains("amd sfh")
                    || desc.contains("amd smbus")
                    || desc.contains("amd pci")
                    || desc.contains("amd i2c")
                    || desc.contains("amd provisioning")));
        if !is_amd_chipset_inf {
            continue;
        }
        if let Some(date) = e.date_raw.as_deref().and_then(parse_driver_date) {
            newest = match newest {
                Some(cur) if cur >= date => Some(cur),
                _ => Some(date),
            };
        }
    }
    newest.map(iso)
}

/// Looks for "AMD Chipset Software" in both native and WOW6432Node Uninstall hives,
/// returning both the program metadata and its registry subkey path (below `HKLM`).
pub fn find_amd_chipset_software_with_path(
    store: &dyn SystemStore,
) -> Option<(InstalledProgram, String)> {
    let mut best: Option<(InstalledProgram, String)> = None;
    for base in UNINSTALL_PATHS {
        let Ok(subs) = store.list_subkeys(RegHive::Hklm, base) else {
            continue;
        };
        for sub in subs {
            let path = format!(r"{base}\{sub}");
            let Some(name) = read_str(store, &path, "DisplayName") else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if !(lower.contains("amd chipset software") || lower.starts_with("amd chipset")) {
                continue;
            }
            let cand = InstalledProgram {
                name,
                version: read_str(store, &path, "DisplayVersion"),
                install_date_raw: read_str(store, &path, "InstallDate"),
            };
            let replace = match &best {
                None => true,
                Some((cur, _)) => {
                    version_key(cand.version.as_deref()) > version_key(cur.version.as_deref())
                }
            };
            if replace {
                best = Some((cand, path));
            }
        }
    }
    best
}

/// Looks for "AMD Chipset Software" in both native and WOW6432Node Uninstall hives.
pub fn find_amd_chipset_software(store: &dyn SystemStore) -> Option<InstalledProgram> {
    find_amd_chipset_software_with_path(store).map(|(pkg, _)| pkg)
}

fn version_key(v: Option<&str>) -> Vec<u32> {
    v.map(|s| {
        s.split('.')
            .map(|p| p.trim().parse::<u32>().unwrap_or(0))
            .collect()
    })
    .unwrap_or_default()
}

/// Intel Management Engine Interface (MEI/HECI) driver — the dated Intel platform driver.
pub fn find_intel_mei_driver(store: &dyn SystemStore) -> Option<ClassDriverEntry> {
    read_class_entries(store, SYSTEM_CLASS_PATH).into_iter().find(|e| {
        let d = e.desc.to_ascii_lowercase();
        d.contains("management engine interface") || d.contains("(r) management engine")
    })
}

pub fn read_cpu_vendor(store: &dyn SystemStore, cpu_name: &str) -> CpuVendor {
    if let Some(id) = read_str(store, CPU0_PATH, "VendorIdentifier") {
        let l = id.to_ascii_lowercase();
        if l.contains("amd") {
            return CpuVendor::Amd;
        }
        if l.contains("intel") {
            return CpuVendor::Intel;
        }
    }
    let l = cpu_name.to_ascii_lowercase();
    if l.contains("amd") || l.contains("ryzen") {
        CpuVendor::Amd
    } else if l.contains("intel") {
        CpuVendor::Intel
    } else {
        CpuVendor::Unknown
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChipsetAudit {
    pub cpu_vendor: CpuVendor,
    pub cpu_name: String,
    pub driver_label: String,
    pub driver_version: Option<String>,
    pub driver_date: Option<String>,
    pub age_days: Option<i64>,
    pub installed: bool,
    pub status: HealthStatus,
    pub note: String,
    pub official_url: Option<String>,
    pub official_label: Option<String>,
    pub x3d: X3dGuard,
}

pub fn evaluate_chipset(
    cpu_vendor: CpuVendor,
    cpu_name: &str,
    topology_hint: &str,
    amd_pkg: Option<&InstalledProgram>,
    intel_mei: Option<&ClassDriverEntry>,
    svc: ServiceProbe,
    today: NaiveDate,
) -> ChipsetAudit {
    let x3d = evaluate_x3d_guard(cpu_name, topology_hint, svc);
    let mut audit = ChipsetAudit {
        cpu_vendor,
        cpu_name: cpu_name.to_string(),
        x3d,
        ..Default::default()
    };

    match cpu_vendor {
        CpuVendor::Amd => {
            audit.driver_label = "AMD Chipset Software".to_string();
            audit.official_url =
                Some("https://www.amd.com/en/support/download/drivers.html".to_string());
            audit.official_label = Some("AMD chipset drivers".to_string());
            match amd_pkg {
                Some(pkg) => {
                    audit.installed = true;
                    audit.driver_version = pkg.version.clone();
                    // `InstallDate` is the install day, not the release date → informational only.
                    audit.driver_date = pkg
                        .install_date_raw
                        .as_deref()
                        .and_then(parse_driver_date)
                        .map(iso);
                    audit.status = HealthStatus::Ok;
                    audit.note = if audit.driver_date.is_some() {
                        "AMD Chipset Software is installed (date shown is the install date)."
                    } else {
                        "AMD Chipset Software is installed."
                    }
                    .to_string();
                }
                None => {
                    audit.status = HealthStatus::Warning;
                    audit.note = "AMD Chipset Software not detected — it provides the Ryzen power plans, PPM and preferred-core drivers."
                        .to_string();
                }
            }
        }
        CpuVendor::Intel => {
            audit.driver_label = "Intel Management Engine (MEI)".to_string();
            audit.official_url = Some(
                "https://www.intel.com/content/www/us/en/download-center/home.html".to_string(),
            );
            audit.official_label = Some("Intel drivers".to_string());
            match intel_mei {
                Some(e) => {
                    audit.installed = true;
                    audit.driver_version = e.version.clone();
                    let date = e.date_raw.as_deref().and_then(parse_driver_date);
                    audit.driver_date = date.map(iso);
                    audit.age_days = date.map(|d| age_in_days(d, today));
                    audit.status = match audit.age_days {
                        Some(d) => classify_age(d, CHIPSET_AGING_DAYS, Some(CHIPSET_OUTDATED_DAYS)),
                        None => HealthStatus::Unknown,
                    };
                    audit.note = match audit.age_days {
                        Some(d) => format!("Intel MEI driver is {d} days old."),
                        None => "Intel MEI driver date unavailable.".to_string(),
                    };
                }
                None => {
                    audit.status = HealthStatus::Info;
                    audit.note = "Intel Management Engine Interface driver not detected.".to_string();
                }
            }
        }
        CpuVendor::Unknown => {
            audit.driver_label = "Chipset driver".to_string();
            audit.status = HealthStatus::NotApplicable;
            audit.note = "CPU vendor could not be determined.".to_string();
        }
    }
    audit.status = audit.status.worst(audit.x3d.status);
    audit
}

// ───────────────────────────── 3. BIOS & microcode ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MicrocodeInfo {
    pub present: bool,
    pub revision: Option<u32>,
    pub revision_hex: Option<String>,
    pub previous_revision: Option<u32>,
    pub previous_revision_hex: Option<String>,
    pub changed_since_previous: bool,
}

/// Decodes `CentralProcessor\0\Update Revision` (REG_BINARY).
///
/// Layouts: 8 bytes (`lo` dword + `hi` dword — Intel keeps the revision in the high dword, AMD in
/// the low dword; whichever is the only non-zero dword wins, otherwise the vendor decides) or
/// 4 bytes (single little-endian dword). Any other length / an all-zero value yields `None`.
pub fn decode_microcode_revision(bytes: &[u8], vendor: CpuVendor) -> Option<u32> {
    let rev = match bytes.len() {
        4 => u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
        8 => {
            let lo = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            let hi = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
            match (lo, hi) {
                (0, h) => h,
                (l, 0) => l,
                (l, h) => {
                    if vendor == CpuVendor::Amd {
                        l
                    } else {
                        h
                    }
                }
            }
        }
        _ => return None,
    };
    if rev == 0 {
        None
    } else {
        Some(rev)
    }
}

fn microcode_from_reg(v: RegValue, vendor: CpuVendor) -> Option<u32> {
    match v {
        RegValue::Binary(b) => decode_microcode_revision(&b, vendor),
        RegValue::Dword(d) if d != 0 => Some(d),
        RegValue::Qword(q) => decode_microcode_revision(&q.to_le_bytes(), vendor),
        _ => None,
    }
}

pub fn read_microcode(store: &dyn SystemStore, vendor: CpuVendor) -> MicrocodeInfo {
    let current = store
        .read_reg(RegHive::Hklm, CPU0_PATH, "Update Revision")
        .ok()
        .and_then(|v| microcode_from_reg(v, vendor));
    let previous = store
        .read_reg(RegHive::Hklm, CPU0_PATH, "Previous Update Revision")
        .ok()
        .and_then(|v| microcode_from_reg(v, vendor));
    MicrocodeInfo {
        present: current.is_some(),
        revision: current,
        revision_hex: current.map(|r| format!("0x{r:08X}")),
        previous_revision: previous,
        previous_revision_hex: previous.map(|r| format!("0x{r:08X}")),
        changed_since_previous: matches!((current, previous), (Some(c), Some(p)) if c != p),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupportLink {
    pub label: String,
    pub url: String,
    /// `true` when the link is a site-restricted web search rather than the vendor's own search page.
    pub is_fallback: bool,
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 3);
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Builds the 1-click motherboard support/BIOS search link.
///
/// MSI and Gigabyte expose stable first-party search URLs; for ASUS, ASRock and generic OEM boards
/// we use a Google search (restricted to the vendor's domain where known), which is the only
/// allowlisted generic fallback.
pub fn motherboard_support_link(manufacturer: Option<&str>, product: Option<&str>) -> Option<SupportLink> {
    let product = product.map(str::trim).filter(|p| !p.is_empty());
    let maker = manufacturer.map(str::trim).filter(|m| !m.is_empty());
    if product.is_none() && maker.is_none() {
        return None;
    }
    let maker_lower = maker.unwrap_or("").to_ascii_lowercase();
    let term = product.unwrap_or_else(|| maker.unwrap_or(""));

    if maker_lower.contains("micro-star") || maker_lower.contains("msi") {
        if let Some(p) = product {
            return Some(SupportLink {
                label: "MSI support search".to_string(),
                url: format!("https://www.msi.com/search/{}", percent_encode(p)),
                is_fallback: false,
            });
        }
    }
    if maker_lower.contains("gigabyte") || maker_lower.contains("aorus") {
        if let Some(p) = product {
            return Some(SupportLink {
                label: "Gigabyte support search".to_string(),
                url: format!("https://www.gigabyte.com/Search?kw={}", percent_encode(p)),
                is_fallback: false,
            });
        }
    }

    let (site, label) = if maker_lower.contains("asus") {
        (Some("asus.com"), "ASUS BIOS search")
    } else if maker_lower.contains("asrock") {
        (Some("asrock.com"), "ASRock BIOS search")
    } else {
        (None, "Motherboard BIOS search")
    };
    let mut query = if product.is_some() && site.is_none() {
        format!("{} {}", maker.unwrap_or(""), term)
    } else {
        term.to_string()
    };
    query.push_str(" BIOS update support");
    if let Some(site) = site {
        query.push_str(&format!(" site:{site}"));
    }
    Some(SupportLink {
        label: label.to_string(),
        url: format!("https://www.google.com/search?q={}", percent_encode(query.trim())),
        is_fallback: true,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BiosAudit {
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub bios_version: Option<String>,
    pub bios_date_raw: Option<String>,
    pub bios_date: Option<String>,
    pub age_days: Option<i64>,
    pub status: HealthStatus,
    pub note: String,
    pub microcode: MicrocodeInfo,
    pub support: Option<SupportLink>,
}

pub fn evaluate_bios(store: &dyn SystemStore, cpu_vendor: CpuVendor, today: NaiveDate) -> BiosAudit {
    let board = read_motherboard_info(store);
    let date = board.bios_date.as_deref().and_then(parse_driver_date);
    let age = date.map(|d| age_in_days(d, today));
    let status = match age {
        Some(d) => classify_age(d, BIOS_AGING_DAYS, None),
        None => HealthStatus::Unknown,
    };
    let note = match (status, age) {
        (HealthStatus::Ok, Some(d)) => format!("BIOS is {d} days old — within the 18-month window."),
        (HealthStatus::Aging, Some(d)) => format!(
            "BIOS is {d} days old (> {BIOS_AGING_DAYS}) — check the vendor page for AGESA/microcode updates."
        ),
        _ => "BIOS release date unavailable.".to_string(),
    };
    BiosAudit {
        support: motherboard_support_link(board.manufacturer.as_deref(), board.product.as_deref()),
        manufacturer: board.manufacturer,
        product: board.product,
        bios_version: board.bios_version,
        bios_date_raw: board.bios_date,
        bios_date: date.map(iso),
        age_days: age,
        status,
        note,
        microcode: read_microcode(store, cpu_vendor),
    }
}

// ───────────────────────────── 4. NIC & audio drivers ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverRow {
    pub id: String,
    pub name: String,
    pub provider: Option<String>,
    pub version: Option<String>,
    pub date: Option<String>,
    pub age_days: Option<i64>,
    pub status: HealthStatus,
    pub note: String,
}

fn is_microsoft_provider(provider: Option<&str>) -> bool {
    provider
        .map(|p| p.to_ascii_lowercase().contains("microsoft"))
        .unwrap_or(false)
}

/// Realtek (`10EC`) / Intel (`8086`) 2.5 GbE or Wi-Fi hardware that should never rely on the
/// generic Windows inbox driver.
pub fn is_generic_inbox_on_target_nic(provider: Option<&str>, name: &str, matching_id: &str) -> bool {
    if !is_microsoft_provider(provider) {
        return false;
    }
    let ven = extract_ven_id(matching_id);
    let realtek_or_intel = matches!(ven, Some(0x10EC) | Some(0x8086));
    let lower = name.to_ascii_lowercase();
    let wanted = [
        "2.5g", "2.5 g", "i225", "i226", "8125", "8126", "8156", "8157", "wi-fi", "wifi", "wireless",
        "802.11", " ax2", " be2", "8852", "8922",
    ];
    realtek_or_intel && wanted.iter().any(|w| lower.contains(w))
}

fn is_virtual_adapter_name(lower: &str) -> bool {
    [
        "virtual", "miniport", "tap-", "tap ", "vpn", "hyper-v", "vmware", "virtualbox", "loopback",
        "wireguard", "tunnel", "bluetooth", "vethernet", "npcap", "pseudo",
    ]
    .iter()
    .any(|k| lower.contains(k))
}

fn evaluate_nic_entry(e: &ClassDriverEntry, today: NaiveDate) -> DriverRow {
    let date = e.date_raw.as_deref().and_then(parse_driver_date);
    let age = date.map(|d| age_in_days(d, today));
    let inbox = is_microsoft_provider(e.provider.as_deref());
    let (status, note) = if is_generic_inbox_on_target_nic(e.provider.as_deref(), &e.desc, &e.matching_id) {
        (
            HealthStatus::Warning,
            "Generic Microsoft inbox driver on a Realtek/Intel 2.5GbE or Wi-Fi adapter — install the vendor driver for full offload and latency features."
                .to_string(),
        )
    } else if inbox {
        (
            HealthStatus::Info,
            "Windows inbox driver (date reflects the OS build, not an outdated vendor driver).".to_string(),
        )
    } else {
        match age {
            Some(d) if d > NIC_AUDIO_ANCIENT_DAYS => (
                HealthStatus::Outdated,
                format!("Driver is {d} days old (> {NIC_AUDIO_ANCIENT_DAYS}) — check the adapter vendor for an update."),
            ),
            Some(d) => (HealthStatus::Ok, format!("Driver is {d} days old.")),
            None => (HealthStatus::Unknown, "Driver date unavailable.".to_string()),
        }
    };
    DriverRow {
        id: e.subkey.clone(),
        name: e.desc.clone(),
        provider: e.provider.clone(),
        version: e.version.clone(),
        date: date.map(iso),
        age_days: age,
        status,
        note,
    }
}

/// Physical NIC driver rows. `active_subkeys` (when `Some`) restricts the result to adapters whose
/// class instance (`0000`…) currently has link; pass `None` to list every physical adapter.
pub fn collect_nic_drivers(
    store: &dyn SystemStore,
    active_subkeys: Option<&[String]>,
    today: NaiveDate,
) -> Vec<DriverRow> {
    let mut rows = Vec::new();
    for e in read_class_entries(store, NET_CLASS_PATH) {
        let physical_flag = e.characteristics.map(|c| c & 0x04 != 0).unwrap_or(false);
        let comp = if e.component_id.is_empty() {
            e.matching_id.to_ascii_lowercase()
        } else {
            e.component_id.to_ascii_lowercase()
        };
        let bus_ok = comp.starts_with("pci\\") || comp.starts_with("usb\\");
        if !physical_flag || !bus_ok {
            continue;
        }
        let lower = e.desc.to_ascii_lowercase();
        if is_virtual_adapter_name(&lower) {
            continue;
        }
        if let Some(active) = active_subkeys {
            if !active.iter().any(|s| s == &e.subkey) {
                continue;
            }
        }
        rows.push(evaluate_nic_entry(&e, today));
    }
    rows
}

fn is_display_audio(e: &ClassDriverEntry) -> bool {
    let lower = e.desc.to_ascii_lowercase();
    let ven = extract_ven_id(&e.matching_id);
    lower.contains("display audio")
        || lower.contains("hdmi")
        || lower.contains("nvidia high definition")
        || lower.contains("amd high definition")
        || lower.contains("displayport")
        || (matches!(ven, Some(0x10DE) | Some(0x1002)) && lower.contains("high definition audio"))
}

fn evaluate_audio_entry(e: &ClassDriverEntry, today: NaiveDate) -> DriverRow {
    let date = e.date_raw.as_deref().and_then(parse_driver_date);
    let age = date.map(|d| age_in_days(d, today));
    let inbox = is_microsoft_provider(e.provider.as_deref());
    let (status, note) = if inbox {
        (
            HealthStatus::Info,
            "Windows inbox audio driver (date reflects the OS build, not an outdated vendor driver).".to_string(),
        )
    } else {
        match age {
            Some(d) if d > AUDIO_OLD_DAYS => (
                HealthStatus::Info,
                format!(
                    "Driver is {d} days old (> 4 years). Vendor USB headset and audio INFs rarely receive new driver dates once stable."
                ),
            ),
            Some(d) => (HealthStatus::Ok, format!("Driver is {d} days old.")),
            None => (HealthStatus::Unknown, "Driver date unavailable.".to_string()),
        }
    };
    DriverRow {
        id: e.subkey.clone(),
        name: e.desc.clone(),
        provider: e.provider.clone(),
        version: e.version.clone(),
        date: date.map(iso),
        age_days: age,
        status,
        note,
    }
}

/// Primary audio controller driver rows (HD Audio codecs, PCI controllers, USB audio) — display
/// (HDMI/DP) audio and virtual devices are excluded. Capped to 2 rows.
pub fn collect_audio_drivers(store: &dyn SystemStore, today: NaiveDate) -> Vec<DriverRow> {
    let mut rows: Vec<DriverRow> = Vec::new();
    for e in read_class_entries(store, MEDIA_CLASS_PATH) {
        let id = e.matching_id.to_ascii_lowercase();
        let hw_ok = id.starts_with("hdaudio\\func_01")
            || id.starts_with("usb\\vid_")
            || id.starts_with("pci\\ven_");
        if !hw_ok || is_display_audio(&e) {
            continue;
        }
        let row = evaluate_audio_entry(&e, today);
        if rows.iter().any(|r| r.name == row.name && r.version == row.version) {
            continue;
        }
        rows.push(row);
        if rows.len() >= 2 {
            break;
        }
    }
    rows
}

// ───────────────────────────── 5. Peripherals ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeripheralBrand {
    pub id: &'static str,
    pub brand: &'static str,
    pub tool: &'static str,
    pub tool_kind: &'static str,
    pub url: &'static str,
    pub note: &'static str,
}

/// Shared OEM controller/chip VIDs (Compx, Nordic Semiconductor, STMicroelectronics) used across
/// many unrelated mouse/keyboard brands. Never hard-map these VIDs to a single vendor; they
/// require a Tier-2 product/friendly-name keyword match.
pub const SHARED_OEM_VIDS: &[u16] = &[0x3554, 0x25A7, 0x1915, 0x0483];

const BRAND_ATK: PeripheralBrand = PeripheralBrand {
    id: "atk",
    brand: "ATK / VGN / VXE",
    tool: "ATK HUB Web",
    tool_kind: "Web configurator",
    url: "https://hub.atk.pro/",
    note: "Web driver & firmware for ATK, VGN, and VXE devices.",
};

const BRAND_HITSCAN: PeripheralBrand = PeripheralBrand {
    id: "hitscan",
    brand: "Hitscan",
    tool: "Hitscan Control",
    tool_kind: "Desktop software",
    url: "https://hitscan.com/pages/download",
    note: "Official Hitscan Control driver & firmware downloads.",
};

const BRAND_WOOTING: PeripheralBrand = PeripheralBrand {
    id: "wooting",
    brand: "Wooting",
    tool: "Wootility Web",
    tool_kind: "Web configurator",
    url: "https://wootility.io/",
    note: "Firmware updates are delivered inside Wootility.",
};

const BRAND_FINALMOUSE: PeripheralBrand = PeripheralBrand {
    id: "finalmouse",
    brand: "Finalmouse",
    tool: "XPanel Web",
    tool_kind: "Web configurator",
    url: "https://xpanel.finalmouse.com/",
    note: "XPanel handles configuration and firmware updates.",
};

const BRAND_LAMZU: PeripheralBrand = PeripheralBrand {
    id: "lamzu",
    brand: "Lamzu",
    tool: "Lamzu Aurora Web",
    tool_kind: "Web configurator",
    url: "https://www.lamzu.net/",
    note: "Official Lamzu Aurora WebHID configurator & firmware.",
};

const BRAND_PULSAR: PeripheralBrand = PeripheralBrand {
    id: "pulsar",
    brand: "Pulsar",
    tool: "Pulsar Bibimbap Web",
    tool_kind: "Web configurator",
    url: "https://bbb.pulsar.gg/",
    note: "Official Pulsar WebHID configurator & firmware updater.",
};

const BRAND_WLMOUSE: PeripheralBrand = PeripheralBrand {
    id: "wlmouse",
    brand: "WLmouse",
    tool: "WLmouse Web Hub",
    tool_kind: "Web configurator",
    url: "https://www.wlmouse.com/pages/web-hub",
    note: "Official WLmouse Web Hub configurator & firmware.",
};

const BRAND_NINJUTSO: PeripheralBrand = PeripheralBrand {
    id: "ninjutso",
    brand: "Ninjutso",
    tool: "NinjaForce Web",
    tool_kind: "Web configurator",
    url: "https://ninjaforce.co/",
    note: "Official Ninjutso NinjaForce WebHID configurator.",
};

const BRAND_SCYROX: PeripheralBrand = PeripheralBrand {
    id: "scyrox",
    brand: "Scyrox",
    tool: "Scyrox Web Hub",
    tool_kind: "Web configurator",
    url: "https://www.scyrox.net/",
    note: "Official Scyrox WebHID configurator & firmware.",
};

const BRAND_WAIZOWL: PeripheralBrand = PeripheralBrand {
    id: "waizowl",
    brand: "Waizowl",
    tool: "OwlNest Web",
    tool_kind: "Web configurator",
    url: "https://owlnest.waizowl.com/",
    note: "Official Waizowl OwlNest WebHID configurator.",
};

const BRAND_MCHOSE: PeripheralBrand = PeripheralBrand {
    id: "mchose",
    brand: "MCHOSE",
    tool: "MCHOSE M HUB",
    tool_kind: "Web configurator",
    url: "https://www.mchose.store/pages/mchose-hub",
    note: "Official MCHOSE M HUB web driver & firmware.",
};

const BRAND_KEYCHRON: PeripheralBrand = PeripheralBrand {
    id: "keychron",
    brand: "Keychron",
    tool: "Keychron Launcher",
    tool_kind: "Web configurator",
    url: "https://launcher.keychron.com/",
    note: "Official Keychron WebHID configurator & firmware.",
};

const BRAND_ENDGAMEGEAR: PeripheralBrand = PeripheralBrand {
    id: "endgamegear",
    brand: "Endgame Gear",
    tool: "Endgame Gear Downloads",
    tool_kind: "Firmware updater",
    url: "https://endgamegear.com/pages/downloads",
    note: "Standalone configurator & firmware updater downloads.",
};

const BRAND_RAZER: PeripheralBrand = PeripheralBrand {
    id: "razer",
    brand: "Razer",
    tool: "Razer Firmware Updater",
    tool_kind: "Firmware updater",
    url: "https://mysupport.razer.com/app/answers/detail/a_id/14044",
    note: "Official Razer firmware updater downloads.",
};

const BRAND_LOGITECH: PeripheralBrand = PeripheralBrand {
    id: "logitech",
    brand: "Logitech G",
    tool: "Logitech G HUB",
    tool_kind: "Desktop software",
    url: "https://support.logi.com/hc/articles/360025298133",
    note: "Firmware updates are delivered through Logitech G HUB.",
};

const BRAND_STEELSERIES: PeripheralBrand = PeripheralBrand {
    id: "steelseries",
    brand: "SteelSeries",
    tool: "SteelSeries GG",
    tool_kind: "Desktop software",
    url: "https://steelseries.com/gg/engine",
    note: "Firmware updates are delivered through SteelSeries GG Engine.",
};

const BRAND_CORSAIR: PeripheralBrand = PeripheralBrand {
    id: "corsair",
    brand: "Corsair",
    tool: "Corsair iCUE",
    tool_kind: "Desktop software",
    url: "https://www.corsair.com/us/en/s/downloads",
    note: "Official Corsair iCUE & firmware downloads.",
};

const BRAND_HYPERX: PeripheralBrand = PeripheralBrand {
    id: "hyperx",
    brand: "HyperX",
    tool: "HyperX NGENUITY",
    tool_kind: "Desktop software",
    url: "https://hyperx.com/pages/ngenuity",
    note: "Firmware updates are delivered through HyperX NGENUITY.",
};

/// Tier-1 exclusive vendor USB VIDs -> official driver/WebHID entry.
/// Shared OEM VIDs (`0x3554`, `0x25A7`, `0x1915`, `0x0483`) and HP's general VID (`0x03F0`)
/// are intentionally excluded here so they never mislabel unrelated devices.
pub const PERIPHERAL_BRANDS: &[(u16, PeripheralBrand)] = &[
    (0x373B, BRAND_ATK),
    (0x3770, BRAND_HITSCAN),
    (0x31E3, BRAND_WOOTING),
    (0x361D, BRAND_FINALMOUSE),
    (0x3710, BRAND_PULSAR),
    (0x3434, BRAND_KEYCHRON),
    (0x3367, BRAND_ENDGAMEGEAR),
    (0x1532, BRAND_RAZER),
    (0x046D, BRAND_LOGITECH),
    (0x1038, BRAND_STEELSERIES),
    (0x1B1C, BRAND_CORSAIR),
    (0x0951, BRAND_HYPERX),
];

/// Every supported peripheral brand entry (for auditing allowlist & zero-storefront invariants).
pub const ALL_PERIPHERAL_BRANDS: &[PeripheralBrand] = &[
    BRAND_ATK,
    BRAND_HITSCAN,
    BRAND_WOOTING,
    BRAND_FINALMOUSE,
    BRAND_LAMZU,
    BRAND_PULSAR,
    BRAND_WLMOUSE,
    BRAND_NINJUTSO,
    BRAND_SCYROX,
    BRAND_WAIZOWL,
    BRAND_MCHOSE,
    BRAND_KEYCHRON,
    BRAND_ENDGAMEGEAR,
    BRAND_RAZER,
    BRAND_LOGITECH,
    BRAND_STEELSERIES,
    BRAND_CORSAIR,
    BRAND_HYPERX,
];

/// Tier-1 lookup: maps only exclusive vendor VIDs (returns `None` for shared OEM VIDs).
pub fn lookup_peripheral_brand(vid: u16) -> Option<&'static PeripheralBrand> {
    if SHARED_OEM_VIDS.contains(&vid) {
        return None;
    }
    PERIPHERAL_BRANDS
        .iter()
        .find(|(v, _)| *v == vid)
        .map(|(_, b)| b)
}

fn is_word_sep(b: u8) -> bool {
    !b.is_ascii_alphanumeric()
}

/// Matches `needle` (lowercase ASCII) when bounded on both sides by start/end or non-alphanumeric.
fn has_exact_token(lower: &str, needle: &str) -> bool {
    let bytes = lower.as_bytes();
    let n = needle.len();
    let mut start = 0;
    while let Some(rel) = lower[start..].find(needle) {
        let idx = start + rel;
        let left_ok = idx == 0 || is_word_sep(bytes[idx - 1]);
        let right_ok = idx + n == bytes.len() || is_word_sep(bytes[idx + n]);
        if left_ok && right_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

/// Matches `needle` at the start of a word (preceded by start or non-alphanumeric).
fn has_prefix_token(lower: &str, needle: &str) -> bool {
    let bytes = lower.as_bytes();
    let mut start = 0;
    while let Some(rel) = lower[start..].find(needle) {
        let idx = start + rel;
        if idx == 0 || is_word_sep(bytes[idx - 1]) {
            return true;
        }
        start = idx + 1;
    }
    false
}

/// Matches short model tokens like `x2`, `x3`, `op1`, `xm1`, `xm2`: preceded by a word boundary
/// and not immediately followed by a digit (so `X2V2`/`OP1we`/`XM2w` match, but `X200`/`AX210` don't).
fn has_model_token(lower: &str, needle: &str) -> bool {
    let bytes = lower.as_bytes();
    let n = needle.len();
    let mut start = 0;
    while let Some(rel) = lower[start..].find(needle) {
        let idx = start + rel;
        let left_ok = idx == 0 || is_word_sep(bytes[idx - 1]);
        let right_ok = idx + n == bytes.len() || !bytes[idx + n].is_ascii_digit();
        if left_ok && right_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

/// Matches short brand codes like `atk`, `vxe`, `vgn`, `ulx`, `ogm`: preceded by a word boundary
/// and followed by end, separator, or digit (so `ATK68`, `ATK F1`, `VXE R1`, `OGM Pro` match).
fn has_code_token(lower: &str, needle: &str) -> bool {
    let bytes = lower.as_bytes();
    let n = needle.len();
    let mut start = 0;
    while let Some(rel) = lower[start..].find(needle) {
        let idx = start + rel;
        let left_ok = idx == 0 || is_word_sep(bytes[idx - 1]);
        let right_ok = idx + n == bytes.len()
            || is_word_sep(bytes[idx + n])
            || bytes[idx + n].is_ascii_digit();
        if left_ok && right_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

/// Tier-2 lookup: matches brand/product keywords from a USB friendly/product name.
pub fn lookup_peripheral_brand_by_name(product_name: &str) -> Option<&'static PeripheralBrand> {
    let lower = product_name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }

    // Check HyperX first so "HyperX Cloud" never matches Waizowl's "cloud".
    if has_prefix_token(&lower, "hyperx") {
        return Some(&BRAND_HYPERX);
    }
    if has_prefix_token(&lower, "hitscan") || has_prefix_token(&lower, "hyperlight") {
        return Some(&BRAND_HITSCAN);
    }
    if has_code_token(&lower, "atk")
        || has_code_token(&lower, "vxe")
        || has_code_token(&lower, "vgn")
    {
        return Some(&BRAND_ATK);
    }
    if has_prefix_token(&lower, "finalmouse")
        || has_prefix_token(&lower, "ultralightx")
        || has_code_token(&lower, "ulx")
        || has_prefix_token(&lower, "starlight")
    {
        return Some(&BRAND_FINALMOUSE);
    }
    if has_prefix_token(&lower, "lamzu")
        || has_prefix_token(&lower, "atlantis")
        || has_exact_token(&lower, "thorn")
        || has_exact_token(&lower, "maya")
        || has_exact_token(&lower, "paro")
    {
        return Some(&BRAND_LAMZU);
    }
    if has_prefix_token(&lower, "pulsar")
        || has_model_token(&lower, "x2")
        || has_prefix_token(&lower, "xlite")
        || has_model_token(&lower, "x3")
        || has_prefix_token(&lower, "crazy")
        || has_prefix_token(&lower, "tenz")
    {
        return Some(&BRAND_PULSAR);
    }
    if has_prefix_token(&lower, "wlmouse")
        || has_exact_token(&lower, "beast x")
        || has_exact_token(&lower, "sword x")
        || has_exact_token(&lower, "ying")
    {
        return Some(&BRAND_WLMOUSE);
    }
    if has_prefix_token(&lower, "ninjutso")
        || has_exact_token(&lower, "sora")
        || has_exact_token(&lower, "ten")
    {
        return Some(&BRAND_NINJUTSO);
    }
    if has_prefix_token(&lower, "scyrox") {
        return Some(&BRAND_SCYROX);
    }
    if has_prefix_token(&lower, "waizowl")
        || has_code_token(&lower, "ogm")
        || has_exact_token(&lower, "cloud")
    {
        return Some(&BRAND_WAIZOWL);
    }
    if has_prefix_token(&lower, "mchose") {
        return Some(&BRAND_MCHOSE);
    }
    if has_prefix_token(&lower, "keychron") {
        return Some(&BRAND_KEYCHRON);
    }
    if has_prefix_token(&lower, "endgame")
        || has_model_token(&lower, "op1")
        || has_model_token(&lower, "xm2")
        || has_model_token(&lower, "xm1")
    {
        return Some(&BRAND_ENDGAMEGEAR);
    }
    if has_prefix_token(&lower, "wooting") {
        return Some(&BRAND_WOOTING);
    }
    None
}

/// 2-tier peripheral brand resolution:
/// 1. Exclusive vendor VID (`lookup_peripheral_brand`).
/// 2. Product/friendly-name keyword match (`lookup_peripheral_brand_by_name`).
///
/// HP's shared VID `0x03F0` only resolves to HyperX when the name mentions HyperX.
/// Shared OEM chip VIDs (`0x3554`, `0x25A7`, `0x1915`, `0x0483`) never hard-map to a single
/// brand and return `None` when the device only reports a generic string like `"Wireless mouse"`.
pub fn resolve_peripheral_brand(
    vid: Option<u16>,
    product_name: &str,
) -> Option<&'static PeripheralBrand> {
    if let Some(v) = vid {
        if v == 0x03F0 {
            let lower = product_name.trim().to_ascii_lowercase();
            return if has_prefix_token(&lower, "hyperx") {
                Some(&BRAND_HYPERX)
            } else {
                None
            };
        }
        if let Some(brand) = lookup_peripheral_brand(v) {
            return Some(brand);
        }
    }
    lookup_peripheral_brand_by_name(product_name)
}

/// Parses `"046D:C08B"` into `(0x046D, 0xC08B)`.
pub fn parse_vid_pid(vid_pid: &str) -> Option<(u16, u16)> {
    let (v, p) = vid_pid.trim().split_once(':')?;
    if v.len() != 4 || p.len() != 4 {
        return None;
    }
    Some((
        u16::from_str_radix(v, 16).ok()?,
        u16::from_str_radix(p, 16).ok()?,
    ))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BcdFormat {
    pub display: Option<String>,
    pub meaningful: bool,
    pub note: String,
}

/// Formats a USB `bcdDevice` (`HIDD_ATTRIBUTES::VersionNumber`) as `major.minor` (BCD digits).
/// `0x0000`, `0x0100` and `0xFFFF` are treated as vendor placeholders (not meaningful).
pub fn format_bcd_device(raw: Option<u16>) -> BcdFormat {
    match raw {
        None => BcdFormat {
            display: None,
            meaningful: false,
            note: "bcdDevice could not be read (no HID handle available for this device).".to_string(),
        },
        Some(0x0000) | Some(0xFFFF) => BcdFormat {
            display: None,
            meaningful: false,
            note: "Device reports an empty bcdDevice — true firmware version lives in the vendor configurator."
                .to_string(),
        },
        Some(0x0100) => BcdFormat {
            display: Some("1.00".to_string()),
            meaningful: false,
            note: "Reports placeholder bcdDevice 0x0100 — this vendor keeps the true firmware version inside its configurator."
                .to_string(),
        },
        Some(v) => BcdFormat {
            display: Some(format!("{:X}.{:02X}", v >> 8, v & 0xFF)),
            meaningful: true,
            note: format!(
                "USB bcdDevice 0x{v:04X} from the device descriptor (hardware/firmware revision). Some vendors still report the full firmware version only in their configurator."
            ),
        },
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeripheralBrandInfo {
    pub id: String,
    pub brand: String,
    pub tool: String,
    pub tool_kind: String,
    pub url: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeripheralRow {
    pub kind: PeripheralKind,
    pub name: String,
    pub vid_pid: Option<String>,
    pub bcd_device_raw: Option<u16>,
    pub bcd_display: Option<String>,
    pub bcd_meaningful: bool,
    pub bcd_note: String,
    pub brand: Option<PeripheralBrandInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralInput {
    pub kind: PeripheralKind,
    pub name: String,
    pub vid_pid: Option<String>,
    pub bcd_device: Option<u16>,
}

pub fn build_peripheral_rows(inputs: Vec<PeripheralInput>) -> Vec<PeripheralRow> {
    let mut rows: Vec<PeripheralRow> = Vec::new();
    for input in inputs {
        if !matches!(input.kind, PeripheralKind::Mouse | PeripheralKind::Keyboard) {
            continue;
        }
        let key = input
            .vid_pid
            .clone()
            .unwrap_or_else(|| input.name.to_ascii_lowercase());
        if rows.iter().any(|r| {
            r.kind == input.kind
                && r.vid_pid
                    .clone()
                    .unwrap_or_else(|| r.name.to_ascii_lowercase())
                    == key
        }) {
            continue;
        }
        let vid = input
            .vid_pid
            .as_deref()
            .and_then(parse_vid_pid)
            .map(|(v, _)| v);
        let brand = resolve_peripheral_brand(vid, &input.name).map(|b| PeripheralBrandInfo {
            id: b.id.to_string(),
            brand: b.brand.to_string(),
            tool: b.tool.to_string(),
            tool_kind: b.tool_kind.to_string(),
            url: b.url.to_string(),
            note: b.note.to_string(),
        });
        let bcd = format_bcd_device(input.bcd_device);
        rows.push(PeripheralRow {
            kind: input.kind,
            name: input.name,
            vid_pid: input.vid_pid,
            bcd_device_raw: input.bcd_device,
            bcd_display: bcd.display,
            bcd_meaningful: bcd.meaningful,
            bcd_note: bcd.note,
            brand,
        });
    }
    rows.sort_by_key(|r| match r.kind {
        PeripheralKind::Mouse => 0,
        _ => 1,
    });
    rows
}

// ───────────────────────────── 6. GPU Driver Store bloat ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuPackageKind {
    Nvidia,
    Amd,
    Intel,
}

/// Classifies a `FileRepository` directory name (`nv_disp*.inf_*`, `u0*.inf_*`, `iigd_dch*.inf_*`).
pub fn classify_gpu_package_dir(dir_name: &str) -> Option<GpuPackageKind> {
    let lower = dir_name.to_ascii_lowercase();
    let (stem, _) = lower.split_once(".inf_")?;
    if stem.starts_with("nv_disp") {
        return Some(GpuPackageKind::Nvidia);
    }
    if stem.starts_with("iigd_dch") {
        return Some(GpuPackageKind::Intel);
    }
    if let Some(rest) = stem.strip_prefix("u0") {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
            return Some(GpuPackageKind::Amd);
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverStorePackage {
    pub dir_name: String,
    pub vendor: String,
    pub size_mb: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DriverStoreBloat {
    pub scanned: bool,
    pub package_count: usize,
    pub total_bytes: u64,
    pub total_mb: u64,
    pub packages: Vec<DriverStorePackage>,
    pub exceeds_threshold: bool,
    pub status: HealthStatus,
    pub note: String,
}

pub fn analyze_driver_store(entries: &[(String, u64)]) -> DriverStoreBloat {
    let mut packages = Vec::new();
    let mut total: u64 = 0;
    for (name, bytes) in entries {
        let Some(kind) = classify_gpu_package_dir(name) else {
            continue;
        };
        total = total.saturating_add(*bytes);
        packages.push(DriverStorePackage {
            dir_name: name.clone(),
            vendor: match kind {
                GpuPackageKind::Nvidia => "NVIDIA",
                GpuPackageKind::Amd => "AMD",
                GpuPackageKind::Intel => "Intel",
            }
            .to_string(),
            size_mb: bytes / (1024 * 1024),
        });
    }
    packages.sort_by(|a, b| b.size_mb.cmp(&a.size_mb).then(a.dir_name.cmp(&b.dir_name)));
    let count = packages.len();
    let total_mb = total / (1024 * 1024);
    let exceeds = count > DRIVER_STORE_MAX_PACKAGES;
    let is_outdated =
        count >= DRIVER_STORE_OUTDATED_PACKAGES || (count >= 2 && total > DRIVER_STORE_OUTDATED_BYTES);
    let (status, note) = if count == 0 {
        (
            HealthStatus::Info,
            "No GPU driver packages found in the DriverStore.".to_string(),
        )
    } else if count == 1 {
        (
            HealthStatus::Ok,
            "1 active GPU driver package — no stacked duplicates".to_string(),
        )
    } else if is_outdated {
        (
            HealthStatus::Outdated,
            format!(
                "{count} stacked GPU driver packages ({total_mb} MB) — remove old versions with DDU or DriverStoreExplorer."
            ),
        )
    } else {
        (
            HealthStatus::Aging,
            format!(
                "{count} stacked GPU driver packages ({total_mb} MB) — old versions can be removed safely with DDU or DriverStoreExplorer."
            ),
        )
    };
    DriverStoreBloat {
        scanned: true,
        package_count: count,
        total_bytes: total,
        total_mb,
        packages,
        exceeds_threshold: exceeds,
        status,
        note,
    }
}

// ───────────────────────────── Aggregate state ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DriversFirmwareState {
    pub scanned_at_utc: String,
    pub gpu: GpuDriverAudit,
    pub chipset: ChipsetAudit,
    pub bios: BiosAudit,
    pub network: Vec<DriverRow>,
    pub audio: Vec<DriverRow>,
    pub peripherals: Vec<PeripheralRow>,
    pub driver_store: DriverStoreBloat,
    pub attention_count: usize,
}

impl DriversFirmwareState {
    pub fn recount_attention(&mut self) {
        let mut n = 0;
        n += self.gpu.status.needs_attention() as usize;
        n += self.chipset.status.needs_attention() as usize;
        n += self.bios.status.needs_attention() as usize;
        n += self.network.iter().filter(|r| r.status.needs_attention()).count();
        n += self.audio.iter().filter(|r| r.status.needs_attention()).count();
        n += self.driver_store.status.needs_attention() as usize;
        self.attention_count = n;
    }
}

// ───────────────────────────── Safe external URL allowlist ─────────────────────────────

/// Official vendor domains the app may open (subdomains allowed, e.g. `www.nvidia.com`).
pub const ALLOWED_URL_DOMAINS: &[&str] = &[
    // GPU, chipset & motherboard vendors
    "nvidia.com",
    "amd.com",
    "intel.com",
    "asus.com",
    "msi.com",
    "gigabyte.com",
    "asrock.com",
    // Official gaming peripheral WebHID & driver/firmware domains
    "atk.pro",
    "hitscan.com",
    "wootility.io",
    "finalmouse.com",
    "lamzu.net",
    "pulsar.gg",
    "wlmouse.com",
    "ninjaforce.co",
    "scyrox.net",
    "waizowl.com",
    "mchose.store",
    "keychron.com",
    "endgamegear.com",
    "razer.com",
    "logi.com",
    "steelseries.com",
    "corsair.com",
    "hyperx.com",
];

/// Strictly validates an external URL before it is handed to `ShellExecuteW`.
///
/// Requirements: ASCII only, no whitespace/control/shell-meta characters, `https://` scheme, no
/// userinfo (`@`) and no explicit port, no path traversal segments (`..` / `%2e%2e`), a plain
/// `[a-z0-9.-]` host that equals an allowlisted domain or is a dot-delimited subdomain of one.
/// `google.com` is allowed ONLY for `/search` (generic OEM motherboard fallback). Returns the
/// normalised URL.
pub fn validate_external_url(raw: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err("URL is empty.".to_string());
    }
    if raw.len() > 2048 {
        return Err("URL is too long.".to_string());
    }
    if !raw.is_ascii()
        || raw.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '\\' | '"' | '<' | '>' | '^' | '`' | '{' | '}' | '|' | '\'')
        })
    {
        return Err("URL contains disallowed characters.".to_string());
    }
    let url = raw;
    let Some(scheme) = url.get(..8) else {
        return Err("Only https:// URLs are allowed.".to_string());
    };
    if !scheme.eq_ignore_ascii_case("https://") {
        return Err("Only https:// URLs are allowed.".to_string());
    }
    let rest = &url[8..];
    let auth_end = rest
        .find(['/', '?', '#'])
        .unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    let tail = &rest[auth_end..];
    if authority.is_empty() {
        return Err("URL has no host.".to_string());
    }
    if authority.contains('@') || authority.contains(':') {
        return Err("URLs with credentials or explicit ports are not allowed.".to_string());
    }
    let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
    let path_part = &tail[..path_end];
    let path_lower = path_part.to_ascii_lowercase();
    if path_lower.contains("%2e%2e")
        || path_lower.contains("%2f..")
        || path_lower.contains("..%2f")
        || path_part.split('/').any(|seg| seg == "..")
    {
        return Err("URL path traversal segments are not allowed.".to_string());
    }
    let host = authority.to_ascii_lowercase();
    if host.len() > 253
        || !host
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
        || host.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
        })
    {
        return Err("URL host is malformed.".to_string());
    }

    if host == "google.com" || host == "www.google.com" {
        let ok = tail == "/search" || tail.starts_with("/search?");
        if !ok {
            return Err("Only google.com/search is allowed.".to_string());
        }
    } else {
        let allowed = ALLOWED_URL_DOMAINS
            .iter()
            .any(|d| host == *d || host.ends_with(&format!(".{d}")));
        if !allowed {
            return Err(format!("Domain '{host}' is not an allowlisted official vendor domain."));
        }
    }
    Ok(format!("https://{host}{tail}"))
}

// ───────────────────────────── Tests ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MockSystemStore;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn parses_registry_and_smbios_date_formats_locale_independently() {
        assert_eq!(parse_driver_date("6-12-2025"), Some(d(2025, 6, 12)));
        assert_eq!(parse_driver_date("06/12/2025"), Some(d(2025, 6, 12)));
        assert_eq!(parse_driver_date("12/31/2024"), Some(d(2024, 12, 31)));
        // unambiguous day/month (DE/TR-style) when first field > 12 or dot-delimited
        assert_eq!(parse_driver_date("31.12.2024"), Some(d(2024, 12, 31)));
        assert_eq!(parse_driver_date("05.03.2025"), Some(d(2025, 3, 5)));
        assert_eq!(parse_driver_date("2024-03-15"), Some(d(2024, 3, 15)));
        assert_eq!(parse_driver_date("2024/03/15"), Some(d(2024, 3, 15)));
        assert_eq!(parse_driver_date("20240315"), Some(d(2024, 3, 15)));
        assert_eq!(parse_driver_date("20240315000000.000000+000"), Some(d(2024, 3, 15)));
        assert_eq!(parse_driver_date("03/15/24"), Some(d(2024, 3, 15)));
        assert_eq!(parse_driver_date("03/15/99"), Some(d(1999, 3, 15)));
        assert_eq!(parse_driver_date("2024-03-15T10:00:00"), Some(d(2024, 3, 15)));
        assert_eq!(parse_driver_date("  6-12-2025  "), Some(d(2025, 6, 12)));
        assert_eq!(parse_driver_date(""), None);
        assert_eq!(parse_driver_date("not a date"), None);
        assert_eq!(parse_driver_date("13/13/2024"), None);
        assert_eq!(parse_driver_date("02/30/2024"), None);
        assert_eq!(parse_driver_date("1-1-1970"), None);
    }

    #[test]
    fn age_thresholds_are_strictly_greater_than() {
        let today = d(2026, 12, 24);
        assert_eq!(classify_age(180, GPU_AGING_DAYS, Some(GPU_OUTDATED_DAYS)), HealthStatus::Ok);
        assert_eq!(classify_age(181, GPU_AGING_DAYS, Some(GPU_OUTDATED_DAYS)), HealthStatus::Aging);
        assert_eq!(classify_age(365, GPU_AGING_DAYS, Some(GPU_OUTDATED_DAYS)), HealthStatus::Aging);
        assert_eq!(classify_age(366, GPU_AGING_DAYS, Some(GPU_OUTDATED_DAYS)), HealthStatus::Outdated);
        assert_eq!(classify_age(540, BIOS_AGING_DAYS, None), HealthStatus::Ok);
        assert_eq!(classify_age(541, BIOS_AGING_DAYS, None), HealthStatus::Aging);
        assert_eq!(classify_age(5000, BIOS_AGING_DAYS, None), HealthStatus::Aging);
        // negative (future-dated) ages never alarm
        assert_eq!(classify_age(-30, GPU_AGING_DAYS, Some(GPU_OUTDATED_DAYS)), HealthStatus::Ok);
        assert_eq!(age_in_days(d(2026, 6, 27), today), 180);
    }

    fn seed_gpu(store: &MockSystemStore, sub: &str, name: &str, id: &str, ver: &str, date: &str) {
        let p = format!(r"{DISPLAY_CLASS_PATH}\{sub}");
        store.seed(RegHive::Hklm, &p, "DriverDesc", RegValue::String(name.into()));
        store.seed(RegHive::Hklm, &p, "MatchingDeviceId", RegValue::String(id.into()));
        store.seed(RegHive::Hklm, &p, "DriverVersion", RegValue::String(ver.into()));
        store.seed(RegHive::Hklm, &p, "DriverDate", RegValue::String(date.into()));
    }

    #[test]
    fn gpu_driver_audit_normalises_nvidia_and_flags_age() {
        let store = MockSystemStore::new();
        seed_gpu(&store, "0000", "NVIDIA GeForce RTX 5090", r"PCI\VEN_10DE&DEV_2B85", "32.0.15.6636", "11-12-2024");
        let adapter = detect_active_adapter(&store).expect("adapter");
        assert_eq!(adapter.vendor, GpuVendor::Nvidia);
        // 2024-11-12 → 2026-12-24 = 772 days
        let audit = evaluate_gpu_driver(Some(&adapter), d(2026, 12, 24));
        assert_eq!(audit.driver_version, "566.36");
        assert_eq!(audit.status, HealthStatus::Outdated);
        assert_eq!(audit.driver_date.as_deref(), Some("2024-11-12"));
        assert_eq!(audit.official_url.as_deref(), Some("https://www.nvidia.com/en-us/drivers/"));

        let aging = evaluate_gpu_driver(Some(&adapter), d(2025, 6, 1));
        assert_eq!(aging.status, HealthStatus::Aging);
        let fresh = evaluate_gpu_driver(Some(&adapter), d(2025, 1, 1));
        assert_eq!(fresh.status, HealthStatus::Ok);
    }

    #[test]
    fn amd_and_intel_driver_versions_stay_clean_strings() {
        let store = MockSystemStore::new();
        seed_gpu(&store, "0000", "AMD Radeon RX 7900 XTX", r"PCI\VEN_1002&DEV_744C", " 32.0.21021.1012 ", "9-3-2025");
        let a = detect_active_adapter(&store).unwrap();
        assert_eq!(a.vendor, GpuVendor::Amd);
        let audit = evaluate_gpu_driver(Some(&a), d(2025, 9, 10));
        assert_eq!(audit.driver_version, "32.0.21021.1012");
        assert_eq!(audit.status, HealthStatus::Ok);
        assert!(audit.official_url.unwrap().contains("amd.com"));

        let intel = MockSystemStore::new();
        seed_gpu(&intel, "0000", "Intel(R) Arc(TM) B580 Graphics", r"PCI\VEN_8086&DEV_E20B", "32.0.101.6078", "1-2-2025");
        let ia = detect_active_adapter(&intel).unwrap();
        assert_eq!(ia.vendor, GpuVendor::Intel);
        assert!(ia.is_discrete);
        assert!(evaluate_gpu_driver(Some(&ia), d(2025, 1, 10)).official_url.unwrap().contains("intel.com"));
    }

    #[test]
    fn discrete_gpu_wins_over_igpu_and_basic_display_is_ignored() {
        let store = MockSystemStore::new();
        seed_gpu(&store, "0000", "AMD Radeon(TM) Graphics", r"PCI\VEN_1002&DEV_164E", "32.0.12033.1030", "1-1-2025");
        seed_gpu(&store, "0001", "NVIDIA GeForce RTX 4080", r"PCI\VEN_10DE&DEV_2704", "32.0.15.6636", "1-1-2025");
        seed_gpu(&store, "0002", "Microsoft Basic Display Adapter", r"PCI\VEN_1414&DEV_008C", "10.0.1", "6-21-2006");
        let a = detect_active_adapter(&store).unwrap();
        assert_eq!(a.vendor, GpuVendor::Nvidia);

        let amd_only = MockSystemStore::new();
        seed_gpu(&amd_only, "0000", "AMD Radeon(TM) Graphics", r"PCI\VEN_1002&DEV_164E", "1.0", "1-1-2025");
        seed_gpu(&amd_only, "0001", "AMD Radeon RX 9070 XT", r"PCI\VEN_1002&DEV_7550", "1.0", "1-1-2025");
        let a = detect_active_adapter(&amd_only).unwrap();
        assert_eq!(a.subkey, "0001");
        assert!(a.is_discrete);

        // DE and TR localized Microsoft Basic Display Adapters with generic PCI VGA id are ignored
        let loc = MockSystemStore::new();
        seed_gpu(&loc, "0000", "Microsoft Basis-Anzeigetreiber", r"PCI\CC_0300", "10.0.1", "6-21-2006");
        seed_gpu(&loc, "0001", "Microsoft Temel Görüntü Bağdaştırıcısı", r"PCI\CC_0300", "10.0.1", "6-21-2006");
        assert!(detect_active_adapter(&loc).is_none());
    }

    #[test]
    fn microcode_revision_decodes_8_and_4_byte_layouts() {
        // Intel: revision in the high dword.
        let intel = [0, 0, 0, 0, 0x2C, 0x01, 0, 0];
        assert_eq!(decode_microcode_revision(&intel, CpuVendor::Intel), Some(0x12C));
        // AMD: revision in the low dword (0x0A601206).
        let amd = [0x06, 0x12, 0x60, 0x0A, 0, 0, 0, 0];
        assert_eq!(decode_microcode_revision(&amd, CpuVendor::Amd), Some(0x0A60_1206));
        // 4-byte layout
        assert_eq!(decode_microcode_revision(&[0x06, 0x12, 0x60, 0x0A], CpuVendor::Amd), Some(0x0A60_1206));
        // both dwords set → vendor decides
        let both = [0x01, 0, 0, 0, 0x02, 0, 0, 0];
        assert_eq!(decode_microcode_revision(&both, CpuVendor::Amd), Some(1));
        assert_eq!(decode_microcode_revision(&both, CpuVendor::Intel), Some(2));
        // unsafe/unknown shapes are rejected, never panic
        assert_eq!(decode_microcode_revision(&[], CpuVendor::Amd), None);
        assert_eq!(decode_microcode_revision(&[1, 2, 3], CpuVendor::Amd), None);
        assert_eq!(decode_microcode_revision(&[0; 8], CpuVendor::Intel), None);
        assert_eq!(decode_microcode_revision(&[1; 12], CpuVendor::Intel), None);
    }

    #[test]
    fn microcode_reads_current_and_previous_revision_from_registry() {
        let store = MockSystemStore::new();
        store.seed(RegHive::Hklm, CPU0_PATH, "Update Revision", RegValue::Binary(vec![0x06, 0x12, 0x60, 0x0A, 0, 0, 0, 0]));
        store.seed(RegHive::Hklm, CPU0_PATH, "Previous Update Revision", RegValue::Binary(vec![0x05, 0x12, 0x60, 0x0A]));
        let mc = read_microcode(&store, CpuVendor::Amd);
        assert!(mc.present);
        assert_eq!(mc.revision_hex.as_deref(), Some("0x0A601206"));
        assert_eq!(mc.previous_revision_hex.as_deref(), Some("0x0A601205"));
        assert!(mc.changed_since_previous);

        let empty = read_microcode(&MockSystemStore::new(), CpuVendor::Intel);
        assert!(!empty.present);
    }

    #[test]
    fn bios_audit_reads_registry_and_flags_after_540_days() {
        let store = MockSystemStore::new();
        let p = r"HARDWARE\DESCRIPTION\System\BIOS";
        store.seed(RegHive::Hklm, p, "BaseBoardManufacturer", RegValue::String("Micro-Star International Co., Ltd.".into()));
        store.seed(RegHive::Hklm, p, "BaseBoardProduct", RegValue::String("MAG X870 TOMAHAWK WIFI (MS-7E51)".into()));
        store.seed(RegHive::Hklm, p, "BIOSVersion", RegValue::String("1.A40".into()));
        store.seed(RegHive::Hklm, p, "BIOSReleaseDate", RegValue::String("03/15/2025".into()));
        let ok = evaluate_bios(&store, CpuVendor::Amd, d(2025, 12, 1));
        assert_eq!(ok.status, HealthStatus::Ok);
        assert_eq!(ok.bios_date.as_deref(), Some("2025-03-15"));
        let aging = evaluate_bios(&store, CpuVendor::Amd, d(2026, 12, 24));
        assert_eq!(aging.status, HealthStatus::Aging);
        let link = aging.support.expect("support link");
        assert!(!link.is_fallback);
        assert!(link.url.starts_with("https://www.msi.com/search/MAG%20X870"));
        assert!(validate_external_url(&link.url).is_ok());
    }

    #[test]
    fn motherboard_support_links_always_pass_the_allowlist() {
        let cases = [
            (Some("ASUSTeK COMPUTER INC."), Some("ROG STRIX X670E-E GAMING WIFI")),
            (Some("Gigabyte Technology Co., Ltd."), Some("B650 AORUS ELITE AX")),
            (Some("ASRock"), Some("B650M Pro RS")),
            (Some("Micro-Star International Co., Ltd."), Some("PRO Z790-P")),
            (Some("Dell Inc."), Some("0X8DXD")),
            (None, Some("Unknown Board")),
            (Some("Lenovo"), None),
        ];
        for (maker, product) in cases {
            let link = motherboard_support_link(maker, product).expect("link");
            assert!(
                validate_external_url(&link.url).is_ok(),
                "{maker:?}/{product:?} -> {}",
                link.url
            );
        }
        let asus = motherboard_support_link(Some("ASUSTeK COMPUTER INC."), Some("PRIME B650M-A")).unwrap();
        assert!(asus.is_fallback && asus.url.contains("site%3Aasus.com"));
        assert!(motherboard_support_link(None, None).is_none());
    }

    #[test]
    fn x3d_guard_warns_only_on_dual_ccd_without_running_service() {
        let missing = ServiceProbe { installed: false, running: false };
        let stopped = ServiceProbe { installed: true, running: false };
        let running = ServiceProbe { installed: true, running: true };

        let g = evaluate_x3d_guard("AMD Ryzen 9 7950X3D 16-Core Processor", DUAL_CCD_X3D_HINT, missing);
        assert!(g.dual_ccd && g.service_required);
        assert_eq!(g.status, HealthStatus::Warning);
        assert_eq!(g.label, "Missing");

        let g = evaluate_x3d_guard("AMD Ryzen 9 9950X3D 16-Core Processor", DUAL_CCD_X3D_HINT, stopped);
        assert_eq!(g.status, HealthStatus::Warning);
        assert_eq!(g.label, "Installed · Stopped");

        let g = evaluate_x3d_guard("AMD Ryzen 9 9900X3D 12-Core Processor", DUAL_CCD_X3D_HINT, running);
        assert_eq!(g.status, HealthStatus::Ok);
        assert!(g.service_running);

        // Single-CCD X3D: never an alarm, even with the service absent.
        for cpu in ["AMD Ryzen 7 9800X3D 8-Core Processor", "AMD Ryzen 7 7800X3D 8-Core Processor", "AMD Ryzen 5 5600X3D"] {
            let g = evaluate_x3d_guard(cpu, "single_ccd_or_uniform", missing);
            assert_eq!(g.status, HealthStatus::Ok, "{cpu}");
            assert_eq!(g.label, "Single-CCD · Not required");
            assert!(!g.service_required && !g.dual_ccd);
        }

        // Non-X3D CPUs are simply not applicable.
        let g = evaluate_x3d_guard("AMD Ryzen 9 7950X 16-Core Processor", "single_ccd_or_uniform", missing);
        assert_eq!(g.status, HealthStatus::NotApplicable);
        assert!(!g.is_x3d);
    }

    #[test]
    fn chipset_audit_combines_amd_package_and_x3d_guard() {
        let pkg = InstalledProgram {
            name: "AMD Chipset Software".into(),
            version: Some("7.06.02.123".into()),
            install_date_raw: Some("20251002".into()),
        };
        let a = evaluate_chipset(
            CpuVendor::Amd,
            "AMD Ryzen 9 9950X3D 16-Core Processor",
            DUAL_CCD_X3D_HINT,
            Some(&pkg),
            None,
            ServiceProbe::default(),
            d(2026, 1, 1),
        );
        assert_eq!(a.driver_version.as_deref(), Some("7.06.02.123"));
        assert_eq!(a.status, HealthStatus::Warning, "dual-CCD without service must surface");

        let a = evaluate_chipset(
            CpuVendor::Amd,
            "AMD Ryzen 7 9800X3D 8-Core Processor",
            "single_ccd_or_uniform",
            Some(&pkg),
            None,
            ServiceProbe::default(),
            d(2026, 1, 1),
        );
        assert_eq!(a.status, HealthStatus::Ok);
        assert_eq!(a.x3d.label, "Single-CCD · Not required");

        let missing = evaluate_chipset(CpuVendor::Amd, "AMD Ryzen 5 7600", "single_ccd_or_uniform", None, None, ServiceProbe::default(), d(2026, 1, 1));
        assert_eq!(missing.status, HealthStatus::Warning);

        // Tooltip wording matches whether a date is actually rendered on the card.
        assert!(a.driver_date.is_some());
        assert!(a.note.contains("(date shown is the install date)"));

        let no_date_pkg = InstalledProgram {
            name: "AMD Chipset Software".into(),
            version: Some("8.08.12.551".into()),
            install_date_raw: None,
        };
        let no_date = evaluate_chipset(
            CpuVendor::Amd,
            "AMD Ryzen 7 9800X3D 8-Core Processor",
            "single_ccd_or_uniform",
            Some(&no_date_pkg),
            None,
            ServiceProbe::default(),
            d(2026, 12, 24),
        );
        assert!(no_date.driver_date.is_none());
        assert_eq!(no_date.note, "AMD Chipset Software is installed.");
        assert!(!no_date.note.contains("date shown"));

        let bad_date_pkg = InstalledProgram {
            name: "AMD Chipset Software".into(),
            version: Some("8.08.12.551".into()),
            install_date_raw: Some("invalid".into()),
        };
        let bad_date = evaluate_chipset(
            CpuVendor::Amd,
            "AMD Ryzen 7 9800X3D 8-Core Processor",
            "single_ccd_or_uniform",
            Some(&bad_date_pkg),
            None,
            ServiceProbe::default(),
            d(2026, 12, 24),
        );
        assert!(bad_date.driver_date.is_none());
        assert_eq!(bad_date.note, "AMD Chipset Software is installed.");
    }

    #[test]
    fn filetime_and_amd_chipset_inf_date_fallbacks_work() {
        // 2026-07-23 00:00:00 UTC in FILETIME 100-ns ticks since 1601-01-01
        let unix_secs = chrono::NaiveDate::from_ymd_opt(2026, 7, 23)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp() as u64;
        let ticks = (unix_secs + 11_644_473_600) * 10_000_000;
        assert_eq!(filetime_to_iso_date(ticks).as_deref(), Some("2026-07-23"));
        assert_eq!(filetime_to_iso_date(0), None);
        assert_eq!(filetime_to_iso_date(10_000_000), None); // year 1601

        let store = MockSystemStore::new();
        let seed_sys = |sub: &str, desc: &str, prov: &str, inf: &str, date: &str| {
            let p = format!(r"{SYSTEM_CLASS_PATH}\{sub}");
            store.seed(RegHive::Hklm, &p, "DriverDesc", RegValue::String(desc.into()));
            store.seed(RegHive::Hklm, &p, "ProviderName", RegValue::String(prov.into()));
            store.seed(RegHive::Hklm, &p, "InfPath", RegValue::String(inf.into()));
            store.seed(RegHive::Hklm, &p, "DriverDate", RegValue::String(date.into()));
        };
        seed_sys("0001", "AMD GPIO Controller", "Advanced Micro Devices, Inc.", "oem4.inf", "3-22-2026");
        seed_sys("0002", "AMD PSP Device", "AMD", "amdpsp.inf", "7-23-2026");
        seed_sys("0003", "Unrelated System Device", "Microsoft", "machine.inf", "12-01-2026");
        assert_eq!(find_newest_amd_chipset_driver_date(&store).as_deref(), Some("2026-07-23"));
        assert_eq!(find_newest_amd_chipset_driver_date(&MockSystemStore::new()), None);
    }

    #[test]
    fn amd_chipset_software_is_found_in_both_uninstall_hives() {
        let store = MockSystemStore::new();
        let native = format!(r"{}\{{ABC}}", UNINSTALL_PATHS[0]);
        let wow = format!(r"{}\AMD_Chipset_Drivers", UNINSTALL_PATHS[1]);
        store.seed(RegHive::Hklm, &native, "DisplayName", RegValue::String("Microsoft Edge".into()));
        store.seed(RegHive::Hklm, &wow, "DisplayName", RegValue::String("AMD Chipset Software".into()));
        store.seed(RegHive::Hklm, &wow, "DisplayVersion", RegValue::String("6.10.17.152".into()));
        let pkg = find_amd_chipset_software(&store).expect("pkg");
        assert_eq!(pkg.version.as_deref(), Some("6.10.17.152"));
        assert!(find_amd_chipset_software(&MockSystemStore::new()).is_none());
    }

    #[test]
    fn nic_audit_flags_generic_inbox_and_ancient_vendor_drivers() {
        let store = MockSystemStore::new();
        let seed = |sub: &str, desc: &str, id: &str, provider: &str, ver: &str, date: &str| {
            let p = format!(r"{NET_CLASS_PATH}\{sub}");
            store.seed(RegHive::Hklm, &p, "DriverDesc", RegValue::String(desc.into()));
            store.seed(RegHive::Hklm, &p, "MatchingDeviceId", RegValue::String(id.into()));
            store.seed(RegHive::Hklm, &p, "ComponentId", RegValue::String(id.into()));
            store.seed(RegHive::Hklm, &p, "ProviderName", RegValue::String(provider.into()));
            store.seed(RegHive::Hklm, &p, "DriverVersion", RegValue::String(ver.into()));
            store.seed(RegHive::Hklm, &p, "DriverDate", RegValue::String(date.into()));
            store.seed(RegHive::Hklm, &p, "Characteristics", RegValue::Dword(0x84));
        };
        seed("0000", "Realtek Gaming 2.5GbE Family Controller", r"PCI\VEN_10EC&DEV_8125", "Microsoft", "10.0.26100.1", "6-21-2006");
        seed("0001", "Intel(R) Ethernet Connection (7) I219-V", r"PCI\VEN_8086&DEV_15BC", "Intel", "12.19.2.45", "3-1-2020");
        seed("0002", "Intel(R) Wi-Fi 6E AX211 160MHz", r"PCI\VEN_8086&DEV_7A70", "Intel", "23.60.1.2", "9-1-2026");
        seed("0003", "Hyper-V Virtual Ethernet Adapter", r"ROOT\VMS_MP", "Microsoft", "10.0.1", "6-21-2006");
        // not physical (Characteristics lacks NCF_PHYSICAL)
        let p = format!(r"{NET_CLASS_PATH}\0004");
        store.seed(RegHive::Hklm, &p, "DriverDesc", RegValue::String("WAN Miniport (IP)".into()));
        store.seed(RegHive::Hklm, &p, "Characteristics", RegValue::Dword(0x1));

        let rows = collect_nic_drivers(&store, None, d(2026, 12, 24));
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].status, HealthStatus::Warning, "generic inbox on Realtek 2.5GbE");
        assert_eq!(rows[1].status, HealthStatus::Outdated, "2020 vendor driver is > 730 days");
        assert_eq!(rows[2].status, HealthStatus::Ok);

        let only = collect_nic_drivers(&store, Some(&["0002".to_string()]), d(2026, 12, 24));
        assert_eq!(only.len(), 1);
        assert_eq!(only[0].id, "0002");

        assert!(is_generic_inbox_on_target_nic(Some("Microsoft"), "Intel(R) Wi-Fi 6 AX201 160MHz", r"PCI\VEN_8086&DEV_06F0"));
        assert!(!is_generic_inbox_on_target_nic(Some("Microsoft"), "Intel(R) Ethernet Connection I217-LM", r"PCI\VEN_8086&DEV_153A"));
        assert!(!is_generic_inbox_on_target_nic(Some("Realtek"), "Realtek Gaming 2.5GbE Family Controller", r"PCI\VEN_10EC&DEV_8125"));
    }

    #[test]
    fn audio_collector_skips_display_audio_and_inbox_date_false_alarms() {
        let store = MockSystemStore::new();
        let seed = |sub: &str, desc: &str, id: &str, provider: &str, date: &str| {
            let p = format!(r"{MEDIA_CLASS_PATH}\{sub}");
            store.seed(RegHive::Hklm, &p, "DriverDesc", RegValue::String(desc.into()));
            store.seed(RegHive::Hklm, &p, "MatchingDeviceId", RegValue::String(id.into()));
            store.seed(RegHive::Hklm, &p, "ProviderName", RegValue::String(provider.into()));
            store.seed(RegHive::Hklm, &p, "DriverVersion", RegValue::String("1.0".into()));
            store.seed(RegHive::Hklm, &p, "DriverDate", RegValue::String(date.into()));
        };
        seed("0000", "NVIDIA High Definition Audio", r"HDAUDIO\FUNC_01&VEN_10DE&DEV_009C", "NVIDIA", "1-1-2026");
        seed("0001", "Logitech PRO X Gaming Headset", r"USB\VID_046D&PID_0AAA", "Logitech", "12-25-2022");
        seed("0002", "High Definition Audio Device", r"HDAUDIO\FUNC_01&VEN_8086&DEV_2812", "Microsoft", "6-21-2006");
        seed("0003", "Microsoft Streaming Service Proxy", r"ROOT\MSSTRMPROXY", "Microsoft", "6-21-2006");
        let rows = collect_audio_drivers(&store, d(2026, 12, 24));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "Logitech PRO X Gaming Headset");
        assert_eq!(rows[0].status, HealthStatus::Ok, "vendor audio <= 4 years (1460d) stays Ok");
        assert_eq!(rows[1].status, HealthStatus::Info, "inbox driver must not look outdated");

        // Boundary check: 1460 days (4y) stays Ok; 1461 days (>4y) becomes Info (never red Outdated)
        let ancient = MockSystemStore::new();
        let seed_a = |sub: &str, desc: &str, id: &str, provider: &str, date: &str| {
            let p = format!(r"{MEDIA_CLASS_PATH}\{sub}");
            ancient.seed(RegHive::Hklm, &p, "DriverDesc", RegValue::String(desc.into()));
            ancient.seed(RegHive::Hklm, &p, "MatchingDeviceId", RegValue::String(id.into()));
            ancient.seed(RegHive::Hklm, &p, "ProviderName", RegValue::String(provider.into()));
            ancient.seed(RegHive::Hklm, &p, "DriverVersion", RegValue::String("1.0".into()));
            ancient.seed(RegHive::Hklm, &p, "DriverDate", RegValue::String(date.into()));
        };
        // 2026-12-24 minus 1460 days = 2022-12-25; minus 1461 days = 2022-12-24
        seed_a("0000", "HyperX Cloud II", r"USB\VID_0951&PID_16A4", "HP Inc.", "12-25-2022");
        seed_a("0001", "Razer BlackShark V2 Pro", r"USB\VID_1532&PID_0528", "Razer Inc.", "12-24-2022");
        let aged_rows = collect_audio_drivers(&ancient, d(2026, 12, 24));
        assert_eq!(aged_rows.len(), 2);
        assert_eq!(aged_rows[0].status, HealthStatus::Ok);
        assert_eq!(aged_rows[1].status, HealthStatus::Info);
        assert!(!aged_rows[1].status.needs_attention());
    }

    #[test]
    fn peripheral_vid_maps_to_official_configurators() {
        let expect = [
            (0x373Bu16, "atk", "https://hub.atk.pro/"),
            (0x3770, "hitscan", "https://hitscan.com/pages/download"),
            (0x31E3, "wooting", "https://wootility.io/"),
            (0x361D, "finalmouse", "https://xpanel.finalmouse.com/"),
            (0x3710, "pulsar", "https://bbb.pulsar.gg/"),
            (0x3434, "keychron", "https://launcher.keychron.com/"),
            (0x3367, "endgamegear", "https://endgamegear.com/pages/downloads"),
            (0x1532, "razer", "https://mysupport.razer.com/app/answers/detail/a_id/14044"),
            (0x046D, "logitech", "https://support.logi.com/hc/articles/360025298133"),
            (0x1038, "steelseries", "https://steelseries.com/gg/engine"),
            (0x1B1C, "corsair", "https://www.corsair.com/us/en/s/downloads"),
            (0x0951, "hyperx", "https://hyperx.com/pages/ngenuity"),
        ];
        for (vid, id, url) in expect {
            let b = lookup_peripheral_brand(vid).unwrap_or_else(|| panic!("VID {vid:04X} unmapped"));
            assert_eq!(b.id, id);
            assert_eq!(b.url, url);
            assert!(validate_external_url(b.url).is_ok(), "{id} url must be allowlisted");
        }
        // Every registered brand URL passes the strict HTTPS allowlist and never points to atk.store
        for b in ALL_PERIPHERAL_BRANDS {
            assert!(validate_external_url(b.url).is_ok(), "{} url rejected", b.id);
            assert!(!b.url.contains("atk.store"), "storefront URL leaked in {}", b.id);
        }
        // ATK (0x373B) must NEVER mention Hitscan anywhere
        let atk = lookup_peripheral_brand(0x373B).unwrap();
        assert_eq!(atk.url, "https://hub.atk.pro/");
        assert_eq!(atk.tool, "ATK HUB Web");
        assert!(!atk.brand.to_ascii_lowercase().contains("hitscan"));
        assert!(!atk.note.to_ascii_lowercase().contains("hitscan"));
        assert!(!atk.tool.to_ascii_lowercase().contains("hitscan"));

        // Shared OEM chip VIDs must never hard-map in Tier 1
        for shared_vid in [0x3554u16, 0x25A7, 0x1915, 0x0483, 0x03F0, 0x1234] {
            assert!(
                lookup_peripheral_brand(shared_vid).is_none(),
                "VID 0x{shared_vid:04X} must not hard-map"
            );
        }
        assert_eq!(parse_vid_pid("31E3:1500"), Some((0x31E3, 0x1500)));
        assert_eq!(parse_vid_pid("31E3-1500"), None);
        assert_eq!(parse_vid_pid("31E:1500"), None);
    }

    #[test]
    fn two_tier_peripheral_matching_handles_shared_oem_vids_and_all_brands() {
        // Shared OEM VIDs with generic names must leave brand as None (zero mislabeling)
        for shared_vid in [0x3554u16, 0x25A7, 0x1915, 0x0483] {
            assert!(
                resolve_peripheral_brand(Some(shared_vid), "Wireless mouse").is_none(),
                "shared VID 0x{shared_vid:04X} with generic name must return None"
            );
            assert!(
                resolve_peripheral_brand(Some(shared_vid), "2.4G Wireless Receiver").is_none(),
                "shared VID 0x{shared_vid:04X} with generic dongle name must return None"
            );
        }

        // Shared OEM VID 0x3554 with real product name resolves cleanly via Tier 2
        let maya = resolve_peripheral_brand(Some(0x3554), "Lamzu Maya").expect("Lamzu Maya");
        assert_eq!(maya.id, "lamzu");
        assert_eq!(maya.url, "https://www.lamzu.net/");
        assert_eq!(maya.tool, "Lamzu Aurora Web");

        // Hitscan dedicated VID 0x3770 and name match
        let hs_vid = resolve_peripheral_brand(Some(0x3770), "Wireless mouse").expect("Hitscan VID");
        assert_eq!(hs_vid.id, "hitscan");
        assert_eq!(hs_vid.url, "https://hitscan.com/pages/download");
        let hs_name = resolve_peripheral_brand(Some(0x3554), "Hitscan Hyperlight").expect("Hitscan name");
        assert_eq!(hs_name.id, "hitscan");

        // ATK dedicated VID 0x373B and Tier-2 name match
        let atk_vid = resolve_peripheral_brand(Some(0x373B), "Wireless mouse 8k dongle-L").expect("ATK VID");
        assert_eq!(atk_vid.id, "atk");
        assert_eq!(atk_vid.url, "https://hub.atk.pro/");
        assert!(!atk_vid.brand.to_ascii_lowercase().contains("hitscan"));
        let vxe = resolve_peripheral_brand(Some(0x3554), "VXE R1 Pro Max").expect("VXE");
        assert_eq!(vxe.id, "atk");
        assert_eq!(vxe.url, "https://hub.atk.pro/");

        // HP 0x03F0 only resolves to HyperX when named HyperX
        assert!(resolve_peripheral_brand(Some(0x03F0), "HP 150 Wired Mouse").is_none());
        let hx = resolve_peripheral_brand(Some(0x03F0), "HyperX Pulsefire Haste 2").expect("HyperX");
        assert_eq!(hx.id, "hyperx");
        assert_eq!(hx.url, "https://hyperx.com/pages/ngenuity");
        // HyperX Cloud never collides with Waizowl's "cloud"
        assert_eq!(
            resolve_peripheral_brand(None, "HyperX Cloud Alpha").unwrap().id,
            "hyperx"
        );
        // "Tenkeyless" never collides with Ninjutso's "ten"
        assert!(resolve_peripheral_brand(None, "Generic Tenkeyless Keyboard").is_none());

        // Tier-2 coverage for every name-matched brand
        let tier2_cases = [
            ("Finalmouse UltralightX", "finalmouse", "https://xpanel.finalmouse.com/"),
            ("Starlight-12 Phantom", "finalmouse", "https://xpanel.finalmouse.com/"),
            ("Lamzu Atlantis Mini", "lamzu", "https://www.lamzu.net/"),
            ("Pulsar X2V2 Mini", "pulsar", "https://bbb.pulsar.gg/"),
            ("Pulsar Xlite V3", "pulsar", "https://bbb.pulsar.gg/"),
            ("WLmouse Beast X Max", "wlmouse", "https://www.wlmouse.com/pages/web-hub"),
            ("Ninjutso Sora V2", "ninjutso", "https://ninjaforce.co/"),
            ("Ninjutso Ten", "ninjutso", "https://ninjaforce.co/"),
            ("Scyrox V8 8K", "scyrox", "https://www.scyrox.net/"),
            ("Waizowl OGM Pro V2", "waizowl", "https://owlnest.waizowl.com/"),
            ("Waizowl Cloud", "waizowl", "https://owlnest.waizowl.com/"),
            ("MCHOSE A7 Ultra", "mchose", "https://www.mchose.store/pages/mchose-hub"),
            ("Keychron Q1 HE", "keychron", "https://launcher.keychron.com/"),
            ("Endgame Gear OP1 8k", "endgamegear", "https://endgamegear.com/pages/downloads"),
            ("XM2we Wireless", "endgamegear", "https://endgamegear.com/pages/downloads"),
        ];
        for (name, id, url) in tier2_cases {
            let b = resolve_peripheral_brand(Some(0x3554), name)
                .unwrap_or_else(|| panic!("expected Tier-2 match for '{name}'"));
            assert_eq!(b.id, id, "{name}");
            assert_eq!(b.url, url, "{name}");
        }
    }

    #[test]
    fn bcd_device_formats_meaningful_values_and_flags_placeholders() {
        let f = format_bcd_device(Some(0x0214));
        assert_eq!(f.display.as_deref(), Some("2.14"));
        assert!(f.meaningful);
        let f = format_bcd_device(Some(0x1103));
        assert_eq!(f.display.as_deref(), Some("11.03"));
        let ph = format_bcd_device(Some(0x0100));
        assert!(!ph.meaningful);
        assert!(ph.note.contains("placeholder"));
        assert!(ph.note.contains("configurator"));
        assert!(!format_bcd_device(Some(0)).meaningful);
        assert!(format_bcd_device(None).display.is_none());
    }

    #[test]
    fn peripheral_rows_dedupe_filter_and_attach_brand() {
        let rows = build_peripheral_rows(vec![
            PeripheralInput { kind: PeripheralKind::Keyboard, name: "Wooting 60HE".into(), vid_pid: Some("31E3:1310".into()), bcd_device: Some(0x0214) },
            PeripheralInput { kind: PeripheralKind::Mouse, name: "Logitech G Pro X Superlight".into(), vid_pid: Some("046D:C54D".into()), bcd_device: Some(0x0100) },
            PeripheralInput { kind: PeripheralKind::Mouse, name: "Logitech G Pro X Superlight".into(), vid_pid: Some("046D:C54D".into()), bcd_device: Some(0x0100) },
            PeripheralInput { kind: PeripheralKind::Mouse, name: "Wireless mouse 8k dongle-L".into(), vid_pid: Some("373B:10A6".into()), bcd_device: Some(0x0100) },
            PeripheralInput { kind: PeripheralKind::Mouse, name: "Wireless mouse".into(), vid_pid: Some("3554:F58A".into()), bcd_device: None },
            PeripheralInput { kind: PeripheralKind::Mouse, name: "Lamzu Maya".into(), vid_pid: Some("3554:F58B".into()), bcd_device: None },
            PeripheralInput { kind: PeripheralKind::Audio, name: "USB Headset".into(), vid_pid: Some("1234:0001".into()), bcd_device: None },
            PeripheralInput { kind: PeripheralKind::Mouse, name: "Generic Mouse".into(), vid_pid: None, bcd_device: None },
        ]);
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0].kind, PeripheralKind::Mouse, "mice sort first");
        assert_eq!(rows[0].brand.as_ref().unwrap().id, "logitech");
        assert!(!rows[0].bcd_meaningful);
        assert!(rows.iter().any(|r| r.brand.as_ref().map(|b| b.id == "wooting").unwrap_or(false) && r.bcd_display.as_deref() == Some("2.14")));
        // ATK 373B resolves to hub.atk.pro with zero Hitscan mention
        let atk_row = rows.iter().find(|r| r.vid_pid.as_deref() == Some("373B:10A6")).unwrap();
        let atk_brand = atk_row.brand.as_ref().unwrap();
        assert_eq!(atk_brand.id, "atk");
        assert_eq!(atk_brand.url, "https://hub.atk.pro/");
        assert!(!atk_brand.brand.to_ascii_lowercase().contains("hitscan"));
        // Shared OEM 3554 with generic name leaves brand as None
        let generic_oem = rows.iter().find(|r| r.vid_pid.as_deref() == Some("3554:F58A")).unwrap();
        assert!(generic_oem.brand.is_none());
        // Shared OEM 3554 with "Lamzu Maya" resolves to lamzu.net
        let maya_row = rows.iter().find(|r| r.vid_pid.as_deref() == Some("3554:F58B")).unwrap();
        assert_eq!(maya_row.brand.as_ref().unwrap().url, "https://www.lamzu.net/");
    }

    #[test]
    fn url_allowlist_accepts_official_domains_and_rejects_everything_else() {
        let ok = [
            "https://www.nvidia.com/en-us/drivers/",
            "https://www.amd.com/en/support/download/drivers.html",
            "https://www.intel.com/content/www/us/en/download-center/home.html",
            "https://www.asus.com/support/",
            "https://www.msi.com/search/X870",
            "https://www.gigabyte.com/Search?kw=B650",
            "https://www.asrock.com/",
            "https://hub.atk.pro/",
            "https://hitscan.com/pages/download",
            "https://wootility.io/",
            "https://xpanel.finalmouse.com/",
            "https://www.lamzu.net/",
            "https://bbb.pulsar.gg/",
            "https://www.wlmouse.com/pages/web-hub",
            "https://ninjaforce.co/",
            "https://www.scyrox.net/",
            "https://owlnest.waizowl.com/",
            "https://www.mchose.store/pages/mchose-hub",
            "https://launcher.keychron.com/",
            "https://endgamegear.com/pages/downloads",
            "https://mysupport.razer.com/app/answers/detail/a_id/14044",
            "https://support.logi.com/hc/articles/360025298133",
            "https://steelseries.com/gg/engine",
            "https://www.corsair.com/us/en/s/downloads",
            "https://hyperx.com/pages/ngenuity",
            "https://www.google.com/search?q=MS-7E51+BIOS",
            "https://google.com/search?q=x",
            "HTTPS://WWW.NVIDIA.COM/drivers",
        ];
        for u in ok {
            assert!(validate_external_url(u).is_ok(), "should accept {u}");
        }
        let bad = [
            "",
            "http://www.nvidia.com/",
            "http://hub.atk.pro/",
            "ftp://nvidia.com/",
            "file:///C:/Windows/System32/cmd.exe",
            "javascript:alert(1)",
            "//nvidia.com",
            "https://",
            "https://www.atk.store/",
            "https://hitscan.gg/",
            "https://lamzu.com/",
            "https://*.atk.pro/",
            "https://hub.atk.pro/../admin",
            "https://hub.atk.pro/%2e%2e/admin",
            "https://evilnvidia.com/",
            "https://nvidia.com.evil.com/",
            "https://nvidia.com@evil.com/",
            "https://www.nvidia.com:8443/",
            "https://www.nvidia.com\\@evil.com/",
            "https://notamd.com/",
            "https://www.google.com/",
            "https://www.google.com/maps",
            "https://www.google.com/searchx",
            "https://www.google.com/search/../url?q=https://evil.com",
            "https://www.google.com/search/sub",
            "https://www.google.com/search#frag",
            "https://mail.google.com/search",
            "https://evil.com/@nvidia.com",
            "https://evil.com?@nvidia.com",
            "https://evil.com#@nvidia.com",
            "https://a-.nvidia.com/",
            "https://foo.-bar.nvidia.com/",
            " https://www.nvidia.com/",
            "https://www.nvidia.com/\r\n",
            "\thttps://www.nvidia.com/",
            "https://www.nvidia.com/a b",
            "https://www.nvidia.com/\"&calc",
            "https://www.nvidia.com/\r\nHost: evil",
            "https://www.nvidia.com/\u{00e4}",
            "https://www.nvidia.com./",
            "https://-nvidia.com/",
            "https://xn--nvidia-9ya.com/",
            "cmd /C start https://www.nvidia.com/",
        ];
        for u in bad {
            assert!(validate_external_url(u).is_err(), "should reject {u:?}");
        }
        assert_eq!(
            validate_external_url("HTTPS://WWW.NVIDIA.COM/Drivers").unwrap(),
            "https://www.nvidia.com/Drivers"
        );
    }

    #[test]
    fn driver_store_bloat_counts_only_gpu_packages_and_applies_thresholds() {
        assert_eq!(classify_gpu_package_dir("nv_dispi.inf_amd64_abcdef"), Some(GpuPackageKind::Nvidia));
        assert_eq!(classify_gpu_package_dir("NV_DISP.INF_AMD64_1"), Some(GpuPackageKind::Nvidia));
        assert_eq!(classify_gpu_package_dir("u0412345.inf_amd64_aa"), Some(GpuPackageKind::Amd));
        assert_eq!(classify_gpu_package_dir("iigd_dch.inf_amd64_bb"), Some(GpuPackageKind::Intel));
        assert_eq!(classify_gpu_package_dir("u0.inf_amd64"), None);
        assert_eq!(classify_gpu_package_dir("u0abc.inf_amd64"), None);
        assert_eq!(classify_gpu_package_dir("usbhub3.inf_amd64_cc"), None);
        assert_eq!(classify_gpu_package_dir("nv_disp"), None);

        let mb = 1024 * 1024u64;
        // 0 packages -> Info
        let empty = analyze_driver_store(&[]);
        assert!(!empty.exceeds_threshold);
        assert_eq!(empty.status, HealthStatus::Info);

        // 1 large active package (~2.7 GB or even > 6 GB) -> always Ok with singular text
        let single_large = analyze_driver_store(&[
            ("nv_dispi.inf_amd64_a".into(), 2700 * mb),
            ("realtek.inf_amd64_c".into(), 9000 * mb),
        ]);
        assert_eq!(single_large.package_count, 1);
        assert!(!single_large.exceeds_threshold);
        assert_eq!(single_large.status, HealthStatus::Ok);
        assert_eq!(
            single_large.note,
            "1 active GPU driver package — no stacked duplicates"
        );

        let single_huge = analyze_driver_store(&[("u0123456.inf_amd64_a".into(), 7000 * mb)]);
        assert_eq!(single_huge.package_count, 1);
        assert!(!single_huge.exceeds_threshold);
        assert_eq!(single_huge.status, HealthStatus::Ok);

        // 2 packages (<= 6 GB) -> Aging with plural wording
        let two = analyze_driver_store(&[
            ("nv_dispi.inf_amd64_a".into(), 700 * mb),
            ("nv_dispig.inf_amd64_b".into(), 650 * mb),
            ("realtek.inf_amd64_c".into(), 9000 * mb),
        ]);
        assert_eq!(two.package_count, 2);
        assert!(two.exceeds_threshold);
        assert_eq!(two.status, HealthStatus::Aging);
        assert!(two.note.contains("2 stacked GPU driver packages"));

        // 3 packages (<= 6 GB) -> Aging
        let three = analyze_driver_store(&[
            ("nv_dispi.inf_amd64_a".into(), 100 * mb),
            ("nv_dispi.inf_amd64_b".into(), 100 * mb),
            ("nv_dispi.inf_amd64_c".into(), 100 * mb),
        ]);
        assert!(three.exceeds_threshold);
        assert_eq!(three.status, HealthStatus::Aging);
        assert_eq!(three.total_mb, 300);

        // 4 packages -> Outdated
        let four = analyze_driver_store(&[
            ("nv_dispi.inf_amd64_a".into(), 100 * mb),
            ("nv_dispi.inf_amd64_b".into(), 100 * mb),
            ("nv_dispi.inf_amd64_c".into(), 100 * mb),
            ("nv_dispi.inf_amd64_d".into(), 100 * mb),
        ]);
        assert!(four.exceeds_threshold);
        assert_eq!(four.status, HealthStatus::Outdated);

        // 2 packages at exactly 6 GB -> Aging; > 6 GB -> Outdated
        let two_exact_6gb = analyze_driver_store(&[
            ("nv_dispi.inf_amd64_a".into(), 3072 * mb),
            ("nv_dispi.inf_amd64_b".into(), 3072 * mb),
        ]);
        assert_eq!(two_exact_6gb.status, HealthStatus::Aging);

        let two_over_6gb = analyze_driver_store(&[
            ("nv_dispi.inf_amd64_a".into(), 3073 * mb),
            ("nv_dispi.inf_amd64_b".into(), 3072 * mb),
        ]);
        assert_eq!(two_over_6gb.status, HealthStatus::Outdated);
    }

    #[test]
    fn attention_count_tallies_aging_and_worse() {
        let mut st = DriversFirmwareState::default();
        st.gpu.status = HealthStatus::Outdated;
        st.bios.status = HealthStatus::Aging;
        st.chipset.status = HealthStatus::Ok;
        st.driver_store.status = HealthStatus::Info;
        st.network.push(DriverRow {
            id: "0000".into(),
            name: "x".into(),
            provider: None,
            version: None,
            date: None,
            age_days: None,
            status: HealthStatus::Warning,
            note: String::new(),
        });
        st.recount_attention();
        assert_eq!(st.attention_count, 3);
    }

    #[test]
    fn integrated_intel_arc_graphics_is_not_classified_as_discrete() {
        assert!(!is_discrete_adapter(GpuVendor::Intel, "Intel(R) Arc(TM) Graphics"));
        assert!(!is_discrete_adapter(GpuVendor::Intel, "Intel(R) Arc(TM) 140V GPU"));
        assert!(!is_discrete_adapter(GpuVendor::Intel, "Intel(R) Arc(TM) 130T GPU"));
        assert!(is_discrete_adapter(GpuVendor::Intel, "Intel(R) Arc(TM) A770 Graphics"));
        assert!(is_discrete_adapter(GpuVendor::Intel, "Intel(R) Arc(TM) B580 Graphics"));
        assert!(is_discrete_adapter(GpuVendor::Amd, "AMD Radeon RX 7900 XTX"));
        assert!(is_discrete_adapter(GpuVendor::Amd, "AMD Radeon W6800"));
        assert!(!is_discrete_adapter(GpuVendor::Amd, "AMD Radeon(TM) Graphics"));
    }
}
