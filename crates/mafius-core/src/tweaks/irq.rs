use crate::snapshot::{SnapshotError, SnapshotManager};
use crate::store::{StoreError, SystemStore};
use crate::types::{ApplyItemResult, RegHive, RegValue, TweakAction, TweakDiffItem};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;

pub const PCI_ENUM_ROOT: &str = r"SYSTEM\CurrentControlSet\Enum\PCI";
pub const MSI_SUBKEY: &str =
    r"Device Parameters\Interrupt Management\MessageSignaledInterruptProperties";
pub const AFFINITY_SUBKEY: &str = r"Device Parameters\Interrupt Management\Affinity Policy";

pub const MSI_SUPPORTED_VALUE: &str = "MSISupported";
pub const DEVICE_POLICY_VALUE: &str = "DevicePolicy";
pub const ASSIGNMENT_OVERRIDE_VALUE: &str = "AssignmentSetOverride";

pub const IRQ_POLICY_SPECIFIED_PROCESSORS: u32 = 4;
pub const MAX_KAFFINITY_THREADS: usize = 64;

const BLOCKED_CLASSES: &[&str] = &["scsiadapter", "hdc", "diskdrive"];
const BLOCKED_STORAGE_SERVICES: &[&str] = &[
    "stornvme",
    "storahci",
    "iastorv",
    "iastorac",
    "iastorvd",
    "iastoravc",
    "rcraid",
    "amd_sata",
    "nvraid",
    "spaceport",
    "vdrvroot",
    "volmgr",
    "pciide",
    "intelide",
    "atapi",
];
const BLOCKED_SYSTEM_SERVICES: &[&str] = &[
    "pci", "acpi", "msisadrv", "isapnp", "amdgpio2", "amdpsp",
];

const ALLOW_USB_SERVICES: &[&str] = &["usbxhci", "usbehci", "usbuhci", "usbohci"];
const ALLOW_AUDIO_SERVICES: &[&str] = &["hdaudbus", "intcazaudaddservice"];

const DISPLAY_CLASS_GUID: &str = "{4d36e968-e325-11ce-bfc1-08002be10318}";
const NET_CLASS_GUID: &str = "{4d36e972-e325-11ce-bfc1-08002be10318}";

#[derive(Debug)]
pub enum IrqError {
    Store(StoreError),
    Snapshot(SnapshotError),
    BlockedDevice(String),
    InvalidMask(String),
    InvalidDevice(String),
}

impl fmt::Display for IrqError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IrqError::Store(e) => write!(f, "{e}"),
            IrqError::Snapshot(e) => write!(f, "{e}"),
            IrqError::BlockedDevice(m) => write!(f, "Safety blocklist rejected device: {m}"),
            IrqError::InvalidMask(m) => write!(f, "Invalid interrupt affinity mask: {m}"),
            IrqError::InvalidDevice(m) => write!(f, "Invalid PCI device identifier: {m}"),
        }
    }
}

impl std::error::Error for IrqError {}

impl From<StoreError> for IrqError {
    fn from(value: StoreError) -> Self {
        IrqError::Store(value)
    }
}

impl From<SnapshotError> for IrqError {
    fn from(value: SnapshotError) -> Self {
        IrqError::Snapshot(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IrqCategory {
    Gpu,
    UsbXhci,
    Nic,
    Audio,
}

impl IrqCategory {
    pub fn as_label(&self) -> &'static str {
        match self {
            IrqCategory::Gpu => "GPU",
            IrqCategory::UsbXhci => "USB xHCI",
            IrqCategory::Nic => "NIC",
            IrqCategory::Audio => "Audio",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IrqAffinityMode {
    Default,
    Specified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeripheralKind {
    Mouse,
    Keyboard,
    Audio,
    Usb,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachedUsbDevice {
    pub kind: PeripheralKind,
    pub name: String,
    pub vid_pid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mi_index: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IrqDevice {
    pub instance_id: String,
    pub hardware_id: String,
    pub instance_subkey: String,
    pub reg_base_path: String,
    pub display_name: String,
    pub category: IrqCategory,
    pub service: String,
    pub class_name: String,
    pub class_guid: String,
    pub msi_supported_raw: Option<u32>,
    pub msi_enabled: bool,
    /// Hardware MSI/MSI-X capability. Defaults to "an `MSISupported` value exists";
    /// the Windows layer overrides it with the PCI property when available.
    pub msi_supported: bool,
    pub device_policy_raw: Option<u32>,
    pub affinity_mode: IrqAffinityMode,
    pub affinity_raw_bytes: Option<Vec<u8>>,
    pub affinity_mask: Option<u64>,
    pub affinity_cpus: Vec<u32>,
    pub attached_peripherals: Vec<AttachedUsbDevice>,
    pub controller_bus_type: Option<String>,
    pub pci_location: Option<String>,
    pub vid_pid: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IrqState {
    pub logical_threads: usize,
    pub physical_cores: usize,
    pub smt_enabled: bool,
    #[serde(default)]
    pub primary_gaming_cores: Vec<u32>,
    pub devices: Vec<IrqDevice>,
}

/// Physical core descriptor extracted from Win32 `GetLogicalProcessorInformationEx`
/// (`RelationProcessorCore`, restricted to Processor Group 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalCoreTopology {
    /// 64-bit Processor Group 0 affinity mask covering all SMT siblings of this physical core.
    pub mask: u64,
    /// Windows `EfficiencyClass` (higher value = higher-performance P-core on hybrid CPUs).
    pub efficiency_class: u8,
}

/// L3 cache domain descriptor extracted from Win32 `GetLogicalProcessorInformationEx`
/// (`RelationCache`, `Level == 3`, `CacheUnified | CacheData`, Group 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct L3CacheDomain {
    /// 64-bit Processor Group 0 affinity mask of threads sharing this L3 cache slice/CCD.
    pub mask: u64,
    /// L3 cache size in bytes (used to select the larger V-Cache CCD on asymmetric X3D CPUs).
    pub cache_size_bytes: u32,
}

/// Result of deterministic tail-downward IRQ pin planning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamingPinPlan {
    /// Maps exact device `instance_id` -> target logical CPU thread ID.
    pub pins: HashMap<String, u32>,
    pub notes: Vec<String>,
}

/// Pure selector that computes `primary_gaming_cores` from raw Group 0 Win32 topology data.
///
/// Guarantees:
/// - **Hybrid P+E Guard**: When multiple distinct `efficiency_class` values exist, keeps
///   ONLY cores with `efficiency_class == max_efficiency_class` (P-cores only).
/// - **Dual-CCD / Asymmetric X3D Guard**: When multiple distinct L3 cache domains exist,
///   selects the domain with the largest `cache_size_bytes` (tie-breaking by lowest thread
///   index, i.e. CCD0) and keeps ONLY cores fully inside that L3 domain.
/// - **Core 0 Exclusion**: Drops the physical core whose mask contains bit 0 (`CPU 0` and
///   its SMT sibling).
/// - Output is sorted ascending, deduplicated, and contains ONLY each core's primary logical
///   thread ID (`mask.trailing_zeros()`).
pub fn select_primary_gaming_cores(
    cores: &[PhysicalCoreTopology],
    l3_domains: &[L3CacheDomain],
) -> Vec<u32> {
    let mut eligible: Vec<PhysicalCoreTopology> =
        cores.iter().copied().filter(|c| c.mask != 0).collect();
    if eligible.is_empty() {
        return Vec::new();
    }

    // 1. Intel Hybrid / Heterogeneous P+E Guard (12th-14th Gen, Arrow Lake, Strix Point).
    let distinct_classes: BTreeSet<u8> = eligible.iter().map(|c| c.efficiency_class).collect();
    if distinct_classes.len() > 1 {
        if let Some(&max_class) = distinct_classes.iter().next_back() {
            eligible.retain(|c| c.efficiency_class == max_class);
        }
    }

    // 2. AMD Dual-CCD / Dual-CCD X3D Guard (largest L3 cache size wins; tie-break by lowest CPU).
    let mut unique_l3: std::collections::BTreeMap<u64, u32> = std::collections::BTreeMap::new();
    for dom in l3_domains {
        if dom.mask == 0 {
            continue;
        }
        unique_l3
            .entry(dom.mask)
            .and_modify(|sz| {
                if dom.cache_size_bytes > *sz {
                    *sz = dom.cache_size_bytes;
                }
            })
            .or_insert(dom.cache_size_bytes);
    }
    if unique_l3.len() > 1 {
        // Select among distinct L3 domains that contain at least one remaining eligible core,
        // preferring largest cache_size_bytes and tie-breaking by lowest thread index (CCD0).
        let candidate = unique_l3
            .iter()
            .filter(|(&mask, _)| eligible.iter().any(|c| (c.mask & mask) == c.mask))
            .max_by(|(mask_a, size_a), (mask_b, size_b)| {
                size_a
                    .cmp(size_b)
                    .then_with(|| mask_b.trailing_zeros().cmp(&mask_a.trailing_zeros()))
            });
        if let Some((&selected_mask, _)) = candidate {
            eligible.retain(|c| (c.mask & selected_mask) == c.mask);
        }
    }

    // 3. Exclude Core 0 completely (both CPU 0 and its SMT sibling).
    let mut threads: Vec<u32> = eligible
        .into_iter()
        .filter(|c| (c.mask & 1) == 0)
        .map(|c| c.mask.trailing_zeros())
        .filter(|&t| (t as usize) < MAX_KAFFINITY_THREADS)
        .collect();
    threads.sort_unstable();
    threads.dedup();
    threads
}

/// Pure deterministic fallback when Win32 `GetLogicalProcessorInformationEx` data is
/// unavailable (tests, preview mock, or WMI-only fallback).
pub fn fallback_primary_gaming_cores(
    physical_cores: usize,
    logical_threads: usize,
    topology_hint: &str,
) -> Vec<u32> {
    let logical = logical_threads.min(MAX_KAFFINITY_THREADS);
    if logical <= 1 || physical_cores == 0 {
        return Vec::new();
    }

    // Determine SMT from unclamped logical_threads so >64-thread CPUs (e.g. 64C/128T)
    // still step by 2 and never select CPU 1 (Core 0's SMT sibling) or sibling pairs.
    let smt = logical_threads > physical_cores;
    let step = if smt { 2 } else { 1 };
    let usable_cores = match topology_hint {
        "likely_dual_ccd_x3d" => physical_cores / 2,
        "hybrid_p_e" if smt => logical_threads.saturating_sub(physical_cores),
        // Without SMT or Win32 EfficiencyClass data we cannot distinguish P-cores from E-cores safely.
        "hybrid_p_e" => return Vec::new(),
        _ => physical_cores,
    };

    if usable_cores <= 1 {
        return Vec::new();
    }

    let mut threads: Vec<u32> = (1..usable_cores)
        .filter_map(|core_idx| core_idx.checked_mul(step))
        .filter(|&t| t > 0 && t < logical)
        .map(|t| t as u32)
        .collect();
    threads.sort_unstable();
    threads.dedup();
    threads
}

/// Deterministically assigns gaming interrupts from the **END (tail)** of
/// `primary_gaming_cores` downward, keeping Core 0 free and never placing two gaming
/// devices on SMT siblings of the same physical core:
/// - Mouse USB xHCI (or shared Mouse+KB xHCI): `cores[len - 1]`
/// - GPU: `cores[len - 2]` (or `cores[0]` when `len == 1`)
/// - Keyboard USB xHCI (only on a distinct `instance_id` from Mouse): `cores[len - 3]`
///   (or `cores[0]` when `len == 2` or `len == 1`)
pub fn plan_gaming_pins(
    devices: &[IrqDevice],
    primary_gaming_cores: &[u32],
) -> GamingPinPlan {
    let cores: Vec<u32> = primary_gaming_cores
        .iter()
        .copied()
        .filter(|&c| c > 0 && (c as usize) < MAX_KAFFINITY_THREADS)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let mut pins = HashMap::new();
    let mut notes = Vec::new();

    if cores.is_empty() {
        notes.push("No eligible non-zero primary gaming cores detected.".to_string());
        return GamingPinPlan { pins, notes };
    }

    let len = cores.len();
    let mouse_cpu = cores[len - 1];
    let gpu_cpu = if len >= 2 { cores[len - 2] } else { cores[0] };
    let kb_cpu = if len >= 3 { cores[len - 3] } else { cores[0] };

    let gpus: Vec<&IrqDevice> = devices
        .iter()
        .filter(|d| d.category == IrqCategory::Gpu)
        .collect();
    let usb: Vec<&IrqDevice> = devices
        .iter()
        .filter(|d| d.category == IrqCategory::UsbXhci)
        .collect();
    let mice: Vec<&IrqDevice> = usb
        .iter()
        .copied()
        .filter(|d| {
            d.attached_peripherals
                .iter()
                .any(|p| p.kind == PeripheralKind::Mouse)
        })
        .collect();
    let kbs: Vec<&IrqDevice> = usb
        .iter()
        .copied()
        .filter(|d| {
            d.attached_peripherals
                .iter()
                .any(|p| p.kind == PeripheralKind::Keyboard)
        })
        .collect();

    for d in &mice {
        pins.insert(d.instance_id.clone(), mouse_cpu);
    }
    for d in &gpus {
        pins.insert(d.instance_id.clone(), gpu_cpu);
    }
    for d in &kbs {
        if !pins.contains_key(&d.instance_id) {
            pins.insert(d.instance_id.clone(), kb_cpu);
        }
    }

    if mice.is_empty() {
        notes.push("No USB mouse detected.".to_string());
    }
    if kbs.iter().any(|kb| mice.iter().any(|m| m.instance_id == kb.instance_id)) {
        notes.push(
            "Mouse and keyboard share a USB controller, so they share a thread. Another USB port may separate them."
                .to_string(),
        );
    }

    GamingPinPlan { pins, notes }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IrqDeviceEdit {
    pub instance_id: String,
    pub msi_enabled: bool,
    pub affinity_mode: IrqAffinityMode,
    pub affinity_cpus: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyIrqTweaksResult {
    pub snapshot_id: Option<String>,
    pub snapshot_label: String,
    pub results: Vec<ApplyItemResult>,
    pub all_verified: bool,
    pub updated_state: IrqState,
    pub reboot_required: bool,
}

/// Strictly classifies a PCI device using the hard safety blocklist first,
/// followed by the narrow allowlist of tunable device classes.
///
/// Returns `Ok(category)` only when explicitly allowed, or `Err(reason)` when
/// blocked or outside the allowlist.
pub fn classify_pci_device(
    class_name: &str,
    class_guid: &str,
    service: &str,
) -> Result<IrqCategory, String> {
    let class_lc = class_name.trim().to_ascii_lowercase();
    let guid_lc = class_guid.trim().to_ascii_lowercase();
    let svc_lc = service.trim().to_ascii_lowercase();

    // 1. Hard safety blocklist: Storage / NVMe / SATA / RAID.
    if BLOCKED_CLASSES.contains(&class_lc.as_str()) {
        return Err(format!(
            "Storage class '{class_name}' is permanently locked for OS stability."
        ));
    }
    if BLOCKED_STORAGE_SERVICES.contains(&svc_lc.as_str()) {
        return Err(format!(
            "Storage service '{service}' is permanently locked for OS stability."
        ));
    }

    // 2. Hard safety blocklist: PCIe root bridges / chipset / system devices.
    // Explicit exception: HDAudBus is a PCI HD Audio controller even under Class=System.
    if BLOCKED_SYSTEM_SERVICES.contains(&svc_lc.as_str()) {
        return Err(format!(
            "Core system/PCIe service '{service}' is permanently locked."
        ));
    }
    if class_lc == "system" && svc_lc != "hdaudbus" {
        return Err(format!(
            "System class device (service '{service}') is permanently locked."
        ));
    }

    // 3. Narrow allowlist of editable device categories.
    if class_lc == "display" || guid_lc == DISPLAY_CLASS_GUID {
        return Ok(IrqCategory::Gpu);
    }
    if ALLOW_USB_SERVICES.contains(&svc_lc.as_str()) {
        return Ok(IrqCategory::UsbXhci);
    }
    if class_lc == "net" || guid_lc == NET_CLASS_GUID {
        return Ok(IrqCategory::Nic);
    }
    if class_lc == "media" || ALLOW_AUDIO_SERVICES.contains(&svc_lc.as_str()) {
        return Ok(IrqCategory::Audio);
    }

    Err(format!(
        "Device class '{class_name}' / service '{service}' is outside the editable IRQ allowlist."
    ))
}

/// Strips Windows INF localization prefixes like `@oem12.inf,%key%;NVIDIA GeForce RTX 4080`
/// and expands raw parenthetical USB xHCI metadata like `(AMD,3.10,1.10)` into readable names.
pub fn clean_device_name(raw: &str) -> String {
    let trimmed = raw.trim();
    let mut cleaned = trimmed.to_string();

    if cleaned.starts_with('@') || cleaned.contains("%;") {
        if let Some((_, rest)) = cleaned.rsplit_once(';') {
            let after = rest.trim();
            if !after.is_empty() {
                cleaned = after.to_string();
            }
        }
    }

    // Handle USB xHCI labels that collapse to parenthetical metadata like `(AMD,3.10,1.10)`.
    if cleaned.starts_with('(') && cleaned.ends_with(')') {
        let inner = cleaned[1..cleaned.len() - 1].trim();
        let parts: Vec<&str> = inner
            .split(',')
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .collect();
        if let Some(&vendor) = parts.first() {
            if parts.len() >= 2 && vendor.eq_ignore_ascii_case("amd") {
                let versions = parts[1..].join(" · ");
                return format!("AMD USB xHCI Controller ({versions})");
            }
            if parts.len() >= 2
                && (vendor.eq_ignore_ascii_case("intel")
                    || vendor.eq_ignore_ascii_case("asmedia")
                    || vendor.eq_ignore_ascii_case("renesas"))
            {
                let versions = parts[1..].join(" · ");
                return format!("{vendor} USB xHCI Controller ({versions})");
            }
            if vendor.eq_ignore_ascii_case("amd") {
                return format!("AMD USB xHCI Controller {cleaned}");
            }
        }
    }

    cleaned
}

/// Extracts `XXXX:YYYY` uppercase hex from a PnP string containing either
/// `VID_XXXX&PID_YYYY` (USB/HID) or `VEN_XXXX&DEV_YYYY` (PCI).
pub fn extract_vid_pid(id: &str) -> Option<String> {
    let bytes = id.as_bytes();
    for (v_key, p_key) in [(b"VID_" as &[u8], b"PID_" as &[u8]), (b"VEN_", b"DEV_")] {
        let mut i = 0;
        while i + v_key.len() + 4 <= bytes.len() {
            if bytes[i..i + v_key.len()].eq_ignore_ascii_case(v_key) {
                let v_slice = &bytes[i + v_key.len()..i + v_key.len() + 4];
                if v_slice.iter().all(|b| b.is_ascii_hexdigit()) {
                    let mut j = i + v_key.len() + 4;
                    while j + p_key.len() + 4 <= bytes.len() {
                        if bytes[j..j + p_key.len()].eq_ignore_ascii_case(p_key) {
                            let p_slice = &bytes[j + p_key.len()..j + p_key.len() + 4];
                            if p_slice.iter().all(|b| b.is_ascii_hexdigit()) {
                                let v = std::str::from_utf8(v_slice).ok()?.to_ascii_uppercase();
                                let p = std::str::from_utf8(p_slice).ok()?.to_ascii_uppercase();
                                return Some(format!("{v}:{p}"));
                            }
                        }
                        j += 1;
                    }
                }
            }
            i += 1;
        }
    }
    None
}

/// Classifies known AMD/Intel xHCI PCI host controllers as `"CPU DIRECT"` or `"CHIPSET"`.
/// Returns `None` if unrecognized so callers may fall back to PCI bridge topology inspection.
pub fn classify_xhci_bus_type(hardware_id: &str) -> Option<&'static str> {
    let upper = hardware_id.to_ascii_uppercase();
    let chipset_ids = [
        "VEN_1022&DEV_43FC",
        "VEN_1022&DEV_43F7",
        "VEN_1022&DEV_43EE",
        "VEN_1022&DEV_43D5",
        "VEN_1022&DEV_43BB",
        "VEN_1022&DEV_43B9",
        "VEN_1022&DEV_43D0",
        "VEN_1022&DEV_43D1",
        "VEN_1022&DEV_43D2",
        "VEN_1022&DEV_43D6",
        "VEN_1022&DEV_43D7",
        "VEN_1B21&DEV_",
    ];
    if chipset_ids.iter().any(|pat| upper.contains(pat)) {
        return Some("CHIPSET");
    }

    let cpu_direct_ids = [
        "VEN_1022&DEV_15B6",
        "VEN_1022&DEV_15B7",
        "VEN_1022&DEV_15B8",
        "VEN_1022&DEV_15D4",
        "VEN_1022&DEV_15D5",
        "VEN_1022&DEV_149C",
        "VEN_1022&DEV_1639",
        "VEN_1022&DEV_1583",
        "VEN_1022&DEV_1584",
        "VEN_1022&DEV_15E0",
        "VEN_1022&DEV_15E1",
        "VEN_1022&DEV_145F",
        "VEN_1022&DEV_145C",
    ];
    if cpu_direct_ids.iter().any(|pat| upper.contains(pat)) {
        return Some("CPU DIRECT");
    }

    None
}

/// Returns `true` when a USB/HID name is a generic Windows placeholder rather than
/// a specific product / bus-reported hardware string (supports English, German,
/// Turkish, French, and Spanish localized Windows strings).
pub fn is_generic_usb_name(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.starts_with('@') {
        return true;
    }
    let lower = trimmed.to_lowercase().replace('\u{0307}', "");
    let exact_generics = [
        // English
        "hid-compliant mouse",
        "hid-compliant device",
        "hid-compliant vendor-defined device",
        "hid-compliant system controller",
        "hid-compliant consumer control device",
        "hid keyboard device",
        "hid mouse",
        "hid keyboard",
        "usb input device",
        "usb composite device",
        "usb audio device",
        "usb audio 2.0",
        "usb mouse",
        "usb keyboard",
        "usb audio",
        "usb device",
        "usb root hub",
        "usb root hub (usb 3.0)",
        "generic usb hub",
        "generic superspeed usb hub",
        "microsoft usb dual receiver wireless mouse",
        "speakers",
        "microphone",
        "headset",
        // German
        "hid-konforme maus",
        "hid-konformes gerät",
        "hid-konformes benutzersteuergerät",
        "hid-konformer systemcontroller",
        "hid-konformes, vom hersteller definiertes gerät",
        "hid-tastatur",
        "usb-eingabegerät",
        "usb-verbundgerät",
        "usb-audiogerät",
        "usb-root-hub",
        "usb-root-hub (usb 3.0)",
        "generischer usb-hub",
        "generischer superspeed-usb-hub",
        "lautsprecher",
        "mikrofon",
        // Turkish
        "hid uyumlu fare",
        "hid uyumlu aygıt",
        "hid uyumlu tüketici denetim aygıtı",
        "hid uyumlu sistem denetleyicisi",
        "hid uyumlu satıcı tanımlı aygıt",
        "hid klavye aygıtı",
        "usb giriş aygıtı",
        "usb bileşik aygıt",
        "usb ses aygıtı",
        "usb kök hub",
        "usb kök hub (usb 3.0)",
        "genel usb hub",
        "genel superspeed usb hub",
        "hoparlör",
        "mikrofon",
        // French / Spanish
        "souris hid",
        "clavier pih",
        "périphérique d'entrée usb",
        "périphérique usb composite",
        "mouse compatible con hid",
        "dispositivo de teclado hid",
        "dispositivo de entrada usb",
        "dispositivo compuesto usb",
    ];
    if exact_generics.contains(&lower.as_str()) {
        return true;
    }
    lower.starts_with("hid-compliant ")
        || lower.starts_with("hid-konform")
        || lower.starts_with("hid uyumlu ")
        || lower.starts_with("usb root hub")
        || lower.starts_with("usb-root-hub")
        || lower.starts_with("usb kök hub")
        || lower.starts_with("generic superspeed")
        || lower.starts_with("generischer superspeed")
        || lower.starts_with("genel superspeed")
}

/// Extracts the USB interface number (`MI_XX`) as `u8` from a HID/USB instance ID
/// (e.g., `MI_00` -> `Some(0)`, `MI_01` -> `Some(1)`, `MI_03` -> `Some(3)`).
pub fn extract_mi_index(id: &str) -> Option<u8> {
    let bytes = id.as_bytes();
    if bytes.len() < 5 {
        return None;
    }
    let mut i = 0;
    while i + 5 <= bytes.len() {
        let is_mi = (bytes[i] == b'M' || bytes[i] == b'm')
            && (bytes[i + 1] == b'I' || bytes[i + 1] == b'i')
            && bytes[i + 2] == b'_';
        if is_mi && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
            let h0 = bytes[i + 3];
            let h1 = bytes[i + 4];
            if h0.is_ascii_hexdigit() && h1.is_ascii_hexdigit() {
                if let Ok(hex) = std::str::from_utf8(&bytes[i + 3..i + 5]) {
                    if let Ok(val) = u8::from_str_radix(hex, 16) {
                        return Some(val);
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Explicit keyboard product names. Generic placeholders (including our own
/// "USB Keyboard" interface fallback label) say nothing about the physical product,
/// so they never count. Any composite without a match here is treated as a mouse.
fn has_keyboard_keyword(name: &str) -> bool {
    if is_generic_usb_name(name) {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    const KEYBOARD_KEYWORDS: &[&str] = &[
        "wooting",
        "keyboard",
        "kbd",
        "60he",
        "80he",
        "huntsman",
        "apex pro",
        "keychron",
        "ducky",
        "rapid trigger",
    ];
    KEYBOARD_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

/// Groups interfaces by their parent USB composite device (`USB\VID_x&PID_y\Instance`)
/// before assigning a role, so two identical VID:PID units stay independent during
/// role resolution.
pub fn deduplicate_by_composite_parent(
    items: Vec<(Option<String>, AttachedUsbDevice)>,
) -> Vec<AttachedUsbDevice> {
    let mut groups: std::collections::BTreeMap<Option<String>, Vec<AttachedUsbDevice>> =
        std::collections::BTreeMap::new();
    for (parent, item) in items {
        groups
            .entry(parent.map(|p| p.to_ascii_uppercase()))
            .or_default()
            .push(item);
    }
    groups
        .into_values()
        .flat_map(deduplicate_peripherals)
        .collect()
}

fn pick_better_name(cur: &str, next: &str) -> String {
    let cur_generic = is_generic_usb_name(cur);
    let next_generic = is_generic_usb_name(next);
    if (cur_generic && !next_generic) || (cur_generic == next_generic && next.len() > cur.len()) {
        next.to_string()
    } else {
        cur.to_string()
    }
}

fn merge_min_mi(cur: Option<u8>, next: Option<u8>) -> Option<u8> {
    match (cur, next) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// Deduplicates multiple HID/USB interfaces (`MI_00`, `MI_01`, ...) belonging to the
/// same physical peripheral, preferring real hardware names over generic placeholders.
///
/// If a composite USB device exposes BOTH `Mouse` and `Keyboard` interfaces on the
/// same controller, resolves it to ONE primary kind: Keyboard only when a product name
/// says so, otherwise Mouse (gaming mice routinely add a virtual keyboard for macros).
pub fn deduplicate_peripherals(items: Vec<AttachedUsbDevice>) -> Vec<AttachedUsbDevice> {
    let mut groups: HashMap<String, Vec<AttachedUsbDevice>> = HashMap::new();
    let mut group_order: Vec<String> = Vec::new();

    for item in items {
        let phys_key = match &item.vid_pid {
            Some(vp) if !vp.trim().is_empty() => format!("vp:{}", vp.trim().to_ascii_uppercase()),
            _ => format!("nm:{}", item.name.trim().to_ascii_lowercase()),
        };
        if !groups.contains_key(&phys_key) {
            group_order.push(phys_key.clone());
        }
        groups.entry(phys_key).or_default().push(item);
    }

    let mut result: Vec<AttachedUsbDevice> = Vec::new();

    for key in group_order {
        let Some(entries) = groups.remove(&key) else {
            continue;
        };

        let mut mk_entries: Vec<AttachedUsbDevice> = Vec::new();
        let mut other_entries: Vec<AttachedUsbDevice> = Vec::new();

        for e in entries {
            if matches!(e.kind, PeripheralKind::Mouse | PeripheralKind::Keyboard) {
                mk_entries.push(e);
            } else {
                other_entries.push(e);
            }
        }

        if !mk_entries.is_empty() {
            let has_mouse = mk_entries.iter().any(|e| e.kind == PeripheralKind::Mouse);
            let has_kb = mk_entries.iter().any(|e| e.kind == PeripheralKind::Keyboard);

            let mut best_name = mk_entries[0].name.clone();
            let mut best_vp = mk_entries[0].vid_pid.clone();
            let mut min_mouse_mi: Option<u8> = None;
            let mut min_kb_mi: Option<u8> = None;

            for e in &mk_entries {
                best_name = pick_better_name(&best_name, &e.name);
                if best_vp.is_none() && e.vid_pid.is_some() {
                    best_vp = e.vid_pid.clone();
                }
                match e.kind {
                    PeripheralKind::Mouse => min_mouse_mi = merge_min_mi(min_mouse_mi, e.mi_index),
                    PeripheralKind::Keyboard => min_kb_mi = merge_min_mi(min_kb_mi, e.mi_index),
                    _ => {}
                }
            }

            let resolved_kind = if has_mouse && has_kb {
                if mk_entries.iter().any(|e| has_keyboard_keyword(&e.name)) {
                    PeripheralKind::Keyboard
                } else {
                    PeripheralKind::Mouse
                }
            } else if has_mouse {
                PeripheralKind::Mouse
            } else {
                PeripheralKind::Keyboard
            };

            // Never label a resolved mouse with the keyboard interface's placeholder.
            if is_generic_usb_name(&best_name) {
                if let Some(own) = mk_entries
                    .iter()
                    .filter(|e| e.kind == resolved_kind)
                    .map(|e| e.name.clone())
                    .reduce(|a, b| pick_better_name(&a, &b))
                {
                    best_name = own;
                }
            }

            let resolved_mi = match resolved_kind {
                PeripheralKind::Mouse => min_mouse_mi,
                PeripheralKind::Keyboard => min_kb_mi,
                _ => merge_min_mi(min_mouse_mi, min_kb_mi),
            };

            result.push(AttachedUsbDevice {
                kind: resolved_kind,
                name: best_name,
                vid_pid: best_vp,
                mi_index: resolved_mi,
            });
        }

        // Deduplicate non-Mouse/KB kinds (e.g., Audio, generic Usb) by kind within this physical device.
        let mut by_kind: HashMap<PeripheralKind, usize> = HashMap::new();
        for e in other_entries {
            if let Some(&idx) = by_kind.get(&e.kind) {
                let merged_name = pick_better_name(&result[idx].name, &e.name);
                result[idx].name = merged_name;
                if result[idx].vid_pid.is_none() && e.vid_pid.is_some() {
                    result[idx].vid_pid = e.vid_pid;
                }
                result[idx].mi_index = merge_min_mi(result[idx].mi_index, e.mi_index);
            } else {
                by_kind.insert(e.kind, result.len());
                result.push(e);
            }
        }
    }

    result.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    result
}

/// Encodes a 64-bit `KAFFINITY` bitmask into minimal little-endian bytes (`1..=8` bytes),
/// stripping trailing `0x00` bytes while always retaining at least 1 byte.
pub fn encode_kaffinity_le(mask: u64) -> Vec<u8> {
    let mut bytes = mask.to_le_bytes().to_vec();
    while bytes.len() > 1 && bytes.last() == Some(&0) {
        bytes.pop();
    }
    bytes
}

/// Decodes a Windows `AssignmentSetOverride` registry value (`REG_BINARY` 1..=8B LE,
/// `REG_DWORD`, or `REG_QWORD`) into `(mask, sorted_cpu_indices)`.
pub fn decode_kaffinity(val: &RegValue) -> Option<(u64, Vec<u32>)> {
    let mask = match val {
        RegValue::Binary(bytes) => {
            if bytes.is_empty() || bytes.len() > 8 {
                return None;
            }
            let mut buf = [0u8; 8];
            buf[..bytes.len()].copy_from_slice(bytes);
            u64::from_le_bytes(buf)
        }
        RegValue::Dword(v) => *v as u64,
        RegValue::Qword(v) => *v,
        RegValue::String(_) | RegValue::NotPresent => return None,
    };

    let mut cpus = Vec::new();
    for bit in 0..64u32 {
        if (mask >> bit) & 1 == 1 {
            cpus.push(bit);
        }
    }
    Some((mask, cpus))
}

/// Validates and packs a list of logical CPU indices into a single-group `KAFFINITY` mask.
pub fn cpus_to_mask(cpus: &[u32], logical_threads: usize) -> Result<u64, IrqError> {
    let supported = logical_threads.min(MAX_KAFFINITY_THREADS);
    if supported == 0 {
        return Err(IrqError::InvalidMask(
            "Logical thread count must be greater than zero.".to_string(),
        ));
    }
    if cpus.is_empty() {
        return Err(IrqError::InvalidMask(
            "Select at least one logical CPU thread (empty mask is rejected).".to_string(),
        ));
    }

    let mut mask: u64 = 0;
    for &cpu in cpus {
        if cpu as usize >= supported {
            return Err(IrqError::InvalidMask(format!(
                "CPU {cpu} exceeds supported logical thread range (0..{}).",
                supported - 1
            )));
        }
        mask |= 1u64 << cpu;
    }

    if mask == 0 {
        return Err(IrqError::InvalidMask(
            "Computed affinity mask cannot be zero.".to_string(),
        ));
    }

    Ok(mask)
}

fn format_bytes_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn format_cpu_list(cpus: &[u32]) -> String {
    cpus.iter()
        .map(|c| c.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

fn read_string_opt(
    store: &dyn SystemStore,
    hive: RegHive,
    path: &str,
    name: &str,
) -> Result<Option<String>, StoreError> {
    match store.read_reg(hive, path, name)? {
        RegValue::String(s) => {
            let trimmed = s.trim().to_string();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed))
            }
        }
        _ => Ok(None),
    }
}

fn read_dword_opt(
    store: &dyn SystemStore,
    hive: RegHive,
    path: &str,
    name: &str,
) -> Result<Option<u32>, StoreError> {
    match store.read_reg(hive, path, name)? {
        RegValue::Dword(v) => Ok(Some(v)),
        _ => Ok(None),
    }
}

fn normalize_pci_instance_id(instance_id: &str) -> Result<(String, String, String), IrqError> {
    let trimmed = instance_id.trim().trim_matches('\\');
    if trimmed.contains("..") || trimmed.contains('/') {
        return Err(IrqError::InvalidDevice(format!(
            "Unsafe PCI instance path: '{instance_id}'"
        )));
    }
    let parts: Vec<&str> = trimmed.split('\\').collect();
    if parts.len() != 3 || !parts[0].eq_ignore_ascii_case("pci") {
        return Err(IrqError::InvalidDevice(format!(
            "Expected 'PCI\\<HardwareId>\\<InstanceId>', got '{instance_id}'"
        )));
    }
    let hw = parts[1].trim();
    let inst = parts[2].trim();
    if hw.is_empty() || inst.is_empty() {
        return Err(IrqError::InvalidDevice(format!(
            "Empty hardware or instance segment in '{instance_id}'"
        )));
    }
    let normalized = format!("PCI\\{hw}\\{inst}");
    Ok((normalized, hw.to_string(), inst.to_string()))
}

fn format_msi_value(val: &RegValue) -> String {
    match val {
        RegValue::Dword(1) => "REG_DWORD(1) — MSI ON".to_string(),
        RegValue::Dword(0) => "REG_DWORD(0) — Legacy IRQ".to_string(),
        RegValue::NotPresent => "<NOT_PRESENT> — Legacy IRQ".to_string(),
        other => other.display_value(),
    }
}

fn format_policy_value(val: &RegValue) -> String {
    match val {
        RegValue::Dword(IRQ_POLICY_SPECIFIED_PROCESSORS) => {
            "REG_DWORD(4) — Specified Processors".to_string()
        }
        RegValue::NotPresent => "<NOT_PRESENT> — Windows Default".to_string(),
        other => other.display_value(),
    }
}

fn format_override_value(val: &RegValue) -> String {
    match val {
        RegValue::NotPresent => "<NOT_PRESENT> — Windows Default".to_string(),
        other => {
            if let Some((mask, cpus)) = decode_kaffinity(other) {
                let bytes = match other {
                    RegValue::Binary(b) => b.clone(),
                    _ => encode_kaffinity_le(mask),
                };
                format!(
                    "REG_BINARY([{}]) — 0x{mask:X} (CPU {})",
                    format_bytes_hex(&bytes),
                    format_cpu_list(&cpus)
                )
            } else {
                other.display_value()
            }
        }
    }
}

fn sort_key_for_category(cat: IrqCategory) -> u8 {
    match cat {
        IrqCategory::Gpu => 0,
        IrqCategory::UsbXhci => 1,
        IrqCategory::Nic => 2,
        IrqCategory::Audio => 3,
    }
}

fn read_device_display_name(
    store: &dyn SystemStore,
    base_path: &str,
    hw_id: &str,
) -> Result<String, StoreError> {
    if let Some(friendly) = read_string_opt(store, RegHive::Hklm, base_path, "FriendlyName")? {
        let cleaned = clean_device_name(&friendly);
        if !cleaned.is_empty() {
            return Ok(cleaned);
        }
    }
    if let Some(desc) = read_string_opt(store, RegHive::Hklm, base_path, "DeviceDesc")? {
        let cleaned = clean_device_name(&desc);
        if !cleaned.is_empty() {
            return Ok(cleaned);
        }
    }
    Ok(hw_id.to_string())
}

/// Scans `HKLM\SYSTEM\CurrentControlSet\Enum\PCI` strictly read-only, enforcing the
/// hard safety blocklist and narrow allowlist. Devices without `Device Parameters`
/// are skipped cleanly.
pub fn read_irq_devices(
    store: &dyn SystemStore,
    logical_threads: usize,
    attached_usb_controllers: &HashMap<String, Vec<AttachedUsbDevice>>,
) -> Result<Vec<IrqDevice>, StoreError> {
    let mut usb_lookup: HashMap<String, Vec<AttachedUsbDevice>> = HashMap::new();
    for (k, v) in attached_usb_controllers {
        usb_lookup.insert(k.trim().to_ascii_uppercase(), deduplicate_peripherals(v.clone()));
    }

    let mut devices = Vec::new();
    let hw_keys = store.list_subkeys(RegHive::Hklm, PCI_ENUM_ROOT)?;

    for hw_id in hw_keys {
        let hw_path = format!("{PCI_ENUM_ROOT}\\{hw_id}");
        // Individual PCI hardware/instance subkeys (e.g. TPM/security devices) may return
        // AccessDenied when non-elevated; skip unreadable subtrees instead of aborting the scan.
        let Ok(inst_keys) = store.list_subkeys(RegHive::Hklm, &hw_path) else {
            continue;
        };

        for inst_subkey in inst_keys {
            let base_path = format!("{hw_path}\\{inst_subkey}");

            // Skip entries without a `Device Parameters` subkey (or unreadable ACLs).
            let Ok(children) = store.list_subkeys(RegHive::Hklm, &base_path) else {
                continue;
            };
            if !children
                .iter()
                .any(|c| c.eq_ignore_ascii_case("device parameters"))
            {
                continue;
            }

            let class_name = read_string_opt(store, RegHive::Hklm, &base_path, "Class")
                .ok()
                .flatten()
                .unwrap_or_default();
            let class_guid = read_string_opt(store, RegHive::Hklm, &base_path, "ClassGUID")
                .ok()
                .flatten()
                .unwrap_or_default();
            let service = read_string_opt(store, RegHive::Hklm, &base_path, "Service")
                .ok()
                .flatten()
                .unwrap_or_default();

            let Ok(category) = classify_pci_device(&class_name, &class_guid, &service) else {
                continue;
            };

            let display_name = read_device_display_name(store, &base_path, &hw_id)
                .unwrap_or_else(|_| hw_id.clone());
            let instance_id = format!(
                "PCI\\{}\\{}",
                hw_id.to_ascii_uppercase(),
                inst_subkey.to_ascii_uppercase()
            );

            let msi_path = format!("{base_path}\\{MSI_SUBKEY}");
            let msi_supported_raw =
                read_dword_opt(store, RegHive::Hklm, &msi_path, MSI_SUPPORTED_VALUE)
                    .ok()
                    .flatten();
            let msi_enabled = msi_supported_raw == Some(1);

            let affinity_path = format!("{base_path}\\{AFFINITY_SUBKEY}");
            let device_policy_raw =
                read_dword_opt(store, RegHive::Hklm, &affinity_path, DEVICE_POLICY_VALUE)
                    .ok()
                    .flatten();
            let override_val = store
                .read_reg(RegHive::Hklm, &affinity_path, ASSIGNMENT_OVERRIDE_VALUE)
                .unwrap_or(RegValue::NotPresent);

            let (affinity_raw_bytes, affinity_mask, affinity_cpus) =
                if let Some((mask, cpus)) = decode_kaffinity(&override_val) {
                    let raw = match &override_val {
                        RegValue::Binary(b) => b.clone(),
                        _ => encode_kaffinity_le(mask),
                    };
                    (Some(raw), Some(mask), cpus)
                } else {
                    (None, None, Vec::new())
                };

            let affinity_mode = if device_policy_raw == Some(IRQ_POLICY_SPECIFIED_PROCESSORS) {
                IrqAffinityMode::Specified
            } else {
                IrqAffinityMode::Default
            };

            let attached_peripherals = usb_lookup
                .get(&instance_id.to_ascii_uppercase())
                .cloned()
                .unwrap_or_default();
            let hw_upper = hw_id.to_ascii_uppercase();
            let vid_pid = extract_vid_pid(&hw_upper);
            let controller_bus_type = if category == IrqCategory::UsbXhci {
                classify_xhci_bus_type(&hw_upper).map(|s| s.to_string())
            } else {
                None
            };

            let _ = logical_threads; // kept in signature for caller parity and future bounds checks
            devices.push(IrqDevice {
                instance_id,
                hardware_id: hw_upper,
                instance_subkey: inst_subkey.to_ascii_uppercase(),
                reg_base_path: base_path,
                display_name,
                category,
                service,
                class_name,
                class_guid,
                msi_supported_raw,
                msi_enabled,
                msi_supported: msi_supported_raw.is_some(),
                device_policy_raw,
                affinity_mode,
                affinity_raw_bytes,
                affinity_mask,
                affinity_cpus,
                attached_peripherals,
                controller_bus_type,
                pci_location: None,
                vid_pid,
            });
        }
    }

    devices.sort_by(|a, b| {
        sort_key_for_category(a.category)
            .cmp(&sort_key_for_category(b.category))
            .then_with(|| {
                b.attached_peripherals
                    .is_empty()
                    .cmp(&a.attached_peripherals.is_empty())
            })
            .then_with(|| {
                let rank = |bus: &Option<String>| match bus.as_deref() {
                    Some("CPU DIRECT") => 0,
                    Some("CHIPSET") => 1,
                    _ => 2,
                };
                rank(&a.controller_bus_type).cmp(&rank(&b.controller_bus_type))
            })
            .then_with(|| {
                a.display_name
                    .to_ascii_lowercase()
                    .cmp(&b.display_name.to_ascii_lowercase())
            })
            .then_with(|| a.instance_id.cmp(&b.instance_id))
    });

    Ok(devices)
}

/// Filters registry-enumerated `IrqDevice` entries down to only those whose
/// uppercase PnP `instance_id` is present in `present_ids` (`DIGCF_PRESENT`).
pub fn retain_present_irq_devices(devices: &mut Vec<IrqDevice>, present_ids: &HashSet<String>) {
    devices.retain(|d| present_ids.contains(&d.instance_id.trim().to_ascii_uppercase()));
}

/// Returns `true` when `dev` belongs to the gaming-device set displayed in the
/// `IRQ & Affinity` Simple health panel (`interruptRoles` in `src/lib/irqSimple.ts`):
/// - GPUs (`IrqCategory::Gpu`)
/// - Network adapters (`IrqCategory::Nic`)
/// - USB xHCI controllers with a mouse or keyboard attached
///
/// Audio controllers, unused or non-input USB controllers, and any blocked/locked
/// PCI devices are excluded.
pub fn is_gaming_irq_device(dev: &IrqDevice) -> bool {
    if classify_pci_device(&dev.class_name, &dev.class_guid, &dev.service).is_err() {
        return false;
    }
    match dev.category {
        IrqCategory::Gpu | IrqCategory::Nic => true,
        IrqCategory::UsbXhci => dev
            .attached_peripherals
            .iter()
            .any(|p| matches!(p.kind, PeripheralKind::Mouse | PeripheralKind::Keyboard)),
        IrqCategory::Audio => false,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GamingMsiSummary {
    pub total: usize,
    pub enabled: usize,
    pub needed: usize,
    pub undeclared: usize,
}

/// Computes MSI readiness counts strictly across eligible gaming devices,
/// matching the `IRQ & Affinity` Simple health banner.
pub fn summarize_gaming_msi(devices: &[IrqDevice]) -> GamingMsiSummary {
    let mut summary = GamingMsiSummary::default();
    let mut seen_ids = BTreeSet::new();

    for dev in devices {
        if !is_gaming_irq_device(dev) {
            continue;
        }
        let key = dev.instance_id.to_ascii_uppercase();
        if !seen_ids.insert(key) {
            continue;
        }
        if dev.msi_supported {
            summary.total += 1;
            if dev.msi_enabled {
                summary.enabled += 1;
            } else {
                summary.needed += 1;
            }
        } else if dev.msi_enabled {
            summary.total += 1;
            summary.enabled += 1;
        } else {
            summary.undeclared += 1;
        }
    }

    summary
}

struct PlannedIrqChange {
    diff: TweakDiffItem,
    action: TweakAction,
}

fn build_irq_plan(
    store: &dyn SystemStore,
    logical_threads: usize,
    edits: &[IrqDeviceEdit],
) -> Result<Vec<PlannedIrqChange>, IrqError> {
    let mut plan = Vec::new();
    let mut seen_instances = BTreeSet::new();

    for edit in edits {
        let (normalized_id, hw_id, inst_subkey) = normalize_pci_instance_id(&edit.instance_id)?;
        let dedup_key = normalized_id.to_ascii_uppercase();
        if !seen_instances.insert(dedup_key) {
            return Err(IrqError::InvalidDevice(format!(
                "Duplicate edit entry for '{normalized_id}'"
            )));
        }

        let base_path = format!("{PCI_ENUM_ROOT}\\{hw_id}\\{inst_subkey}");

        // Require device to exist with Class/Service metadata and pass blocklist + allowlist.
        let class_name =
            read_string_opt(store, RegHive::Hklm, &base_path, "Class")?.unwrap_or_default();
        let class_guid =
            read_string_opt(store, RegHive::Hklm, &base_path, "ClassGUID")?.unwrap_or_default();
        let service =
            read_string_opt(store, RegHive::Hklm, &base_path, "Service")?.unwrap_or_default();

        if class_name.is_empty() && class_guid.is_empty() && service.is_empty() {
            return Err(IrqError::BlockedDevice(format!(
                "'{normalized_id}' has no readable Class/ClassGUID/Service metadata and cannot be modified."
            )));
        }

        if let Err(reason) = classify_pci_device(&class_name, &class_guid, &service) {
            return Err(IrqError::BlockedDevice(format!("{normalized_id}: {reason}")));
        }

        let display_name = read_device_display_name(store, &base_path, &hw_id)?;

        // 1. MSI Mode diff
        let msi_path = format!("{base_path}\\{MSI_SUBKEY}");
        let cur_msi = store.read_reg(RegHive::Hklm, &msi_path, MSI_SUPPORTED_VALUE)?;
        let next_msi = RegValue::Dword(if edit.msi_enabled { 1 } else { 0 });
        // Compare effective state so a missing value is never materialised as 0.
        if edit.msi_enabled != (cur_msi == RegValue::Dword(1)) {
            let label = format!("{display_name} — MSI Mode");
            plan.push(PlannedIrqChange {
                diff: TweakDiffItem {
                    tweak_label: label,
                    hive: RegHive::Hklm,
                    path: msi_path.clone(),
                    value_name: MSI_SUPPORTED_VALUE.to_string(),
                    target: format!("HKLM\\{msi_path}::{MSI_SUPPORTED_VALUE}"),
                    current_display: format_msi_value(&cur_msi),
                    proposed_display: format_msi_value(&next_msi),
                    requires_reboot: true,
                },
                action: TweakAction::RegistrySet {
                    hive: RegHive::Hklm,
                    path: msi_path,
                    name: MSI_SUPPORTED_VALUE.to_string(),
                    value: next_msi,
                },
            });
        }

        // 2. Affinity Policy diff
        let affinity_path = format!("{base_path}\\{AFFINITY_SUBKEY}");
        let cur_policy = store.read_reg(RegHive::Hklm, &affinity_path, DEVICE_POLICY_VALUE)?;
        let cur_override =
            store.read_reg(RegHive::Hklm, &affinity_path, ASSIGNMENT_OVERRIDE_VALUE)?;

        match edit.affinity_mode {
            IrqAffinityMode::Specified => {
                let mask = cpus_to_mask(&edit.affinity_cpus, logical_threads)?;
                let encoded = encode_kaffinity_le(mask);
                let next_policy = RegValue::Dword(IRQ_POLICY_SPECIFIED_PROCESSORS);
                let next_override = RegValue::Binary(encoded);

                if cur_policy != next_policy {
                    plan.push(PlannedIrqChange {
                        diff: TweakDiffItem {
                            tweak_label: format!("{display_name} — Affinity Policy"),
                            hive: RegHive::Hklm,
                            path: affinity_path.clone(),
                            value_name: DEVICE_POLICY_VALUE.to_string(),
                            target: format!("HKLM\\{affinity_path}::{DEVICE_POLICY_VALUE}"),
                            current_display: format_policy_value(&cur_policy),
                            proposed_display: format_policy_value(&next_policy),
                            requires_reboot: true,
                        },
                        action: TweakAction::RegistrySet {
                            hive: RegHive::Hklm,
                            path: affinity_path.clone(),
                            name: DEVICE_POLICY_VALUE.to_string(),
                            value: next_policy,
                        },
                    });
                }

                if cur_override != next_override {
                    plan.push(PlannedIrqChange {
                        diff: TweakDiffItem {
                            tweak_label: format!("{display_name} — Core Affinity Mask"),
                            hive: RegHive::Hklm,
                            path: affinity_path.clone(),
                            value_name: ASSIGNMENT_OVERRIDE_VALUE.to_string(),
                            target: format!("HKLM\\{affinity_path}::{ASSIGNMENT_OVERRIDE_VALUE}"),
                            current_display: format_override_value(&cur_override),
                            proposed_display: format_override_value(&next_override),
                            requires_reboot: true,
                        },
                        action: TweakAction::RegistrySet {
                            hive: RegHive::Hklm,
                            path: affinity_path,
                            name: ASSIGNMENT_OVERRIDE_VALUE.to_string(),
                            value: next_override,
                        },
                    });
                }
            }
            IrqAffinityMode::Default => {
                if cur_policy != RegValue::NotPresent {
                    plan.push(PlannedIrqChange {
                        diff: TweakDiffItem {
                            tweak_label: format!("{display_name} — Affinity Policy"),
                            hive: RegHive::Hklm,
                            path: affinity_path.clone(),
                            value_name: DEVICE_POLICY_VALUE.to_string(),
                            target: format!("HKLM\\{affinity_path}::{DEVICE_POLICY_VALUE}"),
                            current_display: format_policy_value(&cur_policy),
                            proposed_display: "DELETE (Windows Default)".to_string(),
                            requires_reboot: true,
                        },
                        action: TweakAction::RegistryDelete {
                            hive: RegHive::Hklm,
                            path: affinity_path.clone(),
                            name: DEVICE_POLICY_VALUE.to_string(),
                        },
                    });
                }

                if cur_override != RegValue::NotPresent {
                    plan.push(PlannedIrqChange {
                        diff: TweakDiffItem {
                            tweak_label: format!("{display_name} — Core Affinity Mask"),
                            hive: RegHive::Hklm,
                            path: affinity_path.clone(),
                            value_name: ASSIGNMENT_OVERRIDE_VALUE.to_string(),
                            target: format!("HKLM\\{affinity_path}::{ASSIGNMENT_OVERRIDE_VALUE}"),
                            current_display: format_override_value(&cur_override),
                            proposed_display: "DELETE (Windows Default)".to_string(),
                            requires_reboot: true,
                        },
                        action: TweakAction::RegistryDelete {
                            hive: RegHive::Hklm,
                            path: affinity_path,
                            name: ASSIGNMENT_OVERRIDE_VALUE.to_string(),
                        },
                    });
                }
            }
        }
    }

    Ok(plan)
}

/// Strictly read-only dry-run diff preview. Validates hard blocklist, allowlist,
/// and `KAFFINITY` bitmask constraints before returning diffs. Zero writes.
pub fn preview_irq_diff(
    store: &dyn SystemStore,
    logical_threads: usize,
    edits: &[IrqDeviceEdit],
) -> Result<Vec<TweakDiffItem>, IrqError> {
    let plan = build_irq_plan(store, logical_threads, edits)?;
    Ok(plan.into_iter().map(|p| p.diff).collect())
}

/// Validates, captures an immutable pre-write snapshot, applies registry changes,
/// and verifies every write with a read-after-write check.
pub fn apply_irq_tweaks(
    store: &dyn SystemStore,
    snapshot_mgr: &SnapshotManager,
    logical_threads: usize,
    label: &str,
    edits: &[IrqDeviceEdit],
) -> Result<ApplyIrqTweaksResult, IrqError> {
    let plan = build_irq_plan(store, logical_threads, edits)?;
    let snapshot_label = if label.trim().is_empty() {
        "IRQ, MSI & Affinity".to_string()
    } else {
        label.trim().to_string()
    };

    if plan.is_empty() {
        let devices = read_irq_devices(store, logical_threads, &HashMap::new())?;
        return Ok(ApplyIrqTweaksResult {
            snapshot_id: None,
            snapshot_label,
            results: Vec::new(),
            all_verified: true,
            updated_state: IrqState {
                logical_threads,
                physical_cores: logical_threads,
                smt_enabled: false,
                primary_gaming_cores: Vec::new(),
                devices,
            },
            reboot_required: false,
        });
    }

    let actions: Vec<TweakAction> = plan.iter().map(|p| p.action.clone()).collect();
    let snap = snapshot_mgr.capture_before_apply(store, &snapshot_label, &actions)?;

    let mut results = Vec::with_capacity(plan.len());
    let mut all_verified = true;

    for item in plan {
        let target = item.diff.target.clone();
        let tweak_label = item.diff.tweak_label.clone();

        match item.action {
            TweakAction::RegistrySet {
                hive,
                path,
                name,
                value,
            } => {
                if let Err(err) = store.write_reg(hive, &path, &name, &value) {
                    all_verified = false;
                    results.push(ApplyItemResult {
                        tweak_label,
                        target,
                        status: "write_failed".to_string(),
                        expected: value.display_value(),
                        verified: "<UNVERIFIED>".to_string(),
                        ok: false,
                        requires_reboot: true,
                        message: Some(err.to_string()),
                    });
                    continue;
                }

                match store.read_reg(hive, &path, &name) {
                    Ok(actual) if actual == value => {
                        results.push(ApplyItemResult {
                            tweak_label,
                            target,
                            status: "applied_verified".to_string(),
                            expected: value.display_value(),
                            verified: actual.display_value(),
                            ok: true,
                            requires_reboot: true,
                            message: None,
                        });
                    }
                    Ok(actual) => {
                        all_verified = false;
                        results.push(ApplyItemResult {
                            tweak_label,
                            target,
                            status: "verify_mismatch".to_string(),
                            expected: value.display_value(),
                            verified: actual.display_value(),
                            ok: false,
                            requires_reboot: true,
                            message: Some(
                                "Read-after-write verification did not match expected value."
                                    .to_string(),
                            ),
                        });
                    }
                    Err(err) => {
                        all_verified = false;
                        results.push(ApplyItemResult {
                            tweak_label,
                            target,
                            status: "verify_failed".to_string(),
                            expected: value.display_value(),
                            verified: "<READ_ERROR>".to_string(),
                            ok: false,
                            requires_reboot: true,
                            message: Some(err.to_string()),
                        });
                    }
                }
            }
            TweakAction::RegistryDelete { hive, path, name } => {
                if let Err(err) = store.delete_reg(hive, &path, &name) {
                    all_verified = false;
                    results.push(ApplyItemResult {
                        tweak_label,
                        target,
                        status: "delete_failed".to_string(),
                        expected: "<NOT_PRESENT>".to_string(),
                        verified: "<UNVERIFIED>".to_string(),
                        ok: false,
                        requires_reboot: true,
                        message: Some(err.to_string()),
                    });
                    continue;
                }

                match store.read_reg(hive, &path, &name) {
                    Ok(RegValue::NotPresent) => {
                        results.push(ApplyItemResult {
                            tweak_label,
                            target,
                            status: "deleted_verified".to_string(),
                            expected: "<NOT_PRESENT>".to_string(),
                            verified: "<NOT_PRESENT>".to_string(),
                            ok: true,
                            requires_reboot: true,
                            message: None,
                        });
                    }
                    Ok(actual) => {
                        all_verified = false;
                        results.push(ApplyItemResult {
                            tweak_label,
                            target,
                            status: "verify_mismatch".to_string(),
                            expected: "<NOT_PRESENT>".to_string(),
                            verified: actual.display_value(),
                            ok: false,
                            requires_reboot: true,
                            message: Some(
                                "Registry value still present after delete.".to_string(),
                            ),
                        });
                    }
                    Err(err) => {
                        all_verified = false;
                        results.push(ApplyItemResult {
                            tweak_label,
                            target,
                            status: "verify_failed".to_string(),
                            expected: "<NOT_PRESENT>".to_string(),
                            verified: "<READ_ERROR>".to_string(),
                            ok: false,
                            requires_reboot: true,
                            message: Some(err.to_string()),
                        });
                    }
                }
            }
            _ => unreachable!("IRQ plan emits only registry set/delete actions"),
        }
    }

    let devices = read_irq_devices(store, logical_threads, &HashMap::new())?;
    let reboot_required = results.iter().any(|r| r.ok);
    Ok(ApplyIrqTweaksResult {
        snapshot_id: Some(snap.id),
        snapshot_label,
        results,
        all_verified,
        updated_state: IrqState {
            logical_threads,
            physical_cores: logical_threads,
            smt_enabled: false,
            primary_gaming_cores: Vec::new(),
            devices,
        },
        reboot_required,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MockSystemStore;

    #[allow(clippy::too_many_arguments)]
    fn seed_pci_device(
        store: &MockSystemStore,
        hw: &str,
        inst: &str,
        class_name: &str,
        class_guid: &str,
        service: &str,
        desc: &str,
        with_device_params: bool,
    ) -> String {
        let base = format!("{PCI_ENUM_ROOT}\\{hw}\\{inst}");
        store.seed(
            RegHive::Hklm,
            &base,
            "Class",
            RegValue::String(class_name.to_string()),
        );
        store.seed(
            RegHive::Hklm,
            &base,
            "ClassGUID",
            RegValue::String(class_guid.to_string()),
        );
        store.seed(
            RegHive::Hklm,
            &base,
            "Service",
            RegValue::String(service.to_string()),
        );
        store.seed(
            RegHive::Hklm,
            &base,
            "DeviceDesc",
            RegValue::String(desc.to_string()),
        );
        if with_device_params {
            store.seed(
                RegHive::Hklm,
                &format!("{base}\\Device Parameters"),
                "InstanceIndex",
                RegValue::Dword(1),
            );
        }
        format!("PCI\\{hw}\\{inst}")
    }

    #[test]
    fn clean_device_name_formats_inf_and_usb_xhci_metadata() {
        assert_eq!(
            clean_device_name("@oem12.inf,%nvidia_dev.2702%;NVIDIA GeForce RTX 4080 SUPER"),
            "NVIDIA GeForce RTX 4080 SUPER"
        );
        assert_eq!(
            clean_device_name("@usbxhci.inf,%pci\\ven_1022&dev_15b6%;USB xHCI Compliant Host Controller;(AMD,3.10,1.10)"),
            "AMD USB xHCI Controller (3.10 · 1.10)"
        );
        assert_eq!(
            clean_device_name("(AMD,3.10,1.10)"),
            "AMD USB xHCI Controller (3.10 · 1.10)"
        );
        assert_eq!(
            clean_device_name("%usb.desc%;(AMD,3.20,1.20)"),
            "AMD USB xHCI Controller (3.20 · 1.20)"
        );
    }

    #[test]
    fn kaffinity_encode_and_decode_formats() {
        assert_eq!(encode_kaffinity_le(0x00), vec![0x00]);
        assert_eq!(encode_kaffinity_le(1u64 << 0), vec![0x01]);
        assert_eq!(encode_kaffinity_le(1u64 << 7), vec![0x80]);
        assert_eq!(encode_kaffinity_le(1u64 << 8), vec![0x00, 0x01]);
        assert_eq!(
            encode_kaffinity_le((1u64 << 7) | (1u64 << 8) | (1u64 << 15)),
            vec![0x80, 0x81]
        );
        assert_eq!(encode_kaffinity_le(1u64 << 63), vec![0, 0, 0, 0, 0, 0, 0, 0x80]);

        // Decode REG_BINARY 1B, 2B, 8B
        assert_eq!(
            decode_kaffinity(&RegValue::Binary(vec![0x80])),
            Some((0x80, vec![7]))
        );
        assert_eq!(
            decode_kaffinity(&RegValue::Binary(vec![0x00, 0x01])),
            Some((0x0100, vec![8]))
        );
        assert_eq!(
            decode_kaffinity(&RegValue::Binary(vec![0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80])),
            Some((0x8000_0000_0000_0005, vec![0, 2, 63]))
        );
        assert_eq!(
            decode_kaffinity(&RegValue::Binary(vec![0x01])),
            Some((0x01, vec![0]))
        );
        assert_eq!(decode_kaffinity(&RegValue::Binary(vec![])), None);
        assert_eq!(decode_kaffinity(&RegValue::Binary(vec![0; 9])), None);

        // Decode REG_DWORD and REG_QWORD
        assert_eq!(
            decode_kaffinity(&RegValue::Dword(0x0000_0081)),
            Some((0x81, vec![0, 7]))
        );
        assert_eq!(
            decode_kaffinity(&RegValue::Qword((1u64 << 1) | (1u64 << 40))),
            Some(((1u64 << 1) | (1u64 << 40), vec![1, 40]))
        );
        assert_eq!(decode_kaffinity(&RegValue::NotPresent), None);
    }

    #[test]
    fn blocklist_and_allowlist_enforce_safety_boundaries() {
        let store = MockSystemStore::new();

        let nvme_id = seed_pci_device(
            &store,
            "VEN_144D&DEV_A80A",
            "4&NVME&0&0001",
            "SCSIAdapter",
            "{4d36e97b-e325-11ce-bfc1-08002be10318}",
            "stornvme",
            "Standard NVM Express Controller",
            true,
        );
        let root_bridge_id = seed_pci_device(
            &store,
            "VEN_1022&DEV_14DB",
            "3&ROOT&0&0000",
            "System",
            "{4d36e97d-e325-11ce-bfc1-08002be10318}",
            "pci",
            "PCI Express Root Port",
            true,
        );
        let hdaud_id = seed_pci_device(
            &store,
            "VEN_1022&DEV_15E3",
            "4&AUDIO&0&0046",
            "System",
            "{4d36e97d-e325-11ce-bfc1-08002be10318}",
            "HDAudBus",
            "@hdaudbus.inf,%hdaudio.devicedesc%;High Definition Audio Controller",
            true,
        );
        let gpu_id = seed_pci_device(
            &store,
            "VEN_10DE&DEV_2702",
            "4&GPU&0&0008",
            "Display",
            DISPLAY_CLASS_GUID,
            "nvlddmkm",
            "@oem12.inf,%nvidia_dev.2702%;NVIDIA GeForce RTX 4080 SUPER",
            true,
        );
        // Entry without Device Parameters should be skipped cleanly.
        let _ghost_nic = seed_pci_device(
            &store,
            "VEN_8086&DEV_125C",
            "4&GHOST&0&0000",
            "Net",
            NET_CLASS_GUID,
            "e2fexpress",
            "Intel I226-V",
            false,
        );

        let scanned = read_irq_devices(&store, 16, &HashMap::new()).expect("scan succeeds");
        assert_eq!(scanned.len(), 2);
        assert_eq!(scanned[0].instance_id, gpu_id.to_ascii_uppercase());
        assert_eq!(scanned[0].category, IrqCategory::Gpu);
        assert_eq!(scanned[0].display_name, "NVIDIA GeForce RTX 4080 SUPER");
        assert_eq!(scanned[1].instance_id, hdaud_id.to_ascii_uppercase());
        assert_eq!(scanned[1].category, IrqCategory::Audio);
        assert_eq!(
            scanned[1].display_name,
            "High Definition Audio Controller"
        );

        // Hard-blocklist rejection on NVMe & PCIe Root Bridge
        let nvme_err = preview_irq_diff(
            &store,
            16,
            &[IrqDeviceEdit {
                instance_id: nvme_id.clone(),
                msi_enabled: true,
                affinity_mode: IrqAffinityMode::Default,
                affinity_cpus: vec![],
            }],
        )
        .unwrap_err();
        assert!(matches!(nvme_err, IrqError::BlockedDevice(_)));

        let tmp = tempfile::tempdir().expect("tempdir");
        let mgr = SnapshotManager::new(tmp.path());
        let before_count = store.len();
        let rb_err = apply_irq_tweaks(
            &store,
            &mgr,
            16,
            "should fail",
            &[IrqDeviceEdit {
                instance_id: root_bridge_id,
                msi_enabled: true,
                affinity_mode: IrqAffinityMode::Specified,
                affinity_cpus: vec![7],
            }],
        )
        .unwrap_err();
        assert!(matches!(rb_err, IrqError::BlockedDevice(_)));
        assert_eq!(store.len(), before_count, "blocked apply must perform 0 writes");
    }

    #[test]
    fn rejects_empty_and_out_of_range_affinity_masks() {
        let store = MockSystemStore::new();
        let gpu_id = seed_pci_device(
            &store,
            "VEN_10DE&DEV_2702",
            "4&GPU&0&0008",
            "Display",
            DISPLAY_CLASS_GUID,
            "nvlddmkm",
            "RTX 4080 SUPER",
            true,
        );

        let empty_err = preview_irq_diff(
            &store,
            16,
            &[IrqDeviceEdit {
                instance_id: gpu_id.clone(),
                msi_enabled: true,
                affinity_mode: IrqAffinityMode::Specified,
                affinity_cpus: vec![],
            }],
        )
        .unwrap_err();
        assert!(matches!(empty_err, IrqError::InvalidMask(_)));

        let oor_err = preview_irq_diff(
            &store,
            16,
            &[IrqDeviceEdit {
                instance_id: gpu_id,
                msi_enabled: true,
                affinity_mode: IrqAffinityMode::Specified,
                affinity_cpus: vec![16],
            }],
        )
        .unwrap_err();
        assert!(matches!(oor_err, IrqError::InvalidMask(_)));

        assert_eq!(cpus_to_mask(&[0, 7], 16).unwrap(), 0x81);
    }

    #[test]
    fn preview_apply_reset_default_and_revert_snapshot_roundtrip() {
        let store = MockSystemStore::new();
        let tmp = tempfile::tempdir().expect("tempdir");
        let mgr = SnapshotManager::new(tmp.path());

        let xhci_id = seed_pci_device(
            &store,
            "VEN_1022&DEV_15B6",
            "4&XHCI&0&0041",
            "USB",
            "{36fc9e60-c465-11cf-8056-444553540000}",
            "USBXHCI",
            "AMD USB 3.10 eXtensible Host Controller",
            true,
        );
        let base = format!("{PCI_ENUM_ROOT}\\VEN_1022&DEV_15B6\\4&XHCI&0&0041");
        let msi_path = format!("{base}\\{MSI_SUBKEY}");
        let aff_path = format!("{base}\\{AFFINITY_SUBKEY}");

        // Start with MSI = 0 and no affinity override
        store.seed(RegHive::Hklm, &msi_path, MSI_SUPPORTED_VALUE, RegValue::Dword(0));

        let mut usb_map = HashMap::new();
        usb_map.insert(
            xhci_id.to_ascii_uppercase(),
            vec![
                AttachedUsbDevice {
                    kind: PeripheralKind::Mouse,
                    name: "HID-compliant mouse".to_string(),
                    vid_pid: Some("373B:10A6".to_string()),
                    mi_index: Some(0),
                },
                AttachedUsbDevice {
                    kind: PeripheralKind::Mouse,
                    name: "Wireless mouse 8k dongle-L".to_string(),
                    vid_pid: Some("373B:10A6".to_string()),
                    mi_index: Some(0),
                },
                AttachedUsbDevice {
                    kind: PeripheralKind::Keyboard,
                    name: "Wooting 60HE (ARM)".to_string(),
                    vid_pid: Some("31E3:1312".to_string()),
                    mi_index: Some(0),
                },
            ],
        );
        let devices = read_irq_devices(&store, 16, &usb_map).unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].category, IrqCategory::UsbXhci);
        assert!(!devices[0].msi_enabled);
        assert_eq!(devices[0].affinity_mode, IrqAffinityMode::Default);
        assert_eq!(devices[0].controller_bus_type.as_deref(), Some("CPU DIRECT"));
        assert_eq!(devices[0].vid_pid.as_deref(), Some("1022:15B6"));
        assert_eq!(devices[0].attached_peripherals.len(), 2);
        assert_eq!(devices[0].attached_peripherals[0].kind, PeripheralKind::Mouse);
        assert_eq!(
            devices[0].attached_peripherals[0].name,
            "Wireless mouse 8k dongle-L"
        );
        assert_eq!(devices[0].attached_peripherals[1].kind, PeripheralKind::Keyboard);
        assert_eq!(devices[0].attached_peripherals[1].name, "Wooting 60HE (ARM)");

        // 1. Preview MSI ON + Pin CPU 7
        let pin_edits = vec![IrqDeviceEdit {
            instance_id: xhci_id.clone(),
            msi_enabled: true,
            affinity_mode: IrqAffinityMode::Specified,
            affinity_cpus: vec![7],
        }];
        let diffs = preview_irq_diff(&store, 16, &pin_edits).expect("preview succeeds");
        assert_eq!(diffs.len(), 3);
        assert!(diffs.iter().all(|d| d.requires_reboot));
        // Preview must not mutate store
        assert_eq!(
            store.read_reg(RegHive::Hklm, &msi_path, MSI_SUPPORTED_VALUE).unwrap(),
            RegValue::Dword(0)
        );

        // 2. Apply MSI ON + Pin CPU 7
        let apply1 = apply_irq_tweaks(&store, &mgr, 16, "Pin xHCI to CPU 7", &pin_edits)
            .expect("apply succeeds");
        assert!(apply1.all_verified);
        assert!(apply1.reboot_required);
        let snap1_id = apply1.snapshot_id.expect("snapshot created");

        assert_eq!(
            store.read_reg(RegHive::Hklm, &msi_path, MSI_SUPPORTED_VALUE).unwrap(),
            RegValue::Dword(1)
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, &aff_path, DEVICE_POLICY_VALUE).unwrap(),
            RegValue::Dword(4)
        );
        assert_eq!(
            store
                .read_reg(RegHive::Hklm, &aff_path, ASSIGNMENT_OVERRIDE_VALUE)
                .unwrap(),
            RegValue::Binary(vec![0x80])
        );

        // 3. Reset affinity back to Windows Default (deletes DevicePolicy & AssignmentSetOverride)
        let default_edits = vec![IrqDeviceEdit {
            instance_id: xhci_id,
            msi_enabled: true,
            affinity_mode: IrqAffinityMode::Default,
            affinity_cpus: vec![],
        }];
        let apply2 = apply_irq_tweaks(&store, &mgr, 16, "Reset xHCI affinity", &default_edits)
            .expect("reset default succeeds");
        assert!(apply2.all_verified);
        assert_eq!(apply2.results.len(), 2);
        assert_eq!(
            store.read_reg(RegHive::Hklm, &aff_path, DEVICE_POLICY_VALUE).unwrap(),
            RegValue::NotPresent
        );
        assert_eq!(
            store
                .read_reg(RegHive::Hklm, &aff_path, ASSIGNMENT_OVERRIDE_VALUE)
                .unwrap(),
            RegValue::NotPresent
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, &msi_path, MSI_SUPPORTED_VALUE).unwrap(),
            RegValue::Dword(1)
        );

        // 4. Revert snapshot 2 -> restores DevicePolicy=4 & AssignmentSetOverride=[0x80]
        let rev2 = mgr
            .revert_snapshot(&store, &apply2.snapshot_id.unwrap())
            .expect("revert2 succeeds");
        assert!(rev2.all_verified);
        assert_eq!(
            store.read_reg(RegHive::Hklm, &aff_path, DEVICE_POLICY_VALUE).unwrap(),
            RegValue::Dword(4)
        );
        assert_eq!(
            store
                .read_reg(RegHive::Hklm, &aff_path, ASSIGNMENT_OVERRIDE_VALUE)
                .unwrap(),
            RegValue::Binary(vec![0x80])
        );

        // 5. Revert snapshot 1 -> restores MSI=0 and deletes DevicePolicy & AssignmentSetOverride
        let rev1 = mgr
            .revert_snapshot(&store, &snap1_id)
            .expect("revert1 succeeds");
        assert!(rev1.all_verified);
        assert_eq!(
            store.read_reg(RegHive::Hklm, &msi_path, MSI_SUPPORTED_VALUE).unwrap(),
            RegValue::Dword(0)
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, &aff_path, DEVICE_POLICY_VALUE).unwrap(),
            RegValue::NotPresent
        );
        assert_eq!(
            store
                .read_reg(RegHive::Hklm, &aff_path, ASSIGNMENT_OVERRIDE_VALUE)
                .unwrap(),
            RegValue::NotPresent
        );
    }

    #[test]
    fn pinning_without_msi_value_never_writes_msi_supported() {
        let store = MockSystemStore::new();
        let tmp = tempfile::tempdir().expect("tempdir");
        let mgr = SnapshotManager::new(tmp.path());
        let gpu_id = seed_pci_device(
            &store,
            "VEN_10DE&DEV_2702",
            "4&GPU&0&0008",
            "Display",
            DISPLAY_CLASS_GUID,
            "nvlddmkm",
            "RTX 4080 SUPER",
            true,
        );
        let msi_path = format!("{PCI_ENUM_ROOT}\\VEN_10DE&DEV_2702\\4&GPU&0&0008\\{MSI_SUBKEY}");
        let edits = [IrqDeviceEdit {
            instance_id: gpu_id,
            msi_enabled: false,
            affinity_mode: IrqAffinityMode::Specified,
            affinity_cpus: vec![2],
        }];

        let diffs = preview_irq_diff(&store, 16, &edits).expect("preview succeeds");
        assert_eq!(diffs.len(), 2);
        assert!(diffs.iter().all(|d| d.value_name != MSI_SUPPORTED_VALUE));

        let applied =
            apply_irq_tweaks(&store, &mgr, 16, "Pin GPU", &edits).expect("apply succeeds");
        assert!(applied.all_verified);
        assert_eq!(
            store
                .read_reg(RegHive::Hklm, &msi_path, MSI_SUPPORTED_VALUE)
                .unwrap(),
            RegValue::NotPresent
        );
    }

    #[test]
    fn usb_peripheral_classification_and_dedup() {
        assert_eq!(
            extract_vid_pid(r"USB\VID_373B&PID_10A6&MI_00\7&1A2B3C&0&0000").as_deref(),
            Some("373B:10A6")
        );
        assert_eq!(
            extract_vid_pid(r"PCI\VEN_1022&DEV_15B6&SUBSYS_88771043").as_deref(),
            Some("1022:15B6")
        );
        assert_eq!(classify_xhci_bus_type("VEN_1022&DEV_15B6"), Some("CPU DIRECT"));
        assert_eq!(classify_xhci_bus_type("VEN_1022&DEV_43F7"), Some("CHIPSET"));
        assert_eq!(classify_xhci_bus_type("VEN_1022&DEV_43FC"), Some("CHIPSET"));
        assert!(is_generic_usb_name("HID-compliant mouse"));
        assert!(is_generic_usb_name("USB Composite Device"));
        assert!(!is_generic_usb_name("Wireless mouse 8k dongle-L"));
        assert!(!is_generic_usb_name("Wooting 60HE (ARM)"));

        let deduped = deduplicate_peripherals(vec![
            AttachedUsbDevice {
                kind: PeripheralKind::Audio,
                name: "PRO X".to_string(),
                vid_pid: Some("046D:0AAA".to_string()),
                mi_index: Some(0),
            },
            AttachedUsbDevice {
                kind: PeripheralKind::Mouse,
                name: "USB Input Device".to_string(),
                vid_pid: Some("046D:C547".to_string()),
                mi_index: Some(1),
            },
            AttachedUsbDevice {
                kind: PeripheralKind::Mouse,
                name: "LIGHTSPEED Receiver".to_string(),
                vid_pid: Some("046D:C547".to_string()),
                mi_index: Some(0),
            },
        ]);
        assert_eq!(deduped.len(), 2);
        assert_eq!(deduped[0].kind, PeripheralKind::Mouse);
        assert_eq!(deduped[0].name, "LIGHTSPEED Receiver");
        assert_eq!(deduped[1].kind, PeripheralKind::Audio);
        assert_eq!(deduped[1].name, "PRO X");
    }

    #[test]
    fn composite_gaming_mouse_is_not_mislabelled_as_keyboard() {
        let dev = |kind, name: &str, mi| AttachedUsbDevice {
            kind,
            name: name.to_string(),
            vid_pid: Some("1234:5678".to_string()),
            mi_index: Some(mi),
        };
        let pair = |mouse: &str, kb: &str| {
            deduplicate_peripherals(vec![
                dev(PeripheralKind::Mouse, mouse, 0),
                dev(PeripheralKind::Keyboard, kb, 1),
            ])
        };

        for (mouse, kb) in [
            ("Hitscan Hyperlight", "Hitscan Hyperlight"),
            ("USB Input Device", "USB Input Device"),
            // Placeholder labels produced by the Windows scanner for generic names.
            ("USB Mouse", "USB Keyboard"),
        ] {
            let out = pair(mouse, kb);
            assert_eq!(out.len(), 1);
            assert_eq!(out[0].kind, PeripheralKind::Mouse, "{mouse} / {kb}");
        }
        assert_eq!(pair("USB Mouse", "USB Keyboard")[0].name, "USB Mouse");

        let wooting = pair("Wooting 60HE (ARM)", "Wooting 60HE (ARM)");
        assert_eq!(wooting[0].kind, PeripheralKind::Keyboard);

        // Same VID:PID on different composite parents stays two separate devices.
        let split = deduplicate_by_composite_parent(vec![
            (Some("A".to_string()), dev(PeripheralKind::Mouse, "USB Mouse", 0)),
            (Some("B".to_string()), dev(PeripheralKind::Keyboard, "USB Keyboard", 0)),
        ]);
        assert_eq!(split.len(), 2);
    }

    #[test]
    fn composite_mouse_keyboard_deduplication_resolves_single_primary_kind() {
        assert_eq!(
            extract_mi_index(r"USB\VID_373B&PID_10A6&MI_00\7&1A2B3C&0&0000"),
            Some(0)
        );
        assert_eq!(
            extract_mi_index(r"USB\VID_373B&PID_10A6&MI_01\7&1A2B3C&0&0001"),
            Some(1)
        );
        assert_eq!(
            extract_mi_index(r"HID\VID_31E3&PID_1312&MI_03\8&ABCDEF&0&0000"),
            Some(3)
        );
        assert_eq!(
            extract_mi_index(r"USB\VID_31E3&PID_1312\12345"),
            None
        );

        // 1. 8k mouse dongle: MI_00 mouhid + MI_01 kbdhid -> Mouse only
        let mouse_dongle = deduplicate_peripherals(vec![
            AttachedUsbDevice {
                kind: PeripheralKind::Mouse,
                name: "Wireless mouse 8k dongle-L".to_string(),
                vid_pid: Some("373B:10A6".to_string()),
                mi_index: Some(0),
            },
            AttachedUsbDevice {
                kind: PeripheralKind::Keyboard,
                name: "Wireless mouse 8k dongle-L".to_string(),
                vid_pid: Some("373B:10A6".to_string()),
                mi_index: Some(1),
            },
        ]);
        assert_eq!(mouse_dongle.len(), 1);
        assert_eq!(mouse_dongle[0].kind, PeripheralKind::Mouse);
        assert_eq!(mouse_dongle[0].name, "Wireless mouse 8k dongle-L");
        assert_eq!(mouse_dongle[0].mi_index, Some(0));

        // 2. Wooting 60HE: MI_00 kbdhid + MI_03 mouhid -> Keyboard only
        let wooting = deduplicate_peripherals(vec![
            AttachedUsbDevice {
                kind: PeripheralKind::Keyboard,
                name: "Wooting 60HE (ARM)".to_string(),
                vid_pid: Some("31E3:1312".to_string()),
                mi_index: Some(0),
            },
            AttachedUsbDevice {
                kind: PeripheralKind::Mouse,
                name: "Wooting 60HE (ARM)".to_string(),
                vid_pid: Some("31E3:1312".to_string()),
                mi_index: Some(3),
            },
        ]);
        assert_eq!(wooting.len(), 1);
        assert_eq!(wooting[0].kind, PeripheralKind::Keyboard);
        assert_eq!(wooting[0].name, "Wooting 60HE (ARM)");
        assert_eq!(wooting[0].mi_index, Some(0));

        // 3. Name keyword takes priority even if MI index would pick the other kind
        let kw_mouse = deduplicate_peripherals(vec![
            AttachedUsbDevice {
                kind: PeripheralKind::Keyboard,
                name: "Viper V3 Pro Dongle".to_string(),
                vid_pid: Some("1532:00C1".to_string()),
                mi_index: Some(0),
            },
            AttachedUsbDevice {
                kind: PeripheralKind::Mouse,
                name: "HID-compliant mouse".to_string(),
                vid_pid: Some("1532:00C1".to_string()),
                mi_index: Some(2),
            },
        ]);
        assert_eq!(kw_mouse.len(), 1);
        assert_eq!(kw_mouse[0].kind, PeripheralKind::Mouse);

        // 4. No keyboard keyword: resolves to Mouse even if the keyboard is MI_00
        let generic_fallback_kb = deduplicate_peripherals(vec![
            AttachedUsbDevice {
                kind: PeripheralKind::Keyboard,
                name: "Custom HID 2.4G".to_string(),
                vid_pid: Some("AAAA:BBBB".to_string()),
                mi_index: Some(0),
            },
            AttachedUsbDevice {
                kind: PeripheralKind::Mouse,
                name: "Custom HID 2.4G".to_string(),
                vid_pid: Some("AAAA:BBBB".to_string()),
                mi_index: Some(3),
            },
        ]);
        assert_eq!(generic_fallback_kb.len(), 1);
        assert_eq!(generic_fallback_kb[0].kind, PeripheralKind::Mouse);

        let generic_fallback_mouse = deduplicate_peripherals(vec![
            AttachedUsbDevice {
                kind: PeripheralKind::Mouse,
                name: "Receiver X".to_string(),
                vid_pid: Some("CCCC:DDDD".to_string()),
                mi_index: Some(0),
            },
            AttachedUsbDevice {
                kind: PeripheralKind::Keyboard,
                name: "Receiver X".to_string(),
                vid_pid: Some("CCCC:DDDD".to_string()),
                mi_index: Some(1),
            },
        ]);
        assert_eq!(generic_fallback_mouse.len(), 1);
        assert_eq!(generic_fallback_mouse[0].kind, PeripheralKind::Mouse);
    }

    #[test]
    fn extract_vid_pid_is_safe_on_multibyte_utf8_strings() {
        // Multi-byte UTF-8 chars immediately after VID_/PID_/VEN_/DEV_ must never panic
        assert_eq!(extract_vid_pid("VID_üöä&PID_ğşç"), None);
        assert_eq!(extract_vid_pid("USB\\VID_046D&PID_C547\\Özel_Aygıt"), Some("046D:C547".to_string()));
        assert_eq!(extract_vid_pid("VEN_10DE&DEV_日本語"), None);
        assert_eq!(extract_vid_pid("PCI\\VEN_1002&DEV_744C\\Über"), Some("1002:744C".to_string()));
    }

    #[test]
    fn generic_usb_names_recognized_in_german_and_turkish_locales() {
        assert!(is_generic_usb_name("HID-konforme Maus"));
        assert!(is_generic_usb_name("USB-Eingabegerät"));
        assert!(is_generic_usb_name("HID uyumlu fare"));
        assert!(is_generic_usb_name("USB Giriş Aygıtı"));
        assert!(is_generic_usb_name("HID Klavye Aygıtı"));
        assert!(!is_generic_usb_name("Logitech PRO X SUPERLIGHT 2"));
        assert!(!is_generic_usb_name("Wooting 60HE (ARM)"));

        let dedup = deduplicate_peripherals(vec![
            AttachedUsbDevice {
                kind: PeripheralKind::Mouse,
                name: "HID-konforme Maus".to_string(),
                vid_pid: Some("046D:C547".to_string()),
                mi_index: Some(0),
            },
            AttachedUsbDevice {
                kind: PeripheralKind::Mouse,
                name: "G PRO X".to_string(),
                vid_pid: Some("046D:C547".to_string()),
                mi_index: Some(1),
            },
        ]);
        assert_eq!(dedup.len(), 1);
        assert_eq!(dedup[0].name, "G PRO X");
    }

    #[test]
    fn read_irq_devices_skips_access_denied_subkeys_without_aborting_scan() {
        struct PartialDenyStore {
            inner: MockSystemStore,
            denied_prefix: String,
        }

        impl SystemStore for PartialDenyStore {
            fn read_reg(&self, hive: RegHive, path: &str, name: &str) -> Result<RegValue, StoreError> {
                if path.to_ascii_lowercase().contains(&self.denied_prefix) {
                    return Err(StoreError::AccessDenied("denied".to_string()));
                }
                self.inner.read_reg(hive, path, name)
            }
            fn write_reg(&self, hive: RegHive, path: &str, name: &str, value: &RegValue) -> Result<(), StoreError> {
                self.inner.write_reg(hive, path, name, value)
            }
            fn delete_reg(&self, hive: RegHive, path: &str, name: &str) -> Result<(), StoreError> {
                self.inner.delete_reg(hive, path, name)
            }
            fn list_subkeys(&self, hive: RegHive, path: &str) -> Result<Vec<String>, StoreError> {
                if path.to_ascii_lowercase().contains(&self.denied_prefix) {
                    return Err(StoreError::AccessDenied("denied".to_string()));
                }
                self.inner.list_subkeys(hive, path)
            }
            fn list_values(&self, hive: RegHive, path: &str) -> Result<Vec<(String, RegValue)>, StoreError> {
                self.inner.list_values(hive, path)
            }
            fn key_exists(&self, hive: RegHive, path: &str) -> Result<bool, StoreError> {
                self.inner.key_exists(hive, path)
            }
            fn delete_empty_key(&self, hive: RegHive, path: &str) -> Result<bool, StoreError> {
                self.inner.delete_empty_key(hive, path)
            }
        }

        let inner = MockSystemStore::new();
        seed_pci_device(
            &inner,
            "VEN_1002&DEV_744C",
            "4&AMD&0&0000",
            "Display",
            DISPLAY_CLASS_GUID,
            "amdkmdag",
            "AMD Radeon RX 7900 XTX",
            true,
        );
        seed_pci_device(
            &inner,
            "VEN_DEAD&DEV_BEEF",
            "4&LOCKED&0&0000",
            "System",
            "{4d36e97d-e325-11ce-bfc1-08002be10318}",
            "tpm",
            "Locked Security Device",
            true,
        );

        let wrapped = PartialDenyStore {
            inner,
            denied_prefix: "ven_dead".to_string(),
        };
        let devs = read_irq_devices(&wrapped, 16, &HashMap::new()).expect("scan should succeed");
        assert_eq!(devs.len(), 1);
        assert_eq!(devs[0].display_name, "AMD Radeon RX 7900 XTX");
    }

    #[test]
    fn summarize_gaming_msi_excludes_locked_audio_and_non_input_usb_devices() {
        let store = MockSystemStore::new();
        let gpu = seed_pci_device(
            &store,
            "VEN_10DE&DEV_2F04",
            "4&GPU&0&0000",
            "Display",
            DISPLAY_CLASS_GUID,
            "nvlddmkm",
            "NVIDIA GeForce RTX 5070",
            true,
        );
        let nic = seed_pci_device(
            &store,
            "VEN_10EC&DEV_8125",
            "4&NIC&0&0000",
            "Net",
            NET_CLASS_GUID,
            "rt25cx21",
            "Realtek PCIe 2.5GbE Family Controller",
            true,
        );
        let mouse_usb = seed_pci_device(
            &store,
            "VEN_1022&DEV_15B6",
            "4&MOUSE&0&0000",
            "USB",
            "{36fc9e60-c465-11cf-8056-444553540000}",
            "USBXHCI",
            "AMD USB 3.10 eXtensible Host Controller",
            true,
        );
        let unused_usb = seed_pci_device(
            &store,
            "VEN_1022&DEV_15B7",
            "4&UNUSED&0&0000",
            "USB",
            "{36fc9e60-c465-11cf-8056-444553540000}",
            "USBXHCI",
            "AMD USB 3.10 eXtensible Host Controller",
            true,
        );
        let hda = seed_pci_device(
            &store,
            "VEN_10DE&DEV_2F80",
            "4&HDA&0&0000",
            "System",
            "{4d36e97d-e325-11ce-bfc1-08002be10318}",
            "HDAudBus",
            "High Definition Audio Controller",
            true,
        );
        let _nvme = seed_pci_device(
            &store,
            "VEN_144D&DEV_A80A",
            "4&NVME&0&0000",
            "SCSIAdapter",
            "{4d36e97b-e325-11ce-bfc1-08002be10318}",
            "stornvme",
            "Standard NVM Express Controller",
            true,
        );

        let set_msi = |id: &str, raw: u32| {
            let path = format!(r"SYSTEM\CurrentControlSet\Enum\{id}\{MSI_SUBKEY}");
            store.seed(RegHive::Hklm, &path, MSI_SUPPORTED_VALUE, RegValue::Dword(raw));
        };
        set_msi(&gpu, 1);
        set_msi(&nic, 1);
        set_msi(&mouse_usb, 1);
        // Non-gaming / audio devices on legacy IRQ (MSISupported = 0) must not count.
        set_msi(&unused_usb, 0);
        set_msi(&hda, 0);

        let mut usb_map = HashMap::new();
        usb_map.insert(
            mouse_usb.clone(),
            vec![
                AttachedUsbDevice {
                    kind: PeripheralKind::Mouse,
                    name: "Wireless Mouse 8K".to_string(),
                    vid_pid: Some("046D:C547".to_string()),
                    mi_index: Some(0),
                },
                AttachedUsbDevice {
                    kind: PeripheralKind::Keyboard,
                    name: "Wooting 60HE".to_string(),
                    vid_pid: Some("31E3:1310".to_string()),
                    mi_index: Some(0),
                },
            ],
        );
        // Audio-only USB controller stays out of the gaming set.
        usb_map.insert(
            unused_usb.clone(),
            vec![AttachedUsbDevice {
                kind: PeripheralKind::Audio,
                name: "USB Headset".to_string(),
                vid_pid: Some("1234:5678".to_string()),
                mi_index: Some(0),
            }],
        );

        let mut devs = read_irq_devices(&store, 16, &usb_map).expect("scan should succeed");
        // Even synthetic locked PCI devices stamped with a gaming category are rejected.
        devs.push(IrqDevice {
            instance_id: "PCI\\VEN_144D&DEV_A80A\\4&FAKE&0&0000".to_string(),
            hardware_id: "VEN_144D&DEV_A80A".to_string(),
            instance_subkey: "4&FAKE&0&0000".to_string(),
            reg_base_path: String::new(),
            display_name: "Locked NVMe".to_string(),
            category: IrqCategory::Nic,
            service: "stornvme".to_string(),
            class_name: "SCSIAdapter".to_string(),
            class_guid: "{4d36e97b-e325-11ce-bfc1-08002be10318}".to_string(),
            msi_supported_raw: Some(0),
            msi_enabled: false,
            msi_supported: true,
            device_policy_raw: None,
            affinity_mode: IrqAffinityMode::Default,
            affinity_raw_bytes: None,
            affinity_mask: None,
            affinity_cpus: Vec::new(),
            attached_peripherals: Vec::new(),
            controller_bus_type: None,
            pci_location: None,
            vid_pid: None,
        });
        devs.push(IrqDevice {
            instance_id: "PCI\\VEN_8086&DEV_9999\\4&SYS&0&0000".to_string(),
            hardware_id: "VEN_8086&DEV_9999".to_string(),
            instance_subkey: "4&SYS&0&0000".to_string(),
            reg_base_path: String::new(),
            display_name: "Locked PCIe Bridge".to_string(),
            category: IrqCategory::Gpu,
            service: "pci".to_string(),
            class_name: "System".to_string(),
            class_guid: "{4d36e97d-e325-11ce-bfc1-08002be10318}".to_string(),
            msi_supported_raw: Some(0),
            msi_enabled: false,
            msi_supported: true,
            device_policy_raw: None,
            affinity_mode: IrqAffinityMode::Default,
            affinity_raw_bytes: None,
            affinity_mask: None,
            affinity_cpus: Vec::new(),
            attached_peripherals: Vec::new(),
            controller_bus_type: None,
            pci_location: None,
            vid_pid: None,
        });
        // Duplicate of an already-counted gaming device must not double-count.
        devs.push(devs[0].clone());

        assert_eq!(
            summarize_gaming_msi(&devs),
            GamingMsiSummary {
                total: 3,
                enabled: 3,
                needed: 0,
                undeclared: 0,
            }
        );

        // Eligible gaming device on legacy IRQ counts as needed; undeclared counts separately.
        if let Some(nic_dev) = devs
            .iter_mut()
            .find(|d| d.instance_id.eq_ignore_ascii_case(&nic))
        {
            nic_dev.msi_enabled = false;
        }
        if let Some(mouse_dev) = devs
            .iter_mut()
            .find(|d| d.instance_id.eq_ignore_ascii_case(&mouse_usb))
        {
            mouse_dev.msi_supported = false;
            mouse_dev.msi_enabled = false;
        }
        assert_eq!(
            summarize_gaming_msi(&devs),
            GamingMsiSummary {
                total: 2,
                enabled: 1,
                needed: 1,
                undeclared: 1,
            }
        );
    }

    fn make_test_irq_device(
        id: &str,
        category: IrqCategory,
        peripherals: Vec<PeripheralKind>,
    ) -> IrqDevice {
        IrqDevice {
            instance_id: id.to_string(),
            hardware_id: "VEN_1022&DEV_15B6".to_string(),
            instance_subkey: "4&0&0".to_string(),
            reg_base_path: String::new(),
            display_name: id.to_string(),
            category,
            service: match category {
                IrqCategory::Gpu => "nvlddmkm",
                IrqCategory::UsbXhci => "USBXHCI",
                IrqCategory::Nic => "e2fexpress",
                IrqCategory::Audio => "HDAudBus",
            }
            .to_string(),
            class_name: String::new(),
            class_guid: String::new(),
            msi_supported_raw: Some(1),
            msi_enabled: true,
            msi_supported: true,
            device_policy_raw: None,
            affinity_mode: IrqAffinityMode::Default,
            affinity_raw_bytes: None,
            affinity_mask: None,
            affinity_cpus: Vec::new(),
            attached_peripherals: peripherals
                .into_iter()
                .map(|kind| AttachedUsbDevice {
                    kind,
                    name: format!("{kind:?}"),
                    vid_pid: None,
                    mi_index: None,
                })
                .collect(),
            controller_bus_type: None,
            pci_location: None,
            vid_pid: None,
        }
    }

    #[test]
    fn tail_pin_plan_8c_16t_single_ccd_9800x3d() {
        let cores: Vec<PhysicalCoreTopology> = (0..8)
            .map(|c| PhysicalCoreTopology {
                mask: 0b11u64 << (c * 2),
                efficiency_class: 0,
            })
            .collect();
        let l3 = vec![L3CacheDomain {
            mask: 0xFFFF,
            cache_size_bytes: 96 * 1024 * 1024,
        }];
        let primary = select_primary_gaming_cores(&cores, &l3);
        assert_eq!(primary, vec![2, 4, 6, 8, 10, 12, 14]);
        assert_eq!(
            fallback_primary_gaming_cores(8, 16, "single_ccd_or_uniform"),
            primary
        );

        let devs = vec![
            make_test_irq_device("GPU0", IrqCategory::Gpu, vec![]),
            make_test_irq_device("USB_MOUSE", IrqCategory::UsbXhci, vec![PeripheralKind::Mouse]),
            make_test_irq_device("USB_KB", IrqCategory::UsbXhci, vec![PeripheralKind::Keyboard]),
        ];
        let plan = plan_gaming_pins(&devs, &primary);
        assert_eq!(plan.pins.get("USB_MOUSE"), Some(&14));
        assert_eq!(plan.pins.get("GPU0"), Some(&12));
        assert_eq!(plan.pins.get("USB_KB"), Some(&10));
    }

    #[test]
    fn tail_pin_plan_8c_8t_smt_off() {
        let cores: Vec<PhysicalCoreTopology> = (0..8)
            .map(|c| PhysicalCoreTopology {
                mask: 1u64 << c,
                efficiency_class: 0,
            })
            .collect();
        let primary = select_primary_gaming_cores(&cores, &[]);
        assert_eq!(primary, vec![1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(
            fallback_primary_gaming_cores(8, 8, "single_ccd_or_uniform"),
            primary
        );

        let devs = vec![
            make_test_irq_device("GPU0", IrqCategory::Gpu, vec![]),
            make_test_irq_device("USB_MOUSE", IrqCategory::UsbXhci, vec![PeripheralKind::Mouse]),
            make_test_irq_device("USB_KB", IrqCategory::UsbXhci, vec![PeripheralKind::Keyboard]),
        ];
        let plan = plan_gaming_pins(&devs, &primary);
        assert_eq!(plan.pins.get("USB_MOUSE"), Some(&7));
        assert_eq!(plan.pins.get("GPU0"), Some(&6));
        assert_eq!(plan.pins.get("USB_KB"), Some(&5));
    }

    #[test]
    fn tail_pin_plan_6c_12t_single_ccd() {
        let primary = fallback_primary_gaming_cores(6, 12, "single_ccd_or_uniform");
        assert_eq!(primary, vec![2, 4, 6, 8, 10]);

        let devs = vec![
            make_test_irq_device("GPU0", IrqCategory::Gpu, vec![]),
            make_test_irq_device("USB_MOUSE", IrqCategory::UsbXhci, vec![PeripheralKind::Mouse]),
            make_test_irq_device("USB_KB", IrqCategory::UsbXhci, vec![PeripheralKind::Keyboard]),
        ];
        let plan = plan_gaming_pins(&devs, &primary);
        assert_eq!(plan.pins.get("USB_MOUSE"), Some(&10));
        assert_eq!(plan.pins.get("GPU0"), Some(&8));
        assert_eq!(plan.pins.get("USB_KB"), Some(&6));
    }

    #[test]
    fn tail_pin_plan_4c_8t() {
        let primary = fallback_primary_gaming_cores(4, 8, "single_ccd_or_uniform");
        assert_eq!(primary, vec![2, 4, 6]);

        let devs = vec![
            make_test_irq_device("GPU0", IrqCategory::Gpu, vec![]),
            make_test_irq_device("USB_MOUSE", IrqCategory::UsbXhci, vec![PeripheralKind::Mouse]),
            make_test_irq_device("USB_KB", IrqCategory::UsbXhci, vec![PeripheralKind::Keyboard]),
        ];
        let plan = plan_gaming_pins(&devs, &primary);
        assert_eq!(plan.pins.get("USB_MOUSE"), Some(&6));
        assert_eq!(plan.pins.get("GPU0"), Some(&4));
        assert_eq!(plan.pins.get("USB_KB"), Some(&2));
    }

    #[test]
    fn tail_pin_plan_low_core_3c_6t_and_2c_4t_never_touch_cpu0() {
        let devs = vec![
            make_test_irq_device("GPU0", IrqCategory::Gpu, vec![]),
            make_test_irq_device("USB_MOUSE", IrqCategory::UsbXhci, vec![PeripheralKind::Mouse]),
            make_test_irq_device("USB_KB", IrqCategory::UsbXhci, vec![PeripheralKind::Keyboard]),
        ];

        // 3C/6T -> primary [2, 4] -> Mouse 4, GPU 2, separate KB 2
        let p3 = fallback_primary_gaming_cores(3, 6, "single_ccd_or_uniform");
        assert_eq!(p3, vec![2, 4]);
        let plan3 = plan_gaming_pins(&devs, &p3);
        assert_eq!(plan3.pins.get("USB_MOUSE"), Some(&4));
        assert_eq!(plan3.pins.get("GPU0"), Some(&2));
        assert_eq!(plan3.pins.get("USB_KB"), Some(&2));
        assert!(plan3.pins.values().all(|&c| c > 0));

        // 2C/4T -> primary [2] -> Mouse 2, GPU 2, KB 2 (never touches CPU 0)
        let p2 = fallback_primary_gaming_cores(2, 4, "single_ccd_or_uniform");
        assert_eq!(p2, vec![2]);
        let plan2 = plan_gaming_pins(&devs, &p2);
        assert_eq!(plan2.pins.get("USB_MOUSE"), Some(&2));
        assert_eq!(plan2.pins.get("GPU0"), Some(&2));
        assert_eq!(plan2.pins.get("USB_KB"), Some(&2));
        assert!(plan2.pins.values().all(|&c| c > 0));

        // Empty cores -> stages no pins cleanly without panicking
        let plan_empty = plan_gaming_pins(&devs, &[]);
        assert!(plan_empty.pins.is_empty());
    }

    #[test]
    fn tail_pin_plan_dual_ccd_x3d_selects_larger_vcache_ccd_even_when_enumerated_second() {
        let cores: Vec<PhysicalCoreTopology> = (0..16)
            .map(|c| PhysicalCoreTopology {
                mask: 0b11u64 << (c * 2),
                efficiency_class: 0,
            })
            .collect();
        // Enumerate CCD1 (32 MB, threads 16..31) BEFORE CCD0 (96 MB V-Cache, threads 0..15).
        let l3 = vec![
            L3CacheDomain {
                mask: 0xFFFF_0000,
                cache_size_bytes: 32 * 1024 * 1024,
            },
            L3CacheDomain {
                mask: 0x0000_FFFF,
                cache_size_bytes: 96 * 1024 * 1024,
            },
        ];
        let primary = select_primary_gaming_cores(&cores, &l3);
        assert_eq!(primary, vec![2, 4, 6, 8, 10, 12, 14]);
        assert!(primary.iter().all(|&c| c < 16));

        let devs = vec![
            make_test_irq_device("GPU0", IrqCategory::Gpu, vec![]),
            make_test_irq_device("USB_MOUSE", IrqCategory::UsbXhci, vec![PeripheralKind::Mouse]),
            make_test_irq_device("USB_KB", IrqCategory::UsbXhci, vec![PeripheralKind::Keyboard]),
        ];
        let plan = plan_gaming_pins(&devs, &primary);
        assert_eq!(plan.pins.get("USB_MOUSE"), Some(&14));
        assert_eq!(plan.pins.get("GPU0"), Some(&12));
        assert_eq!(plan.pins.get("USB_KB"), Some(&10));
        assert!(plan.pins.values().all(|&c| c < 16));

        // Verify fallback helper matches for dual-CCD X3D
        assert_eq!(
            fallback_primary_gaming_cores(16, 32, "likely_dual_ccd_x3d"),
            vec![2, 4, 6, 8, 10, 12, 14]
        );
    }

    #[test]
    fn tail_pin_plan_intel_hybrid_contiguous_and_interleaved_arrow_lake_skip_ecores() {
        let devs = vec![
            make_test_irq_device("GPU0", IrqCategory::Gpu, vec![]),
            make_test_irq_device("USB_MOUSE", IrqCategory::UsbXhci, vec![PeripheralKind::Mouse]),
            make_test_irq_device("USB_KB", IrqCategory::UsbXhci, vec![PeripheralKind::Keyboard]),
        ];

        // 14900K-style contiguous 8P (SMT, eff=1, threads 0..15) + 16E (eff=0, threads 16..31)
        let mut rpl_cores = Vec::new();
        for p in 0..8 {
            rpl_cores.push(PhysicalCoreTopology {
                mask: 0b11u64 << (p * 2),
                efficiency_class: 1,
            });
        }
        for e in 0..16 {
            rpl_cores.push(PhysicalCoreTopology {
                mask: 1u64 << (16 + e),
                efficiency_class: 0,
            });
        }
        let rpl_l3 = vec![L3CacheDomain {
            mask: 0xFFFF_FFFF,
            cache_size_bytes: 36 * 1024 * 1024,
        }];
        let rpl_primary = select_primary_gaming_cores(&rpl_cores, &rpl_l3);
        assert_eq!(rpl_primary, vec![2, 4, 6, 8, 10, 12, 14]);
        let rpl_plan = plan_gaming_pins(&devs, &rpl_primary);
        assert_eq!(rpl_plan.pins.get("USB_MOUSE"), Some(&14));
        assert_eq!(rpl_plan.pins.get("GPU0"), Some(&12));
        assert_eq!(rpl_plan.pins.get("USB_KB"), Some(&10));
        assert!(rpl_plan.pins.values().all(|&c| c < 16));

        // Arrow Lake Core Ultra 200S-style interleaved 8P (no SMT, eff=1) + 16E (eff=0)
        // P-cores at indices: 0, 1, 6, 7, 12, 13, 18, 19; E-cores fill the gaps.
        let p_indices = [0u32, 1, 6, 7, 12, 13, 18, 19];
        let arl_cores: Vec<PhysicalCoreTopology> = (0u32..24)
            .map(|idx| PhysicalCoreTopology {
                mask: 1u64 << idx,
                efficiency_class: if p_indices.contains(&idx) { 1 } else { 0 },
            })
            .collect();
        let arl_l3 = vec![L3CacheDomain {
            mask: (1u64 << 24) - 1,
            cache_size_bytes: 36 * 1024 * 1024,
        }];
        let arl_primary = select_primary_gaming_cores(&arl_cores, &arl_l3);
        assert_eq!(arl_primary, vec![1, 6, 7, 12, 13, 18, 19]);
        let arl_plan = plan_gaming_pins(&devs, &arl_primary);
        assert_eq!(arl_plan.pins.get("USB_MOUSE"), Some(&19));
        assert_eq!(arl_plan.pins.get("GPU0"), Some(&18));
        assert_eq!(arl_plan.pins.get("USB_KB"), Some(&13));
        assert!(arl_plan.pins.values().all(|c| p_indices.contains(c) && *c != 0));
    }

    #[test]
    fn tail_pin_plan_shared_mouse_and_keyboard_controller() {
        let primary = vec![2, 4, 6, 8, 10, 12, 14];
        let devs = vec![
            make_test_irq_device("GPU0", IrqCategory::Gpu, vec![]),
            make_test_irq_device(
                "USB_SHARED",
                IrqCategory::UsbXhci,
                vec![PeripheralKind::Mouse, PeripheralKind::Keyboard],
            ),
        ];
        let plan = plan_gaming_pins(&devs, &primary);
        assert_eq!(plan.pins.len(), 2);
        assert_eq!(plan.pins.get("USB_SHARED"), Some(&14));
        assert_eq!(plan.pins.get("GPU0"), Some(&12));
        assert!(plan.notes.iter().any(|n| n.contains("share a USB controller")));
    }

    #[test]
    fn retain_present_irq_devices_excludes_non_present_bios_disabled_wifi() {
        let mut devs = vec![
            make_test_irq_device(
                r"PCI\VEN_10DE&DEV_2702&SUBSYS_89341043&REV_A1\4&1111&0&0008",
                IrqCategory::Gpu,
                vec![],
            ),
            make_test_irq_device(
                r"PCI\VEN_10EC&DEV_8125&SUBSYS_88E11043&REV_0C\01000000684CE00000",
                IrqCategory::Nic,
                vec![],
            ),
            make_test_irq_device(
                r"PCI\VEN_14C3&DEV_0616&SUBSYS_E0CD105B&REV_00\6&769BCDD&0&00580011",
                IrqCategory::Nic,
                vec![],
            ),
        ];
        devs[2].display_name = "MediaTek Wi-Fi 6E MT7922 (RZ616) 160MHz Wireless LAN Card".into();

        let present: HashSet<String> = [
            r"PCI\VEN_10DE&DEV_2702&SUBSYS_89341043&REV_A1\4&1111&0&0008".to_string(),
            r"PCI\VEN_10EC&DEV_8125&SUBSYS_88E11043&REV_0C\01000000684CE00000".to_string(),
        ]
        .into_iter()
        .collect();

        retain_present_irq_devices(&mut devs, &present);

        assert_eq!(devs.len(), 2);
        assert!(devs.iter().all(|d| !d.display_name.contains("MediaTek")));
        assert!(devs.iter().any(|d| d.instance_id.contains("VEN_10EC")));
    }

    #[test]
    fn fallback_primary_gaming_cores_refuses_to_guess_ecores_on_smt_off_hybrid() {
        // Intel Core Ultra 9 285K (24C/24T, SMT off, hybrid_p_e) without Win32 EfficiencyClass
        assert!(fallback_primary_gaming_cores(24, 24, "hybrid_p_e").is_empty());
        // Hybrid WITH SMT still derives P-cores
        assert!(!fallback_primary_gaming_cores(24, 32, "hybrid_p_e").is_empty());
    }

    #[test]
    fn auto_isolate_and_masks_stay_safe_across_4c_6c_32t_and_over_64t_cpus() {
        let devs = vec![
            make_test_irq_device("GPU0", IrqCategory::Gpu, vec![]),
            make_test_irq_device("USB_MOUSE", IrqCategory::UsbXhci, vec![PeripheralKind::Mouse]),
            make_test_irq_device("USB_KB", IrqCategory::UsbXhci, vec![PeripheralKind::Keyboard]),
        ];

        for (phys, logical, expected_step) in [
            (4usize, 4usize, 1u32),
            (4, 8, 2),
            (6, 6, 1),
            (6, 12, 2),
            (16, 32, 2),
            (48, 96, 2),
            (64, 128, 2),
        ] {
            let cores = fallback_primary_gaming_cores(phys, logical, "single_ccd_or_uniform");
            assert!(!cores.is_empty(), "expected non-empty cores for {phys}C/{logical}T");
            assert!(
                cores.iter().all(|&c| c > 0 && c < 64),
                "CPU 0 or >=64 leaked for {phys}C/{logical}T: {cores:?}"
            );
            if expected_step == 2 {
                assert!(
                    cores.iter().all(|&c| c % 2 == 0),
                    "SMT CPU {phys}C/{logical}T must emit only primary even threads (no CPU 1 sibling): {cores:?}"
                );
            }
            let plan = plan_gaming_pins(&devs, &cores);
            assert!(
                plan.pins.values().all(|&c| c > 0 && c < 64),
                "Auto-Isolate chose CPU 0 or >=64 for {phys}C/{logical}T: {:?}",
                plan.pins
            );
            for &cpu in plan.pins.values() {
                let mask = cpus_to_mask(&[cpu], logical).expect("valid KAFFINITY mask");
                assert_eq!(mask, 1u64 << cpu);
            }
        }

        // >64-thread CPU still rejects CPU index >= 64 without shifting overflow.
        assert!(cpus_to_mask(&[64], 128).is_err());
        assert!(cpus_to_mask(&[127], 128).is_err());
        assert_eq!(cpus_to_mask(&[63], 128).unwrap(), 1u64 << 63);
    }
}
