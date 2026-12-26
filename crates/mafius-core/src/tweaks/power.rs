use crate::snapshot::{SnapshotError, SnapshotManager};
use crate::store::{StoreError, SystemStore};
use crate::types::{ApplyItemResult, RegHive, RegValue, RevertOperation, TweakDiffItem};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;

// --- Canonical Windows Power Plan & Setting GUIDs ---

pub const SCHEME_BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
pub const SCHEME_HIGH_PERF: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
pub const SCHEME_ULTIMATE_PERF: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";

pub const MAFIUS_PLAN_NAME: &str = "Mafius Performance";
pub const MAFIUS_PLAN_SCHEMA_TAG: &str = "[mafius-v2]";
pub const MAFIUS_PLAN_DESC: &str =
    "Clean gaming latency profile built from Windows Balanced [mafius-v2]";

pub const SUB_PROCESSOR: &str = "54533251-82be-4824-96c1-47b60b740d00";
pub const SETTING_PROCTHROTTLEMIN: &str = "893dee8e-2bef-41e0-89c6-b55d0929964c";
pub const SETTING_PERFEPP: &str = "36687f9e-e3a5-4dbf-b1dc-15eb381c6863";
pub const SETTING_CPMINCORES: &str = "0cc5b647-c1df-4637-891a-dec35c318583";
pub const SETTING_IDLEDISABLE: &str = "5d76a2ca-e8c0-402f-a133-2158492d58ad";

pub const SUB_PCIEXPRESS: &str = "501a4d13-42af-4429-9fd1-a8218c268e20";
pub const SETTING_ASPM: &str = "ee12f906-d277-404b-b6da-e5fa1a576df5";

pub const SUB_USB: &str = "2a737441-1930-4402-8d77-b2bebba308a3";
pub const SETTING_USBSELECTIVESUSPEND: &str = "48e6b7a6-50f5-4782-a5d4-53bb8f07e226";
pub const SETTING_USB3_LPM: &str = "d4e98f31-5ffe-4ce1-be31-1b38b384c009";

pub const SUB_DISK: &str = "0012ee47-9041-4b5d-9b77-535fba8b1442";
pub const SETTING_DISK_IDLE: &str = "6738e2c4-e8a5-4a42-b16a-e040e769756e";
pub const SETTING_AHCI_LPM_HIPM_DIPM: &str = "0b2d69d7-a2a1-449c-9680-f91c70521c60";
pub const SETTING_AHCI_LPM_ADAPTIVE: &str = "dab60367-53fe-4fbc-825e-521d069d2456";
pub const SETTING_NVME_PRIMARY_IDLE_TIMEOUT: &str = "d639518a-e56d-4345-8af2-b9f32fb26109";
pub const SETTING_NVME_SECONDARY_IDLE_TIMEOUT: &str = "d3d55efd-c1ff-424e-9dc3-441be7833010";
pub const SETTING_NVME_PRIMARY_LATENCY_TOLERANCE: &str = "fc95af4d-40e7-4b6d-835a-56d131dbc80e";
pub const SETTING_NVME_SECONDARY_LATENCY_TOLERANCE: &str = "dbc9e238-6de9-49e3-92cd-8c2b4946b472";

pub const SETTING_IDLEDEMOTE: &str = "4b92d758-5a24-4851-a470-815d78aee119";
pub const SETTING_IDLEPROMOTE: &str = "7b224883-b3cc-4d79-819f-8374152cbe7c";
pub const SETTING_PERFBOOSTPOL: &str = "45bcc044-d885-43e2-8605-ee0ec6e96b59";
pub const SETTING_LATENCY_HINT_EPP: &str = "4b70f900-cdd9-4e66-aa26-ae8417f98173";
pub const SETTING_LATENCY_HINT_PERF: &str = "619b7505-003b-4e82-b7a6-4dd29c300971";

// Core-parking tuning (skipped on dual-CCD X3D & Intel hybrid P/E CPUs)
pub const SETTING_CPINCREASETIME: &str = "2ddd5a84-5a71-437e-912a-db0b8c788732";
pub const SETTING_CPDECREASETIME: &str = "dfd10d17-d5eb-45dd-877a-9a34ddd15c82";
pub const SETTING_CPOVERUTIL: &str = "943c8cb6-6f93-4227-ad87-e9a3feec08d1";

// Class 1 / Class 2 hetero mirrors (under SUB_PROCESSOR)
pub const SETTING_CPMINCORES_C1: &str = "0cc5b647-c1df-4637-891a-dec35c318584";
pub const SETTING_PROCTHROTTLEMIN_C1: &str = "893dee8e-2bef-41e0-89c6-b55d0929964d";
pub const SETTING_PROCTHROTTLEMIN_C2: &str = "893dee8e-2bef-41e0-89c6-b55d0929964e";
pub const SETTING_PERFEPP_C1: &str = "36687f9e-e3a5-4dbf-b1dc-15eb381c6864";
pub const SETTING_PERFEPP_C2: &str = "36687f9e-e3a5-4dbf-b1dc-15eb381c6865";
pub const SETTING_LATENCY_HINT_EPP_C1: &str = "4b70f900-cdd9-4e66-aa26-ae8417f98174";
pub const SETTING_LATENCY_HINT_PERF_C1: &str = "619b7505-003b-4e82-b7a6-4dd29c300972";

pub const SUB_IDLERESILIENCY: &str = "2e601130-5351-4d9d-8e04-252966bad054";
pub const SETTING_DEEP_SLEEP: &str = "d502f7ee-1dc7-4efd-a55d-f04b6f5c0545";

pub const SUB_SLEEP: &str = "238c9fa8-0aad-41ed-83f4-97be242c8f20";
pub const SETTING_STANDBY_IDLE: &str = "29f6c1db-86da-48c5-9fdb-f2b67b1f44da";
pub const SETTING_ALLOW_STANDBY: &str = "abfc2519-3608-4c2a-94ea-171b0ed546ab";
pub const SETTING_HYBRID_SLEEP: &str = "94ac6d29-73ce-41a6-809f-6363ba21b47e";
pub const SETTING_HIBERNATE_IDLE: &str = "9d7815a6-7ee4-497e-8888-515a05f02364";
pub const SETTING_UNATTENDED_SLEEP: &str = "7bc4a2f9-d8fc-4469-b07b-33eb785aaca0";
pub const SETTING_REMOTE_FILE_SLEEP: &str = "d4c1d4c8-d5cc-43d3-b83e-fc51215cb04d";

pub const SUB_VIDEO: &str = "7516b95f-f776-4464-8c53-06167f40cc99";
pub const SETTING_VIDEO_IDLE: &str = "3c0bc021-c8a8-4e07-a973-6b14cbcb2b7e";
pub const SETTING_VIDEO_DIM: &str = "17aaa29b-8b43-4b94-aafe-35f64daaf1ee";
pub const SETTING_VIDEO_CONLOCK: &str = "8ec4b3a5-6868-48c2-be75-4f3044be88a7";

pub const POWER_USER_SCHEMES_PATH: &str =
    r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";
pub const USB_ENUM_PATH: &str = r"SYSTEM\CurrentControlSet\Enum\USB";

// Canonical AC values
pub const PROCTHROTTLEMIN_OPTIMAL: u32 = 100;
pub const PROCTHROTTLEMIN_DEFAULT: u32 = 5;
pub const PERFEPP_MAX_PERF: u32 = 0;
pub const PERFEPP_BALANCED: u32 = 50;
pub const CPMINCORES_UNPARKED: u32 = 100;
pub const CPMINCORES_DEFAULT: u32 = 5;
pub const IDLEDISABLE_ENABLED_CSTATES: u32 = 0;
pub const IDLEDISABLE_DISABLED_CSTATES: u32 = 1;
pub const ASPM_OFF: u32 = 0;
pub const ASPM_MODERATE: u32 = 1;
pub const ASPM_MAX_SAVINGS: u32 = 2;
pub const USB_SUSPEND_OFF: u32 = 0;
pub const USB_SUSPEND_ON: u32 = 1;

// USB filter allowlist / denylist
const ALLOWED_USB_SERVICES: &[&str] = &["usbxhci", "usbhub3", "usbhub", "hidusb"];
const ALLOWED_USB_CLASSES: &[&str] = &["usb", "hidclass"];
const EXCLUDED_USB_SERVICES: &[&str] = &[
    "usbstor",
    "uaspstor",
    "usbprint",
    "usbvideo",
    "usbaudio",
    "bthusb",
];
const EXCLUDED_USB_CLASSES: &[&str] = &[
    "diskdrive",
    "printer",
    "image",
    "camera",
    "media",
    "bluetooth",
    "net",
    "wpd",
];

// --- Types ---

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerSchemeInfo {
    pub guid: String,
    pub name: String,
    pub is_active: bool,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsbPowerDevice {
    pub device_name: String,
    pub instance_id: String,
    pub reg_params_path: String,
    pub enhanced_pm_enabled: Option<bool>,
    pub raw_value: Option<u32>,
    pub service: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerTweaksState {
    pub active_scheme_guid: String,
    pub active_scheme_name: String,
    pub mafius_plan_exists: bool,
    pub mafius_plan_guid: Option<String>,
    pub is_using_mafius_plan: bool,
    #[serde(default)]
    pub mafius_plan_is_legacy: bool,
    #[serde(default)]
    pub mafius_plan_duplicates: usize,

    pub min_processor_state: u32,
    pub min_processor_state_raw: Option<u32>,
    pub epp: u32,
    pub epp_raw: Option<u32>,
    pub core_parking_min_cores: u32,
    pub core_parking_raw: Option<u32>,
    pub idle_disable: u32,
    pub idle_disable_raw: Option<u32>,

    pub pcie_aspm: u32,
    pub pcie_aspm_raw: Option<u32>,
    pub usb_selective_suspend: u32,
    pub usb_selective_suspend_raw: Option<u32>,

    pub usb_devices: Vec<UsbPowerDevice>,
    pub usb_enhanced_pm_disabled_count: usize,
    pub usb_enhanced_pm_all_off: bool,

    pub topology_hint: String,
    pub core_parking_locked: bool,
    pub core_parking_lock_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerTweaksDesired {
    pub ensure_mafius_plan: bool,
    pub min_processor_state: u32,
    pub epp: u32,
    pub core_parking_min_cores: u32,
    pub idle_disable: u32,
    pub pcie_aspm: u32,
    pub usb_selective_suspend: u32,
    /// `None` leaves per-device EnhancedPowerManagementEnabled completely untouched.
    #[serde(default)]
    pub usb_enhanced_pm_off: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyPowerTweaksResult {
    pub snapshot_id: Option<String>,
    pub snapshot_label: String,
    pub results: Vec<ApplyItemResult>,
    pub all_verified: bool,
    pub updated_state: PowerTweaksState,
    pub reboot_required: bool,
}

/// Abstraction over Windows `powercfg` commands so all power plan, GUID,
/// diff, snapshot, and rollback logic is unit-testable without mutating
/// live Windows power plans.
pub trait PowerControl: Send + Sync {
    fn list_schemes(&self) -> Result<Vec<PowerSchemeInfo>, StoreError>;
    fn get_active_scheme(&self) -> Result<PowerSchemeInfo, StoreError>;
    fn set_active_scheme(&self, scheme_guid: &str) -> Result<(), StoreError>;
    fn duplicate_scheme(
        &self,
        source_guid: &str,
        new_name: &str,
    ) -> Result<PowerSchemeInfo, StoreError>;
    fn delete_scheme(&self, scheme_guid: &str) -> Result<(), StoreError>;
    fn read_ac_value(
        &self,
        store: &dyn SystemStore,
        scheme_guid: &str,
        subgroup_guid: &str,
        setting_guid: &str,
    ) -> Result<Option<u32>, StoreError>;
    fn set_ac_value(
        &self,
        scheme_guid: &str,
        subgroup_guid: &str,
        setting_guid: &str,
        value: u32,
    ) -> Result<(), StoreError>;
}

// --- Deterministic In-Memory MockPowerControl ---

#[derive(Debug)]
pub struct MockPowerControl {
    schemes: Mutex<Vec<PowerSchemeInfo>>,
    active_guid: Mutex<String>,
    ac_values: Mutex<HashMap<(String, String, String), u32>>,
    clone_counter: Mutex<u32>,
    cloned_sources: Mutex<Vec<String>>,
    deleted_guids: Mutex<Vec<String>>,
    event_log: Mutex<Vec<String>>,
    fail_set_ac_setting: Mutex<Option<String>>,
    fail_set_active: Mutex<bool>,
}

impl Default for MockPowerControl {
    fn default() -> Self {
        Self::new_with_balanced()
    }
}

impl MockPowerControl {
    pub fn new_with_balanced() -> Self {
        let schemes = vec![
            PowerSchemeInfo {
                guid: SCHEME_BALANCED.to_string(),
                name: "Balanced".to_string(),
                is_active: true,
                description: Some("Automatically balances performance with energy consumption.".to_string()),
            },
            PowerSchemeInfo {
                guid: SCHEME_HIGH_PERF.to_string(),
                name: "High performance".to_string(),
                is_active: false,
                description: Some("Favors performance, but may use more energy.".to_string()),
            },
        ];
        let mut ac = HashMap::new();
        for (sub, set, val) in [
            (SUB_PROCESSOR, SETTING_PROCTHROTTLEMIN, PROCTHROTTLEMIN_DEFAULT),
            (SUB_PROCESSOR, SETTING_PERFEPP, PERFEPP_BALANCED),
            (SUB_PROCESSOR, SETTING_CPMINCORES, CPMINCORES_DEFAULT),
            (SUB_PROCESSOR, SETTING_IDLEDISABLE, IDLEDISABLE_ENABLED_CSTATES),
            (SUB_PCIEXPRESS, SETTING_ASPM, ASPM_MODERATE),
            (SUB_USB, SETTING_USBSELECTIVESUSPEND, USB_SUSPEND_ON),
        ] {
            ac.insert(
                (
                    SCHEME_BALANCED.to_ascii_lowercase(),
                    sub.to_ascii_lowercase(),
                    set.to_ascii_lowercase(),
                ),
                val,
            );
        }
        Self {
            schemes: Mutex::new(schemes),
            active_guid: Mutex::new(SCHEME_BALANCED.to_string()),
            ac_values: Mutex::new(ac),
            clone_counter: Mutex::new(1),
            cloned_sources: Mutex::new(Vec::new()),
            deleted_guids: Mutex::new(Vec::new()),
            event_log: Mutex::new(Vec::new()),
            fail_set_ac_setting: Mutex::new(None),
            fail_set_active: Mutex::new(false),
        }
    }

    pub fn add_scheme(&self, guid: &str, name: &str, make_active: bool) {
        self.add_scheme_with_desc(guid, name, None, make_active);
    }

    pub fn add_scheme_with_desc(
        &self,
        guid: &str,
        name: &str,
        description: Option<&str>,
        make_active: bool,
    ) {
        let mut schemes = self.schemes.lock().expect("mock power schemes poisoned");
        let lower = guid.to_ascii_lowercase();
        if make_active {
            for s in schemes.iter_mut() {
                s.is_active = false;
            }
            *self.active_guid.lock().expect("mock active guid poisoned") = lower.clone();
        }
        schemes.push(PowerSchemeInfo {
            guid: lower,
            name: name.to_string(),
            is_active: make_active,
            description: description.map(|s| s.to_string()),
        });
    }

    pub fn set_fail_set_ac(&self, setting_guid: Option<&str>) {
        *self
            .fail_set_ac_setting
            .lock()
            .expect("mock fail_set_ac poisoned") = setting_guid.map(|s| s.to_ascii_lowercase());
    }

    pub fn set_fail_set_active(&self, fail: bool) {
        *self
            .fail_set_active
            .lock()
            .expect("mock fail_set_active poisoned") = fail;
    }

    pub fn deleted_guids(&self) -> Vec<String> {
        self.deleted_guids
            .lock()
            .expect("mock deleted guids poisoned")
            .clone()
    }

    pub fn event_log(&self) -> Vec<String> {
        self.event_log
            .lock()
            .expect("mock event log poisoned")
            .clone()
    }

    pub fn has_scheme(&self, guid: &str) -> bool {
        let schemes = self.schemes.lock().expect("mock power schemes poisoned");
        schemes.iter().any(|s| s.guid.eq_ignore_ascii_case(guid))
    }

    pub fn seed_ac(
        &self,
        scheme_guid: &str,
        subgroup_guid: &str,
        setting_guid: &str,
        value: u32,
    ) {
        let mut ac = self.ac_values.lock().expect("mock power ac poisoned");
        ac.insert(
            (
                scheme_guid.to_ascii_lowercase(),
                subgroup_guid.to_ascii_lowercase(),
                setting_guid.to_ascii_lowercase(),
            ),
            value,
        );
    }

    pub fn clone_calls(&self) -> u32 {
        *self.clone_counter.lock().expect("mock clone counter poisoned") - 1
    }

    pub fn cloned_sources(&self) -> Vec<String> {
        self.cloned_sources
            .lock()
            .expect("mock cloned sources poisoned")
            .clone()
    }

    pub fn remove_scheme(&self, guid: &str) {
        let mut schemes = self.schemes.lock().expect("mock power schemes poisoned");
        schemes.retain(|s| !s.guid.eq_ignore_ascii_case(guid));
    }
}

impl PowerControl for MockPowerControl {
    fn list_schemes(&self) -> Result<Vec<PowerSchemeInfo>, StoreError> {
        let active = self
            .active_guid
            .lock()
            .expect("mock active guid poisoned")
            .clone();
        let schemes = self.schemes.lock().expect("mock power schemes poisoned");
        Ok(schemes
            .iter()
            .map(|s| PowerSchemeInfo {
                guid: s.guid.clone(),
                name: s.name.clone(),
                is_active: s.guid.eq_ignore_ascii_case(&active),
                description: s.description.clone(),
            })
            .collect())
    }

    fn get_active_scheme(&self) -> Result<PowerSchemeInfo, StoreError> {
        let active = self
            .active_guid
            .lock()
            .expect("mock active guid poisoned")
            .clone();
        let schemes = self.schemes.lock().expect("mock power schemes poisoned");
        schemes
            .iter()
            .find(|s| s.guid.eq_ignore_ascii_case(&active))
            .map(|s| PowerSchemeInfo {
                guid: s.guid.clone(),
                name: s.name.clone(),
                is_active: true,
                description: s.description.clone(),
            })
            .ok_or_else(|| StoreError::Io(format!("Active scheme {active} not found")))
    }

    fn set_active_scheme(&self, scheme_guid: &str) -> Result<(), StoreError> {
        if *self
            .fail_set_active
            .lock()
            .expect("mock fail_set_active poisoned")
        {
            return Err(StoreError::Io("Simulated set_active_scheme failure".to_string()));
        }
        let lower = scheme_guid.to_ascii_lowercase();
        let mut schemes = self.schemes.lock().expect("mock power schemes poisoned");
        if !schemes.iter().any(|s| s.guid.eq_ignore_ascii_case(&lower)) {
            return Err(StoreError::Io(format!("Power scheme not found: {lower}")));
        }
        for s in schemes.iter_mut() {
            s.is_active = s.guid.eq_ignore_ascii_case(&lower);
        }
        *self.active_guid.lock().expect("mock active guid poisoned") = lower.clone();
        self.event_log
            .lock()
            .expect("mock event log poisoned")
            .push(format!("activate:{lower}"));
        Ok(())
    }

    fn duplicate_scheme(
        &self,
        source_guid: &str,
        new_name: &str,
    ) -> Result<PowerSchemeInfo, StoreError> {
        let src_lower = source_guid.to_ascii_lowercase();
        self.cloned_sources
            .lock()
            .expect("mock cloned sources poisoned")
            .push(src_lower.clone());
        let mut counter = self
            .clone_counter
            .lock()
            .expect("mock clone counter poisoned");
        let seq = *counter;
        *counter += 1;
        drop(counter);

        let new_guid = format!("a1b2c3d4-0000-4000-8000-{seq:012x}");

        // Copy AC values from source scheme to cloned scheme.
        let mut ac = self.ac_values.lock().expect("mock power ac poisoned");
        let to_copy: Vec<((String, String), u32)> = ac
            .iter()
            .filter(|((sch, _, _), _)| sch.eq_ignore_ascii_case(&src_lower))
            .map(|((_, sub, set), v)| ((sub.clone(), set.clone()), *v))
            .collect();
        for ((sub, set), v) in to_copy {
            ac.insert((new_guid.clone(), sub, set), v);
        }
        drop(ac);

        let info = PowerSchemeInfo {
            guid: new_guid.clone(),
            name: new_name.to_string(),
            is_active: false,
            description: if new_name.trim().eq_ignore_ascii_case(MAFIUS_PLAN_NAME) {
                Some(MAFIUS_PLAN_DESC.to_string())
            } else {
                None
            },
        };
        let mut schemes = self.schemes.lock().expect("mock power schemes poisoned");
        schemes.push(info.clone());
        self.event_log
            .lock()
            .expect("mock event log poisoned")
            .push(format!("duplicate:{src_lower}->{new_guid}"));
        Ok(info)
    }

    fn delete_scheme(&self, scheme_guid: &str) -> Result<(), StoreError> {
        let lower = scheme_guid.to_ascii_lowercase();
        let active = self
            .active_guid
            .lock()
            .expect("mock active guid poisoned")
            .clone();
        if active.eq_ignore_ascii_case(&lower) {
            return Err(StoreError::Io(format!(
                "Cannot delete active power scheme: {lower}"
            )));
        }
        let mut schemes = self.schemes.lock().expect("mock power schemes poisoned");
        schemes.retain(|s| !s.guid.eq_ignore_ascii_case(&lower));
        self.deleted_guids
            .lock()
            .expect("mock deleted guids poisoned")
            .push(lower.clone());
        self.event_log
            .lock()
            .expect("mock event log poisoned")
            .push(format!("delete:{lower}"));
        Ok(())
    }

    fn read_ac_value(
        &self,
        store: &dyn SystemStore,
        scheme_guid: &str,
        subgroup_guid: &str,
        setting_guid: &str,
    ) -> Result<Option<u32>, StoreError> {
        // Mirror WindowsPowerControl priority: registry ACSettingIndex override first.
        if let Some(reg_val) = read_ac_from_registry(store, scheme_guid, subgroup_guid, setting_guid)
        {
            return Ok(Some(reg_val));
        }
        let ac = self.ac_values.lock().expect("mock power ac poisoned");
        Ok(ac
            .get(&(
                scheme_guid.to_ascii_lowercase(),
                subgroup_guid.to_ascii_lowercase(),
                setting_guid.to_ascii_lowercase(),
            ))
            .copied())
    }

    fn set_ac_value(
        &self,
        scheme_guid: &str,
        subgroup_guid: &str,
        setting_guid: &str,
        value: u32,
    ) -> Result<(), StoreError> {
        if let Some(fail_target) = self
            .fail_set_ac_setting
            .lock()
            .expect("mock fail_set_ac poisoned")
            .as_deref()
        {
            if setting_guid.eq_ignore_ascii_case(fail_target) {
                return Err(StoreError::AccessDenied(format!(
                    "Simulated set_ac_value failure for {setting_guid}"
                )));
            }
        }
        let mut ac = self.ac_values.lock().expect("mock power ac poisoned");
        ac.insert(
            (
                scheme_guid.to_ascii_lowercase(),
                subgroup_guid.to_ascii_lowercase(),
                setting_guid.to_ascii_lowercase(),
            ),
            value,
        );
        Ok(())
    }
}

// --- Locale-Resilient Parsing Helpers ---

/// Extracts all canonical 8-4-4-4-12 hex GUIDs from arbitrary text (lowercased).
pub fn extract_guids(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    const GUID_LEN: usize = 36;
    if bytes.len() < GUID_LEN {
        return out;
    }

    let is_hex = |b: u8| b.is_ascii_hexdigit();
    let is_guid_at = |start: usize| -> bool {
        if start + GUID_LEN > bytes.len() {
            return false;
        }
        // Check word boundaries so we don't slice inside a longer hex string.
        if start > 0 && is_hex(bytes[start - 1]) {
            return false;
        }
        if start + GUID_LEN < bytes.len() && is_hex(bytes[start + GUID_LEN]) {
            return false;
        }
        let slice = &bytes[start..start + GUID_LEN];
        for (i, &b) in slice.iter().enumerate() {
            if matches!(i, 8 | 13 | 18 | 23) {
                if b != b'-' {
                    return false;
                }
            } else if !is_hex(b) {
                return false;
            }
        }
        true
    };

    let mut i = 0;
    while i + GUID_LEN <= bytes.len() {
        if is_guid_at(i) {
            if let Ok(s) = std::str::from_utf8(&bytes[i..i + GUID_LEN]) {
                out.push(s.to_ascii_lowercase());
            }
            i += GUID_LEN;
        } else {
            i += 1;
        }
    }
    out
}

/// Extracts all `0x[0-9a-fA-F]+` tokens from text as `u32`.
pub fn parse_hex_u32_tokens(text: &str) -> Vec<u32> {
    let bytes = text.as_bytes();
    let mut values = Vec::new();
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == b'0' && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X') {
            // Ensure not immediately preceded by an alphanumeric char (e.g., "foo0x12").
            if i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
                i += 1;
                continue;
            }
            let start = i + 2;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_hexdigit() {
                end += 1;
            }
            if end > start {
                if let Ok(hex_str) = std::str::from_utf8(&bytes[start..end]) {
                    if let Ok(val) = u32::from_str_radix(hex_str, 16) {
                        values.push(val);
                    }
                }
            }
            i = end;
        } else {
            i += 1;
        }
    }
    values
}

/// Classifies non-zero `powercfg.exe` failures without assuming English Windows locale.
/// Win32 `ERROR_ACCESS_DENIED` (5) and `ERROR_PRIVILEGE_NOT_HELD` (1314) are checked
/// first, followed by multilingual access-denied substrings (EN/DE/TR/FR/ES).
pub fn classify_powercfg_error(
    exit_code: Option<i32>,
    status_display: &str,
    stdout: &str,
    stderr: &str,
) -> StoreError {
    let combined = format!("{stderr} {stdout}").trim().to_string();
    // Strip U+0307 combining dot above produced by lowercasing Turkish dotted capital 'İ'.
    let lower = combined
        .to_lowercase()
        .replace('\u{0307}', "")
        .replace('ı', "i");
    let is_access_denied = matches!(exit_code, Some(5) | Some(1314))
        || lower.contains("access is denied")
        || lower.contains("0x80070005")
        || lower.contains("zugriff verweigert")
        || lower.contains("nicht berechtigt")
        || lower.contains("erişim engellendi")
        || lower.contains("erisim engellendi")
        || lower.contains("yönetici")
        || lower.contains("accès refusé")
        || lower.contains("acceso denegado")
        || lower.contains("administrator");
    if is_access_denied {
        return StoreError::AccessDenied(if combined.is_empty() {
            format!("powercfg access denied (exit {status_display})")
        } else {
            combined
        });
    }
    StoreError::Io(if combined.is_empty() {
        format!("powercfg exited with status {status_display}")
    } else {
        combined
    })
}

/// Locale-independent parser for `powercfg /list`.
/// Works across English, German, Turkish, French, Japanese, Polish, Spanish, etc.,
/// including OEM/localized scheme names with nested parentheses like `Balanced (Recommended)`.
pub fn parse_powercfg_list(output: &str) -> Vec<PowerSchemeInfo> {
    let mut schemes = Vec::new();
    for line in output.lines() {
        let guids = extract_guids(line);
        let Some(guid) = guids.into_iter().next() else {
            continue;
        };
        let is_active = line.trim_end().ends_with('*');
        let after_guid = line
            .to_ascii_lowercase()
            .find(&guid)
            .and_then(|idx| line.get(idx + guid.len()..))
            .unwrap_or(line);
        let name = if let (Some(open), Some(close)) = (after_guid.find('('), after_guid.rfind(')')) {
            if close > open {
                after_guid[open + 1..close].trim().to_string()
            } else {
                guid.clone()
            }
        } else {
            guid.clone()
        };
        schemes.push(PowerSchemeInfo {
            guid,
            name,
            is_active,
            description: None,
        });
    }
    schemes
}

/// Locale-independent parser for `powercfg /getactivescheme`.
pub fn parse_powercfg_active_scheme(output: &str) -> Option<PowerSchemeInfo> {
    parse_powercfg_list(output).into_iter().next().map(|mut s| {
        s.is_active = true;
        s
    })
}

/// Locale-independent parser for `powercfg /query <scheme> <subgroup> <setting>` (or `/qh`).
///
/// Windows prints AC and DC index lines at the end of every setting block across all locales:
/// - Range settings print Min (`0x...`), Max (`0x...`), Increment (`0x...`), then AC (`0x...`), DC (`0x...`).
/// - Enum settings print possible values (`000`, `001`, ...), then AC (`0x...`), DC (`0x...`).
///
/// Thus, the second-to-last `0x...` token in the setting block is ALWAYS the AC Power Setting Index.
pub fn parse_powercfg_query_ac_index(output: &str) -> Option<u32> {
    let hex_vals = parse_hex_u32_tokens(output);
    match hex_vals.len() {
        0 => None,
        1 => Some(hex_vals[0]),
        n => Some(hex_vals[n - 2]),
    }
}

/// Reads ACSettingIndex directly from Windows User PowerSchemes registry path when present.
pub fn read_ac_from_registry(
    store: &dyn SystemStore,
    scheme_guid: &str,
    subgroup_guid: &str,
    setting_guid: &str,
) -> Option<u32> {
    let path = format!(
        r"{POWER_USER_SCHEMES_PATH}\{}\{}\{}",
        scheme_guid.to_ascii_lowercase(),
        subgroup_guid.to_ascii_lowercase(),
        setting_guid.to_ascii_lowercase()
    );
    match store.read_reg(RegHive::Hklm, &path, "ACSettingIndex") {
        Ok(RegValue::Dword(v)) => Some(v),
        _ => None,
    }
}

// --- Topology Guard & Normalization ---

pub fn is_core_parking_locked(topology_hint: &str) -> bool {
    matches!(
        topology_hint,
        "likely_dual_ccd_x3d" | "hybrid_p_e"
    )
}

pub fn core_parking_lock_reason(topology_hint: &str) -> Option<String> {
    match topology_hint {
        "likely_dual_ccd_x3d" => Some(
            "Locked on Dual-CCD X3D CPUs: AMD 3D V-Cache scheduling relies on Core Parking to keep games on the V-Cache CCD."
                .to_string(),
        ),
        "hybrid_p_e" => Some(
            "Locked on Intel Hybrid P/E CPUs: Thread Director relies on Core Parking to route work cleanly between P-cores and E-cores."
                .to_string(),
        ),
        _ => None,
    }
}

pub fn recommended_desired(topology_hint: &str) -> PowerTweaksDesired {
    PowerTweaksDesired {
        ensure_mafius_plan: true,
        min_processor_state: PROCTHROTTLEMIN_OPTIMAL,
        epp: PERFEPP_MAX_PERF,
        core_parking_min_cores: if is_core_parking_locked(topology_hint) {
            CPMINCORES_DEFAULT
        } else {
            CPMINCORES_UNPARKED
        },
        // CRITICAL: Never disable C-States in recommended preset.
        idle_disable: IDLEDISABLE_ENABLED_CSTATES,
        pcie_aspm: ASPM_OFF,
        usb_selective_suspend: USB_SUSPEND_OFF,
        usb_enhanced_pm_off: None,
    }
}

fn normalize_desired(desired: &PowerTweaksDesired, topology_hint: &str) -> PowerTweaksDesired {
    let min_state = if desired.min_processor_state >= 100 {
        PROCTHROTTLEMIN_OPTIMAL
    } else {
        PROCTHROTTLEMIN_DEFAULT
    };
    let epp = if desired.epp == 0 {
        PERFEPP_MAX_PERF
    } else {
        PERFEPP_BALANCED
    };
    // Topology guard: block disabling core parking on dual-CCD X3D / hybrid P+E CPUs.
    let cp_min_cores = if is_core_parking_locked(topology_hint) {
        desired.core_parking_min_cores.min(CPMINCORES_DEFAULT)
    } else if desired.core_parking_min_cores >= 100 {
        CPMINCORES_UNPARKED
    } else {
        CPMINCORES_DEFAULT
    };
    let idle_disable = if desired.idle_disable != 0 {
        IDLEDISABLE_DISABLED_CSTATES
    } else {
        IDLEDISABLE_ENABLED_CSTATES
    };
    let aspm = match desired.pcie_aspm {
        0 => ASPM_OFF,
        1 => ASPM_MODERATE,
        _ => ASPM_MAX_SAVINGS,
    };
    let usb_suspend = if desired.usb_selective_suspend == 0 {
        USB_SUSPEND_OFF
    } else {
        USB_SUSPEND_ON
    };

    PowerTweaksDesired {
        ensure_mafius_plan: desired.ensure_mafius_plan,
        min_processor_state: min_state,
        epp,
        core_parking_min_cores: cp_min_cores,
        idle_disable,
        pcie_aspm: aspm,
        usb_selective_suspend: usb_suspend,
        usb_enhanced_pm_off: desired.usb_enhanced_pm_off,
    }
}

// --- USB Per-Device EnhancedPowerManagementEnabled Scanner ---

fn clean_device_desc(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(pos) = trimmed.rfind(';') {
        let after = trimmed[pos + 1..].trim();
        if !after.is_empty() {
            return after.to_string();
        }
    }
    trimmed.to_string()
}

fn read_str(store: &dyn SystemStore, path: &str, name: &str) -> Option<String> {
    match store.read_reg(RegHive::Hklm, path, name) {
        Ok(RegValue::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    }
}

/// Scans `HKLM\SYSTEM\CurrentControlSet\Enum\USB\...\Device Parameters` strictly for
/// active USB Root Hubs, xHCI Host Controllers, and USB HID/input devices.
pub fn scan_usb_power_devices(store: &dyn SystemStore) -> Vec<UsbPowerDevice> {
    let mut devices = Vec::new();
    let Ok(vid_keys) = store.list_subkeys(RegHive::Hklm, USB_ENUM_PATH) else {
        return devices;
    };

    for vid in vid_keys {
        let vid_path = format!(r"{USB_ENUM_PATH}\{vid}");
        let Ok(instances) = store.list_subkeys(RegHive::Hklm, &vid_path) else {
            continue;
        };
        for inst in instances {
            let dev_path = format!(r"{vid_path}\{inst}");
            let params_path = format!(r"{dev_path}\Device Parameters");

            let service_raw = read_str(store, &dev_path, "Service").unwrap_or_default();
            let class_raw = read_str(store, &dev_path, "Class").unwrap_or_default();
            let service_lc = service_raw.to_ascii_lowercase();
            let class_lc = class_raw.to_ascii_lowercase();

            if EXCLUDED_USB_SERVICES.contains(&service_lc.as_str())
                || EXCLUDED_USB_CLASSES.contains(&class_lc.as_str())
            {
                continue;
            }

            let service_allowed = ALLOWED_USB_SERVICES.contains(&service_lc.as_str());
            let class_allowed = ALLOWED_USB_CLASSES.contains(&class_lc.as_str());
            if !service_allowed && !class_allowed {
                continue;
            }

            let raw_value = match store.read_reg(
                RegHive::Hklm,
                &params_path,
                "EnhancedPowerManagementEnabled",
            ) {
                Ok(RegValue::Dword(v)) => Some(v),
                _ => None,
            };

            // For generic "USB" class entries without a recognized hub/xHCI/HID service,
            // only include them if they already expose EnhancedPowerManagementEnabled.
            if !service_allowed && raw_value.is_none() {
                continue;
            }

            let friendly = read_str(store, &dev_path, "FriendlyName")
                .or_else(|| read_str(store, &dev_path, "DeviceDesc"))
                .map(|s| clean_device_desc(&s))
                .unwrap_or_else(|| vid.clone());

            let enhanced_pm_enabled = raw_value.map(|v| v != 0);
            devices.push(UsbPowerDevice {
                device_name: friendly,
                instance_id: format!(r"USB\{vid}\{inst}"),
                reg_params_path: params_path,
                enhanced_pm_enabled,
                raw_value,
                service: if service_raw.is_empty() {
                    class_raw
                } else {
                    service_raw
                },
            });
        }
    }

    devices.sort_by(|a, b| {
        a.service
            .to_ascii_lowercase()
            .cmp(&b.service.to_ascii_lowercase())
            .then_with(|| a.device_name.cmp(&b.device_name))
            .then_with(|| a.instance_id.cmp(&b.instance_id))
    });
    devices
}

// --- Read / Preview / Apply Workflow ---

/// Returns `true` when a power scheme description contains the current `[mafius-v2]` schema tag.
pub fn is_current_mafius_description(description: Option<&str>) -> bool {
    description
        .map(|d| d.contains(MAFIUS_PLAN_SCHEMA_TAG))
        .unwrap_or(false)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MafiusPlanAudit {
    /// All existing schemes whose name matches `MAFIUS_PLAN_NAME` (case-insensitive trimmed).
    pub all: Vec<PowerSchemeInfo>,
    /// The single clean `[mafius-v2]` scheme when reusable without rebuild.
    pub primary: Option<PowerSchemeInfo>,
    /// True if at least one `Mafius Performance` scheme is missing `[mafius-v2]`.
    pub is_legacy: bool,
    /// Number of extra duplicate `Mafius Performance` schemes (`all.len().saturating_sub(1)`).
    pub duplicates: usize,
    /// True if the currently active scheme is one of the existing Mafius schemes.
    pub active_is_mafius: bool,
}

impl MafiusPlanAudit {
    pub fn exists(&self) -> bool {
        !self.all.is_empty()
    }

    pub fn needs_rebuild(&self) -> bool {
        !self.all.is_empty() && (self.is_legacy || self.duplicates > 0)
    }

    pub fn active_is_legacy_or_duplicate(&self) -> bool {
        self.active_is_mafius && self.needs_rebuild()
    }
}

pub fn audit_mafius_plans(
    schemes: &[PowerSchemeInfo],
    active: &PowerSchemeInfo,
) -> MafiusPlanAudit {
    let all: Vec<PowerSchemeInfo> = schemes
        .iter()
        .filter(|s| s.name.trim().eq_ignore_ascii_case(MAFIUS_PLAN_NAME))
        .cloned()
        .collect();
    let duplicates = all.len().saturating_sub(1);
    let is_legacy = all
        .iter()
        .any(|s| !is_current_mafius_description(s.description.as_deref()));
    let active_is_mafius = all
        .iter()
        .any(|s| s.guid.eq_ignore_ascii_case(&active.guid));
    // Display/reference GUID: prefer clean tagged scheme, else active Mafius scheme, else first.
    let primary = all
        .iter()
        .find(|s| is_current_mafius_description(s.description.as_deref()))
        .or_else(|| all.iter().find(|s| s.guid.eq_ignore_ascii_case(&active.guid)))
        .or_else(|| all.first())
        .cloned();
    MafiusPlanAudit {
        all,
        primary,
        is_legacy,
        duplicates,
        active_is_mafius,
    }
}

fn resolve_base_scheme(
    schemes: &[PowerSchemeInfo],
    active: &PowerSchemeInfo,
) -> PowerSchemeInfo {
    schemes
        .iter()
        .find(|s| s.guid.eq_ignore_ascii_case(SCHEME_BALANCED))
        .cloned()
        .or_else(|| {
            if !active.name.trim().eq_ignore_ascii_case(MAFIUS_PLAN_NAME) {
                Some(active.clone())
            } else {
                schemes
                    .iter()
                    .find(|s| !s.name.trim().eq_ignore_ascii_case(MAFIUS_PLAN_NAME))
                    .cloned()
            }
        })
        .unwrap_or_else(|| active.clone())
}

fn ensure_or_find_mafius_plan(
    power: &dyn PowerControl,
) -> Result<(PowerSchemeInfo, bool, Vec<String>), StoreError> {
    let schemes = power.list_schemes()?;
    let active = power.get_active_scheme()?;
    let audit = audit_mafius_plans(&schemes, &active);
    if let Some(existing) = audit.primary.as_ref() {
        if !audit.needs_rebuild() {
            return Ok((existing.clone(), false, Vec::new()));
        }
    }
    let old_guids: Vec<String> = audit.all.iter().map(|s| s.guid.clone()).collect();
    // Always duplicate stock Windows Balanced when present so Power Saver, OEM
    // Silent, legacy Mafius, or third-party .pow junk never leaks into Mafius Performance.
    // Only fall back to a non-Mafius active/other scheme if stock Balanced is genuinely absent.
    let base = resolve_base_scheme(&schemes, &active);
    let cloned = power.duplicate_scheme(&base.guid, MAFIUS_PLAN_NAME)?;
    Ok((cloned, true, old_guids))
}

struct AcSettingSpec {
    label: &'static str,
    subgroup: &'static str,
    setting: &'static str,
    value_name: &'static str,
    desired_val: u32,
    fallback_default: u32,
    fmt: fn(u32) -> String,
    optional: bool,
}

fn fmt_pct(v: u32) -> String {
    format!("{v}%")
}
fn fmt_epp(v: u32) -> String {
    if v == 0 {
        "0 (Max Performance)".to_string()
    } else {
        format!("{v} (Balanced)")
    }
}
fn fmt_cp(v: u32) -> String {
    if v >= 100 {
        "100% (Core Parking OFF)".to_string()
    } else {
        format!("{v}% (Default)")
    }
}
fn fmt_idle(v: u32) -> String {
    if v == 0 {
        "0 (C-States Enabled)".to_string()
    } else {
        "1 (C-States Disabled)".to_string()
    }
}
fn fmt_aspm(v: u32) -> String {
    match v {
        0 => "0 (Off)".to_string(),
        1 => "1 (Moderate Savings)".to_string(),
        _ => "2 (Max Savings)".to_string(),
    }
}
fn fmt_usb_suspend(v: u32) -> String {
    if v == 0 {
        "0 (Disabled)".to_string()
    } else {
        "1 (Enabled)".to_string()
    }
}
fn fmt_off_val(v: u32) -> String {
    if v == 0 {
        "0 (Off)".to_string()
    } else {
        format!("{v}")
    }
}
fn fmt_never_sec(v: u32) -> String {
    if v == 0 {
        "0 (Never)".to_string()
    } else {
        format!("{v} s ({} min)", v / 60)
    }
}

fn build_specs(d: &PowerTweaksDesired) -> Vec<AcSettingSpec> {
    vec![
        AcSettingSpec {
            label: "Min Processor State",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_PROCTHROTTLEMIN,
            value_name: "PROCTHROTTLEMIN",
            desired_val: d.min_processor_state,
            fallback_default: PROCTHROTTLEMIN_DEFAULT,
            fmt: fmt_pct,
            optional: false,
        },
        AcSettingSpec {
            label: "Energy Perf Preference",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_PERFEPP,
            value_name: "PERFEPP",
            desired_val: d.epp,
            fallback_default: PERFEPP_BALANCED,
            fmt: fmt_epp,
            optional: false,
        },
        AcSettingSpec {
            label: "Core Parking (Min Cores)",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_CPMINCORES,
            value_name: "CPMINCORES",
            desired_val: d.core_parking_min_cores,
            fallback_default: CPMINCORES_DEFAULT,
            fmt: fmt_cp,
            optional: false,
        },
        AcSettingSpec {
            label: "CPU C-States (IDLEDISABLE)",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_IDLEDISABLE,
            value_name: "IDLEDISABLE",
            desired_val: d.idle_disable,
            fallback_default: IDLEDISABLE_ENABLED_CSTATES,
            fmt: fmt_idle,
            optional: false,
        },
        AcSettingSpec {
            label: "PCIe Link State (ASPM)",
            subgroup: SUB_PCIEXPRESS,
            setting: SETTING_ASPM,
            value_name: "ASPM",
            desired_val: d.pcie_aspm,
            fallback_default: ASPM_MODERATE,
            fmt: fmt_aspm,
            optional: false,
        },
        AcSettingSpec {
            label: "USB Selective Suspend",
            subgroup: SUB_USB,
            setting: SETTING_USBSELECTIVESUSPEND,
            value_name: "USBSELECTIVESUSPEND",
            desired_val: d.usb_selective_suspend,
            fallback_default: USB_SUSPEND_ON,
            fmt: fmt_usb_suspend,
            optional: false,
        },
    ]
}

/// Additional active-latency AC settings applied alongside the core controls
/// when creating/applying the dedicated `Mafius Performance` plan built from
/// stock Windows Balanced. Universal safety guardrails apply: C-States stay
/// enabled, Core Parking tuning is skipped on dual-CCD X3D and Intel hybrid
/// P/E CPUs, DC (battery) settings, display brightness, sleep, hibernate, and
/// display-off timers are never forcibly overridden.
fn build_mafius_parity_specs(d: &PowerTweaksDesired, topology_hint: &str) -> Vec<AcSettingSpec> {
    if !d.ensure_mafius_plan {
        return Vec::new();
    }
    let locked = is_core_parking_locked(topology_hint);
    let mut specs = vec![
        // USB 3 Link Power Management
        AcSettingSpec {
            label: "USB 3 Link Power Management",
            subgroup: SUB_USB,
            setting: SETTING_USB3_LPM,
            value_name: "USB3LPM",
            desired_val: 0,
            fallback_default: 2,
            fmt: fmt_off_val,
            optional: true,
        },
        // Disk / AHCI / NVMe
        AcSettingSpec {
            label: "Hard Disk Idle Timeout",
            subgroup: SUB_DISK,
            setting: SETTING_DISK_IDLE,
            value_name: "DISKIDLE",
            desired_val: 0,
            fallback_default: 1200,
            fmt: fmt_never_sec,
            optional: true,
        },
        AcSettingSpec {
            label: "AHCI Link Power Mgmt (HIPM/DIPM)",
            subgroup: SUB_DISK,
            setting: SETTING_AHCI_LPM_HIPM_DIPM,
            value_name: "AHCI_HIPM_DIPM",
            desired_val: 0,
            fallback_default: 1,
            fmt: fmt_off_val,
            optional: true,
        },
        AcSettingSpec {
            label: "AHCI Link Power Mgmt (Adaptive)",
            subgroup: SUB_DISK,
            setting: SETTING_AHCI_LPM_ADAPTIVE,
            value_name: "AHCI_ADAPTIVE",
            desired_val: 0,
            fallback_default: 100,
            fmt: fmt_off_val,
            optional: true,
        },
        AcSettingSpec {
            label: "Primary NVMe Idle Timeout",
            subgroup: SUB_DISK,
            setting: SETTING_NVME_PRIMARY_IDLE_TIMEOUT,
            value_name: "NVMEPRIMARYIDLETIMEOUT",
            desired_val: 0,
            fallback_default: 200,
            fmt: fmt_off_val,
            optional: true,
        },
        AcSettingSpec {
            label: "Secondary NVMe Idle Timeout",
            subgroup: SUB_DISK,
            setting: SETTING_NVME_SECONDARY_IDLE_TIMEOUT,
            value_name: "NVMESECONDARYIDLETIMEOUT",
            desired_val: 0,
            fallback_default: 2000,
            fmt: fmt_off_val,
            optional: true,
        },
        AcSettingSpec {
            label: "Primary NVMe Latency Tolerance",
            subgroup: SUB_DISK,
            setting: SETTING_NVME_PRIMARY_LATENCY_TOLERANCE,
            value_name: "NVMEPRIMARYLATENCYTOL",
            desired_val: 0,
            fallback_default: 15,
            fmt: fmt_off_val,
            optional: true,
        },
        AcSettingSpec {
            label: "Secondary NVMe Latency Tolerance",
            subgroup: SUB_DISK,
            setting: SETTING_NVME_SECONDARY_LATENCY_TOLERANCE,
            value_name: "NVMESECONDARYLATENCYTOL",
            desired_val: 0,
            fallback_default: 100,
            fmt: fmt_off_val,
            optional: true,
        },
        // Processor idle thresholds, boost policy & latency hints
        AcSettingSpec {
            label: "Processor Idle Demote Threshold",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_IDLEDEMOTE,
            value_name: "IDLEDEMOTE",
            desired_val: 100,
            fallback_default: 40,
            fmt: fmt_pct,
            optional: true,
        },
        AcSettingSpec {
            label: "Processor Idle Promote Threshold",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_IDLEPROMOTE,
            value_name: "IDLEPROMOTE",
            desired_val: 100,
            fallback_default: 60,
            fmt: fmt_pct,
            optional: true,
        },
        AcSettingSpec {
            label: "Processor Performance Boost Policy",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_PERFBOOSTPOL,
            value_name: "PERFBOOSTPOL",
            desired_val: 100,
            fallback_default: 60,
            fmt: fmt_pct,
            optional: true,
        },
        AcSettingSpec {
            label: "Latency Hint EPP",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_LATENCY_HINT_EPP,
            value_name: "LATENCYHINTEPP",
            desired_val: 0,
            fallback_default: 100,
            fmt: fmt_epp,
            optional: true,
        },
        AcSettingSpec {
            label: "Latency Hint Processor Perf",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_LATENCY_HINT_PERF,
            value_name: "LATENCYHINTPERF",
            desired_val: 100,
            fallback_default: 99,
            fmt: fmt_pct,
            optional: true,
        },
        // Class 1 / Class 2 hetero mirrors (always safe)
        AcSettingSpec {
            label: "Min Processor State (Class 1)",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_PROCTHROTTLEMIN_C1,
            value_name: "PROCTHROTTLEMIN1",
            desired_val: d.min_processor_state,
            fallback_default: PROCTHROTTLEMIN_DEFAULT,
            fmt: fmt_pct,
            optional: true,
        },
        AcSettingSpec {
            label: "Min Processor State (Class 2)",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_PROCTHROTTLEMIN_C2,
            value_name: "PROCTHROTTLEMIN2",
            desired_val: d.min_processor_state,
            fallback_default: PROCTHROTTLEMIN_DEFAULT,
            fmt: fmt_pct,
            optional: true,
        },
        AcSettingSpec {
            label: "Energy Perf Preference (Class 1)",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_PERFEPP_C1,
            value_name: "PERFEPP1",
            desired_val: d.epp,
            fallback_default: PERFEPP_BALANCED,
            fmt: fmt_epp,
            optional: true,
        },
        AcSettingSpec {
            label: "Energy Perf Preference (Class 2)",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_PERFEPP_C2,
            value_name: "PERFEPP2",
            desired_val: d.epp,
            fallback_default: 33,
            fmt: fmt_epp,
            optional: true,
        },
        AcSettingSpec {
            label: "Latency Hint EPP (Class 1)",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_LATENCY_HINT_EPP_C1,
            value_name: "LATENCYHINTEPP1",
            desired_val: 0,
            fallback_default: 100,
            fmt: fmt_epp,
            optional: true,
        },
        AcSettingSpec {
            label: "Latency Hint Processor Perf (Class 1)",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_LATENCY_HINT_PERF_C1,
            value_name: "LATENCYHINTPERF1",
            desired_val: 100,
            fallback_default: 50,
            fmt: fmt_pct,
            optional: true,
        },
        // Idle Resiliency
        AcSettingSpec {
            label: "Deep Sleep (Idle Resiliency)",
            subgroup: SUB_IDLERESILIENCY,
            setting: SETTING_DEEP_SLEEP,
            value_name: "DEEPSLEEP",
            desired_val: 0,
            fallback_default: 1,
            fmt: fmt_off_val,
            optional: true,
        },
    ];

    if !locked {
        specs.push(AcSettingSpec {
            label: "Core Parking Min Cores (Class 1)",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_CPMINCORES_C1,
            value_name: "CPMINCORES1",
            desired_val: d.core_parking_min_cores,
            fallback_default: 0,
            fmt: fmt_cp,
            optional: true,
        });
        specs.push(AcSettingSpec {
            label: "Core Parking Increase Time",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_CPINCREASETIME,
            value_name: "CPINCREASETIME",
            desired_val: 7,
            fallback_default: 3,
            fmt: fmt_off_val,
            optional: true,
        });
        specs.push(AcSettingSpec {
            label: "Core Parking Decrease Time",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_CPDECREASETIME,
            value_name: "CPDECREASETIME",
            desired_val: 20,
            fallback_default: 10,
            fmt: fmt_off_val,
            optional: true,
        });
        specs.push(AcSettingSpec {
            label: "Core Parking Overutilization Threshold",
            subgroup: SUB_PROCESSOR,
            setting: SETTING_CPOVERUTIL,
            value_name: "CPOVERUTIL",
            desired_val: 60,
            fallback_default: 85,
            fmt: fmt_pct,
            optional: true,
        });
    }

    specs
}

fn build_all_specs(d: &PowerTweaksDesired, topology_hint: &str) -> Vec<AcSettingSpec> {
    let mut specs = build_specs(d);
    specs.extend(build_mafius_parity_specs(d, topology_hint));
    specs
}

pub fn read_state(
    store: &dyn SystemStore,
    power: &dyn PowerControl,
    topology_hint: &str,
) -> Result<PowerTweaksState, StoreError> {
    let schemes = power.list_schemes()?;
    let active = power.get_active_scheme()?;
    let audit = audit_mafius_plans(&schemes, &active);
    let mafius_plan_exists = audit.exists();
    let mafius_plan_guid = audit.primary.as_ref().map(|s| s.guid.clone());
    let is_using_mafius_plan = audit.active_is_mafius;
    let mafius_plan_is_legacy = audit.is_legacy;
    let mafius_plan_duplicates = audit.duplicates;

    let scheme_guid = &active.guid;
    let min_raw = power.read_ac_value(store, scheme_guid, SUB_PROCESSOR, SETTING_PROCTHROTTLEMIN)?;
    let epp_raw = power.read_ac_value(store, scheme_guid, SUB_PROCESSOR, SETTING_PERFEPP)?;
    let cp_raw = power.read_ac_value(store, scheme_guid, SUB_PROCESSOR, SETTING_CPMINCORES)?;
    let idle_raw = power.read_ac_value(store, scheme_guid, SUB_PROCESSOR, SETTING_IDLEDISABLE)?;
    let aspm_raw = power.read_ac_value(store, scheme_guid, SUB_PCIEXPRESS, SETTING_ASPM)?;
    let usb_susp_raw =
        power.read_ac_value(store, scheme_guid, SUB_USB, SETTING_USBSELECTIVESUSPEND)?;

    let usb_devices = scan_usb_power_devices(store);
    let usb_disabled = usb_devices.iter().filter(|d| d.raw_value == Some(0)).count();
    let usb_all_off = !usb_devices.is_empty() && usb_disabled == usb_devices.len();

    let locked = is_core_parking_locked(topology_hint);

    Ok(PowerTweaksState {
        active_scheme_guid: active.guid,
        active_scheme_name: active.name,
        mafius_plan_exists,
        mafius_plan_guid,
        is_using_mafius_plan,
        mafius_plan_is_legacy,
        mafius_plan_duplicates,

        min_processor_state: min_raw.unwrap_or(PROCTHROTTLEMIN_DEFAULT),
        min_processor_state_raw: min_raw,
        epp: epp_raw.unwrap_or(PERFEPP_BALANCED),
        epp_raw,
        core_parking_min_cores: cp_raw.unwrap_or(CPMINCORES_DEFAULT),
        core_parking_raw: cp_raw,
        idle_disable: idle_raw.unwrap_or(IDLEDISABLE_ENABLED_CSTATES),
        idle_disable_raw: idle_raw,

        pcie_aspm: aspm_raw.unwrap_or(ASPM_MODERATE),
        pcie_aspm_raw: aspm_raw,
        usb_selective_suspend: usb_susp_raw.unwrap_or(USB_SUSPEND_ON),
        usb_selective_suspend_raw: usb_susp_raw,

        usb_devices,
        usb_enhanced_pm_disabled_count: usb_disabled,
        usb_enhanced_pm_all_off: usb_all_off,

        topology_hint: topology_hint.to_string(),
        core_parking_locked: locked,
        core_parking_lock_reason: core_parking_lock_reason(topology_hint),
    })
}

pub fn preview_diff(
    store: &dyn SystemStore,
    power: &dyn PowerControl,
    topology_hint: &str,
    desired: &PowerTweaksDesired,
) -> Result<Vec<TweakDiffItem>, StoreError> {
    let norm = normalize_desired(desired, topology_hint);
    let schemes = power.list_schemes()?;
    let active = power.get_active_scheme()?;
    let audit = audit_mafius_plans(&schemes, &active);
    let locked = is_core_parking_locked(topology_hint);

    let mut diffs = Vec::new();
    let target_scheme_guid: String;
    let target_scheme_label: String;

    if norm.ensure_mafius_plan {
        if audit.needs_rebuild() {
            let base = resolve_base_scheme(&schemes, &active);
            target_scheme_guid = base.guid.clone();
            let timeout_note = if audit.active_is_legacy_or_duplicate() {
                "keeps Balanced display/sleep timeout defaults"
            } else {
                "preserves current AC display/sleep timeouts"
            };
            let old_count = audit.all.len();
            let reason_label = if audit.is_legacy && audit.duplicates > 0 {
                format!("{old_count} legacy/duplicate Mafius plans")
            } else if audit.is_legacy {
                "legacy untagged Mafius Performance".to_string()
            } else {
                format!("{old_count} duplicate Mafius Performance plans")
            };
            target_scheme_label = format!(
                "{MAFIUS_PLAN_NAME} {MAFIUS_PLAN_SCHEMA_TAG} (from {}; removes {old_count} old GUID(s); {timeout_note})",
                base.name
            );
            diffs.push(TweakDiffItem {
                tweak_label: "Rebuild legacy Mafius Performance plan from Windows Balanced"
                    .to_string(),
                hive: RegHive::Hklm,
                path: POWER_USER_SCHEMES_PATH.to_string(),
                value_name: "ActivePowerScheme".to_string(),
                target: "POWERCFG_REBUILD::MafiusPerformance".to_string(),
                current_display: format!("{reason_label} ({})", active.guid),
                proposed_display: target_scheme_label.clone(),
                requires_reboot: false,
            });
        } else if let Some(m) = audit.primary.as_ref() {
            target_scheme_guid = m.guid.clone();
            target_scheme_label = format!("{} ({})", m.name, m.guid);
            if !m.guid.eq_ignore_ascii_case(&active.guid) {
                diffs.push(TweakDiffItem {
                    tweak_label: "Switch Active Power Plan".to_string(),
                    hive: RegHive::Hklm,
                    path: POWER_USER_SCHEMES_PATH.to_string(),
                    value_name: "ActivePowerScheme".to_string(),
                    target: format!("POWERCFG_ACTIVE::{}", m.guid),
                    current_display: format!("{} ({})", active.name, active.guid),
                    proposed_display: format!("{} ({})", m.name, m.guid),
                    requires_reboot: false,
                });
            }
        } else {
            let base = resolve_base_scheme(&schemes, &active);
            target_scheme_guid = base.guid.clone();
            target_scheme_label = format!("{MAFIUS_PLAN_NAME} (from {})", base.name);
            diffs.push(TweakDiffItem {
                tweak_label: "Create & Activate Power Plan".to_string(),
                hive: RegHive::Hklm,
                path: POWER_USER_SCHEMES_PATH.to_string(),
                value_name: "ActivePowerScheme".to_string(),
                target: "POWERCFG_CREATE::MafiusPerformance".to_string(),
                current_display: format!("{} ({})", active.name, active.guid),
                proposed_display: target_scheme_label.clone(),
                requires_reboot: false,
            });
        }
    } else {
        target_scheme_guid = active.guid.clone();
        target_scheme_label = format!("{} ({})", active.name, active.guid);
    }

    for spec in build_all_specs(&norm, topology_hint) {
        // Topology guard: never stage CPMINCORES override on dual-CCD X3D / hybrid CPUs.
        if locked && spec.setting == SETTING_CPMINCORES {
            continue;
        }
        let cur_raw = power.read_ac_value(store, &target_scheme_guid, spec.subgroup, spec.setting)?;
        if cur_raw != Some(spec.desired_val) {
            diffs.push(TweakDiffItem {
                tweak_label: spec.label.to_string(),
                hive: RegHive::Hklm,
                path: format!(
                    r"{POWER_USER_SCHEMES_PATH}\<scheme>\{}\{}",
                    spec.subgroup, spec.setting
                ),
                value_name: spec.value_name.to_string(),
                target: format!("POWERCFG_AC::{}\\{}", spec.subgroup, spec.setting),
                current_display: cur_raw
                    .map(spec.fmt)
                    .unwrap_or_else(|| format!("{} (inherited)", (spec.fmt)(spec.fallback_default))),
                proposed_display: (spec.fmt)(spec.desired_val),
                requires_reboot: false,
            });
        }
    }

    // Per-device USB EnhancedPowerManagementEnabled diffs (only when explicitly requested)
    let usb_devices = norm
        .usb_enhanced_pm_off
        .map(|_| scan_usb_power_devices(store))
        .unwrap_or_default();
    for dev in usb_devices {
        if norm.usb_enhanced_pm_off == Some(true) {
            if dev.raw_value != Some(0) {
                diffs.push(TweakDiffItem {
                    tweak_label: format!("USB PM: {}", dev.device_name),
                    hive: RegHive::Hklm,
                    path: dev.reg_params_path.clone(),
                    value_name: "EnhancedPowerManagementEnabled".to_string(),
                    target: format!(
                        "HKLM\\{}::EnhancedPowerManagementEnabled",
                        dev.reg_params_path
                    ),
                    current_display: match dev.raw_value {
                        Some(v) => RegValue::Dword(v).display_value(),
                        None => "<NOT_PRESENT>".to_string(),
                    },
                    proposed_display: RegValue::Dword(0).display_value(),
                    requires_reboot: true,
                });
            }
        } else if dev.raw_value == Some(0) {
            diffs.push(TweakDiffItem {
                tweak_label: format!("USB PM: {}", dev.device_name),
                hive: RegHive::Hklm,
                path: dev.reg_params_path.clone(),
                value_name: "EnhancedPowerManagementEnabled".to_string(),
                target: format!(
                    "HKLM\\{}::EnhancedPowerManagementEnabled",
                    dev.reg_params_path
                ),
                current_display: RegValue::Dword(0).display_value(),
                proposed_display: RegValue::Dword(1).display_value(),
                requires_reboot: true,
            });
        }
    }

    let _ = target_scheme_label;
    Ok(diffs)
}

pub fn apply_power_tweaks(
    store: &dyn SystemStore,
    power: &dyn PowerControl,
    mgr: &SnapshotManager,
    label: &str,
    topology_hint: &str,
    desired: &PowerTweaksDesired,
) -> Result<ApplyPowerTweaksResult, SnapshotError> {
    let norm = normalize_desired(desired, topology_hint);
    let locked = is_core_parking_locked(topology_hint);
    let active_before = power.get_active_scheme()?;
    let schemes_before = power.list_schemes()?;
    let audit_before = audit_mafius_plans(&schemes_before, &active_before);
    let needs_rebuild = norm.ensure_mafius_plan && audit_before.needs_rebuild();
    let active_was_legacy_mafius = audit_before.active_is_legacy_or_duplicate();
    let existing_clean_mafius = if needs_rebuild {
        None
    } else {
        audit_before.primary.clone()
    };

    // Determine target scheme WITHOUT creating it yet if there are no changes at all.
    let specs = build_all_specs(&norm, topology_hint);
    let usb_devices = norm
        .usb_enhanced_pm_off
        .map(|_| scan_usb_power_devices(store))
        .unwrap_or_default();

    let scheme_will_switch = if norm.ensure_mafius_plan {
        needs_rebuild
            || existing_clean_mafius
                .as_ref()
                .map(|m| !m.guid.eq_ignore_ascii_case(&active_before.guid))
                .unwrap_or(true)
    } else {
        false
    };

    let base_scheme = resolve_base_scheme(&schemes_before, &active_before);
    let ref_scheme_guid = if norm.ensure_mafius_plan {
        existing_clean_mafius
            .as_ref()
            .map(|m| m.guid.as_str())
            .unwrap_or(base_scheme.guid.as_str())
    } else {
        active_before.guid.as_str()
    };

    let mut pending_specs = Vec::new();
    for spec in &specs {
        if locked && spec.setting == SETTING_CPMINCORES {
            continue;
        }
        let cur = power.read_ac_value(store, ref_scheme_guid, spec.subgroup, spec.setting)?;
        if cur != Some(spec.desired_val) {
            pending_specs.push((spec, cur));
        }
    }

    let mut pending_usb: Vec<(UsbPowerDevice, RegValue, u32)> = Vec::new();
    for dev in usb_devices {
        let cur_reg = store.read_reg(
            RegHive::Hklm,
            &dev.reg_params_path,
            "EnhancedPowerManagementEnabled",
        )?;
        if norm.usb_enhanced_pm_off == Some(true) {
            if cur_reg != RegValue::Dword(0) {
                pending_usb.push((dev, cur_reg, 0));
            }
        } else if cur_reg == RegValue::Dword(0) {
            pending_usb.push((dev, cur_reg, 1));
        }
    }

    if !scheme_will_switch && pending_specs.is_empty() && pending_usb.is_empty() {
        let updated_state = read_state(store, power, topology_hint)?;
        return Ok(ApplyPowerTweaksResult {
            snapshot_id: None,
            snapshot_label: label.to_string(),
            results: Vec::new(),
            all_verified: true,
            updated_state,
            reboot_required: false,
        });
    }

    // 1. Resolve/clone target scheme before snapshotting exact AC overrides on target scheme.
    // For legacy/duplicate rebuilds this creates a NEW scheme GUID while leaving old GUID(s)
    // untouched and active until the replacement is fully stamped, activated, and verified.
    let (target_scheme, created_new, legacy_guids_to_delete) = if norm.ensure_mafius_plan {
        ensure_or_find_mafius_plan(power)?
    } else {
        (active_before.clone(), false, Vec::new())
    };
    let is_rebuilding = created_new && !legacy_guids_to_delete.is_empty();

    // Re-evaluate AC previous values against the actual target scheme GUID.
    let mut revert_ops: Vec<RevertOperation> = Vec::new();
    if scheme_will_switch || !target_scheme.guid.eq_ignore_ascii_case(&active_before.guid) {
        revert_ops.push(RevertOperation::PowerCfgActiveScheme {
            previous_scheme_guid: active_before.guid.clone(),
        });
    }

    let mut spec_changes: Vec<(&AcSettingSpec, Option<u32>)> = Vec::new();
    for spec in &specs {
        if locked && spec.setting == SETTING_CPMINCORES {
            continue;
        }
        let prev = power.read_ac_value(store, &target_scheme.guid, spec.subgroup, spec.setting)?;
        if prev != Some(spec.desired_val) {
            revert_ops.push(RevertOperation::PowerCfgSetAc {
                scheme_guid: target_scheme.guid.clone(),
                subgroup_guid: spec.subgroup.to_string(),
                setting_guid: spec.setting.to_string(),
                previous_value: prev,
            });
            spec_changes.push((spec, prev));
        }
    }

    for (dev, prev_reg, _next_val) in &pending_usb {
        revert_ops.push(RevertOperation::RegistryRestore {
            hive: RegHive::Hklm,
            path: dev.reg_params_path.clone(),
            name: "EnhancedPowerManagementEnabled".to_string(),
            previous: prev_reg.clone(),
            created_keys: SnapshotManager::missing_key_ancestors(
                store,
                RegHive::Hklm,
                &dev.reg_params_path,
            ),
        });
    }

    // When creating a fresh Mafius Performance plan from stock Balanced, copy ONLY
    // the user's current AC display-off (VIDEOIDLE) and sleep (STANDBYIDLE) timers
    // from their previously active plan so OLED/sleep preferences are respected
    // without inheriting any CPU/PCIe/USB/power-saving junk.
    struct PreservedTimer {
        label: &'static str,
        subgroup: &'static str,
        setting: &'static str,
        value: u32,
    }
    let mut preserved_timers: Vec<PreservedTimer> = Vec::new();
    // Copy AC display-off (VIDEOIDLE) and sleep (STANDBYIDLE) ONLY when the previously
    // active plan is NOT a legacy/duplicate Mafius plan being replaced — so old forced
    // `0`/`600` timers never carry over into the clean [mafius-v2] plan.
    if created_new
        && !active_was_legacy_mafius
        && !active_before.guid.eq_ignore_ascii_case(&base_scheme.guid)
    {
        for (label, subgroup, setting) in [
            ("Preserve Display Off Timeout", SUB_VIDEO, SETTING_VIDEO_IDLE),
            ("Preserve Sleep Timeout", SUB_SLEEP, SETTING_STANDBY_IDLE),
        ] {
            if let Ok(Some(user_val)) =
                power.read_ac_value(store, &active_before.guid, subgroup, setting)
            {
                let base_val = power
                    .read_ac_value(store, &target_scheme.guid, subgroup, setting)
                    .ok()
                    .flatten();
                if base_val != Some(user_val) {
                    revert_ops.push(RevertOperation::PowerCfgSetAc {
                        scheme_guid: target_scheme.guid.clone(),
                        subgroup_guid: subgroup.to_string(),
                        setting_guid: setting.to_string(),
                        previous_value: base_val,
                    });
                    preserved_timers.push(PreservedTimer {
                        label,
                        subgroup,
                        setting,
                        value: user_val,
                    });
                }
            }
        }
    }

    // 2. Persist immutable snapshot BEFORE any mutation occurs.
    // If snapshot persistence fails after cloning a brand-new scheme, delete the orphan scheme.
    let snap = match mgr.record_snapshot(label, revert_ops) {
        Ok(s) => s,
        Err(err) => {
            if created_new {
                let _ = power.delete_scheme(&target_scheme.guid);
            }
            return Err(err);
        }
    };

    let mut results: Vec<ApplyItemResult> = Vec::new();
    let mut reboot_required = false;

    // 3. Apply AC values on target scheme and verify readback.
    let mut abort_migration = false;
    for (spec, _prev) in spec_changes {
        let target_label = format!("POWERCFG_AC::{}\\{}", spec.subgroup, spec.setting);
        if let Err(err) = power.set_ac_value(
            &target_scheme.guid,
            spec.subgroup,
            spec.setting,
            spec.desired_val,
        ) {
            // Non-fatal skip for optional hidden GUIDs that aren't present on a given Windows SKU.
            if spec.optional && !matches!(err, StoreError::AccessDenied(_)) {
                results.push(ApplyItemResult {
                    tweak_label: spec.label.to_string(),
                    target: target_label,
                    status: "skipped_unsupported".to_string(),
                    expected: (spec.fmt)(spec.desired_val),
                    verified: "<UNSUPPORTED>".to_string(),
                    ok: true,
                    requires_reboot: false,
                    message: Some(err.to_string()),
                });
                continue;
            }
            if is_rebuilding {
                abort_migration = true;
            }
            results.push(ApplyItemResult {
                tweak_label: spec.label.to_string(),
                target: target_label,
                status: "write_failed".to_string(),
                expected: (spec.fmt)(spec.desired_val),
                verified: "<UNVERIFIED>".to_string(),
                ok: false,
                requires_reboot: false,
                message: Some(err.to_string()),
            });
            if abort_migration {
                break;
            }
            continue;
        }

        match power.read_ac_value(store, &target_scheme.guid, spec.subgroup, spec.setting) {
            Ok(Some(actual)) if actual == spec.desired_val => {
                results.push(ApplyItemResult {
                    tweak_label: spec.label.to_string(),
                    target: target_label,
                    status: "applied_verified".to_string(),
                    expected: (spec.fmt)(spec.desired_val),
                    verified: (spec.fmt)(actual),
                    ok: true,
                    requires_reboot: false,
                    message: None,
                });
            }
            Ok(None) if spec.optional => {
                results.push(ApplyItemResult {
                    tweak_label: spec.label.to_string(),
                    target: target_label,
                    status: "applied_unverified".to_string(),
                    expected: (spec.fmt)(spec.desired_val),
                    verified: "<HIDDEN_OR_UNREADABLE>".to_string(),
                    ok: true,
                    requires_reboot: false,
                    message: Some("Hidden AC setting written; SKU does not expose readback".to_string()),
                });
            }
            Ok(actual) => {
                if is_rebuilding {
                    abort_migration = true;
                }
                results.push(ApplyItemResult {
                    tweak_label: spec.label.to_string(),
                    target: target_label,
                    status: "verify_mismatch".to_string(),
                    expected: (spec.fmt)(spec.desired_val),
                    verified: actual
                        .map(spec.fmt)
                        .unwrap_or_else(|| "<UNAVAILABLE>".to_string()),
                    ok: false,
                    requires_reboot: false,
                    message: Some("Read-after-write AC index did not match expected value".to_string()),
                });
                if abort_migration {
                    break;
                }
            }
            Err(err) => {
                if is_rebuilding {
                    abort_migration = true;
                }
                results.push(ApplyItemResult {
                    tweak_label: spec.label.to_string(),
                    target: target_label,
                    status: "verify_failed".to_string(),
                    expected: (spec.fmt)(spec.desired_val),
                    verified: "<READ_ERROR>".to_string(),
                    ok: false,
                    requires_reboot: false,
                    message: Some(err.to_string()),
                });
                if abort_migration {
                    break;
                }
            }
        }
    }

    // If a migration failed while stamping the new GUID, clean up ONLY the incomplete temp
    // GUID and leave the user's previous active plan and all legacy GUIDs untouched.
    if abort_migration {
        let _ = power.delete_scheme(&target_scheme.guid);
        let updated_state = read_state(store, power, topology_hint)?;
        return Ok(ApplyPowerTweaksResult {
            snapshot_id: Some(snap.id),
            snapshot_label: snap.label,
            results,
            all_verified: false,
            updated_state,
            reboot_required: false,
        });
    }

    // 3b. Copy preserved user display-off & sleep timeouts onto freshly created plan.
    for timer in preserved_timers {
        let target_label = format!("POWERCFG_AC::{}\\{}", timer.subgroup, timer.setting);
        if let Err(err) = power.set_ac_value(
            &target_scheme.guid,
            timer.subgroup,
            timer.setting,
            timer.value,
        ) {
            if !matches!(err, StoreError::AccessDenied(_)) {
                results.push(ApplyItemResult {
                    tweak_label: timer.label.to_string(),
                    target: target_label,
                    status: "skipped_unsupported".to_string(),
                    expected: fmt_never_sec(timer.value),
                    verified: "<UNSUPPORTED>".to_string(),
                    ok: true,
                    requires_reboot: false,
                    message: Some(err.to_string()),
                });
            } else {
                results.push(ApplyItemResult {
                    tweak_label: timer.label.to_string(),
                    target: target_label,
                    status: "write_failed".to_string(),
                    expected: fmt_never_sec(timer.value),
                    verified: "<UNVERIFIED>".to_string(),
                    ok: false,
                    requires_reboot: false,
                    message: Some(err.to_string()),
                });
            }
            continue;
        }

        match power.read_ac_value(store, &target_scheme.guid, timer.subgroup, timer.setting) {
            Ok(Some(actual)) if actual == timer.value => {
                results.push(ApplyItemResult {
                    tweak_label: timer.label.to_string(),
                    target: target_label,
                    status: "applied_verified".to_string(),
                    expected: fmt_never_sec(timer.value),
                    verified: fmt_never_sec(actual),
                    ok: true,
                    requires_reboot: false,
                    message: None,
                });
            }
            Ok(None) => {
                results.push(ApplyItemResult {
                    tweak_label: timer.label.to_string(),
                    target: target_label,
                    status: "applied_unverified".to_string(),
                    expected: fmt_never_sec(timer.value),
                    verified: "<HIDDEN_OR_UNREADABLE>".to_string(),
                    ok: true,
                    requires_reboot: false,
                    message: Some("Preserved timer written; readback unavailable".to_string()),
                });
            }
            Ok(actual) => {
                results.push(ApplyItemResult {
                    tweak_label: timer.label.to_string(),
                    target: target_label,
                    status: "verify_mismatch".to_string(),
                    expected: fmt_never_sec(timer.value),
                    verified: actual
                        .map(fmt_never_sec)
                        .unwrap_or_else(|| "<UNAVAILABLE>".to_string()),
                    ok: false,
                    requires_reboot: false,
                    message: Some("Preserved timer readback did not match expected value".to_string()),
                });
            }
            Err(err) => {
                results.push(ApplyItemResult {
                    tweak_label: timer.label.to_string(),
                    target: target_label,
                    status: "verify_failed".to_string(),
                    expected: fmt_never_sec(timer.value),
                    verified: "<READ_ERROR>".to_string(),
                    ok: false,
                    requires_reboot: false,
                    message: Some(err.to_string()),
                });
            }
        }
    }

    // 4. Activate target power scheme so Windows applies settings immediately.
    let mut activation_verified = false;
    if scheme_will_switch || created_new || !target_scheme.guid.eq_ignore_ascii_case(&active_before.guid)
    {
        let switch_target = format!("POWERCFG_ACTIVE::{}", target_scheme.guid);
        match power.set_active_scheme(&target_scheme.guid) {
            Ok(()) => match power.get_active_scheme() {
                Ok(now_active) if now_active.guid.eq_ignore_ascii_case(&target_scheme.guid) => {
                    activation_verified = true;
                    results.push(ApplyItemResult {
                        tweak_label: if is_rebuilding {
                            "Rebuild & Activate Clean Mafius Plan".to_string()
                        } else if created_new {
                            "Create & Activate Power Plan".to_string()
                        } else {
                            "Activate Power Plan".to_string()
                        },
                        target: switch_target,
                        status: "applied_verified".to_string(),
                        expected: target_scheme.name.clone(),
                        verified: now_active.name,
                        ok: true,
                        requires_reboot: false,
                        message: None,
                    });
                }
                Ok(now_active) => {
                    results.push(ApplyItemResult {
                        tweak_label: "Activate Power Plan".to_string(),
                        target: switch_target,
                        status: "verify_mismatch".to_string(),
                        expected: target_scheme.guid.clone(),
                        verified: now_active.guid,
                        ok: false,
                        requires_reboot: false,
                        message: Some("Active scheme GUID did not match target after setactive".to_string()),
                    });
                }
                Err(err) => {
                    results.push(ApplyItemResult {
                        tweak_label: "Activate Power Plan".to_string(),
                        target: switch_target,
                        status: "verify_failed".to_string(),
                        expected: target_scheme.guid.clone(),
                        verified: "<READ_ERROR>".to_string(),
                        ok: false,
                        requires_reboot: false,
                        message: Some(err.to_string()),
                    });
                }
            },
            Err(err) => {
                results.push(ApplyItemResult {
                    tweak_label: "Activate Power Plan".to_string(),
                    target: switch_target,
                    status: "write_failed".to_string(),
                    expected: target_scheme.name.clone(),
                    verified: "<UNVERIFIED>".to_string(),
                    ok: false,
                    requires_reboot: false,
                    message: Some(err.to_string()),
                });
            }
        }
    }

    // 4b. Create-before-delete cleanup:
    // - If rebuilding and activation SUCCEEDED & VERIFIED, delete all old legacy/duplicate GUIDs.
    // - If rebuilding and activation FAILED, clean up ONLY the incomplete temp GUID and preserve
    //   all old legacy/duplicate GUIDs and the user's previous active scheme.
    if is_rebuilding {
        if activation_verified {
            for old_guid in &legacy_guids_to_delete {
                if old_guid.eq_ignore_ascii_case(&target_scheme.guid) {
                    continue;
                }
                let del_target = format!("POWERCFG_DELETE::{old_guid}");
                match power.delete_scheme(old_guid) {
                    Ok(()) => results.push(ApplyItemResult {
                        tweak_label: "Remove Legacy / Duplicate Mafius Plan".to_string(),
                        target: del_target,
                        status: "deleted_verified".to_string(),
                        expected: "<DELETED>".to_string(),
                        verified: "<DELETED>".to_string(),
                        ok: true,
                        requires_reboot: false,
                        message: None,
                    }),
                    Err(err) => results.push(ApplyItemResult {
                        tweak_label: "Remove Legacy / Duplicate Mafius Plan".to_string(),
                        target: del_target,
                        status: "delete_failed".to_string(),
                        expected: "<DELETED>".to_string(),
                        verified: "<STILL_PRESENT>".to_string(),
                        ok: false,
                        requires_reboot: false,
                        message: Some(err.to_string()),
                    }),
                }
            }
        } else {
            let _ = power.delete_scheme(&target_scheme.guid);
            let updated_state = read_state(store, power, topology_hint)?;
            return Ok(ApplyPowerTweaksResult {
                snapshot_id: Some(snap.id),
                snapshot_label: snap.label,
                results,
                all_verified: false,
                updated_state,
                reboot_required: false,
            });
        }
    }

    // 5. Apply USB EnhancedPowerManagementEnabled registry values and verify readback.
    for (dev, _prev_reg, next_val) in pending_usb {
        let next_reg = RegValue::Dword(next_val);
        let target_label = format!(
            "HKLM\\{}::EnhancedPowerManagementEnabled",
            dev.reg_params_path
        );
        if let Err(err) = store.write_reg(
            RegHive::Hklm,
            &dev.reg_params_path,
            "EnhancedPowerManagementEnabled",
            &next_reg,
        ) {
            results.push(ApplyItemResult {
                tweak_label: format!("USB PM: {}", dev.device_name),
                target: target_label,
                status: "write_failed".to_string(),
                expected: next_reg.display_value(),
                verified: "<UNVERIFIED>".to_string(),
                ok: false,
                requires_reboot: true,
                message: Some(err.to_string()),
            });
            continue;
        }
        reboot_required = true;

        match store.read_reg(
            RegHive::Hklm,
            &dev.reg_params_path,
            "EnhancedPowerManagementEnabled",
        ) {
            Ok(actual) if actual == next_reg => {
                results.push(ApplyItemResult {
                    tweak_label: format!("USB PM: {}", dev.device_name),
                    target: target_label,
                    status: "applied_verified".to_string(),
                    expected: next_reg.display_value(),
                    verified: actual.display_value(),
                    ok: true,
                    requires_reboot: true,
                    message: None,
                });
            }
            Ok(actual) => {
                results.push(ApplyItemResult {
                    tweak_label: format!("USB PM: {}", dev.device_name),
                    target: target_label,
                    status: "verify_mismatch".to_string(),
                    expected: next_reg.display_value(),
                    verified: actual.display_value(),
                    ok: false,
                    requires_reboot: true,
                    message: Some("USB EnhancedPowerManagementEnabled readback mismatch".to_string()),
                });
            }
            Err(err) => {
                results.push(ApplyItemResult {
                    tweak_label: format!("USB PM: {}", dev.device_name),
                    target: target_label,
                    status: "verify_failed".to_string(),
                    expected: next_reg.display_value(),
                    verified: "<READ_ERROR>".to_string(),
                    ok: false,
                    requires_reboot: true,
                    message: Some(err.to_string()),
                });
            }
        }
    }

    let all_verified = results.iter().all(|r| r.ok);
    let updated_state = read_state(store, power, topology_hint)?;

    Ok(ApplyPowerTweaksResult {
        snapshot_id: Some(snap.id),
        snapshot_label: snap.label,
        results,
        all_verified,
        updated_state,
        reboot_required,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MockSystemStore;

    fn seed_sample_usb(store: &MockSystemStore) {
        // Allowed: xHCI host controller
        let xhci = r"SYSTEM\CurrentControlSet\Enum\USB\ROOT_HUB30\4&12345&0&0";
        store.seed(RegHive::Hklm, xhci, "Service", RegValue::String("USBHUB3".into()));
        store.seed(RegHive::Hklm, xhci, "Class", RegValue::String("USB".into()));
        store.seed(RegHive::Hklm, xhci, "DeviceDesc", RegValue::String("@usbhub3.inf,%desc%;USB Root Hub (USB 3.0)".into()));
        store.seed(
            RegHive::Hklm,
            &format!(r"{xhci}\Device Parameters"),
            "EnhancedPowerManagementEnabled",
            RegValue::Dword(1),
        );

        // Allowed: Gaming mouse (HidUsb) without existing value (NotPresent)
        let mouse = r"SYSTEM\CurrentControlSet\Enum\USB\VID_046D&PID_C547\5&abcd&0&1";
        store.seed(RegHive::Hklm, mouse, "Service", RegValue::String("HidUsb".into()));
        store.seed(RegHive::Hklm, mouse, "Class", RegValue::String("HIDClass".into()));
        store.seed(RegHive::Hklm, mouse, "FriendlyName", RegValue::String("LIGHTSPEED Receiver".into()));

        // Excluded: Mass storage drive (USBSTOR)
        let disk = r"SYSTEM\CurrentControlSet\Enum\USB\VID_0781&PID_5581\123456";
        store.seed(RegHive::Hklm, disk, "Service", RegValue::String("USBSTOR".into()));
        store.seed(RegHive::Hklm, disk, "Class", RegValue::String("DiskDrive".into()));
        store.seed(
            RegHive::Hklm,
            &format!(r"{disk}\Device Parameters"),
            "EnhancedPowerManagementEnabled",
            RegValue::Dword(1),
        );

        // Excluded: Webcam (usbvideo)
        let cam = r"SYSTEM\CurrentControlSet\Enum\USB\VID_046D&PID_085E\654321";
        store.seed(RegHive::Hklm, cam, "Service", RegValue::String("usbvideo".into()));
        store.seed(RegHive::Hklm, cam, "Class", RegValue::String("Camera".into()));
    }

    #[test]
    fn locale_independent_powercfg_parsing_works_for_english_and_localized_output() {
        let list_de = "\
Bestehende Energieschemen (* Aktiv)\r\n\
-----------------------------------\r\n\
Energieschema-GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Ausbalanciert) *\r\n\
Energieschema-GUID: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c  (Höchstleistung)\r\n";
        let parsed = parse_powercfg_list(list_de);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].guid, SCHEME_BALANCED);
        assert_eq!(parsed[0].name, "Ausbalanciert");
        assert!(parsed[0].is_active);
        assert_eq!(parsed[1].guid, SCHEME_HIGH_PERF);
        assert!(!parsed[1].is_active);

        // Range setting (English)
        let query_en = "\
Power Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced)\r\n\
  Subgroup GUID: 54533251-82be-4824-96c1-47b60b740d00  (Processor power management)\r\n\
    Power Setting GUID: 893dee8e-2bef-41e0-89c6-b55d0929964c  (Minimum processor state)\r\n\
      Minimum Possible Setting: 0x00000000\r\n\
      Maximum Possible Setting: 0x00000064\r\n\
      Possible Settings increment: 0x00000001\r\n\
      Possible Settings units: %\r\n\
    Current AC Power Setting Index: 0x00000064\r\n\
    Current DC Power Setting Index: 0x00000005\r\n";
        assert_eq!(parse_powercfg_query_ac_index(query_en), Some(100));

        // Enum setting (Japanese-style non-English labels)
        let query_jp = "\
電源設定の GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (バランス)\r\n\
  サブグループの GUID: 501a4d13-42af-4429-9fd1-a8218c268e20  (PCI Express)\r\n\
    電源設定の GUID: ee12f906-d277-404b-b6da-e5fa1a576df5  (リンク状態の電源管理)\r\n\
      可能な設定インデックス: 000\r\n\
      可能な設定のフレンドリ名: オフ\r\n\
      可能な設定インデックス: 001\r\n\
      可能な設定のフレンドリ名: 適切な省電力\r\n\
      可能な設定インデックス: 002\r\n\
      可能な設定のフレンドリ名: 最大の省電力\r\n\
    現在の AC 電源設定のインデックス: 0x00000000\r\n\
    現在の DC 電源設定のインデックス: 0x00000002\r\n";
        assert_eq!(parse_powercfg_query_ac_index(query_jp), Some(0));

        // PERFCHECK localized (German)
        let query_check_de = "\
    Minimal mögliche Einstellung: 0x0000000f\r\n\
    Maximal mögliche Einstellung: 0x00001388\r\n\
    Inkrement: 0x00000001\r\n\
    Aktueller Index der Wechselstromeinstellung: 0x00001388\r\n\
    Aktueller Index der Gleichstromeinstellung: 0x0000000f\r\n";
        assert_eq!(parse_powercfg_query_ac_index(query_check_de), Some(5000));

        // Nested parentheses in localized / OEM power plan names (German & Turkish)
        let list_nested = "\
Güç Düzeni GUID'si: 381b4222-f694-41f0-9685-ff5bb260df2e  (Dengeli (Önerilen)) *\r\n\
Energieschema-GUID: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c  (Höchstleistung (ASUS))\r\n";
        let parsed_nested = parse_powercfg_list(list_nested);
        assert_eq!(parsed_nested.len(), 2);
        assert_eq!(parsed_nested[0].name, "Dengeli (Önerilen)");
        assert!(parsed_nested[0].is_active);
        assert_eq!(parsed_nested[1].name, "Höchstleistung (ASUS)");
        assert!(!parsed_nested[1].is_active);
    }

    #[test]
    fn classify_powercfg_error_handles_exit_codes_and_localized_access_denied() {
        assert!(matches!(
            classify_powercfg_error(Some(5), "exit code: 5", "", ""),
            StoreError::AccessDenied(_)
        ));
        assert!(matches!(
            classify_powercfg_error(Some(1314), "exit code: 1314", "", ""),
            StoreError::AccessDenied(_)
        ));
        assert!(matches!(
            classify_powercfg_error(Some(1), "exit code: 1", "Zugriff verweigert", ""),
            StoreError::AccessDenied(_)
        ));
        assert!(matches!(
            classify_powercfg_error(Some(1), "exit code: 1", "", "Erişim engellendi"),
            StoreError::AccessDenied(_)
        ));
        assert!(matches!(
            classify_powercfg_error(Some(1), "exit code: 1", "Invalid Parameters", ""),
            StoreError::Io(_)
        ));
    }

    #[test]
    fn topology_guard_locks_core_parking_on_dual_ccd_x3d_and_hybrid_cpus() {
        let store = MockSystemStore::new();
        let power = MockPowerControl::new_with_balanced();

        for topo in ["likely_dual_ccd_x3d", "hybrid_p_e"] {
            let rec = recommended_desired(topo);
            assert_eq!(rec.core_parking_min_cores, CPMINCORES_DEFAULT);
            assert_eq!(rec.idle_disable, IDLEDISABLE_ENABLED_CSTATES);

            // Even if someone attempts to force CPMINCORES=100, preview_diff blocks it.
            let mut forced = rec.clone();
            forced.core_parking_min_cores = CPMINCORES_UNPARKED;
            let diffs = preview_diff(&store, &power, topo, &forced).expect("preview");
            assert!(
                !diffs.iter().any(|d| d.value_name == "CPMINCORES"),
                "CPMINCORES override must be blocked on {topo}"
            );
        }

        // Safe & unlocked on single-CCD (e.g., 9800X3D)
        let rec_9800 = recommended_desired("single_ccd_or_uniform");
        assert_eq!(rec_9800.core_parking_min_cores, CPMINCORES_UNPARKED);
        assert_eq!(rec_9800.idle_disable, IDLEDISABLE_ENABLED_CSTATES);
        let diffs = preview_diff(&store, &power, "single_ccd_or_uniform", &rec_9800).expect("preview");
        assert!(diffs.iter().any(|d| d.value_name == "CPMINCORES"));
    }

    #[test]
    fn recommended_preset_keeps_c_states_enabled_and_omits_perfcheck() {
        let store = MockSystemStore::new();
        let power = MockPowerControl::new_with_balanced();

        let rec = recommended_desired("single_ccd_or_uniform");
        assert_eq!(rec.idle_disable, IDLEDISABLE_ENABLED_CSTATES);
        assert_eq!(rec.min_processor_state, 100);

        let diffs = preview_diff(&store, &power, "single_ccd_or_uniform", &rec).expect("preview");
        assert!(!diffs.iter().any(|d| d.value_name == "PERFCHECK"));
        assert!(!diffs
            .iter()
            .any(|d| d.target.contains("4d2b0152-7d5c-498b-88e2-34345392a2c5")));
    }

    #[test]
    fn ensure_mafius_plan_reuses_existing_without_duplicating() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        let power = MockPowerControl::new_with_balanced();

        let rec = recommended_desired("single_ccd_or_uniform");
        let r1 = apply_power_tweaks(
            &store,
            &power,
            &mgr,
            "First apply",
            "single_ccd_or_uniform",
            &rec,
        )
        .expect("first apply");
        assert!(r1.all_verified);
        assert_eq!(power.clone_calls(), 1);
        let plan_guid_1 = r1.updated_state.mafius_plan_guid.clone().expect("guid");

        // Switch back to Balanced, then re-apply: must reuse existing Mafius Performance plan.
        power.set_active_scheme(SCHEME_BALANCED).unwrap();
        let r2 = apply_power_tweaks(
            &store,
            &power,
            &mgr,
            "Second apply",
            "single_ccd_or_uniform",
            &rec,
        )
        .expect("second apply");
        assert!(r2.all_verified);
        assert_eq!(power.clone_calls(), 1, "Must NOT duplicate Mafius Performance plan");
        assert_eq!(r2.updated_state.mafius_plan_guid.as_deref(), Some(plan_guid_1.as_str()));
        assert_eq!(r2.updated_state.active_scheme_guid, plan_guid_1);
    }

    #[test]
    fn full_preview_apply_verify_and_revert_roundtrip() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        let power = MockPowerControl::new_with_balanced();
        seed_sample_usb(&store);

        // Verify USB scanner filters out USBSTOR and usbvideo cleanly.
        let initial_state = read_state(&store, &power, "single_ccd_or_uniform").expect("read_state");
        assert_eq!(initial_state.usb_devices.len(), 2);
        assert!(initial_state.usb_devices.iter().any(|d| d.service == "USBHUB3"));
        assert!(initial_state.usb_devices.iter().any(|d| d.service == "HidUsb"));
        assert_eq!(initial_state.active_scheme_guid, SCHEME_BALANCED);

        let mut rec = recommended_desired("single_ccd_or_uniform");
        rec.usb_enhanced_pm_off = Some(true); // exercise legacy apply + revert path
        let diffs = preview_diff(&store, &power, "single_ccd_or_uniform", &rec).expect("preview");
        assert!(!diffs.is_empty());
        assert!(diffs.iter().any(|d| d.value_name == "ActivePowerScheme"));
        assert!(diffs.iter().any(|d| d.value_name == "PROCTHROTTLEMIN"));
        assert!(diffs.iter().any(|d| d.value_name == "ASPM"));
        assert!(diffs.iter().any(|d| d.value_name == "USBSELECTIVESUSPEND"));
        assert!(diffs.iter().any(|d| d.value_name == "EnhancedPowerManagementEnabled"));

        // Apply with snapshot capture & readback verification
        let applied = apply_power_tweaks(
            &store,
            &power,
            &mgr,
            "Slice3 Roundtrip",
            "single_ccd_or_uniform",
            &rec,
        )
        .expect("apply");
        assert!(applied.all_verified, "apply results: {:?}", applied.results);
        assert!(applied.reboot_required, "USB PM write should set reboot_required");
        let snap_id = applied.snapshot_id.expect("snapshot_id");

        let post = &applied.updated_state;
        assert!(post.is_using_mafius_plan);
        assert_eq!(post.min_processor_state, 100);
        assert_eq!(post.epp, 0);
        assert_eq!(post.core_parking_min_cores, 100);
        assert_eq!(post.idle_disable, 0); // C-States remain enabled!
        assert_eq!(post.pcie_aspm, 0);
        assert_eq!(post.usb_selective_suspend, 0);
        assert!(post.usb_enhanced_pm_all_off);

        // Revert snapshot via SnapshotManager::revert_snapshot_with_power
        let report = mgr
            .revert_snapshot_with_power(&store, Some(&power), &snap_id)
            .expect("revert");
        assert!(report.all_verified, "revert report: {report:?}");

        let reverted = read_state(&store, &power, "single_ccd_or_uniform").expect("read_state after revert");
        assert_eq!(reverted.active_scheme_guid, SCHEME_BALANCED);
        assert_eq!(reverted.min_processor_state, PROCTHROTTLEMIN_DEFAULT);
        assert_eq!(reverted.epp, PERFEPP_BALANCED);
        assert_eq!(reverted.core_parking_min_cores, CPMINCORES_DEFAULT);
        assert_eq!(reverted.pcie_aspm, ASPM_MODERATE);
        assert_eq!(reverted.usb_selective_suspend, USB_SUSPEND_ON);

        // Previously present USB hub restored to 1; previously NotPresent mouse deleted back to None.
        let hub = reverted
            .usb_devices
            .iter()
            .find(|d| d.service == "USBHUB3")
            .expect("hub");
        assert_eq!(hub.raw_value, Some(1));
        let mouse = reverted
            .usb_devices
            .iter()
            .find(|d| d.service == "HidUsb")
            .expect("mouse");
        assert_eq!(mouse.raw_value, None);
    }

    #[test]
    fn recommended_apply_never_touches_usb_enhanced_pm() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        let power = MockPowerControl::new_with_balanced();
        seed_sample_usb(&store);
        let before = scan_usb_power_devices(&store);

        let topo = "single_ccd_or_uniform";
        let rec = recommended_desired(topo);
        let diffs = preview_diff(&store, &power, topo, &rec).expect("preview");
        assert!(!diffs.iter().any(|d| d.value_name == "EnhancedPowerManagementEnabled"));

        let applied = apply_power_tweaks(&store, &power, &mgr, "No USB PM", topo, &rec)
            .expect("apply");
        assert!(applied.all_verified);
        assert!(!applied.reboot_required);
        assert_eq!(scan_usb_power_devices(&store), before);
    }

    #[test]
    fn mafius_performance_parity_guids_and_topology_guard() {
        let store = MockSystemStore::new();
        let power = MockPowerControl::new_with_balanced();
        let tmp = tempfile::tempdir().expect("tempdir");
        let mgr = SnapshotManager::new(tmp.path());

        // Single-CCD: includes active-latency hardware GUIDs (core-parking tuning included).
        let rec_single = recommended_desired("single_ccd_or_uniform");
        let diffs_single = preview_diff(&store, &power, "single_ccd_or_uniform", &rec_single).expect("preview");
        assert!(!diffs_single.iter().any(|d| d.value_name == "PERFCHECK"));
        for expected_name in [
            "USB3LPM",
            "DISKIDLE",
            "AHCI_HIPM_DIPM",
            "AHCI_ADAPTIVE",
            "NVMEPRIMARYIDLETIMEOUT",
            "NVMESECONDARYIDLETIMEOUT",
            "NVMEPRIMARYLATENCYTOL",
            "NVMESECONDARYLATENCYTOL",
            "IDLEDEMOTE",
            "IDLEPROMOTE",
            "PERFBOOSTPOL",
            "LATENCYHINTEPP",
            "LATENCYHINTPERF",
            "CPMINCORES1",
            "CPINCREASETIME",
            "CPDECREASETIME",
            "CPOVERUTIL",
            "PROCTHROTTLEMIN1",
            "PROCTHROTTLEMIN2",
            "PERFEPP1",
            "PERFEPP2",
            "LATENCYHINTEPP1",
            "LATENCYHINTPERF1",
            "DEEPSLEEP",
        ] {
            assert!(
                diffs_single.iter().any(|d| d.value_name == expected_name),
                "Expected parity GUID diff '{expected_name}' missing on single_ccd_or_uniform"
            );
        }

        // Zero forced SUB_SLEEP or SUB_VIDEO overrides must ever be emitted.
        for forbidden_name in [
            "STANDBYIDLE",
            "ALLOWSTANDBY",
            "HYBRIDSLEEP",
            "HIBERNATEIDLE",
            "UNATTENDSLEEP",
            "REMOTEFILESLEEP",
            "VIDEOIDLE",
            "VIDEODIM",
            "VIDEOCONLOCK",
        ] {
            assert!(
                !diffs_single.iter().any(|d| d.value_name == forbidden_name),
                "Forbidden sleep/video override '{forbidden_name}' must NOT be emitted"
            );
        }
        assert!(
            !diffs_single
                .iter()
                .any(|d| d.target.contains(SUB_SLEEP) || d.target.contains(SUB_VIDEO)),
            "No SUB_SLEEP or SUB_VIDEO diffs may be emitted"
        );
        assert!(
            !diffs_single
                .iter()
                .any(|d| d.proposed_display.starts_with("600 s")),
            "Hardcoded 600 s display-off override must NOT be emitted"
        );

        // Dual-CCD X3D & Hybrid P/E: MUST skip Core Parking & core-parking tuning GUIDs.
        for topo in ["likely_dual_ccd_x3d", "hybrid_p_e"] {
            let rec = recommended_desired(topo);
            let diffs = preview_diff(&store, &power, topo, &rec).expect("preview");
            assert!(!diffs.iter().any(|d| d.target.contains(SETTING_CPMINCORES_C1)));
            assert!(!diffs.iter().any(|d| d.target.contains(SETTING_CPMINCORES)));
            assert!(!diffs.iter().any(|d| d.target.contains(SETTING_CPINCREASETIME)));
            assert!(!diffs.iter().any(|d| d.target.contains(SETTING_CPDECREASETIME)));
            assert!(!diffs.iter().any(|d| d.target.contains(SETTING_CPOVERUTIL)));
            // Non-parking active-latency GUIDs are still included.
            assert!(diffs.iter().any(|d| d.target.contains(SETTING_USB3_LPM)));
            assert!(diffs.iter().any(|d| d.target.contains(SETTING_NVME_PRIMARY_IDLE_TIMEOUT)));
            assert!(diffs.iter().any(|d| d.target.contains(SETTING_NVME_SECONDARY_IDLE_TIMEOUT)));
            assert!(diffs.iter().any(|d| d.target.contains(SETTING_DEEP_SLEEP)));
            // Sleep & Video overrides remain absent.
            assert!(!diffs.iter().any(|d| d.target.contains(SUB_SLEEP)));
            assert!(!diffs.iter().any(|d| d.target.contains(SUB_VIDEO)));
        }

        // Apply on single-CCD, verify written AC values, and verify no forced sleep/video writes.
        let applied = apply_power_tweaks(
            &store,
            &power,
            &mgr,
            "Parity Apply",
            "single_ccd_or_uniform",
            &rec_single,
        )
        .expect("apply");
        assert!(applied.all_verified);
        let plan_guid = applied.updated_state.mafius_plan_guid.expect("mafius plan guid");
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_USB, SETTING_USB3_LPM).unwrap(), Some(0));
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_DISK, SETTING_DISK_IDLE).unwrap(), Some(0));
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_DISK, SETTING_AHCI_LPM_HIPM_DIPM).unwrap(), Some(0));
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_DISK, SETTING_AHCI_LPM_ADAPTIVE).unwrap(), Some(0));
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_DISK, SETTING_NVME_PRIMARY_IDLE_TIMEOUT).unwrap(), Some(0));
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_DISK, SETTING_NVME_SECONDARY_IDLE_TIMEOUT).unwrap(), Some(0));
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_DISK, SETTING_NVME_PRIMARY_LATENCY_TOLERANCE).unwrap(), Some(0));
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_DISK, SETTING_NVME_SECONDARY_LATENCY_TOLERANCE).unwrap(), Some(0));
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_PROCESSOR, SETTING_IDLEDEMOTE).unwrap(), Some(100));
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_PROCESSOR, SETTING_IDLEPROMOTE).unwrap(), Some(100));
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_PROCESSOR, SETTING_PERFBOOSTPOL).unwrap(), Some(100));
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_PROCESSOR, SETTING_LATENCY_HINT_EPP).unwrap(), Some(0));
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_PROCESSOR, SETTING_LATENCY_HINT_PERF).unwrap(), Some(100));
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_PROCESSOR, SETTING_CPMINCORES_C1).unwrap(), Some(100));
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_PROCESSOR, SETTING_CPINCREASETIME).unwrap(), Some(7));
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_PROCESSOR, SETTING_CPDECREASETIME).unwrap(), Some(20));
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_PROCESSOR, SETTING_CPOVERUTIL).unwrap(), Some(60));
        assert_eq!(power.read_ac_value(&store, &plan_guid, SUB_IDLERESILIENCY, SETTING_DEEP_SLEEP).unwrap(), Some(0));
        // Zero forced sleep / video writes.
        for (sub, set) in [
            (SUB_SLEEP, SETTING_STANDBY_IDLE),
            (SUB_SLEEP, SETTING_ALLOW_STANDBY),
            (SUB_SLEEP, SETTING_HYBRID_SLEEP),
            (SUB_SLEEP, SETTING_HIBERNATE_IDLE),
            (SUB_SLEEP, SETTING_UNATTENDED_SLEEP),
            (SUB_SLEEP, SETTING_REMOTE_FILE_SLEEP),
            (SUB_VIDEO, SETTING_VIDEO_IDLE),
            (SUB_VIDEO, SETTING_VIDEO_DIM),
            (SUB_VIDEO, SETTING_VIDEO_CONLOCK),
        ] {
            assert_eq!(power.read_ac_value(&store, &plan_guid, sub, set).unwrap(), None);
        }
    }

    #[test]
    fn mafius_plan_duplicates_balanced_and_preserves_only_video_and_standby_timers() {
        let store = MockSystemStore::new();
        let power = MockPowerControl::new_with_balanced();
        let tmp = tempfile::tempdir().expect("tempdir");
        let mgr = SnapshotManager::new(tmp.path());

        let oem_guid = "99999999-1111-4000-8000-000000000001";
        let junk_sub = "deadbeef-0000-4000-8000-000000000000";
        let junk_set = "11111111-0000-4000-8000-000000000000";

        power.add_scheme(oem_guid, "OEM Silent Power Saver", true);
        // Seed junk settings + user display/sleep timers on active OEM plan.
        power.seed_ac(oem_guid, junk_sub, junk_set, 42);
        power.seed_ac(oem_guid, SUB_VIDEO, SETTING_VIDEO_IDLE, 180);
        power.seed_ac(oem_guid, SUB_SLEEP, SETTING_STANDBY_IDLE, 1200);
        power.seed_ac(oem_guid, SUB_SLEEP, SETTING_ALLOW_STANDBY, 1);
        power.seed_ac(oem_guid, SUB_SLEEP, SETTING_HIBERNATE_IDLE, 7200);
        power.seed_ac(oem_guid, SUB_VIDEO, SETTING_VIDEO_DIM, 150);
        power.seed_ac(oem_guid, SUB_VIDEO, SETTING_VIDEO_CONLOCK, 90);

        // Seed stock Balanced defaults (no junk setting).
        power.seed_ac(SCHEME_BALANCED, SUB_VIDEO, SETTING_VIDEO_IDLE, 600);
        power.seed_ac(SCHEME_BALANCED, SUB_SLEEP, SETTING_STANDBY_IDLE, 1800);

        let rec = recommended_desired("single_ccd_or_uniform");
        let diffs = preview_diff(&store, &power, "single_ccd_or_uniform", &rec).expect("preview");
        let create_diff = diffs
            .iter()
            .find(|d| d.target == "POWERCFG_CREATE::MafiusPerformance")
            .expect("create diff");
        assert!(
            create_diff.proposed_display.contains("Balanced"),
            "Expected base scheme Balanced in preview diff, got: {}",
            create_diff.proposed_display
        );
        assert!(
            !diffs
                .iter()
                .any(|d| d.target.contains(SUB_SLEEP) || d.target.contains(SUB_VIDEO)),
            "preview_diff must not emit forced SUB_SLEEP or SUB_VIDEO overrides"
        );

        let applied = apply_power_tweaks(
            &store,
            &power,
            &mgr,
            "From Balanced",
            "single_ccd_or_uniform",
            &rec,
        )
        .expect("apply");
        assert!(applied.all_verified);
        assert_eq!(
            power.cloned_sources(),
            vec![SCHEME_BALANCED.to_string()],
            "Mafius Performance must duplicate stock Balanced, never the active OEM/Power Saver plan"
        );

        let plan_guid = applied.updated_state.mafius_plan_guid.expect("plan guid");
        // Junk setting from OEM Silent MUST NOT leak in.
        assert_eq!(power.read_ac_value(&store, &plan_guid, junk_sub, junk_set).unwrap(), None);
        // Only VIDEOIDLE & STANDBYIDLE copied from previously active plan.
        assert_eq!(
            power.read_ac_value(&store, &plan_guid, SUB_VIDEO, SETTING_VIDEO_IDLE).unwrap(),
            Some(180)
        );
        assert_eq!(
            power.read_ac_value(&store, &plan_guid, SUB_SLEEP, SETTING_STANDBY_IDLE).unwrap(),
            Some(1200)
        );
        // Other sleep/video settings from OEM plan MUST NOT be copied or overridden.
        for (sub, set) in [
            (SUB_SLEEP, SETTING_ALLOW_STANDBY),
            (SUB_SLEEP, SETTING_HIBERNATE_IDLE),
            (SUB_VIDEO, SETTING_VIDEO_DIM),
            (SUB_VIDEO, SETTING_VIDEO_CONLOCK),
        ] {
            assert_eq!(power.read_ac_value(&store, &plan_guid, sub, set).unwrap(), None);
        }
    }

    #[test]
    fn mafius_plan_falls_back_to_active_when_balanced_absent() {
        let store = MockSystemStore::new();
        let power = MockPowerControl::new_with_balanced();
        let tmp = tempfile::tempdir().expect("tempdir");
        let mgr = SnapshotManager::new(tmp.path());

        let custom_guid = "88888888-2222-4000-8000-000000000002";
        power.add_scheme(custom_guid, "Custom Only", true);
        power.remove_scheme(SCHEME_BALANCED);

        let rec = recommended_desired("single_ccd_or_uniform");
        let applied = apply_power_tweaks(
            &store,
            &power,
            &mgr,
            "Fallback",
            "single_ccd_or_uniform",
            &rec,
        )
        .expect("apply");
        assert!(applied.all_verified);
        assert_eq!(power.cloned_sources(), vec![custom_guid.to_string()]);
    }

    #[test]
    fn classify_powercfg_error_handles_turkish_uppercase_dotted_i() {
        assert!(matches!(
            classify_powercfg_error(Some(1), "exit code: 1", "", "ERİŞİM ENGELLENDİ"),
            StoreError::AccessDenied(_)
        ));
        assert!(matches!(
            classify_powercfg_error(Some(1), "exit code: 1", "", "YÖNETİCİ İZNİ GEREKLİ"),
            StoreError::AccessDenied(_)
        ));
    }

    #[test]
    fn legacy_untagged_mafius_plan_rebuilds_create_before_delete_and_removes_duplicates() {
        let store = MockSystemStore::new();
        let power = MockPowerControl::new_with_balanced();
        let tmp = tempfile::tempdir().expect("tempdir");
        let mgr = SnapshotManager::new(tmp.path());

        // Case A: legacy untagged Mafius plan IS active + duplicate exists.
        let legacy_active = "11111111-1111-4000-8000-000000000001";
        let legacy_dup = "22222222-2222-4000-8000-000000000002";
        power.add_scheme_with_desc(
            legacy_active,
            MAFIUS_PLAN_NAME,
            Some("Old v1.1 Mafius scheme without tag"),
            true,
        );
        power.add_scheme_with_desc(legacy_dup, MAFIUS_PLAN_NAME, None, false);
        // Old forced timers on legacy plan MUST NOT carry over.
        power.seed_ac(legacy_active, SUB_VIDEO, SETTING_VIDEO_IDLE, 0);
        power.seed_ac(legacy_active, SUB_SLEEP, SETTING_STANDBY_IDLE, 600);
        // Stock Balanced defaults remain intact.
        power.seed_ac(SCHEME_BALANCED, SUB_VIDEO, SETTING_VIDEO_IDLE, 300);
        power.seed_ac(SCHEME_BALANCED, SUB_SLEEP, SETTING_STANDBY_IDLE, 1800);

        let st = read_state(&store, &power, "single_ccd_or_uniform").expect("state");
        assert!(st.mafius_plan_is_legacy);
        assert_eq!(st.mafius_plan_duplicates, 1);

        let rec = recommended_desired("single_ccd_or_uniform");
        let diffs = preview_diff(&store, &power, "single_ccd_or_uniform", &rec).expect("preview");
        let rebuild = diffs
            .iter()
            .find(|d| d.target == "POWERCFG_REBUILD::MafiusPerformance")
            .expect("rebuild diff");
        assert!(rebuild.tweak_label.contains("Rebuild legacy Mafius Performance"));
        assert!(rebuild.proposed_display.contains("Balanced"));

        let applied = apply_power_tweaks(
            &store,
            &power,
            &mgr,
            "Migrate Active Legacy",
            "single_ccd_or_uniform",
            &rec,
        )
        .expect("apply");
        assert!(applied.all_verified, "results: {:?}", applied.results);

        let new_guid = applied
            .updated_state
            .mafius_plan_guid
            .clone()
            .expect("new guid");
        assert_ne!(new_guid, legacy_active);
        assert_ne!(new_guid, legacy_dup);
        assert_eq!(applied.updated_state.active_scheme_guid, new_guid);
        assert!(!applied.updated_state.mafius_plan_is_legacy);
        assert_eq!(applied.updated_state.mafius_plan_duplicates, 0);
        assert!(!power.has_scheme(legacy_active));
        assert!(!power.has_scheme(legacy_dup));
        assert_eq!(power.cloned_sources(), vec![SCHEME_BALANCED.to_string()]);
        // Balanced defaults kept (old forced 0 / 600 NOT carried over).
        assert_eq!(
            power.read_ac_value(&store, &new_guid, SUB_VIDEO, SETTING_VIDEO_IDLE).unwrap(),
            Some(300)
        );
        assert_eq!(
            power.read_ac_value(&store, &new_guid, SUB_SLEEP, SETTING_STANDBY_IDLE).unwrap(),
            Some(1800)
        );

        // Verify strict create-before-delete ordering: activate happened BEFORE either delete.
        let log = power.event_log();
        let act_idx = log
            .iter()
            .position(|e| e == &format!("activate:{new_guid}"))
            .expect("activate event");
        let del1_idx = log
            .iter()
            .position(|e| e == &format!("delete:{legacy_active}"))
            .expect("delete legacy_active");
        let del2_idx = log
            .iter()
            .position(|e| e == &format!("delete:{legacy_dup}"))
            .expect("delete legacy_dup");
        assert!(act_idx < del1_idx && act_idx < del2_idx);

        // Case B: legacy untagged Mafius plan IS inactive while OEM plan is active -> preserves OEM timers.
        let store2 = MockSystemStore::new();
        let power2 = MockPowerControl::new_with_balanced();
        let oem_guid = "33333333-3333-4000-8000-000000000003";
        let old_inactive = "44444444-4444-4000-8000-000000000004";
        power2.add_scheme(oem_guid, "Custom Non-Mafius", true);
        power2.add_scheme_with_desc(old_inactive, MAFIUS_PLAN_NAME, Some("v1.0"), false);
        power2.seed_ac(oem_guid, SUB_VIDEO, SETTING_VIDEO_IDLE, 420);
        power2.seed_ac(oem_guid, SUB_SLEEP, SETTING_STANDBY_IDLE, 2400);
        power2.seed_ac(SCHEME_BALANCED, SUB_VIDEO, SETTING_VIDEO_IDLE, 600);
        power2.seed_ac(SCHEME_BALANCED, SUB_SLEEP, SETTING_STANDBY_IDLE, 1800);

        let st2 = read_state(&store2, &power2, "single_ccd_or_uniform").expect("state2");
        assert!(st2.mafius_plan_is_legacy);
        assert!(!st2.is_using_mafius_plan);

        let applied2 = apply_power_tweaks(
            &store2,
            &power2,
            &mgr,
            "Migrate Inactive Legacy",
            "single_ccd_or_uniform",
            &rec,
        )
        .expect("apply2");
        assert!(applied2.all_verified);
        let new_guid2 = applied2.updated_state.mafius_plan_guid.expect("new_guid2");
        assert!(!power2.has_scheme(old_inactive));
        assert_eq!(
            power2.read_ac_value(&store2, &new_guid2, SUB_VIDEO, SETTING_VIDEO_IDLE).unwrap(),
            Some(420)
        );
        assert_eq!(
            power2.read_ac_value(&store2, &new_guid2, SUB_SLEEP, SETTING_STANDBY_IDLE).unwrap(),
            Some(2400)
        );
    }

    #[test]
    fn legacy_rebuild_failure_keeps_previous_plan_and_cleans_only_temp_guid() {
        let store = MockSystemStore::new();
        let power = MockPowerControl::new_with_balanced();
        let tmp = tempfile::tempdir().expect("tempdir");
        let mgr = SnapshotManager::new(tmp.path());

        let legacy_guid = "55555555-5555-4000-8000-000000000005";
        power.add_scheme_with_desc(legacy_guid, MAFIUS_PLAN_NAME, Some("legacy untagged"), true);

        // Fail during AC write on the new temporary scheme.
        power.set_fail_set_ac(Some(SETTING_PROCTHROTTLEMIN));
        let rec = recommended_desired("single_ccd_or_uniform");
        let res = apply_power_tweaks(
            &store,
            &power,
            &mgr,
            "Fail Write",
            "single_ccd_or_uniform",
            &rec,
        )
        .expect("apply returns report");
        assert!(!res.all_verified);
        assert_eq!(power.get_active_scheme().unwrap().guid, legacy_guid);
        assert!(power.has_scheme(legacy_guid), "Legacy plan must NOT be deleted on failure");
        let deleted_1 = power.deleted_guids();
        assert_eq!(deleted_1.len(), 1);
        assert_ne!(deleted_1[0], legacy_guid, "Only the incomplete temp GUID may be deleted");

        // Fail during activation.
        power.set_fail_set_ac(None);
        power.set_fail_set_active(true);
        let res2 = apply_power_tweaks(
            &store,
            &power,
            &mgr,
            "Fail Activate",
            "single_ccd_or_uniform",
            &rec,
        )
        .expect("apply2 returns report");
        assert!(!res2.all_verified);
        assert_eq!(power.get_active_scheme().unwrap().guid, legacy_guid);
        assert!(power.has_scheme(legacy_guid), "Legacy plan must remain untouched when setactive fails");
        assert_eq!(power.deleted_guids().len(), 2);
        assert!(power.deleted_guids().iter().all(|g| g != legacy_guid));
    }

    #[test]
    fn clean_v2_mafius_plan_is_reused_without_recreate_or_delete() {
        let store = MockSystemStore::new();
        let power = MockPowerControl::new_with_balanced();
        let tmp = tempfile::tempdir().expect("tempdir");
        let mgr = SnapshotManager::new(tmp.path());

        let clean_guid = "66666666-6666-4000-8000-000000000006";
        power.add_scheme_with_desc(clean_guid, MAFIUS_PLAN_NAME, Some(MAFIUS_PLAN_DESC), false);

        let st = read_state(&store, &power, "single_ccd_or_uniform").expect("state");
        assert!(st.mafius_plan_exists);
        assert!(!st.mafius_plan_is_legacy);
        assert_eq!(st.mafius_plan_duplicates, 0);

        let rec = recommended_desired("single_ccd_or_uniform");
        let applied = apply_power_tweaks(
            &store,
            &power,
            &mgr,
            "Reuse Clean v2",
            "single_ccd_or_uniform",
            &rec,
        )
        .expect("apply");
        assert!(applied.all_verified);
        assert_eq!(power.clone_calls(), 0, "Clean [mafius-v2] plan must NOT be recreated");
        assert!(power.deleted_guids().is_empty(), "Clean [mafius-v2] plan must NOT be deleted");
        assert_eq!(applied.updated_state.active_scheme_guid, clean_guid);
        assert_eq!(applied.updated_state.mafius_plan_guid.as_deref(), Some(clean_guid));
    }

    #[test]
    fn snapshot_revert_handles_deleted_legacy_mafius_guid_gracefully() {
        let store = MockSystemStore::new();
        let power = MockPowerControl::new_with_balanced();
        let tmp = tempfile::tempdir().expect("tempdir");
        let mgr = SnapshotManager::new(tmp.path());

        let legacy_guid = "77777777-7777-4000-8000-000000000007";
        power.add_scheme_with_desc(legacy_guid, MAFIUS_PLAN_NAME, Some("legacy"), true);

        let rec = recommended_desired("single_ccd_or_uniform");
        let applied = apply_power_tweaks(
            &store,
            &power,
            &mgr,
            "Migrate Before Revert",
            "single_ccd_or_uniform",
            &rec,
        )
        .expect("apply");
        assert!(applied.all_verified);
        assert!(!power.has_scheme(legacy_guid));

        let snap_id = applied.snapshot_id.expect("snapshot_id");
        let report = mgr
            .revert_snapshot_with_power(&store, Some(&power), &snap_id)
            .expect("revert should succeed cleanly");
        assert!(report.all_verified, "revert report: {report:?}");
        assert_eq!(
            power.get_active_scheme().unwrap().guid,
            SCHEME_BALANCED,
            "Revert must fall back cleanly to stock Balanced when legacy GUID was deleted"
        );
        assert!(report
            .results
            .iter()
            .any(|r| r.ok && r.status == "restored_fallback"));
    }

    #[test]
    fn cpmincores1_tracks_desired_min_cores_and_failed_snapshot_cleans_orphan_plan() {
        let store = MockSystemStore::new();
        let power = MockPowerControl::new_with_balanced();
        let tmp = tempfile::tempdir().expect("temp dir");
        let mgr = SnapshotManager::new(tmp.path());

        let desired = PowerTweaksDesired {
            ensure_mafius_plan: true,
            min_processor_state: 5,
            epp: 0,
            core_parking_min_cores: 25,
            idle_disable: 0,
            pcie_aspm: 0,
            usb_selective_suspend: 0,
            usb_enhanced_pm_off: None,
        };

        let applied = apply_power_tweaks(
            &store,
            &power,
            &mgr,
            "CPMINCORES1 Parity",
            "single_ccd_or_uniform",
            &desired,
        )
        .expect("apply");
        let plan_guid = applied.updated_state.active_scheme_guid.clone();
        assert_eq!(
            power.read_ac_value(&store, &plan_guid, SUB_PROCESSOR, SETTING_CPMINCORES).unwrap(),
            Some(CPMINCORES_DEFAULT)
        );
        assert_eq!(
            power.read_ac_value(&store, &plan_guid, SUB_PROCESSOR, SETTING_CPMINCORES_C1).unwrap(),
            Some(CPMINCORES_DEFAULT)
        );

        // Idempotency: second preview yields 0 diffs
        let second_diffs =
            preview_diff(&store, &power, "single_ccd_or_uniform", &desired).expect("second preview");
        assert!(second_diffs.is_empty(), "expected 0 diffs, got: {second_diffs:?}");

        // Orphan cleanup: snapshot directory pointing at a regular file forces record_snapshot to fail
        let power2 = MockPowerControl::new_with_balanced();
        let store2 = MockSystemStore::new();
        let blocker_file = tmp.path().join("not_a_dir");
        std::fs::write(&blocker_file, b"block").unwrap();
        let failing_mgr = SnapshotManager::new(&blocker_file);
        let initial_len = power2.list_schemes().unwrap().len();
        let err = apply_power_tweaks(
            &store2,
            &power2,
            &failing_mgr,
            "Should Fail",
            "single_ccd_or_uniform",
            &desired,
        );
        assert!(err.is_err());
        let after_schemes = power2.list_schemes().unwrap();
        assert_eq!(
            after_schemes.len(),
            initial_len,
            "newly cloned Mafius plan must be deleted if record_snapshot fails"
        );
        assert!(
            after_schemes.iter().all(|s| s.name != MAFIUS_PLAN_NAME),
            "orphan Mafius Performance plan must not remain"
        );
    }
}
