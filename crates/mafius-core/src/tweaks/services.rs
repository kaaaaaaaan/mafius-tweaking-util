use crate::snapshot::SnapshotManager;
use crate::store::SystemStore;
use crate::tweaks::network::{plan_nic_writes, read_nic_state, NicParamEdit, PhysicalNicInfo};
use crate::tweaks::startup::{
    apply_startup_writes, plan_startup_edits, read_startup_entries, StartupEdit, StartupEntry,
};
use crate::types::{ApplyItemResult, RegHive, RegValue, RevertOperation, TweakDiffItem};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;

/// Hard-coded protected services that MUST NEVER be disabled or modified.
/// Enforced in both preview and apply before any write occurs.
pub const PROTECTED_SERVICES: &[&str] = &[
    // Anti-cheat kernel & user-mode services
    "vgk",
    "vgc",
    "faceit",
    "faceitservice",
    "easyanticheat",
    "easyanticheat_eos",
    "beservice",
    "bedaisy",
    "eaanticheatservice",
    "ace-base",
    "sguard64",
    "randgrid",
    // Core OS Boot, Storage, Audio, Networking, GPU, Security, Input
    "rpcss",
    "dcomlaunch",
    "plugplay",
    "power",
    "lsm",
    "samss",
    "lsass",
    "gpsvc",
    "profsvc",
    "schedule",
    "brokerinfrastructure",
    "systemeventsbroker",
    "appinfo",
    "keyiso",
    "vaultsvc",
    "trustedinstaller",
    "stornvme",
    "storahci",
    "audiosrv",
    "audioendpointbuilder",
    "dhcp",
    "dnscache",
    "nlasvc",
    "nsi",
    "netman",
    "netprofm",
    "wlansvc",
    "iphlpsvc",
    "tcpip",
    "afd",
    "ndis",
    "bfe",
    "mpssvc",
    "windefend",
    "wdfilter",
    "wdnissvc",
    "wscsvc",
    "securityhealthservice",
    "eventlog",
    "cryptsvc",
    "wuauserv",
    "bits",
    "hidserv",
    "gameinputsvc",
    "nvdisplay.containerlocalsystem",
    "nvlddmkm",
    "amdkmdag",
    "amdfendr",
];

struct CuratedServiceSpec {
    name: &'static str,
    display_name: &'static str,
    description: &'static str,
    recommended_disabled: bool,
    optional: bool,
    default_enabled_start: u32,
}

const CURATED_SERVICES: &[CuratedServiceSpec] = &[
    CuratedServiceSpec {
        name: "DiagTrack",
        display_name: "Connected User Experiences & Telemetry",
        description: "Stops background Windows diagnostic telemetry uploads and disk/network chatter.",
        recommended_disabled: true,
        optional: false,
        default_enabled_start: 2,
    },
    CuratedServiceSpec {
        name: "dmwappushservice",
        display_name: "WAP Push Telemetry Helper",
        description: "Routes diagnostic telemetry push messages alongside DiagTrack.",
        recommended_disabled: true,
        optional: false,
        default_enabled_start: 3,
    },
    CuratedServiceSpec {
        name: "WerSvc",
        display_name: "Windows Error Reporting",
        description: "Stops crash dump packaging and background upload spikes.",
        recommended_disabled: true,
        optional: false,
        default_enabled_start: 3,
    },
    CuratedServiceSpec {
        name: "MapsBroker",
        display_name: "Downloaded Maps Manager",
        description: "Background offline maps updater not needed on gaming PCs.",
        recommended_disabled: true,
        optional: false,
        default_enabled_start: 2,
    },
    CuratedServiceSpec {
        name: "SysMain",
        display_name: "SysMain (Superfetch)",
        description: "Prefetches apps into RAM. Disabling trims background I/O spikes on fast NVMe SSDs.",
        recommended_disabled: true,
        optional: false,
        default_enabled_start: 2,
    },
    CuratedServiceSpec {
        name: "WSearch",
        display_name: "Windows Search Indexer",
        description: "Indexes files for fast search. Optional: disabling slows File Explorer and Start menu search.",
        recommended_disabled: false,
        optional: true,
        default_enabled_start: 2,
    },
];

struct CuratedTaskSpec {
    task_path: &'static str,
    display_name: &'static str,
    description: &'static str,
    recommended_disabled: bool,
}

const CURATED_TASKS: &[CuratedTaskSpec] = &[
    CuratedTaskSpec {
        task_path: r"\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser",
        display_name: "Compatibility Appraiser",
        description: "Stops mid-game CompatTelRunner CPU and disk scanning spikes.",
        recommended_disabled: true,
    },
    CuratedTaskSpec {
        task_path: r"\Microsoft\Windows\Application Experience\ProgramDataUpdater",
        display_name: "Program Data Updater",
        description: "Stops background compatibility telemetry updates.",
        recommended_disabled: true,
    },
    CuratedTaskSpec {
        task_path: r"\Microsoft\Windows\Customer Experience Improvement Program\Consolidator",
        display_name: "CEIP Consolidator",
        description: "Stops periodic Windows usage telemetry aggregation.",
        recommended_disabled: true,
    },
    CuratedTaskSpec {
        task_path: r"\Microsoft\Windows\Customer Experience Improvement Program\UsbCeip",
        display_name: "USB CEIP Telemetry",
        description: "Stops scheduled USB device telemetry collection runs.",
        recommended_disabled: true,
    },
    CuratedTaskSpec {
        task_path: r"\Microsoft\Windows\Windows Error Reporting\QueueReporting",
        display_name: "WER Queue Reporting",
        description: "Stops scheduled Windows error report queue uploads.",
        recommended_disabled: true,
    },
];

/// Parses a Windows Task Scheduler XML file (UTF-16LE/BE with BOM or UTF-8)
/// and returns whether the task is enabled.
///
/// Per Windows Task Scheduler XML schema defaults, a valid `<Task>` document without
/// an explicit `<Enabled>false</Enabled>` element inside `<Settings>...</Settings>`
/// is enabled (`Some(true)`).
pub fn parse_task_xml_enabled(bytes: &[u8]) -> Option<bool> {
    if bytes.is_empty() {
        return None;
    }

    let text = if bytes.starts_with(&[0xFF, 0xFE]) {
        let payload = &bytes[2..];
        let units: Vec<u16> = payload
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        let payload = &bytes[2..];
        let units: Vec<u16> = payload
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(&bytes[3..]).into_owned()
    } else if bytes.len() >= 4 && bytes.iter().take(64).filter(|&&b| b == 0).count() >= 4 {
        // Fallback for BOM-less UTF-16LE XML files
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };

    let lower = text.to_ascii_lowercase();
    if !lower.contains("<task") && !lower.contains("<settings") {
        return None;
    }

    let settings_slice = if let Some(start_pos) = lower.find("<settings") {
        let after_start = &lower[start_pos..];
        if let Some(tag_end) = after_start.find('>') {
            let body = &after_start[tag_end + 1..];
            if let Some(end_pos) = body.find("</settings>") {
                &body[..end_pos]
            } else {
                body
            }
        } else {
            ""
        }
    } else {
        // No <Settings> block present — default enabled per Task Scheduler schema.
        return Some(true);
    };

    let mut search = settings_slice;
    while let Some(pos) = search.find("<enabled") {
        let rest = &search[pos + "<enabled".len()..];
        let next_ch = rest.chars().next();
        if matches!(next_ch, Some('>') | Some(' ') | Some('\t') | Some('\r') | Some('\n')) {
            if let Some(gt) = rest.find('>') {
                let inner = &rest[gt + 1..];
                if let Some(close) = inner.find("</enabled>") {
                    let val = inner[..close].trim();
                    if val.eq_ignore_ascii_case("false") {
                        return Some(false);
                    }
                    if val.eq_ignore_ascii_case("true") {
                        return Some(true);
                    }
                }
            }
        }
        search = rest;
    }

    Some(true)
}

/// Abstraction over Windows Scheduled Tasks so pruning and rollback are 100% unit-testable.
pub trait TaskControl: Send + Sync {
    /// Returns a map of `task_path -> Some(enabled)` (or `None` if task does not exist).
    fn get_tasks_enabled(&self, paths: &[&str]) -> Result<HashMap<String, Option<bool>>, String>;
    fn set_task_enabled(&self, path: &str, enabled: bool) -> Result<(), String>;
}

/// Deterministic in-memory task controller used strictly in unit tests.
#[derive(Default)]
pub struct MockTaskControl {
    states: Mutex<HashMap<String, bool>>,
}

impl MockTaskControl {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn seed(&self, path: &str, enabled: bool) {
        let mut map = self.states.lock().expect("mock task mutex poisoned");
        map.insert(path.to_string(), enabled);
    }

    pub fn get(&self, path: &str) -> Option<bool> {
        let map = self.states.lock().expect("mock task mutex poisoned");
        map.get(path).copied()
    }
}

impl TaskControl for MockTaskControl {
    fn get_tasks_enabled(&self, paths: &[&str]) -> Result<HashMap<String, Option<bool>>, String> {
        let map = self.states.lock().expect("mock task mutex poisoned");
        let mut out = HashMap::with_capacity(paths.len());
        for &p in paths {
            out.insert(p.to_string(), map.get(p).copied());
        }
        Ok(out)
    }

    fn set_task_enabled(&self, path: &str, enabled: bool) -> Result<(), String> {
        let mut map = self.states.lock().expect("mock task mutex poisoned");
        if !map.contains_key(path) {
            return Err(format!("Mock scheduled task not found: {path}"));
        }
        map.insert(path.to_string(), enabled);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceInfo {
    pub name: String,
    pub display_name: String,
    pub description: String,
    pub reg_path: String,
    pub installed: bool,
    pub start_mode_raw: Option<u32>,
    pub enabled: bool,
    pub recommended_disabled: bool,
    pub optional: bool,
    pub default_enabled_start: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledTaskInfo {
    pub task_path: String,
    pub display_name: String,
    pub description: String,
    pub installed: bool,
    pub enabled: bool,
    pub recommended_disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceEdit {
    pub name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskEdit {
    pub task_path: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkServicesState {
    pub nics: Vec<PhysicalNicInfo>,
    pub services: Vec<ServiceInfo>,
    pub tasks: Vec<ScheduledTaskInfo>,
    pub protected_services: Vec<String>,
    #[serde(default)]
    pub startup_entries: Vec<StartupEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkServicesDesired {
    #[serde(default)]
    pub nic_edits: Vec<NicParamEdit>,
    #[serde(default)]
    pub service_edits: Vec<ServiceEdit>,
    #[serde(default)]
    pub task_edits: Vec<TaskEdit>,
    #[serde(default)]
    pub startup_edits: Vec<StartupEdit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkServicesPreview {
    pub diffs: Vec<TweakDiffItem>,
    pub has_nic_changes: bool,
    pub modified_nic_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyNetworkServicesResult {
    pub snapshot_id: Option<String>,
    pub snapshot_label: String,
    pub results: Vec<ApplyItemResult>,
    pub all_verified: bool,
    pub nic_restarted: bool,
    pub nic_restart_message: Option<String>,
    pub modified_nic_guids: Vec<String>,
    pub updated_state: NetworkServicesState,
}

pub fn is_protected_service(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    PROTECTED_SERVICES.iter().any(|&p| p == lower)
}

pub fn ensure_service_not_protected(name: &str) -> Result<(), String> {
    if is_protected_service(name) {
        return Err(format!(
            "Refused: '{name}' is on the hard-coded Anti-Cheat / Core OS protected allowlist and cannot be modified."
        ));
    }
    Ok(())
}

fn service_reg_path(name: &str) -> String {
    format!(r"SYSTEM\CurrentControlSet\Services\{name}")
}

fn format_start_mode(raw: u32) -> &'static str {
    match raw {
        0 => "Boot (0)",
        1 => "System (1)",
        2 => "Automatic (2)",
        3 => "Manual (3)",
        4 => "Disabled (4)",
        _ => "Custom",
    }
}

pub fn read_network_services_state(
    store: &dyn SystemStore,
    tasks: &dyn TaskControl,
) -> Result<NetworkServicesState, String> {
    let nics = read_nic_state(store).map_err(|e| e.to_string())?;

    let mut services = Vec::with_capacity(CURATED_SERVICES.len());
    for spec in CURATED_SERVICES {
        let reg_path = service_reg_path(spec.name);
        let raw_start = match store.read_reg(RegHive::Hklm, &reg_path, "Start") {
            Ok(RegValue::Dword(v)) => Some(v),
            _ => None,
        };
        let installed = raw_start.is_some();
        let enabled = raw_start.map(|v| v != 4).unwrap_or(false);
        services.push(ServiceInfo {
            name: spec.name.to_string(),
            display_name: spec.display_name.to_string(),
            description: spec.description.to_string(),
            reg_path,
            installed,
            start_mode_raw: raw_start,
            enabled,
            recommended_disabled: spec.recommended_disabled,
            optional: spec.optional,
            default_enabled_start: spec.default_enabled_start,
        });
    }

    let task_paths: Vec<&str> = CURATED_TASKS.iter().map(|t| t.task_path).collect();
    let task_states = tasks.get_tasks_enabled(&task_paths).unwrap_or_default();

    let mut task_infos = Vec::with_capacity(CURATED_TASKS.len());
    for spec in CURATED_TASKS {
        let state = task_states.get(spec.task_path).copied().flatten();
        task_infos.push(ScheduledTaskInfo {
            task_path: spec.task_path.to_string(),
            display_name: spec.display_name.to_string(),
            description: spec.description.to_string(),
            installed: state.is_some(),
            enabled: state.unwrap_or(false),
            recommended_disabled: spec.recommended_disabled,
        });
    }

    let startup_entries = read_startup_entries(store)?;

    Ok(NetworkServicesState {
        nics,
        services,
        tasks: task_infos,
        protected_services: PROTECTED_SERVICES.iter().map(|s| s.to_string()).collect(),
        startup_entries,
    })
}

/// Builds the safe recommended configuration from the live state.
/// Intentionally leaves `WSearch`, RSS Queues, Rx/Tx Buffers, and ALL Startup entries untouched.
pub fn recommended_desired_from_state(state: &NetworkServicesState) -> NetworkServicesDesired {
    let mut nic_edits = Vec::new();
    for nic in &state.nics {
        for param in &nic.params {
            if let Some(ref rec) = param.recommended_value {
                if param.current_value != *rec {
                    nic_edits.push(NicParamEdit {
                        class_subkey: nic.class_subkey.clone(),
                        param_key: param.key.clone(),
                        value: rec.clone(),
                    });
                }
            }
        }
    }

    let service_edits = state
        .services
        .iter()
        .filter(|s| s.installed && s.recommended_disabled && !s.optional && s.enabled)
        .map(|s| ServiceEdit {
            name: s.name.clone(),
            enabled: false,
        })
        .collect();

    let task_edits = state
        .tasks
        .iter()
        .filter(|t| t.installed && t.recommended_disabled && t.enabled)
        .map(|t| TaskEdit {
            task_path: t.task_path.clone(),
            enabled: false,
        })
        .collect();

    NetworkServicesDesired {
        nic_edits,
        service_edits,
        task_edits,
        // CRITICAL: Never auto-disable user startup apps!
        startup_edits: Vec::new(),
    }
}

struct PlannedServiceWrite {
    tweak_label: String,
    name: String,
    reg_path: String,
    previous_raw: RegValue,
    target_start: u32,
    diff: TweakDiffItem,
}

struct PlannedTaskWrite {
    tweak_label: String,
    task_path: String,
    previous_enabled: bool,
    desired_enabled: bool,
    diff: TweakDiffItem,
}

fn plan_service_writes(
    store: &dyn SystemStore,
    edits: &[ServiceEdit],
) -> Result<Vec<PlannedServiceWrite>, String> {
    let mut planned = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for edit in edits {
        // Hard-coded allowlist check ALWAYS runs first — zero writes on hit
        ensure_service_not_protected(&edit.name)?;

        let key_lower = edit.name.trim().to_ascii_lowercase();
        if !seen.insert(key_lower) {
            continue;
        }

        let spec = CURATED_SERVICES
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(&edit.name))
            .ok_or_else(|| {
                format!(
                    "Service '{}' is not in the curated safe-pruning list.",
                    edit.name
                )
            })?;

        let reg_path = service_reg_path(spec.name);
        let prev = store
            .read_reg(RegHive::Hklm, &reg_path, "Start")
            .map_err(|e| e.to_string())?;
        let RegValue::Dword(current_start) = prev else {
            // Skip cleanly if not installed
            continue;
        };

        let current_enabled = current_start != 4;
        if current_enabled == edit.enabled {
            continue;
        }

        let target_start = if edit.enabled {
            spec.default_enabled_start
        } else {
            4
        };

        planned.push(PlannedServiceWrite {
            tweak_label: format!("Service: {}", spec.display_name),
            name: spec.name.to_string(),
            reg_path: reg_path.clone(),
            previous_raw: prev,
            target_start,
            diff: TweakDiffItem {
                tweak_label: format!("Service: {}", spec.display_name),
                hive: RegHive::Hklm,
                path: reg_path.clone(),
                value_name: "Start".to_string(),
                target: format!("HKLM\\{reg_path}::Start"),
                current_display: format_start_mode(current_start).to_string(),
                proposed_display: format_start_mode(target_start).to_string(),
                requires_reboot: false,
            },
        });
    }
    Ok(planned)
}

fn plan_task_writes(
    tasks: &dyn TaskControl,
    edits: &[TaskEdit],
) -> Result<Vec<PlannedTaskWrite>, String> {
    if edits.is_empty() {
        return Ok(Vec::new());
    }

    let mut validated = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for edit in edits {
        let key_lower = edit.task_path.trim().to_ascii_lowercase();
        if !seen.insert(key_lower) {
            continue;
        }
        let spec = CURATED_TASKS
            .iter()
            .find(|t| t.task_path.eq_ignore_ascii_case(&edit.task_path))
            .ok_or_else(|| {
                format!(
                    "Scheduled task '{}' is not in the curated safe-pruning list.",
                    edit.task_path
                )
            })?;
        validated.push((spec, edit.enabled));
    }

    let paths: Vec<&str> = validated.iter().map(|(s, _)| s.task_path).collect();
    let live_map = tasks.get_tasks_enabled(&paths)?;

    let mut planned = Vec::new();
    for (spec, desired_enabled) in validated {
        let Some(current_enabled) = live_map.get(spec.task_path).copied().flatten() else {
            // Skip cleanly if task does not exist on this system
            continue;
        };
        if current_enabled == desired_enabled {
            continue;
        }
        planned.push(PlannedTaskWrite {
            tweak_label: format!("Task: {}", spec.display_name),
            task_path: spec.task_path.to_string(),
            previous_enabled: current_enabled,
            desired_enabled,
            diff: TweakDiffItem {
                tweak_label: format!("Task: {}", spec.display_name),
                hive: RegHive::Hklm,
                path: spec.task_path.to_string(),
                value_name: "State".to_string(),
                target: format!("TASK::{}", spec.task_path),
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
    Ok(planned)
}

pub fn preview_network_services(
    store: &dyn SystemStore,
    tasks: &dyn TaskControl,
    desired: &NetworkServicesDesired,
) -> Result<NetworkServicesPreview, String> {
    // Enforce protected service & startup allowlists even before touching NICs or tasks
    let service_plans = plan_service_writes(store, &desired.service_edits)?;
    let startup_plans = plan_startup_edits(store, &desired.startup_edits)?;
    let nic_plans = plan_nic_writes(store, &desired.nic_edits)?;
    let task_plans = plan_task_writes(tasks, &desired.task_edits)?;

    let mut modified_nics = Vec::new();
    for p in &nic_plans {
        if !modified_nics.iter().any(|k| k == &p.path) {
            modified_nics.push(p.path.clone());
        }
    }

    let mut diffs = Vec::with_capacity(
        nic_plans.len() + service_plans.len() + task_plans.len() + startup_plans.len(),
    );
    diffs.extend(nic_plans.into_iter().map(|p| p.diff));
    diffs.extend(service_plans.into_iter().map(|p| p.diff));
    diffs.extend(task_plans.into_iter().map(|p| p.diff));
    diffs.extend(startup_plans.into_iter().map(|p| p.diff));

    let has_nic_changes = !modified_nics.is_empty();
    let modified_nic_count = modified_nics.len();

    Ok(NetworkServicesPreview {
        diffs,
        has_nic_changes,
        modified_nic_count,
    })
}

pub fn apply_network_services(
    store: &dyn SystemStore,
    tasks: &dyn TaskControl,
    snapshots: &SnapshotManager,
    label: &str,
    desired: &NetworkServicesDesired,
) -> Result<ApplyNetworkServicesResult, String> {
    // Enforce protected allowlists and build full plan before any snapshot or write
    let service_plans = plan_service_writes(store, &desired.service_edits)?;
    let startup_plans = plan_startup_edits(store, &desired.startup_edits)?;
    let nic_plans = plan_nic_writes(store, &desired.nic_edits)?;
    let task_plans = plan_task_writes(tasks, &desired.task_edits)?;

    if nic_plans.is_empty()
        && service_plans.is_empty()
        && task_plans.is_empty()
        && startup_plans.is_empty()
    {
        let updated_state = read_network_services_state(store, tasks)?;
        return Ok(ApplyNetworkServicesResult {
            snapshot_id: None,
            snapshot_label: label.to_string(),
            results: Vec::new(),
            all_verified: true,
            nic_restarted: false,
            nic_restart_message: None,
            modified_nic_guids: Vec::new(),
            updated_state,
        });
    }

    // Build single atomic pre-write snapshot across NICs, Services, Tasks, and StartupApproved
    let mut revert_ops = Vec::with_capacity(
        nic_plans.len() + service_plans.len() + task_plans.len() + startup_plans.len(),
    );
    for p in &nic_plans {
        revert_ops.push(RevertOperation::RegistryRestore {
            hive: RegHive::Hklm,
            path: p.path.clone(),
            name: p.param_key.clone(),
            previous: p.previous_raw.clone(),
            created_keys: SnapshotManager::missing_key_ancestors(store, RegHive::Hklm, &p.path),
        });
    }
    for p in &service_plans {
        revert_ops.push(RevertOperation::RegistryRestore {
            hive: RegHive::Hklm,
            path: p.reg_path.clone(),
            name: "Start".to_string(),
            previous: p.previous_raw.clone(),
            created_keys: SnapshotManager::missing_key_ancestors(
                store,
                RegHive::Hklm,
                &p.reg_path,
            ),
        });
    }
    for p in &task_plans {
        revert_ops.push(RevertOperation::ScheduledTaskState {
            task_path: p.task_path.clone(),
            previous_enabled: p.previous_enabled,
        });
    }
    for p in &startup_plans {
        revert_ops.push(RevertOperation::RegistryRestore {
            hive: p.hive,
            path: p.approval_path.clone(),
            name: p.name.clone(),
            previous: p.previous_raw.clone(),
            created_keys: SnapshotManager::missing_key_ancestors(store, p.hive, &p.approval_path),
        });
    }

    let snap = snapshots
        .record_snapshot(label, revert_ops)
        .map_err(|e| e.to_string())?;

    let mut results = Vec::new();
    let mut modified_nic_guids = Vec::new();

    // 1. Apply NIC REG_SZ edits
    for p in nic_plans {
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
                    if !modified_nic_guids
                        .iter()
                        .any(|g: &String| g.eq_ignore_ascii_case(&guid))
                    {
                        modified_nic_guids.push(guid);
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
                message: Some("NIC parameter readback did not match expected value.".to_string()),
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

    // 2. Apply Service Start DWORD edits
    for p in service_plans {
        let new_val = RegValue::Dword(p.target_start);
        let expected_display = format_start_mode(p.target_start).to_string();
        let target = p.diff.target.clone();
        if let Err(err) = store.write_reg(RegHive::Hklm, &p.reg_path, "Start", &new_val) {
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
        match store.read_reg(RegHive::Hklm, &p.reg_path, "Start") {
            Ok(RegValue::Dword(actual)) if actual == p.target_start => results.push(ApplyItemResult {
                tweak_label: p.tweak_label,
                target,
                status: "applied_verified".to_string(),
                expected: expected_display,
                verified: format_start_mode(actual).to_string(),
                ok: true,
                requires_reboot: false,
                message: None,
            }),
            Ok(actual) => results.push(ApplyItemResult {
                tweak_label: p.tweak_label,
                target,
                status: "verify_mismatch".to_string(),
                expected: expected_display,
                verified: actual.display_value(),
                ok: false,
                requires_reboot: false,
                message: Some("Service Start DWORD readback did not match expected value.".to_string()),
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
        let _ = &p.name;
    }

    // 3. Apply Scheduled Task edits
    for p in task_plans {
        let expected_str = if p.desired_enabled {
            "ENABLED".to_string()
        } else {
            "DISABLED".to_string()
        };
        let target = p.diff.target.clone();
        if let Err(err) = tasks.set_task_enabled(&p.task_path, p.desired_enabled) {
            results.push(ApplyItemResult {
                tweak_label: p.tweak_label,
                target,
                status: "write_failed".to_string(),
                expected: expected_str,
                verified: "<UNVERIFIED>".to_string(),
                ok: false,
                requires_reboot: false,
                message: Some(err),
            });
            continue;
        }
        match tasks.get_tasks_enabled(&[p.task_path.as_str()]) {
            Ok(map) => match map.get(&p.task_path).copied().flatten() {
                Some(actual) if actual == p.desired_enabled => results.push(ApplyItemResult {
                    tweak_label: p.tweak_label,
                    target,
                    status: "applied_verified".to_string(),
                    expected: expected_str,
                    verified: if actual {
                        "ENABLED".to_string()
                    } else {
                        "DISABLED".to_string()
                    },
                    ok: true,
                    requires_reboot: false,
                    message: None,
                }),
                Some(actual) => results.push(ApplyItemResult {
                    tweak_label: p.tweak_label,
                    target,
                    status: "verify_mismatch".to_string(),
                    expected: expected_str,
                    verified: if actual {
                        "ENABLED".to_string()
                    } else {
                        "DISABLED".to_string()
                    },
                    ok: false,
                    requires_reboot: false,
                    message: Some("Scheduled task state readback did not match expected state.".to_string()),
                }),
                None => results.push(ApplyItemResult {
                    tweak_label: p.tweak_label,
                    target,
                    status: "verify_mismatch".to_string(),
                    expected: expected_str,
                    verified: "<NOT_FOUND>".to_string(),
                    ok: false,
                    requires_reboot: false,
                    message: Some("Scheduled task missing during readback.".to_string()),
                }),
            },
            Err(err) => results.push(ApplyItemResult {
                tweak_label: p.tweak_label,
                target,
                status: "verify_failed".to_string(),
                expected: expected_str,
                verified: "<READ_ERROR>".to_string(),
                ok: false,
                requires_reboot: false,
                message: Some(err),
            }),
        }
    }

    // 4. Apply non-destructive StartupApproved binary edits
    if !startup_plans.is_empty() {
        results.extend(apply_startup_writes(store, startup_plans));
    }

    let all_verified = results.iter().all(|r| r.ok);
    let updated_state = read_network_services_state(store, tasks)?;

    Ok(ApplyNetworkServicesResult {
        snapshot_id: Some(snap.id),
        snapshot_label: snap.label,
        results,
        all_verified,
        nic_restarted: false,
        nic_restart_message: None,
        modified_nic_guids,
        updated_state,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MockSystemStore;
    use crate::tweaks::network::NET_CLASS_PATH;

    fn seed_mock_realtek_nic(store: &MockSystemStore) {
        let base = format!(r"{NET_CLASS_PATH}\0001");
        store.seed(RegHive::Hklm, &base, "Characteristics", RegValue::Dword(0x84)); // NCF_PHYSICAL | NCF_HASUI
        store.seed(
            RegHive::Hklm,
            &base,
            "ComponentId",
            RegValue::String(r"PCI\VEN_10EC&DEV_8125&SUBSYS_87D71043".to_string()),
        );
        store.seed(
            RegHive::Hklm,
            &base,
            "DriverDesc",
            RegValue::String("Realtek Gaming 2.5GbE Family Controller".to_string()),
        );
        store.seed(
            RegHive::Hklm,
            &base,
            "DriverVersion",
            RegValue::String("10.68.815.2023".to_string()),
        );
        store.seed(
            RegHive::Hklm,
            &base,
            "NetCfgInstanceId",
            RegValue::String("{11111111-2222-3333-4444-555555555555}".to_string()),
        );
        // Active adapter value for *EEE = "1"
        store.seed(RegHive::Hklm, &base, "*EEE", RegValue::String("1".to_string()));
        // Intentionally omit *InterruptModeration from adapter key so it falls back to Ndi\params\...\default!
        store.seed(RegHive::Hklm, &base, "*RSS", RegValue::String("0".to_string()));

        // Ndi\params\*EEE
        let eee = format!(r"{base}\Ndi\params\*EEE");
        store.seed(RegHive::Hklm, &eee, "ParamDesc", RegValue::String("Energy-Efficient Ethernet".to_string()));
        store.seed(RegHive::Hklm, &eee, "default", RegValue::String("1".to_string()));
        store.seed(RegHive::Hklm, &format!(r"{eee}\enum"), "0", RegValue::String("Disabled".to_string()));
        store.seed(RegHive::Hklm, &format!(r"{eee}\enum"), "1", RegValue::String("Enabled".to_string()));

        // Ndi\params\*InterruptModeration
        let im = format!(r"{base}\Ndi\params\*InterruptModeration");
        store.seed(RegHive::Hklm, &im, "ParamDesc", RegValue::String("Interrupt Moderation".to_string()));
        store.seed(RegHive::Hklm, &im, "default", RegValue::String("1".to_string()));
        store.seed(RegHive::Hklm, &format!(r"{im}\enum"), "0", RegValue::String("Disabled".to_string()));
        store.seed(RegHive::Hklm, &format!(r"{im}\enum"), "1", RegValue::String("Enabled".to_string()));

        // Ndi\params\*RSS
        let rss = format!(r"{base}\Ndi\params\*RSS");
        store.seed(RegHive::Hklm, &rss, "ParamDesc", RegValue::String("Receive Side Scaling".to_string()));
        store.seed(RegHive::Hklm, &rss, "default", RegValue::String("1".to_string()));
        store.seed(RegHive::Hklm, &format!(r"{rss}\enum"), "0", RegValue::String("Disabled".to_string()));
        store.seed(RegHive::Hklm, &format!(r"{rss}\enum"), "1", RegValue::String("Enabled".to_string()));

        // Ndi\params\*ReceiveBuffers (range param)
        let rx = format!(r"{base}\Ndi\params\*ReceiveBuffers");
        store.seed(RegHive::Hklm, &rx, "ParamDesc", RegValue::String("Receive Buffers".to_string()));
        store.seed(RegHive::Hklm, &rx, "default", RegValue::String("512".to_string()));
        store.seed(RegHive::Hklm, &rx, "min", RegValue::String("32".to_string()));
        store.seed(RegHive::Hklm, &rx, "max", RegValue::String("2048".to_string()));
        store.seed(RegHive::Hklm, &rx, "step", RegValue::String("32".to_string()));
    }

    fn seed_virtual_adapters(store: &MockSystemStore) {
        // TAP adapter with NCF_PHYSICAL NOT set
        let tap = format!(r"{NET_CLASS_PATH}\0002");
        store.seed(RegHive::Hklm, &tap, "Characteristics", RegValue::Dword(0x01));
        store.seed(RegHive::Hklm, &tap, "ComponentId", RegValue::String("tap0901".to_string()));
        store.seed(RegHive::Hklm, &tap, "DriverDesc", RegValue::String("TAP-Windows Adapter V9".to_string()));

        // Wintun adapter even if someone falsely sets NCF_PHYSICAL
        let wt = format!(r"{NET_CLASS_PATH}\0003");
        store.seed(RegHive::Hklm, &wt, "Characteristics", RegValue::Dword(0x04));
        store.seed(RegHive::Hklm, &wt, "ComponentId", RegValue::String("Wintun".to_string()));
        store.seed(RegHive::Hklm, &wt, "DriverDesc", RegValue::String("WireGuard Tunnel".to_string()));

        // WAN Miniport
        let wan = format!(r"{NET_CLASS_PATH}\0004");
        store.seed(RegHive::Hklm, &wan, "Characteristics", RegValue::Dword(0x04));
        store.seed(RegHive::Hklm, &wan, "ComponentId", RegValue::String(r"ms_ndiswanip".to_string()));
        store.seed(RegHive::Hklm, &wan, "DriverDesc", RegValue::String("WAN Miniport (IP)".to_string()));

        // Virtual adapter with PCI prefix keyword check
        let vm = format!(r"{NET_CLASS_PATH}\0005");
        store.seed(RegHive::Hklm, &vm, "Characteristics", RegValue::Dword(0x04));
        store.seed(RegHive::Hklm, &vm, "ComponentId", RegValue::String(r"pci\ven_1234&dev_5678".to_string()));
        store.seed(RegHive::Hklm, &vm, "DriverDesc", RegValue::String("Hyper-V Virtual Ethernet Adapter".to_string()));
    }

    fn seed_services_and_tasks(store: &MockSystemStore, tasks: &MockTaskControl) {
        store.seed(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\DiagTrack", "Start", RegValue::Dword(2));
        store.seed(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\WerSvc", "Start", RegValue::Dword(3));
        store.seed(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\SysMain", "Start", RegValue::Dword(2));
        store.seed(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\WSearch", "Start", RegValue::Dword(2));
        // MapsBroker intentionally NOT seeded (simulates missing service)

        tasks.seed(r"\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser", true);
        tasks.seed(r"\Microsoft\Windows\Customer Experience Improvement Program\Consolidator", true);
        tasks.seed(r"\Microsoft\Windows\Windows Error Reporting\QueueReporting", true);
    }

    #[test]
    fn filters_physical_nics_and_parses_dynamic_ndi_params_with_default_fallback() {
        let store = MockSystemStore::new();
        seed_mock_realtek_nic(&store);
        seed_virtual_adapters(&store);

        let nics = read_nic_state(&store).expect("read nic state");
        assert_eq!(nics.len(), 1, "only the physical Realtek PCI NIC should be returned");
        assert_eq!(nics[0].name, "Realtek Gaming 2.5GbE Family Controller");

        let eee = nics[0].params.iter().find(|p| p.key == "*EEE").expect("*EEE present");
        assert_eq!(eee.current_value, "1");
        assert!(!eee.from_default);
        assert_eq!(eee.recommended_value.as_deref(), Some("0"));
        assert_eq!(eee.options.len(), 2);

        let im = nics[0]
            .params
            .iter()
            .find(|p| p.key == "*InterruptModeration")
            .expect("*InterruptModeration present");
        assert_eq!(im.current_value, "1");
        assert!(im.from_default, "absent adapter key must fall back to Ndi\\params\\...\\default");
        assert_eq!(im.recommended_value.as_deref(), Some("0"));

        let rx = nics[0]
            .params
            .iter()
            .find(|p| p.key == "*ReceiveBuffers")
            .expect("*ReceiveBuffers present");
        assert!(rx.recommended_value.is_none(), "buffers must stay neutral in recommended");
        assert_eq!(rx.param_type, "range");
        assert_eq!(rx.min, Some(32));
        assert_eq!(rx.max, Some(2048));
    }

    #[test]
    fn protected_service_allowlist_hard_rejects_with_zero_writes() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        let tasks = MockTaskControl::new();

        let protected_cases = ["vgk", "vgc", "EasyAntiCheat_EOS", "AudioSrv", "Dhcp"];
        for svc in protected_cases {
            let path = service_reg_path(svc);
            store.seed(RegHive::Hklm, &path, "Start", RegValue::Dword(2));

            let desired = NetworkServicesDesired {
                nic_edits: Vec::new(),
                service_edits: vec![ServiceEdit {
                    name: svc.to_string(),
                    enabled: false,
                }],
                task_edits: Vec::new(),
                startup_edits: Vec::new(),
            };

            let prev_err = preview_network_services(&store, &tasks, &desired);
            assert!(prev_err.is_err(), "preview MUST reject protected service {svc}");

            let apply_err = apply_network_services(&store, &tasks, &mgr, "Test", &desired);
            assert!(apply_err.is_err(), "apply MUST reject protected service {svc}");

            assert_eq!(
                store.read_reg(RegHive::Hklm, &path, "Start").unwrap(),
                RegValue::Dword(2),
                "protected service {svc} must have 0 writes"
            );
        }
        assert!(mgr.list_snapshots().unwrap().is_empty());
    }

    #[test]
    fn load_recommended_leaves_wsearch_untouched_and_stages_telemetry() {
        let store = MockSystemStore::new();
        let tasks = MockTaskControl::new();
        seed_mock_realtek_nic(&store);
        seed_services_and_tasks(&store, &tasks);

        let state = read_network_services_state(&store, &tasks).expect("read state");
        let rec = recommended_desired_from_state(&state);

        assert!(rec.service_edits.iter().any(|s| s.name == "DiagTrack" && !s.enabled));
        assert!(rec.service_edits.iter().any(|s| s.name == "SysMain" && !s.enabled));
        assert!(
            !rec.service_edits.iter().any(|s| s.name.eq_ignore_ascii_case("WSearch")),
            "WSearch is optional and must NOT be staged by LOAD RECOMMENDED"
        );
        assert!(rec
            .task_edits
            .iter()
            .any(|t| t.task_path.contains("Microsoft Compatibility Appraiser") && !t.enabled));
        assert!(rec.nic_edits.iter().any(|n| n.param_key == "*EEE" && n.value == "0"));
        assert!(rec.nic_edits.iter().any(|n| n.param_key == "*RSS" && n.value == "1"));
        assert!(
            !rec.nic_edits.iter().any(|n| n.param_key == "*ReceiveBuffers"),
            "Receive Buffers must stay neutral in LOAD RECOMMENDED"
        );
        assert!(
            rec.startup_edits.is_empty(),
            "Load recommended must NEVER auto-disable user startup entries"
        );
    }

    #[test]
    fn preview_apply_verify_and_revert_snapshot_full_roundtrip() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        let tasks = MockTaskControl::new();
        seed_mock_realtek_nic(&store);
        seed_services_and_tasks(&store, &tasks);

        let state = read_network_services_state(&store, &tasks).expect("read state");
        let desired = recommended_desired_from_state(&state);

        let preview = preview_network_services(&store, &tasks, &desired).expect("preview");
        assert!(preview.has_nic_changes);
        assert_eq!(preview.modified_nic_count, 1);
        assert!(!preview.diffs.is_empty());

        let applied = apply_network_services(&store, &tasks, &mgr, "Slice5 Roundtrip", &desired)
            .expect("apply");
        assert!(applied.all_verified, "all writes must verify: {:?}", applied.results);
        let snap_id = applied.snapshot_id.expect("snapshot id created");
        assert_eq!(
            applied.modified_nic_guids,
            vec!["{11111111-2222-3333-4444-555555555555}".to_string()]
        );

        let nic_base = format!(r"{NET_CLASS_PATH}\0001");
        assert_eq!(
            store.read_reg(RegHive::Hklm, &nic_base, "*EEE").unwrap(),
            RegValue::String("0".to_string())
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, &nic_base, "*InterruptModeration").unwrap(),
            RegValue::String("0".to_string())
        );
        assert_eq!(
            store
                .read_reg(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\DiagTrack", "Start")
                .unwrap(),
            RegValue::Dword(4)
        );
        assert_eq!(
            tasks.get(r"\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser"),
            Some(false)
        );

        // Now revert cleanly with revert_snapshot_full
        let report = mgr
            .revert_snapshot_full(&store, None, Some(&tasks), None, &snap_id)
            .expect("revert full");
        assert!(report.all_verified, "revert should verify all items: {report:?}");

        assert_eq!(
            store.read_reg(RegHive::Hklm, &nic_base, "*EEE").unwrap(),
            RegValue::String("1".to_string())
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, &nic_base, "*InterruptModeration").unwrap(),
            RegValue::NotPresent,
            "absent-before-apply NIC param must be deleted on revert"
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, &nic_base, "*RSS").unwrap(),
            RegValue::String("0".to_string())
        );
        assert_eq!(
            store
                .read_reg(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\DiagTrack", "Start")
                .unwrap(),
            RegValue::Dword(2)
        );
        assert_eq!(
            store
                .read_reg(RegHive::Hklm, r"SYSTEM\CurrentControlSet\Services\WerSvc", "Start")
                .unwrap(),
            RegValue::Dword(3)
        );
        assert_eq!(
            tasks.get(r"\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser"),
            Some(true)
        );
        assert_eq!(
            tasks.get(r"\Microsoft\Windows\Windows Error Reporting\QueueReporting"),
            Some(true)
        );
    }

    #[test]
    fn deduplicates_service_and_task_edits_and_blocks_all_protected_anticheats() {
        for protected in [
            "vgk",
            "vgc",
            "EasyAntiCheat",
            "EasyAntiCheat_EOS",
            "BEDaisy",
            "FACEIT",
            "EAAntiCheatService",
            "NvDisplay.ContainerLocalSystem",
            "nvlddmkm",
            "amdkmdag",
            "WlanSvc",
            "Tcpip",
            "stornvme",
            "TrustedInstaller",
            "WdFilter",
            "Schedule",
        ] {
            assert!(
                ensure_service_not_protected(protected).is_err(),
                "must refuse protected service: {protected}"
            );
        }

        let store = MockSystemStore::new();
        let tasks = MockTaskControl::new();
        store.seed(RegHive::Hklm, &service_reg_path("DiagTrack"), "Start", RegValue::Dword(2));
        tasks.seed(
            r"\Microsoft\Windows\Windows Error Reporting\QueueReporting",
            true,
        );

        let desired = NetworkServicesDesired {
            nic_edits: Vec::new(),
            service_edits: vec![
                ServiceEdit { name: "DiagTrack".into(), enabled: false },
                ServiceEdit { name: "diagtrack".into(), enabled: false },
            ],
            task_edits: vec![
                TaskEdit {
                    task_path: r"\Microsoft\Windows\Windows Error Reporting\QueueReporting".into(),
                    enabled: false,
                },
                TaskEdit {
                    task_path: r"\microsoft\windows\windows error reporting\queuereporting".into(),
                    enabled: false,
                },
            ],
            startup_edits: Vec::new(),
        };
        let preview = preview_network_services(&store, &tasks, &desired).expect("preview");
        assert_eq!(preview.diffs.len(), 2, "duplicate service/task edits must be deduplicated");
    }
}
