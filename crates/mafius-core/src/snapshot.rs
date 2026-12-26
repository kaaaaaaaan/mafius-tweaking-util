use crate::store::{StoreError, SystemStore};
use crate::tweaks::dns::DnsControl;
use crate::tweaks::gpu_security::NvDrsControl;
use crate::tweaks::power::PowerControl;
use crate::tweaks::services::TaskControl;
use crate::types::{
    RegValue, RestorePointResult, RevertItemResult, RevertOperation, RevertReport, SnapshotEntry,
    TweakAction,
};
use chrono::Utc;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static SNAPSHOT_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
pub enum SnapshotError {
    Io(String),
    Serialization(String),
    Store(StoreError),
    NotFound(String),
    InvalidId(String),
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SnapshotError::Io(m) => write!(f, "Snapshot I/O error: {m}"),
            SnapshotError::Serialization(m) => write!(f, "Snapshot JSON error: {m}"),
            SnapshotError::Store(e) => write!(f, "{e}"),
            SnapshotError::NotFound(id) => write!(f, "Snapshot not found: {id}"),
            SnapshotError::InvalidId(id) => write!(f, "Invalid snapshot ID: {id}"),
        }
    }
}

impl std::error::Error for SnapshotError {}

impl From<StoreError> for SnapshotError {
    fn from(value: StoreError) -> Self {
        SnapshotError::Store(value)
    }
}

pub struct SnapshotManager {
    dir: PathBuf,
}

impl SnapshotManager {
    pub fn new<P: Into<PathBuf>>(dir: P) -> Self {
        Self { dir: dir.into() }
    }

    /// Resolves `%APPDATA%\MafiusTweakingUtil\snapshots\`.
    pub fn default_dir() -> PathBuf {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("MafiusTweakingUtil").join("snapshots")
    }

    pub fn from_default_dir() -> Self {
        Self::new(Self::default_dir())
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn ensure_dir(&self) -> Result<(), SnapshotError> {
        fs::create_dir_all(&self.dir).map_err(|e| SnapshotError::Io(e.to_string()))
    }

    fn validate_id(id: &str) -> Result<(), SnapshotError> {
        let valid = !id.is_empty()
            && id.len() <= 128
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if valid {
            Ok(())
        } else {
            Err(SnapshotError::InvalidId(id.to_string()))
        }
    }

    fn snapshot_path(&self, id: &str) -> Result<PathBuf, SnapshotError> {
        Self::validate_id(id)?;
        Ok(self.dir.join(format!("{id}.json")))
    }

    fn next_snapshot_id(now: &chrono::DateTime<Utc>) -> String {
        let seq = SNAPSHOT_COUNTER.fetch_add(1, Ordering::Relaxed);
        format!(
            "snap-{}-{:03}-{seq:04}",
            now.format("%Y%m%d-%H%M%S"),
            now.timestamp_subsec_millis()
        )
    }

    /// Persists an immutable JSON snapshot containing pre-captured revert operations.
    pub fn record_snapshot(
        &self,
        label: &str,
        changes: Vec<RevertOperation>,
    ) -> Result<SnapshotEntry, SnapshotError> {
        self.ensure_dir()?;

        let now = Utc::now();
        let entry = SnapshotEntry {
            id: Self::next_snapshot_id(&now),
            timestamp_utc: now.to_rfc3339(),
            label: label.trim().to_string(),
            changes,
        };

        let path = self.snapshot_path(&entry.id)?;
        let tmp_path = self.dir.join(format!(".{}.tmp", entry.id));
        let json = serde_json::to_string_pretty(&entry)
            .map_err(|e| SnapshotError::Serialization(e.to_string()))?;

        // Atomic write: write temp file then rename over target path.
        fs::write(&tmp_path, json.as_bytes()).map_err(|e| SnapshotError::Io(e.to_string()))?;
        fs::rename(&tmp_path, &path).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            SnapshotError::Io(e.to_string())
        })?;

        Ok(entry)
    }

    /// Returns any missing registry subkey paths along `path` (deepest-first) that
    /// would be newly created by `write_reg`. Never includes shallow top-level roots
    /// (fewer than 2 path segments).
    pub fn missing_key_ancestors(
        store: &dyn SystemStore,
        hive: crate::types::RegHive,
        path: &str,
    ) -> Vec<String> {
        let mut missing = Vec::new();
        let mut current = path.trim_matches('\\').to_string();
        while !current.is_empty() {
            // Safety guardrail: never track top-level roots (e.g. "SOFTWARE", "SYSTEM").
            if !current.contains('\\') {
                break;
            }
            match store.key_exists(hive, &current) {
                Ok(true) => break,
                Ok(false) => {
                    missing.push(current.clone());
                    if let Some(pos) = current.rfind('\\') {
                        current.truncate(pos);
                    } else {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        missing
    }

    /// Captures the exact prior state for all planned actions before any mutation occurs,
    /// and atomically persists an immutable JSON snapshot to disk.
    pub fn capture_before_apply(
        &self,
        store: &dyn SystemStore,
        label: &str,
        planned_actions: &[TweakAction],
    ) -> Result<SnapshotEntry, SnapshotError> {
        let mut changes = Vec::with_capacity(planned_actions.len());
        for action in planned_actions {
            let revert_op = match action {
                TweakAction::RegistrySet {
                    hive, path, name, ..
                } => {
                    let previous = store.read_reg(*hive, path, name)?;
                    let created_keys = Self::missing_key_ancestors(store, *hive, path);
                    RevertOperation::RegistryRestore {
                        hive: *hive,
                        path: path.clone(),
                        name: name.clone(),
                        previous,
                        created_keys,
                    }
                }
                TweakAction::RegistryDelete { hive, path, name } => {
                    let previous = store.read_reg(*hive, path, name)?;
                    RevertOperation::RegistryRestore {
                        hive: *hive,
                        path: path.clone(),
                        name: name.clone(),
                        previous,
                        created_keys: Vec::new(),
                    }
                }
                TweakAction::PowerCfg {
                    scheme,
                    subgroup,
                    setting,
                    ..
                } => RevertOperation::PowerCfgRestore {
                    scheme: scheme.clone(),
                    subgroup: subgroup.clone(),
                    setting: setting.clone(),
                    previous_value: None,
                },
                TweakAction::ServiceStartMode { name, .. } => {
                    RevertOperation::ServiceStartModeRestore {
                        name: name.clone(),
                        previous_start_mode: None,
                    }
                }
                TweakAction::NicParam {
                    instance_id, param, ..
                } => RevertOperation::NicParamRestore {
                    instance_id: instance_id.clone(),
                    param: param.clone(),
                    previous_value: None,
                },
            };
            changes.push(revert_op);
        }

        self.record_snapshot(label, changes)
    }

    pub fn load_snapshot(&self, snapshot_id: &str) -> Result<SnapshotEntry, SnapshotError> {
        let path = self.snapshot_path(snapshot_id)?;
        if !path.exists() {
            return Err(SnapshotError::NotFound(snapshot_id.to_string()));
        }
        let raw = fs::read_to_string(&path).map_err(|e| SnapshotError::Io(e.to_string()))?;
        serde_json::from_str(&raw).map_err(|e| SnapshotError::Serialization(e.to_string()))
    }

    /// Lists all persisted snapshots sorted newest-first.
    pub fn list_snapshots(&self) -> Result<Vec<SnapshotEntry>, SnapshotError> {
        if !self.dir.exists() {
            return Ok(Vec::new());
        }

        let mut entries = Vec::new();
        for dir_entry in fs::read_dir(&self.dir).map_err(|e| SnapshotError::Io(e.to_string()))? {
            let dir_entry = dir_entry.map_err(|e| SnapshotError::Io(e.to_string()))?;
            let path = dir_entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let file_name = match path.file_name().and_then(|s| s.to_str()) {
                Some(n) if !n.starts_with('.') => n,
                _ => continue,
            };
            let _ = file_name;
            let Ok(raw) = fs::read_to_string(&path) else {
                continue;
            };
            if let Ok(entry) = serde_json::from_str::<SnapshotEntry>(&raw) {
                entries.push(entry);
            }
        }

        entries.sort_by(|a, b| b.timestamp_utc.cmp(&a.timestamp_utc).then_with(|| b.id.cmp(&a.id)));
        Ok(entries)
    }

    /// Reverts all operations stored in the snapshot in reverse order (LIFO)
    /// and verifies every registry operation with a read-after-write check.
    pub fn revert_snapshot(
        &self,
        store: &dyn SystemStore,
        snapshot_id: &str,
    ) -> Result<RevertReport, SnapshotError> {
        self.revert_snapshot_with_power(store, None, snapshot_id)
    }

    /// Reverts all operations stored in the snapshot in reverse order (LIFO),
    /// supporting both registry and `powercfg` rollback with read-after-write verification.
    pub fn revert_snapshot_with_power(
        &self,
        store: &dyn SystemStore,
        power: Option<&dyn PowerControl>,
        snapshot_id: &str,
    ) -> Result<RevertReport, SnapshotError> {
        self.revert_snapshot_full(store, power, None, None, snapshot_id)
    }

    /// Reverts all operations stored in the snapshot in reverse order (LIFO),
    /// supporting registry, `powercfg`, scheduled tasks, and NVIDIA DRS rollback with read-after-write verification.
    pub fn revert_snapshot_full(
        &self,
        store: &dyn SystemStore,
        power: Option<&dyn PowerControl>,
        tasks: Option<&dyn TaskControl>,
        nv_drs: Option<&dyn NvDrsControl>,
        snapshot_id: &str,
    ) -> Result<RevertReport, SnapshotError> {
        self.revert_snapshot_all(store, power, tasks, nv_drs, None, snapshot_id)
    }

    /// Reverts all operations stored in the snapshot in reverse order (LIFO),
    /// supporting registry, `powercfg`, scheduled tasks, NVIDIA DRS, and adapter DNS rollback
    /// with read-after-write verification.
    pub fn revert_snapshot_all(
        &self,
        store: &dyn SystemStore,
        power: Option<&dyn PowerControl>,
        tasks: Option<&dyn TaskControl>,
        nv_drs: Option<&dyn NvDrsControl>,
        dns: Option<&dyn DnsControl>,
        snapshot_id: &str,
    ) -> Result<RevertReport, SnapshotError> {
        let entry = self.load_snapshot(snapshot_id)?;
        let mut results = Vec::with_capacity(entry.changes.len());
        let mut succeeded = 0usize;
        let mut failed = 0usize;

        for op in entry.changes.iter().rev() {
            let target = op.target_label();
            match op {
                RevertOperation::RegistryRestore {
                    hive,
                    path,
                    name,
                    previous,
                    created_keys,
                } => {
                    let write_res = if *previous == RegValue::NotPresent {
                        store.delete_reg(*hive, path, name)
                    } else {
                        store.write_reg(*hive, path, name, previous)
                    };

                    if let Err(err) = write_res {
                        failed += 1;
                        results.push(RevertItemResult {
                            target,
                            status: "write_failed".to_string(),
                            expected: previous.display_value(),
                            verified: "<UNVERIFIED>".to_string(),
                            ok: false,
                            message: Some(err.to_string()),
                        });
                        continue;
                    }

                    // Cleanly prune any registry subkeys that were newly created by apply
                    // once they become empty (deepest-first).
                    if *previous == RegValue::NotPresent {
                        for key_path in created_keys {
                            let _ = store.delete_empty_key(*hive, key_path);
                        }
                    }

                    match store.read_reg(*hive, path, name) {
                        Ok(actual) if actual == *previous => {
                            succeeded += 1;
                            results.push(RevertItemResult {
                                target,
                                status: if *previous == RegValue::NotPresent {
                                    "deleted_verified".to_string()
                                } else {
                                    "restored_verified".to_string()
                                },
                                expected: previous.display_value(),
                                verified: actual.display_value(),
                                ok: true,
                                message: None,
                            });
                        }
                        Ok(actual) => {
                            failed += 1;
                            results.push(RevertItemResult {
                                target,
                                status: "verify_mismatch".to_string(),
                                expected: previous.display_value(),
                                verified: actual.display_value(),
                                ok: false,
                                message: Some(
                                    "Read-after-write verification did not match snapshot value"
                                        .to_string(),
                                ),
                            });
                        }
                        Err(err) => {
                            failed += 1;
                            results.push(RevertItemResult {
                                target,
                                status: "verify_failed".to_string(),
                                expected: previous.display_value(),
                                verified: "<READ_ERROR>".to_string(),
                                ok: false,
                                message: Some(err.to_string()),
                            });
                        }
                    }
                }
                RevertOperation::PowerCfgSetAc {
                    scheme_guid,
                    subgroup_guid,
                    setting_guid,
                    previous_value,
                } => {
                    let Some(pwr) = power else {
                        failed += 1;
                        results.push(RevertItemResult {
                            target,
                            status: "power_handler_unavailable".to_string(),
                            expected: previous_value
                                .map(|v| format!("AC={v}"))
                                .unwrap_or_else(|| "<INHERITED>".to_string()),
                            verified: "<NOT_EXECUTED>".to_string(),
                            ok: false,
                            message: Some(
                                "PowerControl backend was not provided for snapshot revert."
                                    .to_string(),
                            ),
                        });
                        continue;
                    };

                    // If the target scheme was a legacy plan removed during migration, skip cleanly.
                    if let Ok(schemes) = pwr.list_schemes() {
                        if !schemes
                            .iter()
                            .any(|s| s.guid.eq_ignore_ascii_case(scheme_guid))
                        {
                            succeeded += 1;
                            results.push(RevertItemResult {
                                target,
                                status: "skipped_scheme_deleted".to_string(),
                                expected: previous_value
                                    .map(|v| format!("AC={v}"))
                                    .unwrap_or_else(|| "<INHERITED>".to_string()),
                                verified: "<SCHEME_DELETED>".to_string(),
                                ok: true,
                                message: Some(format!(
                                    "Scheme {scheme_guid} no longer exists (removed during plan cleanup); skipped AC restore."
                                )),
                            });
                            continue;
                        }
                    }

                    if let Some(prev) = previous_value {
                        if let Err(err) =
                            pwr.set_ac_value(scheme_guid, subgroup_guid, setting_guid, *prev)
                        {
                            failed += 1;
                            results.push(RevertItemResult {
                                target,
                                status: "write_failed".to_string(),
                                expected: format!("AC={prev}"),
                                verified: "<UNVERIFIED>".to_string(),
                                ok: false,
                                message: Some(err.to_string()),
                            });
                            continue;
                        }

                        match pwr.read_ac_value(store, scheme_guid, subgroup_guid, setting_guid) {
                            Ok(Some(actual)) if actual == *prev => {
                                succeeded += 1;
                                results.push(RevertItemResult {
                                    target,
                                    status: "restored_verified".to_string(),
                                    expected: format!("AC={prev}"),
                                    verified: format!("AC={actual}"),
                                    ok: true,
                                    message: None,
                                });
                            }
                            Ok(actual) => {
                                failed += 1;
                                results.push(RevertItemResult {
                                    target,
                                    status: "verify_mismatch".to_string(),
                                    expected: format!("AC={prev}"),
                                    verified: actual
                                        .map(|v| format!("AC={v}"))
                                        .unwrap_or_else(|| "<UNAVAILABLE>".to_string()),
                                    ok: false,
                                    message: Some(
                                        "Power setting readback did not match snapshot AC value"
                                            .to_string(),
                                    ),
                                });
                            }
                            Err(err) => {
                                failed += 1;
                                results.push(RevertItemResult {
                                    target,
                                    status: "verify_failed".to_string(),
                                    expected: format!("AC={prev}"),
                                    verified: "<READ_ERROR>".to_string(),
                                    ok: false,
                                    message: Some(err.to_string()),
                                });
                            }
                        }
                    } else {
                        // Setting had no previous AC value recorded — remove any user override key if present
                        // and verify the value is actually gone.
                        let user_path = format!(
                            r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes\{scheme_guid}\{subgroup_guid}\{setting_guid}"
                        );
                        if let Err(err) = store.delete_reg(
                            crate::types::RegHive::Hklm,
                            &user_path,
                            "ACSettingIndex",
                        ) {
                            failed += 1;
                            results.push(RevertItemResult {
                                target,
                                status: "write_failed".to_string(),
                                expected: "<INHERITED>".to_string(),
                                verified: "<UNVERIFIED>".to_string(),
                                ok: false,
                                message: Some(err.to_string()),
                            });
                            continue;
                        }
                        let _ = store.delete_empty_key(crate::types::RegHive::Hklm, &user_path);
                        // Notify Windows power manager if we cleared an override on the active scheme.
                        if let Ok(active) = pwr.get_active_scheme() {
                            if active.guid.eq_ignore_ascii_case(scheme_guid) {
                                let _ = pwr.set_active_scheme(scheme_guid);
                            }
                        }
                        match store.read_reg(
                            crate::types::RegHive::Hklm,
                            &user_path,
                            "ACSettingIndex",
                        ) {
                            Ok(RegValue::NotPresent) => {
                                succeeded += 1;
                                results.push(RevertItemResult {
                                    target,
                                    status: "deleted_verified".to_string(),
                                    expected: "<INHERITED>".to_string(),
                                    verified: "<INHERITED>".to_string(),
                                    ok: true,
                                    message: Some(
                                        "No prior AC override existed; cleared override."
                                            .to_string(),
                                    ),
                                });
                            }
                            Ok(actual) => {
                                failed += 1;
                                results.push(RevertItemResult {
                                    target,
                                    status: "verify_mismatch".to_string(),
                                    expected: "<INHERITED>".to_string(),
                                    verified: actual.display_value(),
                                    ok: false,
                                    message: Some(
                                        "ACSettingIndex override still present after delete."
                                            .to_string(),
                                    ),
                                });
                            }
                            Err(err) => {
                                failed += 1;
                                results.push(RevertItemResult {
                                    target,
                                    status: "verify_failed".to_string(),
                                    expected: "<INHERITED>".to_string(),
                                    verified: "<READ_ERROR>".to_string(),
                                    ok: false,
                                    message: Some(err.to_string()),
                                });
                            }
                        }
                    }
                }
                RevertOperation::PowerCfgActiveScheme {
                    previous_scheme_guid,
                } => {
                    let Some(pwr) = power else {
                        failed += 1;
                        results.push(RevertItemResult {
                            target,
                            status: "power_handler_unavailable".to_string(),
                            expected: previous_scheme_guid.clone(),
                            verified: "<NOT_EXECUTED>".to_string(),
                            ok: false,
                            message: Some(
                                "PowerControl backend was not provided for snapshot revert."
                                    .to_string(),
                            ),
                        });
                        continue;
                    };

                    let schemes = pwr.list_schemes().ok();
                    let target_exists = schemes
                        .as_ref()
                        .map(|list| {
                            list.iter()
                                .any(|s| s.guid.eq_ignore_ascii_case(previous_scheme_guid))
                        })
                        .unwrap_or(true);

                    let (restore_guid, used_fallback_note) = if target_exists {
                        (previous_scheme_guid.clone(), None)
                    } else if let Some(list) = &schemes {
                        let fallback = list
                            .iter()
                            .find(|s| {
                                s.guid.eq_ignore_ascii_case(crate::tweaks::power::SCHEME_BALANCED)
                            })
                            .or_else(|| {
                                list.iter().find(|s| {
                                    !s.name
                                        .trim()
                                        .eq_ignore_ascii_case(crate::tweaks::power::MAFIUS_PLAN_NAME)
                                })
                            })
                            .or_else(|| list.first());
                        if let Some(fb) = fallback {
                            (
                                fb.guid.clone(),
                                Some(format!(
                                    "Previous scheme {previous_scheme_guid} no longer exists (removed during plan cleanup); restored fallback scheme {} ({}).",
                                    fb.name, fb.guid
                                )),
                            )
                        } else {
                            failed += 1;
                            results.push(RevertItemResult {
                                target,
                                status: "write_failed".to_string(),
                                expected: previous_scheme_guid.clone(),
                                verified: "<NO_SCHEME_AVAILABLE>".to_string(),
                                ok: false,
                                message: Some(
                                    "Previous scheme no longer exists and no fallback power scheme was found."
                                        .to_string(),
                                ),
                            });
                            continue;
                        }
                    } else {
                        (previous_scheme_guid.clone(), None)
                    };

                    if let Err(err) = pwr.set_active_scheme(&restore_guid) {
                        failed += 1;
                        results.push(RevertItemResult {
                            target,
                            status: "write_failed".to_string(),
                            expected: restore_guid,
                            verified: "<UNVERIFIED>".to_string(),
                            ok: false,
                            message: Some(err.to_string()),
                        });
                        continue;
                    }

                    match pwr.get_active_scheme() {
                        Ok(active) if active.guid.eq_ignore_ascii_case(&restore_guid) => {
                            succeeded += 1;
                            results.push(RevertItemResult {
                                target,
                                status: if used_fallback_note.is_some() {
                                    "restored_fallback".to_string()
                                } else {
                                    "restored_verified".to_string()
                                },
                                expected: restore_guid,
                                verified: active.guid,
                                ok: true,
                                message: used_fallback_note,
                            });
                        }
                        Ok(active) => {
                            failed += 1;
                            results.push(RevertItemResult {
                                target,
                                status: "verify_mismatch".to_string(),
                                expected: restore_guid,
                                verified: active.guid,
                                ok: false,
                                message: Some(
                                    "Active power scheme readback did not match snapshot GUID"
                                        .to_string(),
                                ),
                            });
                        }
                        Err(err) => {
                            failed += 1;
                            results.push(RevertItemResult {
                                target,
                                status: "verify_failed".to_string(),
                                expected: restore_guid,
                                verified: "<READ_ERROR>".to_string(),
                                ok: false,
                                message: Some(err.to_string()),
                            });
                        }
                    }
                }
                RevertOperation::ScheduledTaskState {
                    task_path,
                    previous_enabled,
                } => {
                    let Some(tc) = tasks else {
                        failed += 1;
                        results.push(RevertItemResult {
                            target,
                            status: "task_handler_unavailable".to_string(),
                            expected: if *previous_enabled {
                                "ENABLED".to_string()
                            } else {
                                "DISABLED".to_string()
                            },
                            verified: "<NOT_EXECUTED>".to_string(),
                            ok: false,
                            message: Some(
                                "TaskControl backend was not provided for snapshot revert."
                                    .to_string(),
                            ),
                        });
                        continue;
                    };

                    let expected_str = if *previous_enabled {
                        "ENABLED".to_string()
                    } else {
                        "DISABLED".to_string()
                    };

                    if let Err(err) = tc.set_task_enabled(task_path, *previous_enabled) {
                        failed += 1;
                        results.push(RevertItemResult {
                            target,
                            status: "write_failed".to_string(),
                            expected: expected_str,
                            verified: "<UNVERIFIED>".to_string(),
                            ok: false,
                            message: Some(err),
                        });
                        continue;
                    }

                    match tc.get_tasks_enabled(&[task_path.as_str()]) {
                        Ok(map) => match map.get(task_path).copied().flatten() {
                            Some(actual) if actual == *previous_enabled => {
                                succeeded += 1;
                                results.push(RevertItemResult {
                                    target,
                                    status: "restored_verified".to_string(),
                                    expected: expected_str,
                                    verified: if actual {
                                        "ENABLED".to_string()
                                    } else {
                                        "DISABLED".to_string()
                                    },
                                    ok: true,
                                    message: None,
                                });
                            }
                            Some(actual) => {
                                failed += 1;
                                results.push(RevertItemResult {
                                    target,
                                    status: "verify_mismatch".to_string(),
                                    expected: expected_str,
                                    verified: if actual {
                                        "ENABLED".to_string()
                                    } else {
                                        "DISABLED".to_string()
                                    },
                                    ok: false,
                                    message: Some(
                                        "Scheduled task state readback did not match snapshot value"
                                            .to_string(),
                                    ),
                                });
                            }
                            None => {
                                failed += 1;
                                results.push(RevertItemResult {
                                    target,
                                    status: "verify_mismatch".to_string(),
                                    expected: expected_str,
                                    verified: "<NOT_FOUND>".to_string(),
                                    ok: false,
                                    message: Some(
                                        "Scheduled task could not be found during readback verification"
                                            .to_string(),
                                    ),
                                });
                            }
                        },
                        Err(err) => {
                            failed += 1;
                            results.push(RevertItemResult {
                                target,
                                status: "verify_failed".to_string(),
                                expected: expected_str,
                                verified: "<READ_ERROR>".to_string(),
                                ok: false,
                                message: Some(err),
                            });
                        }
                    }
                }
                RevertOperation::NvDrsBaseDword {
                    setting_id,
                    previous_value,
                } => {
                    let Some(drs) = nv_drs else {
                        failed += 1;
                        results.push(RevertItemResult {
                            target,
                            status: "nvdrs_handler_unavailable".to_string(),
                            expected: previous_value
                                .map(|v| format!("DWORD(0x{v:08X} / {v})"))
                                .unwrap_or_else(|| "<NOT_SET>".to_string()),
                            verified: "<NOT_EXECUTED>".to_string(),
                            ok: false,
                            message: Some(
                                "NvDrsControl backend was not provided for snapshot revert."
                                    .to_string(),
                            ),
                        });
                        continue;
                    };

                    let write_res = match previous_value {
                        Some(v) => drs.set_base_dword(*setting_id, *v),
                        None => drs.delete_base_setting(*setting_id),
                    };
                    let expected_str = previous_value
                        .map(|v| format!("DWORD(0x{v:08X} / {v})"))
                        .unwrap_or_else(|| "<NOT_SET>".to_string());

                    if let Err(err) = write_res {
                        failed += 1;
                        results.push(RevertItemResult {
                            target,
                            status: "write_failed".to_string(),
                            expected: expected_str,
                            verified: "<UNVERIFIED>".to_string(),
                            ok: false,
                            message: Some(err),
                        });
                        continue;
                    }

                    match drs.read_base_dword(*setting_id) {
                        Ok(actual) if actual == *previous_value => {
                            succeeded += 1;
                            results.push(RevertItemResult {
                                target,
                                status: if previous_value.is_none() {
                                    "deleted_verified".to_string()
                                } else {
                                    "restored_verified".to_string()
                                },
                                expected: expected_str,
                                verified: actual
                                    .map(|v| format!("DWORD(0x{v:08X} / {v})"))
                                    .unwrap_or_else(|| "<NOT_SET>".to_string()),
                                ok: true,
                                message: None,
                            });
                        }
                        Ok(actual) => {
                            failed += 1;
                            results.push(RevertItemResult {
                                target,
                                status: "verify_mismatch".to_string(),
                                expected: expected_str,
                                verified: actual
                                    .map(|v| format!("DWORD(0x{v:08X} / {v})"))
                                    .unwrap_or_else(|| "<NOT_SET>".to_string()),
                                ok: false,
                                message: Some(
                                    "NVAPI DRS base profile setting readback did not match snapshot value."
                                        .to_string(),
                                ),
                            });
                        }
                        Err(err) => {
                            failed += 1;
                            results.push(RevertItemResult {
                                target,
                                status: "verify_failed".to_string(),
                                expected: expected_str,
                                verified: "<READ_ERROR>".to_string(),
                                ok: false,
                                message: Some(err),
                            });
                        }
                    }
                }
                RevertOperation::NvDrsAppDword {
                    exe_name,
                    profile_name,
                    setting_id,
                    previous_value,
                } => {
                    let Some(drs) = nv_drs else {
                        failed += 1;
                        results.push(RevertItemResult {
                            target,
                            status: "nvdrs_handler_unavailable".to_string(),
                            expected: previous_value
                                .map(|v| format!("DWORD(0x{v:08X} / {v})"))
                                .unwrap_or_else(|| "<INHERITED>".to_string()),
                            verified: "<NOT_EXECUTED>".to_string(),
                            ok: false,
                            message: Some(
                                "NvDrsControl backend was not provided for snapshot revert."
                                    .to_string(),
                            ),
                        });
                        continue;
                    };

                    let write_res = match previous_value {
                        Some(v) => drs.set_app_dword(exe_name, profile_name, *setting_id, *v),
                        None => drs.delete_app_setting(exe_name, *setting_id),
                    };
                    let expected_str = previous_value
                        .map(|v| format!("DWORD(0x{v:08X} / {v})"))
                        .unwrap_or_else(|| "<INHERITED>".to_string());

                    if let Err(err) = write_res {
                        failed += 1;
                        results.push(RevertItemResult {
                            target,
                            status: "write_failed".to_string(),
                            expected: expected_str,
                            verified: "<UNVERIFIED>".to_string(),
                            ok: false,
                            message: Some(err),
                        });
                        continue;
                    }

                    match drs.read_app_dword(exe_name, *setting_id) {
                        Ok(actual) if actual == *previous_value => {
                            succeeded += 1;
                            results.push(RevertItemResult {
                                target,
                                status: if previous_value.is_none() {
                                    "deleted_verified".to_string()
                                } else {
                                    "restored_verified".to_string()
                                },
                                expected: expected_str,
                                verified: actual
                                    .map(|v| format!("DWORD(0x{v:08X} / {v})"))
                                    .unwrap_or_else(|| "<INHERITED>".to_string()),
                                ok: true,
                                message: None,
                            });
                        }
                        Ok(actual) => {
                            failed += 1;
                            results.push(RevertItemResult {
                                target,
                                status: "verify_mismatch".to_string(),
                                expected: expected_str,
                                verified: actual
                                    .map(|v| format!("DWORD(0x{v:08X} / {v})"))
                                    .unwrap_or_else(|| "<INHERITED>".to_string()),
                                ok: false,
                                message: Some(
                                    "NVAPI DRS app profile setting readback did not match snapshot value."
                                        .to_string(),
                                ),
                            });
                        }
                        Err(err) => {
                            failed += 1;
                            results.push(RevertItemResult {
                                target,
                                status: "verify_failed".to_string(),
                                expected: expected_str,
                                verified: "<READ_ERROR>".to_string(),
                                ok: false,
                                message: Some(err),
                            });
                        }
                    }
                }
                RevertOperation::DnsConfigRestore {
                    interface_index,
                    previous_ipv4,
                    previous_ipv6,
                    previous_ipv4_dhcp,
                    previous_ipv6_dhcp,
                    previous_doh_template,
                    ..
                } => {
                    let expected_str = if *previous_ipv4_dhcp {
                        "DHCP (Automatic)".to_string()
                    } else {
                        format!(
                            "{}{}",
                            previous_ipv4.join(", "),
                            if previous_doh_template.is_some() {
                                " [DoH]"
                            } else {
                                ""
                            }
                        )
                    };

                    let Some(dns_ctl) = dns else {
                        failed += 1;
                        results.push(RevertItemResult {
                            target,
                            status: "dns_handler_unavailable".to_string(),
                            expected: expected_str,
                            verified: "<NOT_EXECUTED>".to_string(),
                            ok: false,
                            message: Some(
                                "DnsControl backend was not provided for snapshot revert."
                                    .to_string(),
                            ),
                        });
                        continue;
                    };

                    let restore_v4: &[String] = if *previous_ipv4_dhcp {
                        &[]
                    } else {
                        previous_ipv4.as_slice()
                    };
                    let restore_v6: &[String] = if *previous_ipv6_dhcp {
                        &[]
                    } else {
                        previous_ipv6.as_slice()
                    };
                    let restore_doh = if *previous_ipv4_dhcp {
                        None
                    } else {
                        previous_doh_template.as_deref()
                    };

                    if let Err(err) = dns_ctl.apply_adapter_dns(
                        *interface_index,
                        restore_v4,
                        restore_v6,
                        restore_doh,
                    ) {
                        failed += 1;
                        results.push(RevertItemResult {
                            target,
                            status: "write_failed".to_string(),
                            expected: expected_str,
                            verified: "<UNVERIFIED>".to_string(),
                            ok: false,
                            message: Some(err),
                        });
                        continue;
                    }
                    let _ = dns_ctl.flush_dns_cache();

                    match dns_ctl.read_adapter_dns(*interface_index) {
                        Ok(actual) => {
                            let v4_ok = if *previous_ipv4_dhcp {
                                actual.ipv4_dhcp
                            } else {
                                !actual.ipv4_dhcp && actual.ipv4_servers == *previous_ipv4
                            };
                            let v6_ok = if *previous_ipv6_dhcp || previous_ipv6.is_empty() {
                                true
                            } else {
                                !actual.ipv6_dhcp && actual.ipv6_servers == *previous_ipv6
                            };
                            let doh_ok = if *previous_ipv4_dhcp {
                                true
                            } else if previous_doh_template.is_some() {
                                actual.doh_enabled
                            } else {
                                !actual.doh_enabled
                            };
                            let ok = v4_ok && v6_ok && doh_ok;
                            let verified_str = if actual.ipv4_dhcp {
                                "DHCP (Automatic)".to_string()
                            } else {
                                format!(
                                    "{}{}",
                                    actual.ipv4_servers.join(", "),
                                    if actual.doh_enabled { " [DoH]" } else { "" }
                                )
                            };
                            if ok {
                                succeeded += 1;
                                results.push(RevertItemResult {
                                    target,
                                    status: "restored_verified".to_string(),
                                    expected: expected_str,
                                    verified: verified_str,
                                    ok: true,
                                    message: None,
                                });
                            } else {
                                failed += 1;
                                results.push(RevertItemResult {
                                    target,
                                    status: "verify_mismatch".to_string(),
                                    expected: expected_str,
                                    verified: verified_str,
                                    ok: false,
                                    message: Some(
                                        "Adapter DNS readback did not match snapshot servers."
                                            .to_string(),
                                    ),
                                });
                            }
                        }
                        Err(err) => {
                            failed += 1;
                            results.push(RevertItemResult {
                                target,
                                status: "verify_failed".to_string(),
                                expected: expected_str,
                                verified: "<READ_ERROR>".to_string(),
                                ok: false,
                                message: Some(err),
                            });
                        }
                    }
                }
                RevertOperation::PowerCfgRestore { .. }
                | RevertOperation::ServiceStartModeRestore { .. }
                | RevertOperation::NicParamRestore { .. } => {
                    failed += 1;
                    results.push(RevertItemResult {
                        target,
                        status: "deferred_slice".to_string(),
                        expected: "Revert handler scheduled for later slice".to_string(),
                        verified: "<NOT_EXECUTED>".to_string(),
                        ok: false,
                        message: Some(
                            "Legacy/non-registry revert handler not active in this slice"
                                .to_string(),
                        ),
                    });
                }
            }
        }

        let total = results.len();
        Ok(RevertReport {
            snapshot_id: entry.id,
            snapshot_label: entry.label,
            total,
            succeeded,
            failed,
            all_verified: failed == 0,
            results,
        })
    }
}

/// Locale-resilient classifier for `Checkpoint-Computer` PowerShell output
/// (handles English, German, Turkish, French, Spanish, and universal numeric codes).
pub fn classify_restore_point_output(
    success: bool,
    status_display: &str,
    description: String,
    stdout: &str,
    stderr: &str,
) -> RestorePointResult {
    let combined = format!("{stdout}\n{stderr}");
    // Strip U+0307 combining dot above produced by lowercasing Turkish dotted capital 'İ'.
    let lower = combined
        .to_lowercase()
        .replace('\u{0307}', "")
        .replace('ı', "i");

    let throttled = lower.contains("already been created")
        || lower.contains("within the past 24 hours")
        || lower.contains("1440")
        || lower.contains("frequency")
        || lower.contains("bereits ein neuer")
        || lower.contains("son 24 saat");
    let disabled = lower.contains("cannot create a restore point")
        || lower.contains("system protection")
        || lower.contains("systemschutz")
        || lower.contains("sistem korumas")
        || lower.contains("protection du système")
        || lower.contains("protección del sistema")
        || lower.contains("disabled")
        || lower.contains("deaktiviert")
        || lower.contains("devre dişi")
        || lower.contains("devre disi")
        || lower.contains("0x80042302")
        || lower.contains("1058");
    let access_denied = lower.contains("access is denied")
        || lower.contains("0x80070005")
        || lower.contains("zugriff verweigert")
        || lower.contains("erişim engellendi")
        || lower.contains("erisim engellendi")
        || lower.contains("accès refusé")
        || lower.contains("acceso denegado")
        || lower.contains("administrator")
        || lower.contains("yönetici")
        || lower.contains("privilege");

    if success && !throttled {
        RestorePointResult {
            ok: true,
            description,
            message: "Windows System Restore Point created successfully.".to_string(),
            throttled: false,
            system_protection_disabled: false,
        }
    } else if throttled {
        RestorePointResult {
            ok: false,
            description,
            message: "Windows 24-hour restore point frequency throttle is active. A restore point was already created recently; JSON snapshots remain available.".to_string(),
            throttled: true,
            system_protection_disabled: false,
        }
    } else if disabled {
        RestorePointResult {
            ok: false,
            description,
            message: "System Protection appears disabled for the OS drive. Enable it in System Properties (sysdm.cpl) -> System Protection to create restore points.".to_string(),
            throttled: false,
            system_protection_disabled: true,
        }
    } else if access_denied {
        RestorePointResult {
            ok: false,
            description,
            message: "Administrator elevation is required to create a Windows System Restore Point.".to_string(),
            throttled: false,
            system_protection_disabled: false,
        }
    } else {
        let detail = if !stderr.is_empty() {
            stderr.to_string()
        } else if !stdout.is_empty() {
            stdout.to_string()
        } else {
            format!("PowerShell exited with status {status_display}")
        };
        RestorePointResult {
            ok: false,
            description,
            message: detail,
            throttled: false,
            system_protection_disabled: false,
        }
    }
}

/// Creates a Windows System Restore Point via PowerShell `Checkpoint-Computer`.
/// Cleanly surfaces common Windows failure modes (System Protection disabled,
/// 24-hour frequency throttle, missing administrator elevation).
pub fn create_restore_point(description: &str) -> RestorePointResult {
    let clean_desc = description
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string();
    let final_desc = if clean_desc.is_empty() {
        "Mafius Tweaking Util Pre-Tweak Restore Point".to_string()
    } else {
        clean_desc
    };

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let escaped = final_desc.replace('\'', "''");
        let ps_cmd = format!(
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; $ErrorActionPreference='Stop'; Checkpoint-Computer -Description '{escaped}' -RestorePointType 'MODIFY_SETTINGS'"
        );

        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps_cmd])
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        match output {
            Ok(out) => {
                let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                classify_restore_point_output(
                    out.status.success(),
                    &out.status.to_string(),
                    final_desc,
                    &stdout,
                    &stderr,
                )
            }
            Err(e) => RestorePointResult {
                ok: false,
                description: final_desc,
                message: format!("Failed to invoke PowerShell Checkpoint-Computer: {e}"),
                throttled: false,
                system_protection_disabled: false,
            },
        }
    }

    #[cfg(not(windows))]
    {
        RestorePointResult {
            ok: false,
            description: final_desc,
            message: "System Restore Points are only supported on Windows.".to_string(),
            throttled: false,
            system_protection_disabled: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MockSystemStore;
    use crate::types::RegHive;

    #[test]
    fn capture_apply_and_revert_all_value_types_including_not_present() {
        let tmp = tempfile::tempdir().expect("create temp dir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();

        let base_path = r"SOFTWARE\MafiusTweakingUtil\Test";
        let orig_dword = RegValue::Dword(2);
        let orig_qword = RegValue::Qword(0x0000_0001_0000_0042);
        let orig_string = RegValue::String("HighPerformance".to_string());
        let orig_binary = RegValue::Binary(vec![0xDE, 0xAD, 0xBE, 0xEF]);

        store.seed(RegHive::Hklm, base_path, "DwordKey", orig_dword.clone());
        store.seed(RegHive::Hklm, base_path, "QwordKey", orig_qword.clone());
        store.seed(RegHive::Hkcu, base_path, "StringKey", orig_string.clone());
        store.seed(RegHive::Hklm, base_path, "BinaryKey", orig_binary.clone());

        let actions = vec![
            TweakAction::RegistrySet {
                hive: RegHive::Hklm,
                path: base_path.to_string(),
                name: "DwordKey".to_string(),
                value: RegValue::Dword(6),
            },
            TweakAction::RegistrySet {
                hive: RegHive::Hklm,
                path: base_path.to_string(),
                name: "QwordKey".to_string(),
                value: RegValue::Qword(99),
            },
            TweakAction::RegistrySet {
                hive: RegHive::Hkcu,
                path: base_path.to_string(),
                name: "StringKey".to_string(),
                value: RegValue::String("GamingMode".to_string()),
            },
            TweakAction::RegistrySet {
                hive: RegHive::Hklm,
                path: base_path.to_string(),
                name: "BinaryKey".to_string(),
                value: RegValue::Binary(vec![0x01, 0x02]),
            },
            TweakAction::RegistrySet {
                hive: RegHive::Hklm,
                path: base_path.to_string(),
                name: "NewKey".to_string(),
                value: RegValue::Dword(1),
            },
            TweakAction::RegistryDelete {
                hive: RegHive::Hklm,
                path: base_path.to_string(),
                name: "DwordKey".to_string(),
            },
        ];

        let snap = mgr
            .capture_before_apply(&store, "Slice1 Roundtrip Test", &actions)
            .expect("capture snapshot");
        assert_eq!(snap.changes.len(), 6);

        let listed = mgr.list_snapshots().expect("list snapshots");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, snap.id);
        assert_eq!(listed[0].label, "Slice1 Roundtrip Test");

        for action in &actions {
            match action {
                TweakAction::RegistrySet {
                    hive,
                    path,
                    name,
                    value,
                } => store.write_reg(*hive, path, name, value).expect("apply set"),
                TweakAction::RegistryDelete { hive, path, name } => {
                    store.delete_reg(*hive, path, name).expect("apply delete")
                }
                _ => {}
            }
        }

        assert_eq!(
            store.read_reg(RegHive::Hklm, base_path, "DwordKey").unwrap(),
            RegValue::NotPresent
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, base_path, "NewKey").unwrap(),
            RegValue::Dword(1)
        );
        assert_eq!(
            store.read_reg(RegHive::Hkcu, base_path, "StringKey").unwrap(),
            RegValue::String("GamingMode".to_string())
        );

        let report = mgr
            .revert_snapshot(&store, &snap.id)
            .expect("revert snapshot");
        assert!(report.all_verified, "report should be fully verified: {report:?}");
        assert_eq!(report.total, 6);
        assert_eq!(report.succeeded, 6);
        assert_eq!(report.failed, 0);

        assert_eq!(
            store.read_reg(RegHive::Hklm, base_path, "DwordKey").unwrap(),
            orig_dword
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, base_path, "QwordKey").unwrap(),
            orig_qword
        );
        assert_eq!(
            store.read_reg(RegHive::Hkcu, base_path, "StringKey").unwrap(),
            orig_string
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, base_path, "BinaryKey").unwrap(),
            orig_binary
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, base_path, "NewKey").unwrap(),
            RegValue::NotPresent
        );
        assert_eq!(store.len(), 4);
    }

    #[test]
    fn snapshot_rejects_path_traversal_ids() {
        let tmp = tempfile::tempdir().expect("create temp dir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();

        let err = mgr.revert_snapshot(&store, "../evil").unwrap_err();
        assert!(matches!(err, SnapshotError::InvalidId(_)));
        let err2 = mgr.load_snapshot("a/b").unwrap_err();
        assert!(matches!(err2, SnapshotError::InvalidId(_)));
    }

    #[test]
    fn revert_deletes_newly_created_registry_keys_but_preserves_preexisting_keys() {
        let tmp = tempfile::tempdir().expect("create temp dir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();

        // Pre-existing parent key
        let parent_root = r"SOFTWARE\Policies\Microsoft\Windows";
        store.seed_key(RegHive::Hklm, parent_root);
        // Pre-existing empty sibling key that must NOT be deleted on revert
        let preexisting_empty = r"SOFTWARE\Policies\Microsoft\Windows\ExistingEmpty";
        store.seed_key(RegHive::Hklm, preexisting_empty);

        // Newly created nested path (two new subkey levels: GameDVR + Nested)
        let new_nested_path = r"SOFTWARE\Policies\Microsoft\Windows\GameDVR\Nested";
        let actions = vec![
            TweakAction::RegistrySet {
                hive: RegHive::Hklm,
                path: new_nested_path.to_string(),
                name: "ValA".to_string(),
                value: RegValue::Dword(0),
            },
            TweakAction::RegistrySet {
                hive: RegHive::Hklm,
                path: new_nested_path.to_string(),
                name: "ValB".to_string(),
                value: RegValue::Dword(1),
            },
            TweakAction::RegistrySet {
                hive: RegHive::Hklm,
                path: preexisting_empty.to_string(),
                name: "TempVal".to_string(),
                value: RegValue::Dword(42),
            },
        ];

        let snap = mgr
            .capture_before_apply(&store, "Created Keys Test", &actions)
            .expect("capture");

        // Apply all actions (creating the new nested keys)
        for action in &actions {
            if let TweakAction::RegistrySet {
                hive,
                path,
                name,
                value,
            } = action
            {
                store.write_reg(*hive, path, name, value).expect("write");
            }
        }
        assert!(store.key_exists(RegHive::Hklm, new_nested_path).unwrap());
        assert!(store
            .key_exists(RegHive::Hklm, r"SOFTWARE\Policies\Microsoft\Windows\GameDVR")
            .unwrap());

        // Revert must delete all values AND prune the newly created nested keys,
        // while keeping the pre-existing parent and pre-existing empty key intact.
        let report = mgr.revert_snapshot(&store, &snap.id).expect("revert");
        assert!(report.all_verified, "report: {report:?}");
        assert_eq!(
            store.read_reg(RegHive::Hklm, new_nested_path, "ValA").unwrap(),
            RegValue::NotPresent
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, new_nested_path, "ValB").unwrap(),
            RegValue::NotPresent
        );
        assert!(
            !store.key_exists(RegHive::Hklm, new_nested_path).unwrap(),
            "newly created leaf subkey must be removed on revert"
        );
        assert!(
            !store
                .key_exists(RegHive::Hklm, r"SOFTWARE\Policies\Microsoft\Windows\GameDVR")
                .unwrap(),
            "newly created intermediate subkey must be removed on revert"
        );
        assert!(
            store.key_exists(RegHive::Hklm, parent_root).unwrap(),
            "pre-existing parent key must remain"
        );
        assert!(
            store.key_exists(RegHive::Hklm, preexisting_empty).unwrap(),
            "pre-existing empty key must NOT be deleted on revert"
        );
    }

    #[test]
    fn revert_powercfg_none_previous_verifies_override_deletion() {
        let tmp = tempfile::tempdir().expect("create temp dir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        let power = crate::tweaks::power::MockPowerControl::new_with_balanced();

        let scheme = crate::tweaks::power::SCHEME_BALANCED;
        let sub = crate::tweaks::power::SUB_PROCESSOR;
        let setting = crate::tweaks::power::SETTING_PERFEPP;
        let user_path = format!(
            r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes\{scheme}\{sub}\{setting}"
        );
        store.seed(RegHive::Hklm, &user_path, "ACSettingIndex", RegValue::Dword(5000));

        let snap = mgr
            .record_snapshot(
                "Power None Override",
                vec![RevertOperation::PowerCfgSetAc {
                    scheme_guid: scheme.to_string(),
                    subgroup_guid: sub.to_string(),
                    setting_guid: setting.to_string(),
                    previous_value: None,
                }],
            )
            .expect("record");

        let report = mgr
            .revert_snapshot_with_power(&store, Some(&power), &snap.id)
            .expect("revert");
        assert!(report.all_verified, "report: {report:?}");
        assert_eq!(report.results[0].status, "deleted_verified");
        assert_eq!(
            store
                .read_reg(RegHive::Hklm, &user_path, "ACSettingIndex")
                .unwrap(),
            RegValue::NotPresent
        );
        assert!(!store.key_exists(RegHive::Hklm, &user_path).unwrap());
    }

    #[test]
    fn classify_restore_point_handles_german_and_turkish_locales() {
        // German 24h throttle warning (exits 0 with warning text)
        let de_throttle = classify_restore_point_output(
            true,
            "exit code: 0",
            "Test".to_string(),
            "WARNUNG: Es wurde bereits ein neuer Systemwiederherstellungspunkt innerhalb der letzten 1440 Minuten erstellt.",
            "",
        );
        assert!(!de_throttle.ok);
        assert!(de_throttle.throttled);

        // Turkish System Protection disabled
        let tr_disabled = classify_restore_point_output(
            false,
            "exit code: 1",
            "Test".to_string(),
            "",
            "Sistem koruması sürücüde devre dışı bırakıldı (0x80042302).",
        );
        assert!(!tr_disabled.ok);
        assert!(tr_disabled.system_protection_disabled);

        // German Access Denied
        let de_denied = classify_restore_point_output(
            false,
            "exit code: 1",
            "Test".to_string(),
            "",
            "Zugriff verweigert.",
        );
        assert!(!de_denied.ok);
        assert!(de_denied.message.contains("Administrator"));

        // Turkish Access Denied (including uppercase Turkish dotted-İ)
        let tr_denied = classify_restore_point_output(
            false,
            "exit code: 1",
            "Test".to_string(),
            "",
            "ERİŞİM ENGELLENDİ. YÖNETİCİ OLARAK ÇALIŞTIRIN.",
        );
        assert!(!tr_denied.ok);
        assert!(tr_denied.message.contains("Administrator"));

        let tr_upper_disabled = classify_restore_point_output(
            false,
            "exit code: 1",
            "Test".to_string(),
            "",
            "SİSTEM KORUMASI DEVRE DIŞI",
        );
        assert!(!tr_upper_disabled.ok);
        assert!(tr_upper_disabled.system_protection_disabled);
    }

    #[test]
    fn list_snapshots_handles_empty_dir_truncated_json_and_invalid_utf8() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let empty_mgr = SnapshotManager::new(tmp.path().join("does_not_exist"));
        assert!(empty_mgr.list_snapshots().unwrap().is_empty());

        let mgr = SnapshotManager::new(tmp.path());
        let valid = mgr
            .record_snapshot(
                "Good Snapshot",
                vec![RevertOperation::RegistryRestore {
                    hive: RegHive::Hkcu,
                    path: r"Software\MafiusTest".to_string(),
                    name: "Val".to_string(),
                    previous: RegValue::Dword(1),
                    created_keys: Vec::new(),
                }],
            )
            .expect("record valid");

        // Truncated/malformed JSON
        fs::write(tmp.path().join("snap-bad-json.json"), b"{ \"id\": \"trunc").unwrap();
        // Invalid UTF-8 binary garbage with .json extension
        fs::write(tmp.path().join("snap-bad-utf8.json"), [0xFF, 0xFE, 0x80, 0xC3, 0x28]).unwrap();
        // Hidden temp file should also be ignored
        fs::write(tmp.path().join(".partial.json"), b"{}").unwrap();

        let listed = mgr.list_snapshots().expect("list must succeed despite bad files");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, valid.id);
    }

    #[test]
    fn mixed_multi_subsystem_lifo_rollback_across_all_five_backends() {
        use crate::tweaks::dns::{AdapterDnsSnapshot, DnsControl, MockDnsControl};
        use crate::tweaks::gpu_security::{MockNvDrsControl, NvDrsControl};
        use crate::tweaks::power::{MockPowerControl, PowerControl, SCHEME_BALANCED, SUB_PROCESSOR, SETTING_PERFEPP};
        use crate::tweaks::services::MockTaskControl;

        let tmp = tempfile::tempdir().expect("temp dir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        let power = MockPowerControl::new_with_balanced();
        let tasks = MockTaskControl::new();
        let nvdrs = MockNvDrsControl::new(true);
        let dns = MockDnsControl::new(vec![AdapterDnsSnapshot {
            interface_index: 9,
            interface_guid: "{12345678-1234-1234-1234-1234567890AB}".to_string(),
            adapter_name: "Ethernet".to_string(),
            ipv4_servers: vec!["1.1.1.1".to_string(), "1.0.0.1".to_string()],
            ipv6_servers: vec!["2606:4700:4700::1111".to_string()],
            ipv4_dhcp: false,
            ipv6_dhcp: false,
            doh_enabled: true,
            link_up: Some(true),
        }]);

        // Seed mutated state across all 5 subsystems
        let reg_path = r"Software\MafiusLifo\Leaf";
        store.seed(RegHive::Hkcu, reg_path, "Temp", RegValue::Dword(99));
        let created_key = r"Software\MafiusLifo\Leaf".to_string();
        power.set_ac_value(SCHEME_BALANCED, SUB_PROCESSOR, SETTING_PERFEPP, 0).unwrap();
        let task_path = r"\Microsoft\Windows\TestTask";
        tasks.seed(task_path, false);
        nvdrs.seed_base(0x1057_EB71, 1);
        dns.apply_adapter_dns(9, &["8.8.8.8".into()], &[], None).unwrap();

        // LIFO: last op in Vec executes FIRST on revert.
        // Put RegistryRestore (prev=1) BEFORE RegistryRestore (prev=2) so LIFO ends at 1.
        let snap = mgr
            .record_snapshot(
                "Mixed 5-Subsystem LIFO",
                vec![
                    RevertOperation::RegistryRestore {
                        hive: RegHive::Hkcu,
                        path: reg_path.to_string(),
                        name: "OrderTest".to_string(),
                        previous: RegValue::Dword(1),
                        created_keys: Vec::new(),
                    },
                    RevertOperation::RegistryRestore {
                        hive: RegHive::Hkcu,
                        path: reg_path.to_string(),
                        name: "OrderTest".to_string(),
                        previous: RegValue::Dword(2),
                        created_keys: Vec::new(),
                    },
                    RevertOperation::RegistryRestore {
                        hive: RegHive::Hkcu,
                        path: reg_path.to_string(),
                        name: "Temp".to_string(),
                        previous: RegValue::NotPresent,
                        created_keys: vec![created_key],
                    },
                    RevertOperation::PowerCfgSetAc {
                        scheme_guid: SCHEME_BALANCED.to_string(),
                        subgroup_guid: SUB_PROCESSOR.to_string(),
                        setting_guid: SETTING_PERFEPP.to_string(),
                        previous_value: Some(50),
                    },
                    RevertOperation::ScheduledTaskState {
                        task_path: task_path.to_string(),
                        previous_enabled: true,
                    },
                    RevertOperation::NvDrsBaseDword {
                        setting_id: 0x1057_EB71,
                        previous_value: None,
                    },
                    RevertOperation::DnsConfigRestore {
                        interface_index: 9,
                        interface_guid: "{12345678-1234-1234-1234-1234567890AB}".to_string(),
                        adapter_name: "Ethernet".to_string(),
                        previous_ipv4: vec!["1.1.1.1".to_string(), "1.0.0.1".to_string()],
                        previous_ipv6: vec!["2606:4700:4700::1111".to_string()],
                        previous_ipv4_dhcp: false,
                        previous_ipv6_dhcp: false,
                        previous_doh_template: Some("https://cloudflare-dns.com/dns-query".to_string()),
                    },
                ],
            )
            .expect("record mixed snapshot");

        let report = mgr
            .revert_snapshot_all(&store, Some(&power), Some(&tasks), Some(&nvdrs), Some(&dns), &snap.id)
            .expect("revert mixed");
        assert!(report.all_verified, "report: {report:?}");
        assert_eq!(report.total, 7);
        assert_eq!(report.succeeded, 7);
        // Verify LIFO ordering: OrderTest was first reverted to 2, then finally to 1.
        assert_eq!(
            store.read_reg(RegHive::Hkcu, reg_path, "OrderTest").unwrap(),
            RegValue::Dword(1)
        );
        assert_eq!(store.read_reg(RegHive::Hkcu, reg_path, "Temp").unwrap(), RegValue::NotPresent);
        assert_eq!(power.read_ac_value(&store, SCHEME_BALANCED, SUB_PROCESSOR, SETTING_PERFEPP).unwrap(), Some(50));
        assert_eq!(tasks.get(task_path), Some(true));
        assert_eq!(nvdrs.read_base_dword(0x1057_EB71).unwrap(), None);
        let after_dns = dns.read_adapter_dns(9).unwrap();
        assert_eq!(after_dns.ipv4_servers, vec!["1.1.1.1", "1.0.0.1"]);
        assert_eq!(after_dns.ipv6_servers, vec!["2606:4700:4700::1111"]);
        assert!(after_dns.doh_enabled);
    }

    #[test]
    fn dns_revert_fails_verification_when_doh_or_ipv6_not_restored() {
        use crate::tweaks::dns::{AdapterDnsSnapshot, DnsControl, FlushDnsResult};

        struct BrokenDohDnsMock;
        impl DnsControl for BrokenDohDnsMock {
            fn list_adapters_dns(&self) -> Result<Vec<AdapterDnsSnapshot>, String> {
                Ok(Vec::new())
            }
            fn read_adapter_dns(&self, interface_index: u32) -> Result<AdapterDnsSnapshot, String> {
                Ok(AdapterDnsSnapshot {
                    interface_index,
                    interface_guid: "{AAAA}".into(),
                    adapter_name: "NIC".into(),
                    ipv4_servers: vec!["1.1.1.1".into()],
                    ipv6_servers: Vec::new(), // dropped!
                    ipv4_dhcp: false,
                    ipv6_dhcp: false,
                    doh_enabled: false, // dropped!
                    link_up: Some(true),
                })
            }
            fn apply_adapter_dns(
                &self,
                _interface_index: u32,
                _ipv4_servers: &[String],
                _ipv6_servers: &[String],
                _doh_template: Option<&str>,
            ) -> Result<Option<String>, String> {
                Ok(None)
            }
            fn flush_dns_cache(&self) -> Result<FlushDnsResult, String> {
                Ok(FlushDnsResult { ok: true, message: "ok".into() })
            }
        }

        let tmp = tempfile::tempdir().expect("temp dir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        let snap = mgr
            .record_snapshot(
                "Broken DoH Verify",
                vec![RevertOperation::DnsConfigRestore {
                    interface_index: 5,
                    interface_guid: "{AAAA}".into(),
                    adapter_name: "NIC".into(),
                    previous_ipv4: vec!["1.1.1.1".into()],
                    previous_ipv6: vec!["2606:4700:4700::1111".into()],
                    previous_ipv4_dhcp: false,
                    previous_ipv6_dhcp: false,
                    previous_doh_template: Some("https://cloudflare-dns.com/dns-query".into()),
                }],
            )
            .unwrap();

        let report = mgr
            .revert_snapshot_all(&store, None, None, None, Some(&BrokenDohDnsMock), &snap.id)
            .unwrap();
        assert!(!report.all_verified);
        assert_eq!(report.results[0].status, "verify_mismatch");
    }
}
