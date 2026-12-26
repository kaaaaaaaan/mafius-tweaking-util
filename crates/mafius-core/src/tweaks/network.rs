use crate::snapshot::SnapshotManager;
use crate::store::{StoreError, SystemStore};
use crate::types::{
    ApplyItemResult, RegHive, RegValue, RevertOperation, SnapshotEntry, TweakDiffItem,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};

pub const NET_CLASS_PATH: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}";
const NCF_PHYSICAL: u32 = 0x04;

const VIRTUAL_KEYWORDS: &[&str] = &[
    "wan miniport",
    "tap-windows",
    "tap adapter",
    "wintun",
    "wireguard",
    "hyper-v",
    "loopback",
    "bluetooth pan",
    "personal area network",
    "ndis virtual",
    "teredo",
    "virtualbox",
    "vmware",
    "virtual ethernet",
    "virtual wifi",
    "wi-fi direct virtual",
    "kernel debug network",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NicParamCategory {
    Eee,
    PowerSaving,
    InterruptModeration,
    FlowControl,
    Rss,
    RssQueues,
    Buffers,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NicParamOption {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NicParamInfo {
    pub key: String,
    pub display_name: String,
    pub description: String,
    pub category: NicParamCategory,
    pub current_value: String,
    pub default_value: Option<String>,
    pub from_default: bool,
    pub recommended_value: Option<String>,
    pub param_type: String,
    pub options: Vec<NicParamOption>,
    pub min: Option<u32>,
    pub max: Option<u32>,
    pub step: Option<u32>,
    pub requires_nic_restart: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhysicalNicInfo {
    pub class_subkey: String,
    pub reg_path: String,
    pub name: String,
    pub driver_version: String,
    pub net_cfg_instance_id: Option<String>,
    pub component_id: String,
    #[serde(default)]
    pub link_up: Option<bool>,
    pub params: Vec<NicParamInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NicParamEdit {
    pub class_subkey: String,
    pub param_key: String,
    pub value: String,
}

struct ParamRule {
    category: NicParamCategory,
    friendly_name: &'static str,
    description: &'static str,
    recommended: Option<&'static str>,
    sort_order: u8,
}

fn match_param_rule(key: &str) -> Option<ParamRule> {
    let lower = key.to_ascii_lowercase();
    match lower.as_str() {
        "*eee" | "eee" | "eeelinkadvertisement" | "advancedeee" => Some(ParamRule {
            category: NicParamCategory::Eee,
            friendly_name: "Energy-Efficient Ethernet (802.3az)",
            description: "Prevents the NIC PHY from entering low-power sleep between packets, eliminating wake-up latency spikes.",
            recommended: Some("0"),
            sort_order: 10,
        }),
        "enablegreenethernet" => Some(ParamRule {
            category: NicParamCategory::PowerSaving,
            friendly_name: "Green Ethernet",
            description: "Stops cable-length/idle power scaling that can introduce micro-stalls on Realtek NICs.",
            recommended: Some("0"),
            sort_order: 20,
        }),
        "powersavingmode" => Some(ParamRule {
            category: NicParamCategory::PowerSaving,
            friendly_name: "Power Saving Mode",
            description: "Keeps the adapter PHY fully powered for consistent packet arrival timing.",
            recommended: Some("0"),
            sort_order: 21,
        }),
        "ulpmode" => Some(ParamRule {
            category: NicParamCategory::PowerSaving,
            friendly_name: "Ultra Low Power Mode",
            description: "Disables ultra-low-power link state transitions on Intel/Killer NICs.",
            recommended: Some("0"),
            sort_order: 22,
        }),
        "gigalite" | "gigabitlite" => Some(ParamRule {
            category: NicParamCategory::PowerSaving,
            friendly_name: "Gigabit Lite",
            description: "Prevents automatic link down-shifting from full speed during light traffic.",
            recommended: Some("0"),
            sort_order: 23,
        }),
        "reducespeedonpowerdown" => Some(ParamRule {
            category: NicParamCategory::PowerSaving,
            friendly_name: "Reduce Speed On Power Down",
            description: "Prevents the adapter from stepping link speed down during power transitions.",
            recommended: Some("0"),
            sort_order: 24,
        }),
        "*interruptmoderation" => Some(ParamRule {
            category: NicParamCategory::InterruptModeration,
            friendly_name: "Interrupt Moderation",
            description: "Disables packet coalescing so incoming frames trigger immediate CPU processing for lowest ping jitter.",
            recommended: Some("0"),
            sort_order: 30,
        }),
        "*flowcontrol" => Some(ParamRule {
            category: NicParamCategory::FlowControl,
            friendly_name: "Flow Control",
            description: "Disables Ethernet pause frames that can briefly stall packet delivery under congestion.",
            recommended: Some("0"),
            sort_order: 40,
        }),
        "*rss" => Some(ParamRule {
            category: NicParamCategory::Rss,
            friendly_name: "Receive Side Scaling (RSS)",
            description: "Distributes incoming network interrupts across multiple CPU cores instead of piling onto one core.",
            recommended: Some("1"),
            sort_order: 50,
        }),
        "*numrssqueues" => Some(ParamRule {
            category: NicParamCategory::RssQueues,
            friendly_name: "RSS Queue Count",
            description: "Number of hardware receive queues exposed by the driver. Neutral by default — tune per CPU/NIC.",
            recommended: None,
            sort_order: 60,
        }),
        "*receivebuffers" => Some(ParamRule {
            category: NicParamCategory::Buffers,
            friendly_name: "Receive Buffers",
            description: "Driver ring buffer depth for incoming packets. Neutral by default; higher values reduce drops under heavy burst load.",
            recommended: None,
            sort_order: 70,
        }),
        "*transmitbuffers" => Some(ParamRule {
            category: NicParamCategory::Buffers,
            friendly_name: "Transmit Buffers",
            description: "Driver ring buffer depth for outgoing packets. Neutral by default; lower values reduce queueing latency.",
            recommended: None,
            sort_order: 71,
        }),
        _ => None,
    }
}

fn reg_value_to_string(v: &RegValue) -> Option<String> {
    match v {
        RegValue::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        RegValue::Dword(d) => Some(d.to_string()),
        RegValue::Qword(q) => Some(q.to_string()),
        _ => None,
    }
}

fn reg_value_to_u32(v: &RegValue) -> Option<u32> {
    match v {
        RegValue::Dword(d) => Some(*d),
        RegValue::String(s) => s.trim().parse::<u32>().ok(),
        _ => None,
    }
}

fn read_str(store: &dyn SystemStore, path: &str, name: &str) -> Option<String> {
    store
        .read_reg(RegHive::Hklm, path, name)
        .ok()
        .and_then(|v| reg_value_to_string(&v))
}

fn read_u32(store: &dyn SystemStore, path: &str, name: &str) -> Option<u32> {
    store
        .read_reg(RegHive::Hklm, path, name)
        .ok()
        .and_then(|v| reg_value_to_u32(&v))
}

fn is_virtual_name(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    VIRTUAL_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

fn snap_to_step(value: u32, min: u32, max: u32, step: u32) -> u32 {
    let s = step.max(1);
    let clamped = value.clamp(min, max);
    let offset = clamped.saturating_sub(min);
    let snapped_offset = (offset.saturating_add(s / 2) / s).saturating_mul(s);
    (min.saturating_add(snapped_offset)).clamp(min, max)
}

/// Extracts the 4-digit network class subkey (e.g. `"0000"`) from a Win32 `SPDRP_DRIVER`
/// value such as `"{4d36e972-e325-11ce-bfc1-08002be10318}\\0000"`.
pub fn extract_driver_class_subkey(spdrp_driver: &str) -> Option<String> {
    let (_, suffix) = spdrp_driver.trim().rsplit_once('\\')?;
    let sub = suffix.trim();
    if sub.len() == 4 && sub.chars().all(|c| c.is_ascii_digit()) {
        Some(sub.to_string())
    } else {
        None
    }
}

/// Filters registry-enumerated `PhysicalNicInfo` entries strictly to currently present
/// network class subkeys (`SetupDiGetClassDevsW` with `DIGCF_PRESENT`).
pub fn retain_present_nics(nics: &mut Vec<PhysicalNicInfo>, present_subkeys: &HashSet<String>) {
    nics.retain(|n| present_subkeys.contains(n.class_subkey.trim()));
}

/// Extracts an uppercased `{GUID}` substring from a Win32 interface name such as
/// `\DEVICE\TCPIP_{11111111-2222-3333-4444-555555555555}`.
pub fn extract_braced_guid(text: &str) -> Option<String> {
    let start = text.find('{')?;
    let rest = text.get(start..)?;
    let end = rest.find('}')?;
    let candidate = rest.get(..=end)?;
    if candidate.len() == 38 {
        Some(candidate.to_ascii_uppercase())
    } else {
        None
    }
}

/// Looks up a NIC's `DriverVersion` under the Windows network adapter class key by
/// matching `DriverDesc` case-insensitively. Skips empty/incomplete class subkeys
/// instead of aborting early.
pub fn lookup_nic_driver_version(store: &dyn SystemStore, desc: Option<&str>) -> Option<String> {
    let target = desc?.trim().to_ascii_lowercase();
    if target.is_empty() {
        return None;
    }
    let subkeys = store.list_subkeys(RegHive::Hklm, NET_CLASS_PATH).ok()?;
    for sub in subkeys {
        if sub.len() != 4 || !sub.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let path = format!(r"{NET_CLASS_PATH}\{sub}");
        let Some(d_desc) = read_str(store, &path, "DriverDesc") else {
            continue;
        };
        if d_desc.trim().to_ascii_lowercase() == target {
            return read_str(store, &path, "DriverVersion");
        }
    }
    None
}

/// Parses `Get-NetAdapter -Physical | ConvertTo-Json` output using the locale-independent
/// numeric `InterfaceOperationalStatus` (`1 == Up`) before falling back to `Status` text.
pub fn parse_net_adapter_json(
    store: &dyn SystemStore,
    raw: &str,
) -> Vec<crate::types::NicInfo> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    let items = match val {
        serde_json::Value::Array(arr) => arr,
        obj @ serde_json::Value::Object(_) => vec![obj],
        _ => Vec::new(),
    };
    let mut nics = Vec::new();
    for item in items {
        let name = item
            .get("Name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let desc = item
            .get("InterfaceDescription")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string());
        let pnp = item
            .get("PnPDeviceID")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let oper_status = item
            .get("InterfaceOperationalStatus")
            .and_then(|v| v.as_u64());
        let status = match oper_status {
            Some(1) => Some("Up".to_string()),
            Some(2) | Some(5) | Some(7) => Some("Disconnected".to_string()),
            Some(6) => Some("Not Present".to_string()),
            _ => item
                .get("Status")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string()),
        };
        let interface_guid = item
            .get("InterfaceGuid")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let link_speed = item
            .get("LinkSpeed")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string());

        if name.is_empty() && desc.is_none() {
            continue;
        }
        let combined = format!(
            "{} {}",
            name.to_ascii_lowercase(),
            desc.as_deref().unwrap_or("").to_ascii_lowercase()
        );
        if combined.contains("loopback")
            || combined.contains("virtual")
            || combined.contains("wan miniport")
            || combined.contains("hyper-v")
        {
            continue;
        }

        let driver_version = lookup_nic_driver_version(store, desc.as_deref());
        nics.push(crate::types::NicInfo {
            name: if name.is_empty() {
                desc.clone().unwrap_or_else(|| "Physical NIC".to_string())
            } else {
                name
            },
            pnp_device_id: if pnp.is_empty() {
                "Unavailable".to_string()
            } else {
                pnp
            },
            interface_description: desc,
            status,
            link_speed,
            driver_version,
            interface_guid,
        });
    }
    nics
}

/// Normalizes localized boolean-style NDI enum display labels (English, German, Turkish,
/// French, Spanish, Italian, Polish, Portuguese) to short `OFF`/`ON`.
/// Returns `None` for non-boolean values so callers can fall back to the raw driver label.
pub fn normalize_short_nic_label(raw_label: &str) -> Option<&'static str> {
    let norm = raw_label
        .trim()
        .to_lowercase()
        .replace('\u{0307}', "")
        .replace('ı', "i");
    match norm.as_str() {
        "disabled"
        | "deaktiviert"
        | "off"
        | "aus"
        | "devre dişi"
        | "devre disi"
        | "kapali"
        | "désactivé"
        | "desactive"
        | "deshabilitado"
        | "disabilitato"
        | "wyłączone"
        | "wylaczone"
        | "desativado" => Some("OFF"),
        "enabled"
        | "aktiviert"
        | "on"
        | "ein"
        | "etkin"
        | "etkinleştirildi"
        | "etkinlestirildi"
        | "açik"
        | "acik"
        | "activé"
        | "active"
        | "habilitado"
        | "abilitato"
        | "włączone"
        | "wlaczone"
        | "ativado" => Some("ON"),
        _ => None,
    }
}

fn build_range_options(
    category: NicParamCategory,
    min: u32,
    max: u32,
    step: u32,
    default_val: Option<u32>,
    current_val: Option<u32>,
) -> Vec<NicParamOption> {
    let s = step.max(1);
    if min >= max {
        return vec![NicParamOption {
            value: min.to_string(),
            label: min.to_string(),
        }];
    }

    let steps = (max - min) / s;
    if category == NicParamCategory::RssQueues && steps <= 7 {
        let mut values = BTreeSet::new();
        let mut cur = min;
        while cur <= max {
            values.insert(cur);
            match cur.checked_add(s) {
                Some(n) if n > cur => cur = n,
                _ => break,
            }
        }
        if let Some(c) = current_val {
            values.insert(c);
        }
        return values
            .into_iter()
            .map(|v| {
                let label = if Some(v) == default_val {
                    format!("{v} (Default)")
                } else {
                    v.to_string()
                };
                NicParamOption {
                    value: v.to_string(),
                    label,
                }
            })
            .collect();
    }

    let mut values = BTreeSet::new();
    values.insert(min);
    if let Some(d) = default_val {
        values.insert(snap_to_step(d, min, max, s));
    }
    let mid = snap_to_step(min + (max - min) / 2, min, max, s);
    values.insert(mid);
    values.insert(max);
    // Always include the adapter's live value so the active pill is highlighted.
    if let Some(c) = current_val {
        values.insert(c);
    }

    let default_snapped = default_val.map(|d| snap_to_step(d, min, max, s));
    values
        .into_iter()
        .map(|v| {
            let label = if Some(v) == default_snapped {
                format!("{v} (Default)")
            } else if v == min {
                format!("{v} (Low)")
            } else if v == max {
                format!("{v} (High)")
            } else {
                v.to_string()
            };
            NicParamOption {
                value: v.to_string(),
                label,
            }
        })
        .collect()
}

fn find_actual_subkey_case_insensitive(
    store: &dyn SystemStore,
    parent: &str,
    target_lower: &str,
) -> Option<String> {
    store
        .list_subkeys(RegHive::Hklm, parent)
        .ok()?
        .into_iter()
        .find(|s| s.to_ascii_lowercase() == target_lower)
}

/// Scans physical network adapters under `NET_CLASS_PATH\0000..` and dynamically
/// exposes ONLY latency-relevant parameters advertised by each driver's `Ndi\params`.
pub fn read_nic_state(store: &dyn SystemStore) -> Result<Vec<PhysicalNicInfo>, StoreError> {
    let subkeys = store.list_subkeys(RegHive::Hklm, NET_CLASS_PATH)?;
    let mut nics = Vec::new();

    for subkey in subkeys {
        if subkey.len() != 4 || !subkey.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let adapter_path = format!(r"{NET_CLASS_PATH}\{subkey}");

        // Physical check 1: Characteristics DWORD must have NCF_PHYSICAL (0x04)
        let characteristics = match read_u32(store, &adapter_path, "Characteristics") {
            Some(c) => c,
            None => continue,
        };
        if (characteristics & NCF_PHYSICAL) == 0 {
            continue;
        }

        // Physical check 2: ComponentId (fallback MatchingDeviceId) must start with pci\ or usb\
        let component_id = read_str(store, &adapter_path, "ComponentId")
            .or_else(|| read_str(store, &adapter_path, "MatchingDeviceId"))
            .unwrap_or_default();
        let comp_lower = component_id.to_ascii_lowercase();
        if !comp_lower.starts_with("pci\\") && !comp_lower.starts_with("usb\\") {
            continue;
        }

        let driver_desc = read_str(store, &adapter_path, "DriverDesc")
            .unwrap_or_else(|| format!("Physical Network Adapter ({subkey})"));
        if is_virtual_name(&driver_desc) || is_virtual_name(&comp_lower) {
            continue;
        }

        let driver_version =
            read_str(store, &adapter_path, "DriverVersion").unwrap_or_else(|| "Unknown".to_string());
        let net_cfg_instance_id = read_str(store, &adapter_path, "NetCfgInstanceId");

        // Locate Ndi\params case-insensitively
        let ndi_sub = find_actual_subkey_case_insensitive(store, &adapter_path, "ndi")
            .unwrap_or_else(|| "Ndi".to_string());
        let ndi_path = format!(r"{adapter_path}\{ndi_sub}");
        let params_sub = find_actual_subkey_case_insensitive(store, &ndi_path, "params")
            .unwrap_or_else(|| "params".to_string());
        let params_root = format!(r"{ndi_path}\{params_sub}");

        let param_keys = store
            .list_subkeys(RegHive::Hklm, &params_root)
            .unwrap_or_default();
        let mut params_with_order: Vec<(u8, NicParamInfo)> = Vec::new();

        for param_key in param_keys {
            let Some(rule) = match_param_rule(&param_key) else {
                continue;
            };
            let param_path = format!(r"{params_root}\{param_key}");
            let driver_param_desc = read_str(store, &param_path, "ParamDesc");
            let display_name = match driver_param_desc {
                Some(ref desc) if !desc.is_empty() => desc.clone(),
                _ => rule.friendly_name.to_string(),
            };
            let default_value = read_str(store, &param_path, "default");
            let raw_current = read_str(store, &adapter_path, &param_key);
            let live_u32 = raw_current
                .as_deref()
                .or(default_value.as_deref())
                .and_then(|s| s.parse::<u32>().ok());

            // Check enum subkey first (case-insensitive)
            let enum_sub = find_actual_subkey_case_insensitive(store, &param_path, "enum")
                .unwrap_or_else(|| "enum".to_string());
            let enum_path = format!(r"{param_path}\{enum_sub}");
            let enum_vals = store.list_values(RegHive::Hklm, &enum_path).unwrap_or_default();

            let (param_type, options, min_v, max_v, step_v) = if !enum_vals.is_empty() {
                let mut opts: Vec<NicParamOption> = enum_vals
                    .into_iter()
                    .filter_map(|(k, v)| {
                        let label = reg_value_to_string(&v)?;
                        Some(NicParamOption { value: k, label })
                    })
                    .collect();
                let all_numeric = opts.iter().all(|o| o.value.parse::<u32>().is_ok());
                if all_numeric {
                    opts.sort_by_key(|o| o.value.parse::<u32>().unwrap_or(u32::MAX));
                } else {
                    opts.sort_by(|a, b| a.value.cmp(&b.value));
                }
                ("enum".to_string(), opts, None, None, None)
            } else {
                let min_opt = read_u32(store, &param_path, "min");
                let max_opt = read_u32(store, &param_path, "max");
                let step_opt = read_u32(store, &param_path, "step").unwrap_or(1).max(1);
                if let (Some(min), Some(max)) = (min_opt, max_opt) {
                    let def_u32 = default_value.as_deref().and_then(|s| s.parse::<u32>().ok());
                    let opts =
                        build_range_options(rule.category, min, max, step_opt, def_u32, live_u32);
                    ("range".to_string(), opts, Some(min), Some(max), Some(step_opt))
                } else {
                    // Unsupported/malformed param metadata — skip cleanly
                    continue;
                }
            };

            if options.is_empty() {
                continue;
            }

            // Read actual current adapter value, falling back to Ndi\params\<key>\default
            let (current_value, from_default) = match raw_current {
                Some(v) => (v, false),
                None => match &default_value {
                    Some(d) => (d.clone(), true),
                    None => (options[0].value.clone(), true),
                },
            };

            // Only advertise a recommended value if that exact value is valid for this driver
            let recommended_value = rule.recommended.and_then(|rec| {
                if options.iter().any(|o| o.value == rec) {
                    Some(rec.to_string())
                } else {
                    None
                }
            });

            params_with_order.push((
                rule.sort_order,
                NicParamInfo {
                    key: param_key,
                    display_name,
                    description: rule.description.to_string(),
                    category: rule.category,
                    current_value,
                    default_value,
                    from_default,
                    recommended_value,
                    param_type,
                    options,
                    min: min_v,
                    max: max_v,
                    step: step_v,
                    requires_nic_restart: true,
                },
            ));
        }

        params_with_order.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.key.cmp(&b.1.key)));
        let params: Vec<NicParamInfo> = params_with_order.into_iter().map(|(_, p)| p).collect();

        nics.push(PhysicalNicInfo {
            class_subkey: subkey,
            reg_path: adapter_path,
            name: driver_desc,
            driver_version,
            net_cfg_instance_id,
            component_id,
            link_up: None,
            params,
        });
    }

    nics.sort_by(|a, b| a.class_subkey.cmp(&b.class_subkey));
    Ok(nics)
}

pub(crate) struct PlannedNicWrite {
    pub tweak_label: String,
    pub path: String,
    pub param_key: String,
    pub net_cfg_instance_id: Option<String>,
    pub previous_raw: RegValue,
    pub desired_value: String,
    pub diff: TweakDiffItem,
}

pub(crate) fn plan_nic_writes(
    store: &dyn SystemStore,
    edits: &[NicParamEdit],
) -> Result<Vec<PlannedNicWrite>, String> {
    if edits.is_empty() {
        return Ok(Vec::new());
    }
    let nics = read_nic_state(store).map_err(|e| e.to_string())?;
    let mut planned = Vec::new();
    let mut seen: std::collections::HashSet<(String, String)> = std::collections::HashSet::new();

    for edit in edits {
        let dedup_key = (
            edit.class_subkey.to_ascii_lowercase(),
            edit.param_key.to_ascii_lowercase(),
        );
        if !seen.insert(dedup_key) {
            continue;
        }
        let nic = nics
            .iter()
            .find(|n| n.class_subkey == edit.class_subkey)
            .ok_or_else(|| {
                format!(
                    "NIC class subkey '{}' was not found as a physical adapter.",
                    edit.class_subkey
                )
            })?;
        let param = nic
            .params
            .iter()
            .find(|p| p.key.eq_ignore_ascii_case(&edit.param_key))
            .ok_or_else(|| {
                format!(
                    "Parameter '{}' is not supported by adapter '{}'.",
                    edit.param_key, nic.name
                )
            })?;

        let desired_val = edit.value.trim().to_string();
        let valid_option = param.options.iter().any(|o| o.value == desired_val);
        let valid_range = if let (Some(min), Some(max)) = (param.min, param.max) {
            let step = param.step.unwrap_or(1).max(1);
            desired_val
                .parse::<u32>()
                .map(|v| v >= min && v <= max && (v - min) % step == 0)
                .unwrap_or(false)
        } else {
            false
        };
        if !valid_option && !valid_range {
            return Err(format!(
                "Value '{}' is not valid for NIC parameter '{}'.",
                desired_val, param.key
            ));
        }

        let previous_raw = store
            .read_reg(RegHive::Hklm, &nic.reg_path, &param.key)
            .map_err(|e| e.to_string())?;
        // When both the registry value and Ndi\params\<key>\default are absent,
        // `current_value` fell back to `options[0]` (often "0"), so an explicit
        // request must still be written once to lock the real driver setting.
        let unknown_default =
            matches!(previous_raw, RegValue::NotPresent) && param.default_value.is_none();
        if param.current_value == desired_val && !unknown_default {
            continue;
        }
        let cur_label = param
            .options
            .iter()
            .find(|o| o.value == param.current_value)
            .map(|o| format!("\"{}\" ({})", param.current_value, o.label))
            .unwrap_or_else(|| format!("\"{}\"", param.current_value));
        let next_label = param
            .options
            .iter()
            .find(|o| o.value == desired_val)
            .map(|o| format!("\"{}\" ({})", desired_val, o.label))
            .unwrap_or_else(|| format!("\"{}\"", desired_val));

        let cur_display = if param.from_default {
            format!("{cur_label} [default]")
        } else {
            cur_label
        };

        planned.push(PlannedNicWrite {
            tweak_label: format!("NIC: {}", param.display_name),
            path: nic.reg_path.clone(),
            param_key: param.key.clone(),
            net_cfg_instance_id: nic.net_cfg_instance_id.clone(),
            previous_raw,
            desired_value: desired_val,
            diff: TweakDiffItem {
                tweak_label: format!("NIC: {}", param.display_name),
                hive: RegHive::Hklm,
                path: nic.reg_path.clone(),
                value_name: param.key.clone(),
                target: format!("HKLM\\{}::{}", nic.reg_path, param.key),
                current_display: cur_display,
                proposed_display: format!("REG_SZ({next_label})"),
                requires_reboot: false,
            },
        });
    }

    Ok(planned)
}

pub fn preview_nic_diff(
    store: &dyn SystemStore,
    edits: &[NicParamEdit],
) -> Result<Vec<TweakDiffItem>, String> {
    Ok(plan_nic_writes(store, edits)?
        .into_iter()
        .map(|p| p.diff)
        .collect())
}

#[allow(clippy::type_complexity)]
pub fn apply_nic_tweaks(
    store: &dyn SystemStore,
    snapshots: &SnapshotManager,
    label: &str,
    edits: &[NicParamEdit],
) -> Result<(Option<SnapshotEntry>, Vec<ApplyItemResult>, Vec<String>), String> {
    let planned = plan_nic_writes(store, edits)?;
    if planned.is_empty() {
        return Ok((None, Vec::new(), Vec::new()));
    }

    let revert_ops: Vec<RevertOperation> = planned
        .iter()
        .map(|p| RevertOperation::RegistryRestore {
            hive: RegHive::Hklm,
            path: p.path.clone(),
            name: p.param_key.clone(),
            previous: p.previous_raw.clone(),
            created_keys: SnapshotManager::missing_key_ancestors(store, RegHive::Hklm, &p.path),
        })
        .collect();
    let snap = snapshots
        .record_snapshot(label, revert_ops)
        .map_err(|e| e.to_string())?;

    let mut results = Vec::with_capacity(planned.len());
    let mut modified_guids = Vec::new();

    for p in planned {
        let new_val = RegValue::String(p.desired_value.clone());
        let expected_display = new_val.display_value();
        let target = p.diff.target.clone();

        if let Err(err) = store.write_reg(RegHive::Hklm, &p.path, &p.param_key, &new_val) {
            results.push(ApplyItemResult {
                tweak_label: p.tweak_label,
                target,
                status: "write_failed".to_string(),
                expected: expected_display,
                verified: "<UNVERIFIED>".to_string(),
                ok: false,
                requires_reboot: false,
                message: Some(err.to_string()),
            });
            continue;
        }

        match store.read_reg(RegHive::Hklm, &p.path, &p.param_key) {
            Ok(actual) if actual == new_val => {
                if let Some(guid) = p.net_cfg_instance_id {
                    if !modified_guids
                        .iter()
                        .any(|g: &String| g.eq_ignore_ascii_case(&guid))
                    {
                        modified_guids.push(guid);
                    }
                }
                results.push(ApplyItemResult {
                    tweak_label: p.tweak_label,
                    target,
                    status: "applied_verified".to_string(),
                    expected: expected_display,
                    verified: actual.display_value(),
                    ok: true,
                    requires_reboot: false,
                    message: None,
                });
            }
            Ok(actual) => results.push(ApplyItemResult {
                tweak_label: p.tweak_label,
                target,
                status: "verify_mismatch".to_string(),
                expected: expected_display,
                verified: actual.display_value(),
                ok: false,
                requires_reboot: false,
                message: Some("Read-after-write verification did not match expected REG_SZ value.".to_string()),
            }),
            Err(err) => results.push(ApplyItemResult {
                tweak_label: p.tweak_label,
                target,
                status: "verify_failed".to_string(),
                expected: expected_display,
                verified: "<READ_ERROR>".to_string(),
                ok: false,
                requires_reboot: false,
                message: Some(err.to_string()),
            }),
        }
    }

    Ok((Some(snap), results, modified_guids))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MockSystemStore;

    #[test]
    fn normalize_short_nic_label_handles_multilingual_windows_strings() {
        assert_eq!(normalize_short_nic_label("Disabled"), Some("OFF"));
        assert_eq!(normalize_short_nic_label("Deaktiviert"), Some("OFF"));
        assert_eq!(normalize_short_nic_label("Devre Dışı"), Some("OFF"));
        assert_eq!(normalize_short_nic_label("DEVRE DIŞI"), Some("OFF"));
        assert_eq!(normalize_short_nic_label("Désactivé"), Some("OFF"));
        assert_eq!(normalize_short_nic_label("Deshabilitado"), Some("OFF"));

        assert_eq!(normalize_short_nic_label("Enabled"), Some("ON"));
        assert_eq!(normalize_short_nic_label("Aktiviert"), Some("ON"));
        assert_eq!(normalize_short_nic_label("Etkin"), Some("ON"));
        assert_eq!(normalize_short_nic_label("ETKİN"), Some("ON"));
        assert_eq!(normalize_short_nic_label("Activé"), Some("ON"));
        assert_eq!(normalize_short_nic_label("Habilitado"), Some("ON"));

        assert_eq!(normalize_short_nic_label("Rx & Tx Enabled"), None);
    }

    #[test]
    fn read_nic_state_continues_when_one_adapter_ndi_is_access_denied() {
        struct DenyOneNdi {
            inner: MockSystemStore,
        }

        impl SystemStore for DenyOneNdi {
            fn read_reg(&self, hive: RegHive, path: &str, name: &str) -> Result<RegValue, StoreError> {
                self.inner.read_reg(hive, path, name)
            }
            fn write_reg(&self, hive: RegHive, path: &str, name: &str, value: &RegValue) -> Result<(), StoreError> {
                self.inner.write_reg(hive, path, name, value)
            }
            fn delete_reg(&self, hive: RegHive, path: &str, name: &str) -> Result<(), StoreError> {
                self.inner.delete_reg(hive, path, name)
            }
            fn list_subkeys(&self, hive: RegHive, path: &str) -> Result<Vec<String>, StoreError> {
                if path.to_ascii_lowercase().contains(r"\0000\ndi\params") {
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
        // Adapter 0000 (Wi-Fi with AccessDenied Ndi\params)
        let wifi = format!(r"{NET_CLASS_PATH}\0000");
        inner.seed(RegHive::Hklm, &wifi, "Characteristics", RegValue::Dword(0x84));
        inner.seed(RegHive::Hklm, &wifi, "ComponentId", RegValue::String(r"PCI\VEN_8086&DEV_51F0".into()));
        inner.seed(RegHive::Hklm, &wifi, "DriverDesc", RegValue::String("Intel Wi-Fi 6E".into()));
        // Adapter 0001 (healthy Ethernet with *EEE)
        let eth = format!(r"{NET_CLASS_PATH}\0001");
        inner.seed(RegHive::Hklm, &eth, "Characteristics", RegValue::Dword(0x84));
        inner.seed(RegHive::Hklm, &eth, "ComponentId", RegValue::String(r"PCI\VEN_10EC&DEV_8125".into()));
        inner.seed(RegHive::Hklm, &eth, "DriverDesc", RegValue::String("Realtek 2.5GbE".into()));
        let eee = format!(r"{eth}\Ndi\params\*EEE");
        inner.seed(RegHive::Hklm, &eee, "default", RegValue::String("1".into()));
        inner.seed(RegHive::Hklm, &format!(r"{eee}\enum"), "0", RegValue::String("Disabled".into()));
        inner.seed(RegHive::Hklm, &format!(r"{eee}\enum"), "1", RegValue::String("Enabled".into()));

        let wrapped = DenyOneNdi { inner };
        let nics = read_nic_state(&wrapped).expect("scan must succeed");
        assert_eq!(nics.len(), 2);
        assert_eq!(nics[0].params.len(), 0);
        assert_eq!(nics[1].params.len(), 1);
    }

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

    #[test]
    fn lookup_nic_driver_version_skips_subkey_missing_driver_desc() {
        let store = MockSystemStore::new();
        // 0000 exists with unrelated value and NO DriverDesc
        store.seed(
            RegHive::Hklm,
            &format!(r"{NET_CLASS_PATH}\0000"),
            "Characteristics",
            RegValue::Dword(0),
        );
        // 0001 has our target NIC
        store.seed(
            RegHive::Hklm,
            &format!(r"{NET_CLASS_PATH}\0001"),
            "DriverDesc",
            RegValue::String("Realtek PCIe 2.5GbE Family Controller".to_string()),
        );
        store.seed(
            RegHive::Hklm,
            &format!(r"{NET_CLASS_PATH}\0001"),
            "DriverVersion",
            RegValue::String("10.68.815.2023".to_string()),
        );

        assert_eq!(
            lookup_nic_driver_version(&store, Some("Realtek PCIe 2.5GbE Family Controller"))
                .as_deref(),
            Some("10.68.815.2023")
        );
    }

    #[test]
    fn parse_net_adapter_json_uses_locale_independent_oper_status() {
        let store = MockSystemStore::new();
        let json = r#"[
            {
                "Name": "WLAN",
                "InterfaceDescription": "Intel(R) Wi-Fi 6E AX211",
                "PnPDeviceID": "PCI\\VEN_8086&DEV_51F0",
                "Status": "Getrennt",
                "InterfaceOperationalStatus": 2,
                "InterfaceGuid": "{AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE}",
                "LinkSpeed": "0 bps"
            },
            {
                "Name": "Ethernet",
                "InterfaceDescription": "Realtek Gaming 2.5GbE Family Controller",
                "PnPDeviceID": "PCI\\VEN_10EC&DEV_8125",
                "Status": "Bağlı",
                "InterfaceOperationalStatus": 1,
                "InterfaceGuid": "{11111111-2222-3333-4444-555555555555}",
                "LinkSpeed": "2.5 Gbps"
            }
        ]"#;
        let nics = parse_net_adapter_json(&store, json);
        assert_eq!(nics.len(), 2);
        assert_eq!(nics[0].status.as_deref(), Some("Disconnected"));
        assert_eq!(nics[1].status.as_deref(), Some("Up"));
        assert_eq!(
            nics[1].interface_guid.as_deref(),
            Some("{11111111-2222-3333-4444-555555555555}")
        );
    }

    #[test]
    fn retain_present_nics_excludes_non_present_bios_disabled_wifi() {
        assert_eq!(
            extract_driver_class_subkey(r"{4d36e972-e325-11ce-bfc1-08002be10318}\0000").as_deref(),
            Some("0000")
        );
        assert_eq!(extract_driver_class_subkey("invalid"), None);

        let mut nics = vec![
            PhysicalNicInfo {
                class_subkey: "0000".to_string(),
                reg_path: format!(r"{NET_CLASS_PATH}\0000"),
                name: "Realtek PCIe 2.5GbE Family Controller".to_string(),
                driver_version: "10.68.815.2023".to_string(),
                net_cfg_instance_id: Some("{314A379A-DB46-4CEB-B41F-5C08A9D9EDED}".to_string()),
                component_id: r"PCI\VEN_10EC&DEV_8125".to_string(),
                link_up: Some(true),
                params: Vec::new(),
            },
            PhysicalNicInfo {
                class_subkey: "0001".to_string(),
                reg_path: format!(r"{NET_CLASS_PATH}\0001"),
                name: "MediaTek Wi-Fi 6E MT7922 (RZ616) 160MHz Wireless LAN Card".to_string(),
                driver_version: "3.4.0.1063".to_string(),
                net_cfg_instance_id: Some("{4135A488-D044-497F-ABD6-E387D260D7E3}".to_string()),
                component_id: r"PCI\VEN_14C3&DEV_0616".to_string(),
                link_up: None,
                params: Vec::new(),
            },
        ];

        let present: HashSet<String> = ["0000".to_string()].into_iter().collect();
        retain_present_nics(&mut nics, &present);

        assert_eq!(nics.len(), 1);
        assert_eq!(nics[0].class_subkey, "0000");
        assert!(nics[0].name.contains("Realtek"));
    }

    #[test]
    fn missing_value_without_default_still_writes_zero_and_enforces_step_and_dedup() {
        let store = MockSystemStore::new();
        let path = format!(r"{NET_CLASS_PATH}\0000");
        store.seed(RegHive::Hklm, &path, "DriverDesc", RegValue::String("Intel I226-V".into()));
        store.seed(RegHive::Hklm, &path, "Characteristics", RegValue::Dword(0x84));
        store.seed(RegHive::Hklm, &path, "ComponentId", RegValue::String(r"PCI\VEN_8086&DEV_125C".into()));
        // Enum param *EEE with NO default value and NO live adapter value
        let eee_key = format!(r"{path}\Ndi\params\*EEE");
        store.seed(RegHive::Hklm, &eee_key, "ParamDesc", RegValue::String("Energy Efficient Ethernet".into()));
        store.seed(RegHive::Hklm, &eee_key, "type", RegValue::String("enum".into()));
        store.seed(RegHive::Hklm, &format!(r"{eee_key}\enum"), "0", RegValue::String("Disabled".into()));
        store.seed(RegHive::Hklm, &format!(r"{eee_key}\enum"), "1", RegValue::String("Enabled".into()));

        // Numeric range param with step=32
        let rx_key = format!(r"{path}\Ndi\params\*ReceiveBuffers");
        store.seed(RegHive::Hklm, &rx_key, "ParamDesc", RegValue::String("Receive Buffers".into()));
        store.seed(RegHive::Hklm, &rx_key, "type", RegValue::String("int".into()));
        store.seed(RegHive::Hklm, &rx_key, "min", RegValue::String("32".into()));
        store.seed(RegHive::Hklm, &rx_key, "max", RegValue::String("2048".into()));
        store.seed(RegHive::Hklm, &rx_key, "step", RegValue::String("32".into()));
        store.seed(RegHive::Hklm, &rx_key, "default", RegValue::String("256".into()));

        // Requesting "0" for *EEE MUST NOT be skipped even though options[0] == "0"
        let edits = vec![
            NicParamEdit { class_subkey: "0000".into(), param_key: "*EEE".into(), value: "0".into() },
            NicParamEdit { class_subkey: "0000".into(), param_key: "*eee".into(), value: "0".into() }, // duplicate
        ];
        let planned = plan_nic_writes(&store, &edits).expect("plan eee");
        assert_eq!(planned.len(), 1, "must write missing *EEE='0' exactly once (deduplicated)");

        // After writing, second preview must yield 0 diffs (idempotent)
        store.seed(RegHive::Hklm, &path, "*EEE", RegValue::String("0".into()));
        let second = plan_nic_writes(&store, &edits).expect("second plan");
        assert!(second.is_empty());

        // Non-step-aligned ReceiveBuffers ("33" with min=32, step=32) must be rejected
        let bad_step = plan_nic_writes(
            &store,
            &[NicParamEdit {
                class_subkey: "0000".into(),
                param_key: "*ReceiveBuffers".into(),
                value: "33".into(),
            }],
        );
        assert!(bad_step.is_err());

        // Step-aligned ReceiveBuffers ("64") succeeds
        let good_step = plan_nic_writes(
            &store,
            &[NicParamEdit {
                class_subkey: "0000".into(),
                param_key: "*ReceiveBuffers".into(),
                value: "64".into(),
            }],
        );
        assert_eq!(good_step.unwrap().len(), 1);
    }
}
