use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum RegHive {
    Hklm,
    Hkcu,
    Hkcr,
    Hku,
}

impl RegHive {
    pub fn as_str(&self) -> &'static str {
        match self {
            RegHive::Hklm => "HKLM",
            RegHive::Hkcu => "HKCU",
            RegHive::Hkcr => "HKCR",
            RegHive::Hku => "HKU",
        }
    }
}

impl fmt::Display for RegHive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum RegValue {
    Dword(u32),
    Qword(u64),
    String(String),
    Binary(Vec<u8>),
    NotPresent,
}

impl RegValue {
    pub fn display_value(&self) -> String {
        match self {
            RegValue::Dword(v) => format!("DWORD(0x{v:08x} / {v})"),
            RegValue::Qword(v) => format!("QWORD(0x{v:016x} / {v})"),
            RegValue::String(s) => format!("REG_SZ(\"{s}\")"),
            RegValue::Binary(bytes) => {
                let hex: Vec<String> = bytes.iter().take(16).map(|b| format!("{b:02x}")).collect();
                if bytes.len() > 16 {
                    format!("BINARY({} bytes: {}...)", bytes.len(), hex.join(" "))
                } else {
                    format!("BINARY([{}])", hex.join(" "))
                }
            }
            RegValue::NotPresent => "<NOT_PRESENT>".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TweakAction {
    RegistrySet {
        hive: RegHive,
        path: String,
        name: String,
        value: RegValue,
    },
    RegistryDelete {
        hive: RegHive,
        path: String,
        name: String,
    },
    PowerCfg {
        scheme: String,
        subgroup: String,
        setting: String,
        value: String,
    },
    ServiceStartMode {
        name: String,
        start_mode: String,
    },
    NicParam {
        instance_id: String,
        param: String,
        value: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TweakDiffItem {
    pub tweak_label: String,
    pub hive: RegHive,
    pub path: String,
    pub value_name: String,
    pub target: String,
    pub current_display: String,
    pub proposed_display: String,
    pub requires_reboot: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyItemResult {
    pub tweak_label: String,
    pub target: String,
    pub status: String,
    pub expected: String,
    pub verified: String,
    pub ok: bool,
    pub requires_reboot: bool,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RevertOperation {
    RegistryRestore {
        hive: RegHive,
        path: String,
        name: String,
        previous: RegValue,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        created_keys: Vec<String>,
    },
    PowerCfgSetAc {
        scheme_guid: String,
        subgroup_guid: String,
        setting_guid: String,
        previous_value: Option<u32>,
    },
    PowerCfgActiveScheme {
        previous_scheme_guid: String,
    },
    PowerCfgRestore {
        scheme: String,
        subgroup: String,
        setting: String,
        previous_value: Option<String>,
    },
    ServiceStartModeRestore {
        name: String,
        previous_start_mode: Option<String>,
    },
    NicParamRestore {
        instance_id: String,
        param: String,
        previous_value: Option<String>,
    },
    ScheduledTaskState {
        task_path: String,
        previous_enabled: bool,
    },
    NvDrsBaseDword {
        setting_id: u32,
        previous_value: Option<u32>,
    },
    NvDrsAppDword {
        exe_name: String,
        profile_name: String,
        setting_id: u32,
        previous_value: Option<u32>,
    },
    DnsConfigRestore {
        interface_index: u32,
        interface_guid: String,
        adapter_name: String,
        previous_ipv4: Vec<String>,
        previous_ipv6: Vec<String>,
        previous_ipv4_dhcp: bool,
        previous_ipv6_dhcp: bool,
        #[serde(default)]
        previous_doh_template: Option<String>,
    },
}

impl RevertOperation {
    pub fn target_label(&self) -> String {
        match self {
            RevertOperation::RegistryRestore {
                hive, path, name, ..
            } => format!("{hive}\\{path}::{name}"),
            RevertOperation::PowerCfgSetAc {
                scheme_guid,
                subgroup_guid,
                setting_guid,
                ..
            } => format!("POWERCFG_AC::{scheme_guid}\\{subgroup_guid}\\{setting_guid}"),
            RevertOperation::PowerCfgActiveScheme {
                previous_scheme_guid,
            } => format!("POWERCFG_ACTIVE::{previous_scheme_guid}"),
            RevertOperation::PowerCfgRestore {
                scheme,
                subgroup,
                setting,
                ..
            } => format!("POWERCFG::{scheme}\\{subgroup}\\{setting}"),
            RevertOperation::ServiceStartModeRestore { name, .. } => format!("SERVICE::{name}"),
            RevertOperation::NicParamRestore {
                instance_id, param, ..
            } => format!("NIC::{instance_id}::{param}"),
            RevertOperation::ScheduledTaskState { task_path, .. } => {
                format!("TASK::{task_path}")
            }
            RevertOperation::NvDrsBaseDword { setting_id, .. } => {
                format!("NVDRS_BASE::0x{setting_id:08X}")
            }
            RevertOperation::NvDrsAppDword {
                exe_name,
                setting_id,
                ..
            } => format!("NVDRS_APP::{exe_name}::0x{setting_id:08X}"),
            RevertOperation::DnsConfigRestore {
                interface_index,
                adapter_name,
                ..
            } => format!("DNS::ifIndex={interface_index} ({adapter_name})"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotEntry {
    pub id: String,
    pub timestamp_utc: String,
    pub label: String,
    pub changes: Vec<RevertOperation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevertItemResult {
    pub target: String,
    pub status: String,
    pub expected: String,
    pub verified: String,
    pub ok: bool,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevertReport {
    pub snapshot_id: String,
    pub snapshot_label: String,
    pub total: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub all_verified: bool,
    pub results: Vec<RevertItemResult>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestorePointResult {
    pub ok: bool,
    pub description: String,
    pub message: String,
    pub throttled: bool,
    pub system_protection_disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CpuInfo {
    pub name: String,
    pub physical_cores: usize,
    pub logical_threads: usize,
    pub topology_hint: String,
    pub topology_label: String,
    /// Sorted ascending primary logical thread IDs for each physical core in the
    /// primary gaming domain (Group 0, P-cores only on hybrid CPUs, largest L3
    /// CCD on dual-CCD X3D CPUs, excluding the physical core containing CPU 0).
    #[serde(default)]
    pub primary_gaming_cores: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuInfo {
    pub name: String,
    pub driver_version: String,
    #[serde(default)]
    pub driver_short_version: Option<String>,
    pub driver_date: Option<String>,
    pub pnp_device_id: Option<String>,
    #[serde(default)]
    pub pcie_current_speed: Option<u32>,
    #[serde(default)]
    pub pcie_max_speed: Option<u32>,
    #[serde(default)]
    pub pcie_current_width: Option<u32>,
    #[serde(default)]
    pub pcie_max_width: Option<u32>,
    #[serde(default)]
    pub pcie_width_warning: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryInfo {
    pub total_gb: u64,
    pub speed_mts: Option<u32>,
    pub memory_type: Option<String>,
    pub stick_count: usize,
    pub stick_size_gb: Option<u64>,
    pub part_number: Option<String>,
    #[serde(default)]
    pub form_factor: Option<String>,
    #[serde(default)]
    pub is_mobile_platform: bool,
    #[serde(default)]
    pub xmp_warning: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MotherboardInfo {
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub bios_version: Option<String>,
    pub bios_date: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BiosCategory {
    Performance,
    OnboardHardware,
    Security,
    Manual,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BiosVerdict {
    Enable,
    Disable,
    DisableIfUnused,
    KeepOn,
    Optional,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BiosHealthStatus {
    Optimal,
    Attention,
    Info,
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiosSettingItem {
    pub id: String,
    pub name: String,
    pub category: BiosCategory,
    pub verdict: BiosVerdict,
    pub verdict_label: String,
    pub status: BiosHealthStatus,
    pub live_value: String,
    pub what_it_does: String,
    pub when_needed: String,
    pub bios_path: String,
    #[serde(default)]
    pub bios_search_hint: Option<String>,
    pub is_live_verified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiosAuditReport {
    pub motherboard_vendor: String,
    pub motherboard_model: String,
    pub bios_version: String,
    #[serde(default)]
    pub bios_search_hint: Option<String>,
    pub cpu_vendor: String,
    pub is_uefi: bool,
    pub is_laptop: bool,
    pub bitlocker_active_on_os: Option<bool>,
    pub live_items: Vec<BiosSettingItem>,
    pub manual_items: Vec<BiosSettingItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub primary: bool,
    #[serde(default)]
    pub max_refresh_hz: Option<u32>,
    #[serde(default)]
    pub refresh_trap: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimerResolutionInfo {
    pub coarsest_100ns: u32,
    pub finest_100ns: u32,
    pub current_100ns: u32,
    pub coarsest_ms: f64,
    pub finest_ms: f64,
    pub current_ms: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickStatusSnapshot {
    pub power_plan_name: String,
    pub game_mode_enabled: bool,
    pub game_dvr_off: bool,
    pub hags_enabled: bool,
    pub windowed_opt_enabled: bool,
    pub priority_separation_hex: String,
    pub memory_integrity_on: bool,
    pub gpu_irq_cpus: Vec<u32>,
    pub mouse_device_name: Option<String>,
    pub mouse_controller_bus: Option<String>,
    pub mouse_irq_cpus: Vec<u32>,
    pub keyboard_device_name: Option<String>,
    #[serde(default)]
    pub keyboard_controller_bus: Option<String>,
    #[serde(default)]
    pub keyboard_irq_cpus: Vec<u32>,
    #[serde(default)]
    pub msi_total_count: usize,
    #[serde(default)]
    pub msi_enabled_count: usize,
    #[serde(default)]
    pub msi_needed_count: usize,
    #[serde(default)]
    pub msi_undeclared_count: usize,
    #[serde(default)]
    pub active_dns_label: Option<String>,
    #[serde(default)]
    pub active_dns_servers: Vec<String>,
    #[serde(default)]
    pub active_dns_doh: bool,
    #[serde(default)]
    pub active_dns_dhcp: bool,
    pub core0_free: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NicInfo {
    pub name: String,
    pub pnp_device_id: String,
    pub interface_description: Option<String>,
    pub status: Option<String>,
    pub link_speed: Option<String>,
    #[serde(default)]
    pub driver_version: Option<String>,
    #[serde(default)]
    pub interface_guid: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AntiCheatInfo {
    pub id: String,
    pub name: String,
    pub service_name: String,
    pub running: bool,
    pub start_type: Option<String>,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VbsHvciStatus {
    pub vbs_enabled_reg: Option<bool>,
    pub hvci_enabled_reg: Option<bool>,
    pub vbs_running_cim: Option<bool>,
    pub hvci_running_cim: Option<bool>,
    pub status_label: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsInfo {
    pub product_name: String,
    pub display_version: String,
    pub build_number: u32,
    pub ubr: Option<u32>,
    pub edition: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemProfile {
    pub scan_timestamp_utc: String,
    pub is_admin: bool,
    pub cpu: CpuInfo,
    pub gpus: Vec<GpuInfo>,
    #[serde(default)]
    pub memory: MemoryInfo,
    #[serde(default)]
    pub motherboard: MotherboardInfo,
    #[serde(default)]
    pub displays: Vec<DisplayInfo>,
    pub active_nics: Vec<NicInfo>,
    pub windows: WindowsInfo,
    pub anti_cheats: Vec<AntiCheatInfo>,
    pub vbs_hvci: VbsHvciStatus,
    #[serde(default)]
    pub timer_resolution: Option<TimerResolutionInfo>,
    #[serde(default)]
    pub quick_status: QuickStatusSnapshot,
    pub scan_notes: Vec<String>,
}

/// Converts a WDDM NVIDIA driver version (e.g. `32.0.16.1692`) into the clean
/// GeForce marketing format (`616.92`). Returns `None` for non-NVIDIA adapters
/// or unrecognized version strings.
pub fn format_nvidia_driver_version(
    wddm_version: &str,
    pnp_device_id: Option<&str>,
    adapter_name: Option<&str>,
) -> Option<String> {
    let is_nvidia_pnp = pnp_device_id
        .map(|id| id.to_ascii_uppercase().contains("VEN_10DE"))
        .unwrap_or(false);
    let is_nvidia_name = adapter_name
        .map(|n| n.to_ascii_lowercase().contains("nvidia"))
        .unwrap_or(false);
    if !is_nvidia_pnp && !is_nvidia_name {
        return None;
    }

    let parts: Vec<&str> = wddm_version.trim().split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let third: u32 = parts[2].parse().ok()?;
    let fourth: u32 = parts[3].parse().ok()?;
    if fourth > 9999 {
        return None;
    }
    let last_third = third % 10;
    let fourth_padded = format!("{fourth:04}");
    Some(format!(
        "{last_third}{}.{}",
        &fourth_padded[..2],
        &fourth_padded[2..]
    ))
}

fn smbios_get_string(strings: &[&str], index: u8) -> Option<String> {
    if index == 0 {
        return None;
    }
    let s = strings.get((index - 1) as usize)?.trim();
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "not specified" | "unknown" | "none" | "n/a" | "to be filled by o.e.m." | "default string"
    ) {
        return None;
    }
    Some(s.to_string())
}

fn smbios_memory_type_label(code: u8) -> Option<&'static str> {
    match code {
        0x12 => Some("DDR"),
        0x13 | 0x14 => Some("DDR2"),
        0x18 => Some("DDR3"),
        0x1A => Some("DDR4"),
        0x1B => Some("LPDDR"),
        0x1C => Some("LPDDR2"),
        0x1D => Some("LPDDR3"),
        0x1E => Some("LPDDR4"),
        0x22 => Some("DDR5"),
        0x23 => Some("LPDDR5"),
        0x24 => Some("LPDDR5X"),
        _ => None,
    }
}

/// Filters common OEM SMBIOS/BIOS placeholder strings (`"To be filled by O.E.M."`,
/// `"Default string"`, etc.) so laptop/OEM hardware scanners fall back cleanly.
pub fn clean_oem_placeholder(val: Option<String>) -> Option<String> {
    let s = val?.trim().to_string();
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "to be filled by o.e.m."
            | "default string"
            | "not specified"
            | "unknown"
            | "none"
            | "n/a"
            | "system product name"
            | "system manufacturer"
    ) {
        return None;
    }
    Some(s)
}

/// Reads motherboard/BIOS metadata from `HKLM\HARDWARE\DESCRIPTION\System\BIOS`,
/// falling back to `SystemManufacturer`/`SystemProductName` when OEM placeholders appear.
pub fn read_motherboard_info(store: &dyn crate::store::SystemStore) -> MotherboardInfo {
    let path = r"HARDWARE\DESCRIPTION\System\BIOS";
    let read_str = |name: &str| match store.read_reg(RegHive::Hklm, path, name) {
        Ok(RegValue::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    };
    let manufacturer = clean_oem_placeholder(read_str("BaseBoardManufacturer"))
        .or_else(|| clean_oem_placeholder(read_str("SystemManufacturer")));
    let product = clean_oem_placeholder(read_str("BaseBoardProduct"))
        .or_else(|| clean_oem_placeholder(read_str("SystemProductName")));
    let bios_version = clean_oem_placeholder(read_str("BIOSVersion"));
    let bios_date = clean_oem_placeholder(read_str("BIOSReleaseDate"));
    MotherboardInfo {
        manufacturer,
        product,
        bios_version,
        bios_date,
    }
}

fn smbios_form_factor_label(code: u8) -> Option<&'static str> {
    match code {
        0x09 => Some("DIMM"),
        0x0D => Some("SODIMM"),
        0x0F => Some("FB-DIMM"),
        0x10 => Some("Die"),
        _ => None,
    }
}

/// Parses a raw Win32 `GetSystemFirmwareTable(RSMB)` buffer and extracts installed
/// SMBIOS Type 17 (Memory Device) DIMM summary details plus Type 3 mobile chassis hint.
pub fn parse_smbios_memory_table(raw: &[u8]) -> MemoryInfo {
    if raw.len() < 8 {
        return MemoryInfo::default();
    }
    let declared_len = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]) as usize;
    let table_end = raw.len().min(8usize.saturating_add(declared_len));
    let data = &raw[8..table_end];

    let mut pos = 0usize;
    let mut total_mb: u64 = 0;
    let mut stick_count: usize = 0;
    let mut first_stick_gb: Option<u64> = None;
    let mut uniform_stick_size = true;
    let mut speed_mts: Option<u32> = None;
    let mut memory_type: Option<String> = None;
    let mut part_number: Option<String> = None;
    let mut form_factor: Option<String> = None;
    let mut is_mobile_platform = false;

    while pos + 4 <= data.len() {
        let struct_type = data[pos];
        let struct_len = data[pos + 1] as usize;
        if struct_len < 4 || pos + struct_len > data.len() {
            break;
        }

        let formatted = &data[pos..pos + struct_len];

        // Locate double-null-terminated string table immediately following the struct.
        let str_start = pos + struct_len;
        let mut cursor = str_start;
        let mut strings: Vec<&str> = Vec::new();
        while cursor < data.len() {
            if data[cursor] == 0 {
                if cursor == str_start {
                    cursor += 1;
                    if cursor < data.len() && data[cursor] == 0 {
                        cursor += 1;
                    }
                    break;
                }
                cursor += 1;
                break;
            }
            let start = cursor;
            while cursor < data.len() && data[cursor] != 0 {
                cursor += 1;
            }
            if let Ok(s) = std::str::from_utf8(&data[start..cursor]) {
                strings.push(s);
            } else {
                strings.push("");
            }
            if cursor < data.len() {
                cursor += 1; // skip null terminator
            }
        }
        pos = cursor;

        if struct_type == 127 {
            break; // End-of-Table marker
        }
        // Type 3: System Enclosure / Chassis Type (offset 0x05, lower 7 bits).
        if struct_type == 3 && struct_len >= 6 {
            let chassis_type = formatted[0x05] & 0x7F;
            if matches!(chassis_type, 8 | 9 | 10 | 11 | 14 | 30 | 31 | 32) {
                is_mobile_platform = true;
            }
            continue;
        }
        if struct_type != 17 || struct_len < 0x15 {
            continue;
        }

        let size_raw = u16::from_le_bytes([formatted[0x0C], formatted[0x0D]]);
        if size_raw == 0 || size_raw == 0xFFFF {
            continue; // empty slot or unknown size
        }

        let size_mb: u64 = if size_raw == 0x7FFF {
            if struct_len >= 0x20 {
                let ext = u32::from_le_bytes([
                    formatted[0x1C],
                    formatted[0x1D],
                    formatted[0x1E],
                    formatted[0x1F],
                ]);
                (ext & 0x7FFF_FFFF) as u64
            } else {
                0
            }
        } else if (size_raw & 0x8000) != 0 {
            // Bit 15 set => value is in KB; convert to MB.
            ((size_raw & 0x7FFF) as u64) / 1024
        } else {
            size_raw as u64
        };

        if size_mb == 0 {
            continue;
        }

        stick_count += 1;
        total_mb = total_mb.saturating_add(size_mb);
        let this_gb = (size_mb + 512) / 1024;
        match first_stick_gb {
            None => first_stick_gb = Some(this_gb),
            Some(prev) if prev != this_gb => uniform_stick_size = false,
            _ => {}
        }

        if form_factor.is_none() && struct_len > 0x0E {
            if let Some(ff) = smbios_form_factor_label(formatted[0x0E]) {
                form_factor = Some(ff.to_string());
            }
        }

        if memory_type.is_none() && struct_len > 0x12 {
            if let Some(label) = smbios_memory_type_label(formatted[0x12]) {
                memory_type = Some(label.to_string());
            }
        }

        // Prefer Configured Memory Speed (offset 0x20, reflects XMP/EXPO) over Rated Speed (0x15).
        let configured_speed = if struct_len >= 0x22 {
            let s = u16::from_le_bytes([formatted[0x20], formatted[0x21]]) as u32;
            if s > 0 && s != 0xFFFF {
                Some(s)
            } else {
                None
            }
        } else {
            None
        };
        let rated_speed = if struct_len >= 0x17 {
            let s = u16::from_le_bytes([formatted[0x15], formatted[0x16]]) as u32;
            if s > 0 && s != 0xFFFF {
                Some(s)
            } else {
                None
            }
        } else {
            None
        };
        if speed_mts.is_none() {
            speed_mts = configured_speed.or(rated_speed);
        }

        if part_number.is_none() && struct_len > 0x1A {
            part_number = smbios_get_string(&strings, formatted[0x1A]);
        }
    }

    let xmp_warning = crate::audits::is_ram_xmp_warning(
        memory_type.as_deref(),
        speed_mts,
        is_mobile_platform,
        form_factor.as_deref(),
    );

    MemoryInfo {
        total_gb: if total_mb > 0 {
            (total_mb + 512) / 1024
        } else {
            0
        },
        speed_mts,
        memory_type,
        stick_count,
        stick_size_gb: if uniform_stick_size {
            first_stick_gb
        } else {
            None
        },
        part_number,
        form_factor,
        is_mobile_platform,
        xmp_warning,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_rsmb_with_dimms(dimms: &[(u16, u8, u16, u16, &str)]) -> Vec<u8> {
        let mut table = Vec::new();
        for &(size_mb, mem_type, rated_mts, cfg_mts, part) in dimms {
            let mut s = vec![0u8; 0x22];
            s[0] = 17; // Type 17 Memory Device
            s[1] = 0x22; // Length
            s[2] = 0x01;
            s[3] = 0x00;
            let sz_bytes = size_mb.to_le_bytes();
            s[0x0C] = sz_bytes[0];
            s[0x0D] = sz_bytes[1];
            s[0x12] = mem_type;
            let rated_b = rated_mts.to_le_bytes();
            s[0x15] = rated_b[0];
            s[0x16] = rated_b[1];
            s[0x1A] = 1; // string index 1 = part number
            let cfg_b = cfg_mts.to_le_bytes();
            s[0x20] = cfg_b[0];
            s[0x21] = cfg_b[1];
            table.extend_from_slice(&s);
            if part.is_empty() {
                table.push(0);
                table.push(0);
            } else {
                table.extend_from_slice(part.as_bytes());
                table.push(0);
                table.push(0);
            }
        }
        // End-of-table Type 127
        table.extend_from_slice(&[127, 4, 0, 0, 0, 0]);

        let mut out = Vec::with_capacity(8 + table.len());
        out.extend_from_slice(&[0, 3, 4, 0]);
        out.extend_from_slice(&(table.len() as u32).to_le_bytes());
        out.extend_from_slice(&table);
        out
    }

    #[test]
    fn formats_nvidia_wddm_versions_to_short_form() {
        assert_eq!(
            format_nvidia_driver_version(
                "32.0.16.1692",
                Some(r"PCI\VEN_10DE&DEV_2B85"),
                Some("NVIDIA GeForce RTX 5090")
            )
            .as_deref(),
            Some("616.92")
        );
        assert_eq!(
            format_nvidia_driver_version(
                "32.0.15.6636",
                Some(r"PCI\VEN_10DE&DEV_2702"),
                None
            )
            .as_deref(),
            Some("566.36")
        );
        assert_eq!(
            format_nvidia_driver_version(
                "32.0.15.1605",
                None,
                Some("NVIDIA GeForce RTX 4080")
            )
            .as_deref(),
            Some("516.05")
        );
        assert_eq!(
            format_nvidia_driver_version(
                "32.0.12011.1036",
                Some(r"PCI\VEN_1002&DEV_744C"),
                Some("AMD Radeon RX 7900 XTX")
            ),
            None
        );
    }

    #[test]
    fn parses_smbios_type_17_ddr5_dual_channel() {
        let raw = build_rsmb_with_dimms(&[
            (16384, 0x22, 4800, 6000, "KF560C30-16"),
            (0, 0x22, 0, 0, ""), // empty slot
            (16384, 0x22, 4800, 6000, "KF560C30-16"),
        ]);
        let mem = parse_smbios_memory_table(&raw);
        assert_eq!(mem.total_gb, 32);
        assert_eq!(mem.stick_count, 2);
        assert_eq!(mem.stick_size_gb, Some(16));
        assert_eq!(mem.memory_type.as_deref(), Some("DDR5"));
        assert_eq!(mem.speed_mts, Some(6000));
        assert_eq!(mem.part_number.as_deref(), Some("KF560C30-16"));
    }

    #[test]
    fn smbios_parser_handles_short_or_empty_buffer() {
        assert_eq!(parse_smbios_memory_table(&[]), MemoryInfo::default());
        assert_eq!(parse_smbios_memory_table(&[1, 2, 3]), MemoryInfo::default());
    }

    #[test]
    fn smbios_parser_handles_single_stick_lpddr5x_and_truncated_extended_size() {
        // Single soldered 16 GB LPDDR5X stick (type 0x24) with OEM placeholder part number
        let raw_single = build_rsmb_with_dimms(&[(16384, 0x24, 7500, 7500, "To Be Filled By O.E.M.")]);
        let mem = parse_smbios_memory_table(&raw_single);
        assert_eq!(mem.total_gb, 16);
        assert_eq!(mem.stick_count, 1);
        assert_eq!(mem.stick_size_gb, Some(16));
        assert_eq!(mem.memory_type.as_deref(), Some("LPDDR5X"));
        assert_eq!(mem.speed_mts, Some(7500));
        assert_eq!(mem.part_number, None);

        // Short Type 17 struct (length 0x17 < 0x20) with extended size sentinel 0x7FFF must NOT report 32GB or panic
        let mut short_struct = vec![0u8; 0x17];
        short_struct[0] = 17;
        short_struct[1] = 0x17;
        short_struct[0x0C] = 0xFF;
        short_struct[0x0D] = 0x7F; // 0x7FFF sentinel
        short_struct[0x12] = 0x22;
        short_struct.extend_from_slice(&[0, 0, 127, 4, 0, 0, 0, 0]);
        let mut buf = vec![0, 3, 4, 0];
        buf.extend_from_slice(&(short_struct.len() as u32).to_le_bytes());
        buf.extend_from_slice(&short_struct);
        let mem_short = parse_smbios_memory_table(&buf);
        assert_eq!(mem_short.total_gb, 0);
        assert_eq!(mem_short.stick_count, 0);
    }

    #[test]
    fn read_motherboard_info_falls_back_from_oem_placeholders_for_laptops() {
        let store = crate::store::MockSystemStore::new();
        let path = r"HARDWARE\DESCRIPTION\System\BIOS";
        store.seed(
            RegHive::Hklm,
            path,
            "BaseBoardManufacturer",
            RegValue::String("To Be Filled By O.E.M.".into()),
        );
        store.seed(
            RegHive::Hklm,
            path,
            "BaseBoardProduct",
            RegValue::String("Default string".into()),
        );
        store.seed(
            RegHive::Hklm,
            path,
            "SystemManufacturer",
            RegValue::String("LENOVO".into()),
        );
        store.seed(
            RegHive::Hklm,
            path,
            "SystemProductName",
            RegValue::String("Legion Pro 7 16IRX9H".into()),
        );
        store.seed(
            RegHive::Hklm,
            path,
            "BIOSVersion",
            RegValue::String("N2CN24WW".into()),
        );

        let mobo = read_motherboard_info(&store);
        assert_eq!(mobo.manufacturer.as_deref(), Some("LENOVO"));
        assert_eq!(mobo.product.as_deref(), Some("Legion Pro 7 16IRX9H"));
        assert_eq!(mobo.bios_version.as_deref(), Some("N2CN24WW"));
    }

    #[test]
    fn smbios_xmp_warning_flags_desktop_jedec_and_skips_laptop_chassis() {
        // Desktop DDR5 at 4800 MT/s => xmp_warning = true
        let desktop_jedec = build_rsmb_with_dimms(&[
            (16384, 0x22, 4800, 4800, "CMK32GX5M2B6000"),
            (16384, 0x22, 4800, 4800, "CMK32GX5M2B6000"),
        ]);
        let mem_desk = parse_smbios_memory_table(&desktop_jedec);
        assert!(!mem_desk.is_mobile_platform);
        assert!(mem_desk.xmp_warning);

        // Prepend SMBIOS Type 3 Notebook chassis (0x0A) before the same DDR5-4800 DIMMs => xmp_warning = false
        let mut laptop_table = vec![3, 0x09, 0x02, 0x00, 0x00, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x00];
        laptop_table.extend_from_slice(&desktop_jedec[8..]);
        let mut laptop_rsmb = vec![0, 3, 4, 0];
        laptop_rsmb.extend_from_slice(&(laptop_table.len() as u32).to_le_bytes());
        laptop_rsmb.extend_from_slice(&laptop_table);
        let mem_lap = parse_smbios_memory_table(&laptop_rsmb);
        assert!(mem_lap.is_mobile_platform);
        assert!(!mem_lap.xmp_warning);
    }
}
