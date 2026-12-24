use crate::snapshot::SnapshotManager;
use crate::store::SystemStore;
use crate::types::{ApplyItemResult, RegHive, RegValue, RevertOperation, TweakDiffItem};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const RUN_KEY_PATH: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
pub const RUN_WOW64_KEY_PATH: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
pub const STARTUP_APPROVED_RUN_PATH: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
pub const STARTUP_APPROVED_RUN32_PATH: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32";

/// Task Manager native enabled state (`REG_BINARY`, 12 bytes, even first byte).
pub const STARTUP_ENABLED_BYTES: [u8; 12] = [0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// Task Manager native disabled state (`REG_BINARY`, 12 bytes, odd first byte).
pub const STARTUP_DISABLED_BYTES: [u8; 12] = [0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupScope {
    HkcuRun,
    HklmRun,
    HklmRun32,
}

impl StartupScope {
    pub const ALL: [StartupScope; 3] = [
        StartupScope::HkcuRun,
        StartupScope::HklmRun,
        StartupScope::HklmRun32,
    ];

    pub fn hive(self) -> RegHive {
        match self {
            StartupScope::HkcuRun => RegHive::Hkcu,
            StartupScope::HklmRun | StartupScope::HklmRun32 => RegHive::Hklm,
        }
    }

    pub fn run_path(self) -> &'static str {
        match self {
            StartupScope::HkcuRun | StartupScope::HklmRun => RUN_KEY_PATH,
            StartupScope::HklmRun32 => RUN_WOW64_KEY_PATH,
        }
    }

    pub fn approval_path(self) -> &'static str {
        match self {
            StartupScope::HkcuRun | StartupScope::HklmRun => STARTUP_APPROVED_RUN_PATH,
            StartupScope::HklmRun32 => STARTUP_APPROVED_RUN32_PATH,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            StartupScope::HkcuRun => "hkcu_run",
            StartupScope::HklmRun => "hklm_run",
            StartupScope::HklmRun32 => "hklm_run32",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupTag {
    Protected,
    Bloat,
    PeripheralSuite,
    Normal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartupEntry {
    pub id: String,
    pub name: String,
    pub command: String,
    pub scope: StartupScope,
    pub hive: RegHive,
    pub run_path: String,
    pub approval_path: String,
    pub enabled: bool,
    pub approved_raw: Option<Vec<u8>>,
    pub protected: bool,
    pub tag: StartupTag,
    pub tag_label: Option<String>,
    pub tag_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartupEdit {
    pub scope: StartupScope,
    pub name: String,
    pub enabled: bool,
}

pub struct PlannedStartupWrite {
    pub tweak_label: String,
    pub hive: RegHive,
    pub approval_path: String,
    pub name: String,
    pub previous_raw: RegValue,
    pub desired_value: RegValue,
    pub diff: TweakDiffItem,
}

/// Decodes Windows `StartupApproved` 12-byte `REG_BINARY` state.
/// Absent or even first byte (`b[0] % 2 == 0`, e.g. `0x02`/`0x06`) = Enabled.
/// Odd first byte (`b[0] % 2 == 1`, e.g. `0x03`/`0x07`) = Disabled.
pub fn decode_startup_approved(value: &RegValue) -> bool {
    match value {
        RegValue::NotPresent => true,
        RegValue::Binary(bytes) => bytes.first().map(|b| b % 2 == 0).unwrap_or(true),
        _ => true,
    }
}

/// Encodes enabled/disabled into a canonical 12-byte Task Manager `StartupApproved` blob.
pub fn encode_startup_approved(enabled: bool) -> Vec<u8> {
    if enabled {
        STARTUP_ENABLED_BYTES.to_vec()
    } else {
        STARTUP_DISABLED_BYTES.to_vec()
    }
}

fn format_bytes_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Hard-protected anti-cheat, Windows Security, and core audio/tray driver tokens.
/// Matched against normalized (Unicode-lowered, Turkish İ/ı-folded, quote/separator-stripped)
/// forms of both the value name and command path so casing, quoting, or spacing cannot bypass it.
const PROTECTED_TOKENS: &[(&str, &str)] = &[
    ("vgtray", "Riot Vanguard tray monitor (anti-cheat)"),
    ("vanguard", "Riot Vanguard anti-cheat"),
    ("faceit", "FACEIT Anti-Cheat"),
    ("easyanticheat", "Easy Anti-Cheat"),
    ("battleye", "BattlEye Anti-Cheat"),
    ("beservice", "BattlEye Anti-Cheat"),
    ("bedaisy", "BattlEye Anti-Cheat"),
    ("securityhealth", "Windows Security health tray"),
    ("windowsdefender", "Windows Defender"),
    ("msascui", "Windows Defender notification tray"),
    ("rtkauduservice", "Realtek core audio service tray"),
];

fn normalize_protection_text(raw: &str) -> String {
    let lowered = raw
        .to_lowercase()
        .replace('\u{0307}', "")
        .replace('ı', "i");
    lowered
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

pub fn protected_reason(name: &str, command: &str) -> Option<&'static str> {
    let name_norm = normalize_protection_text(name);
    let cmd_norm = normalize_protection_text(command);
    for &(token, reason) in PROTECTED_TOKENS {
        if name_norm.contains(token) || cmd_norm.contains(token) {
            return Some(reason);
        }
    }
    None
}

pub fn is_protected_startup(name: &str, command: &str) -> bool {
    protected_reason(name, command).is_some()
}

pub fn ensure_startup_not_protected(name: &str, command: &str) -> Result<(), String> {
    if let Some(reason) = protected_reason(name, command) {
        return Err(format!(
            "Refused: '{name}' is hard-protected ({reason}) and cannot be toggled."
        ));
    }
    Ok(())
}

/// Classifies known frame-time killers, overlays, RGB suites, and optional peripheral suites.
pub fn classify_startup(name: &str, command: &str) -> (StartupTag, Option<&'static str>, Option<&'static str>) {
    if let Some(reason) = protected_reason(name, command) {
        return (StartupTag::Protected, Some("Protected"), Some(reason));
    }

    let combined = format!(
        "{} {}",
        name.to_ascii_lowercase(),
        command.to_ascii_lowercase()
    );

    // Logitech G HUB is tagged separately as optional since users may rely on headset/mouse profiles.
    if combined.contains("lghub")
        || combined.contains("g hub")
        || combined.contains("logitech g hub")
    {
        return (
            StartupTag::PeripheralSuite,
            Some("Peripheral Suite"),
            Some("Optional: Logitech G HUB can add background polling/overlay overhead, but keep it enabled if you rely on headset EQ or mouse DPI/macro profiles."),
        );
    }

    const BLOAT_RULES: &[(&[&str], &str, &str)] = &[
        (
            &[
                "razer synapse",
                "razersynapse",
                "rzsynapse",
                "synapse3",
                "synapse4",
                "razer cortex",
                "razercortex",
                "rzcortex",
                "cortexlauncher",
                "razercentral",
                "razer\\synapse",
                "razer\\cortex",
            ],
            "Overlay / RGB",
            "Razer Synapse/Cortex runs persistent Chromium/telemetry/overlay helpers that can cause DPC latency and frame-time spikes.",
        ),
        (
            &[
                "armoury crate",
                "armourycrate",
                "aura sync",
                "aurasync",
                "lightningservice",
                "asus_framework",
                "acpowernotification",
                "aacsetup",
            ],
            "RGB / Suite",
            "ASUS Armoury Crate/Aura polls SMBus sensors and RGB lighting controllers continuously, frequently causing micro-stutters.",
        ),
        (
            &["icue", "corsair utility engine", "corsair\\corsair icue"],
            "RGB / Suite",
            "Corsair iCUE polls USB HID/SMBus sensors and RGB devices in the background, adding measurable frame-time variance.",
        ),
        (
            &[
                "steelseries gg",
                "steelseriesgg",
                "steelseries engine",
                "steelseriesengine",
                "steelseries moments",
                "steelseries\\gg",
            ],
            "Overlay / Suite",
            "SteelSeries GG runs capture overlays (Moments) and audio/lighting services that can add background CPU spikes.",
        ),
        (
            &["overwolf"],
            "Overlay",
            "Overwolf injects in-game overlays and runs Electron background apps known to increase frame-time hitching.",
        ),
        (
            &[
                "msi center",
                "msicenter",
                "dragon center",
                "dragoncenter",
                "mystic light",
                "mysticlight",
            ],
            "RGB / Suite",
            "MSI Center / Dragon Center runs hardware polling and RGB services that can spike DPC latency during gameplay.",
        ),
        (
            &["nzxt cam", "nzxt_cam", "nzxtcam", "\\nzxt cam\\"],
            "Monitoring / RGB",
            "NZXT CAM continuously polls CPU/GPU/liquid sensors and renders Electron UI overlays.",
        ),
        (
            &[
                "gigabyte control center",
                "gigabyte\\control center",
                "rgb fusion",
                "rgbfusion",
                "aorus engine",
                "aorusengine",
            ],
            "RGB / Suite",
            "Gigabyte Control Center / RGB Fusion runs background polling and lighting services that can cause micro-stutters.",
        ),
    ];

    for &(patterns, label, reason) in BLOAT_RULES {
        if patterns.iter().any(|pat| combined.contains(pat)) {
            return (StartupTag::Bloat, Some(label), Some(reason));
        }
    }

    (StartupTag::Normal, None, None)
}

fn tag_sort_rank(tag: StartupTag) -> u8 {
    match tag {
        StartupTag::Bloat => 0,
        StartupTag::PeripheralSuite => 1,
        StartupTag::Normal => 2,
        StartupTag::Protected => 3,
    }
}

/// Scans `HKCU\...\Run`, `HKLM\...\Run`, and `HKLM\...\WOW6432Node\Run` alongside
/// their matching Task Manager `StartupApproved` approval keys.
pub fn read_startup_entries(store: &dyn SystemStore) -> Result<Vec<StartupEntry>, String> {
    let mut entries = Vec::new();

    for scope in StartupScope::ALL {
        let hive = scope.hive();
        let run_path = scope.run_path();
        let approval_path = scope.approval_path();

        let values = store
            .list_values(hive, run_path)
            .map_err(|e| e.to_string())?;

        for (name, val) in values {
            if name.trim().is_empty() {
                continue;
            }
            let RegValue::String(command) = val else {
                continue;
            };
            if command.trim().is_empty() {
                continue;
            }

            let approval_val = store
                .read_reg(hive, approval_path, &name)
                .map_err(|e| e.to_string())?;
            let enabled = decode_startup_approved(&approval_val);
            let approved_raw = match approval_val {
                RegValue::Binary(bytes) => Some(bytes),
                _ => None,
            };

            let (tag, tag_label, tag_reason) = classify_startup(&name, &command);
            let protected = tag == StartupTag::Protected;

            entries.push(StartupEntry {
                id: format!("{}::{name}", scope.as_str()),
                name,
                command,
                scope,
                hive,
                run_path: run_path.to_string(),
                approval_path: approval_path.to_string(),
                enabled,
                approved_raw,
                protected,
                tag,
                tag_label: tag_label.map(str::to_string),
                tag_reason: tag_reason.map(str::to_string),
            });
        }
    }

    entries.sort_by(|a, b| {
        tag_sort_rank(a.tag)
            .cmp(&tag_sort_rank(b.tag))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            .then_with(|| a.scope.as_str().cmp(b.scope.as_str()))
    });

    Ok(entries)
}

/// Validates and builds non-destructive `StartupApproved` registry diffs.
/// Hard-protected entries are rejected with zero writes. `Run` command paths are never deleted.
pub fn plan_startup_edits(
    store: &dyn SystemStore,
    edits: &[StartupEdit],
) -> Result<Vec<PlannedStartupWrite>, String> {
    if edits.is_empty() {
        return Ok(Vec::new());
    }

    let mut seen = HashSet::new();
    let mut planned = Vec::new();

    for edit in edits {
        let raw_name = edit.name.trim();
        if raw_name.is_empty() || edit.name.contains('\0') {
            return Err("Refused: startup entry name cannot be empty or contain NUL characters.".to_string());
        }
        // Reject crafted edits targeting a hard-protected name even before registry lookup
        // (prevents scope-spoofing probes from silently succeeding).
        ensure_startup_not_protected(raw_name, "")?;

        let dedup_key = (edit.scope, raw_name.to_ascii_lowercase());
        if !seen.insert(dedup_key) {
            continue;
        }
        let hive = edit.scope.hive();
        let run_path = edit.scope.run_path();
        let approval_path = edit.scope.approval_path();

        // Resolve canonical value name from the Run key so crafted case variations never create
        // duplicate StartupApproved value names and always validate the true stored command.
        let run_values = store
            .list_values(hive, run_path)
            .map_err(|e| e.to_string())?;
        let Some((canonical_name, command)) = run_values.into_iter().find_map(|(k, v)| {
            if k.eq_ignore_ascii_case(raw_name) {
                if let RegValue::String(s) = v {
                    return Some((k, s));
                }
            }
            None
        }) else {
            // Skip cleanly if removed externally before apply.
            continue;
        };

        ensure_startup_not_protected(&canonical_name, &command)?;

        let prev_approval = store
            .read_reg(hive, approval_path, &canonical_name)
            .map_err(|e| e.to_string())?;
        let current_enabled = decode_startup_approved(&prev_approval);
        if current_enabled == edit.enabled {
            continue;
        }

        let target_bytes = encode_startup_approved(edit.enabled);
        let desired_value = RegValue::Binary(target_bytes.clone());
        let current_display = match &prev_approval {
            RegValue::NotPresent => "ENABLED (absent)".to_string(),
            RegValue::Binary(b) => format!(
                "{} [{}]",
                if current_enabled { "ENABLED" } else { "DISABLED" },
                format_bytes_hex(b)
            ),
            other => other.display_value(),
        };
        let proposed_display = format!(
            "{} [{}]",
            if edit.enabled { "ENABLED" } else { "DISABLED" },
            format_bytes_hex(&target_bytes)
        );
        let tweak_label = format!("Startup: {canonical_name}");

        planned.push(PlannedStartupWrite {
            tweak_label: tweak_label.clone(),
            hive,
            approval_path: approval_path.to_string(),
            name: canonical_name.clone(),
            previous_raw: prev_approval,
            desired_value,
            diff: TweakDiffItem {
                tweak_label,
                hive,
                path: approval_path.to_string(),
                value_name: canonical_name.clone(),
                target: format!("{hive}\\{approval_path}::{canonical_name}"),
                current_display,
                proposed_display,
                requires_reboot: false,
            },
        });
    }

    Ok(planned)
}

pub fn preview_startup_edits(
    store: &dyn SystemStore,
    edits: &[StartupEdit],
) -> Result<Vec<TweakDiffItem>, String> {
    Ok(plan_startup_edits(store, edits)?
        .into_iter()
        .map(|p| p.diff)
        .collect())
}

pub fn apply_startup_writes(
    store: &dyn SystemStore,
    writes: Vec<PlannedStartupWrite>,
) -> Vec<ApplyItemResult> {
    let mut results = Vec::with_capacity(writes.len());
    for p in writes {
        let expected_display = p.desired_value.display_value();
        let target = p.diff.target.clone();
        if let Err(err) = store.write_reg(p.hive, &p.approval_path, &p.name, &p.desired_value) {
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
        match store.read_reg(p.hive, &p.approval_path, &p.name) {
            Ok(actual) if actual == p.desired_value => results.push(ApplyItemResult {
                tweak_label: p.tweak_label,
                target,
                status: "applied_verified".to_string(),
                expected: expected_display,
                verified: actual.display_value(),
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
                message: Some("StartupApproved binary readback mismatch.".to_string()),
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
    results
}

pub fn apply_startup_edits(
    store: &dyn SystemStore,
    snapshots: &SnapshotManager,
    label: &str,
    edits: &[StartupEdit],
) -> Result<(Option<String>, Vec<ApplyItemResult>), String> {
    let planned = plan_startup_edits(store, edits)?;
    if planned.is_empty() {
        return Ok((None, Vec::new()));
    }
    let revert_ops: Vec<RevertOperation> = planned
        .iter()
        .map(|p| RevertOperation::RegistryRestore {
            hive: p.hive,
            path: p.approval_path.clone(),
            name: p.name.clone(),
            previous: p.previous_raw.clone(),
            created_keys: SnapshotManager::missing_key_ancestors(store, p.hive, &p.approval_path),
        })
        .collect();
    let snap = snapshots
        .record_snapshot(label, revert_ops)
        .map_err(|e| e.to_string())?;
    let results = apply_startup_writes(store, planned);
    Ok((Some(snap.id), results))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MockSystemStore;

    #[test]
    fn startup_approved_binary_codec_handles_even_odd_and_absent() {
        assert!(decode_startup_approved(&RegValue::NotPresent));
        assert!(decode_startup_approved(&RegValue::Binary(vec![
            0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ])));
        assert!(decode_startup_approved(&RegValue::Binary(vec![
            0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ])));
        assert!(!decode_startup_approved(&RegValue::Binary(vec![
            0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ])));
        assert!(!decode_startup_approved(&RegValue::Binary(vec![
            0x07, 0x11, 0x22, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ])));
        assert!(decode_startup_approved(&RegValue::Binary(vec![])));
        // Non-standard lengths (4-byte, 8-byte, >12-byte) must never panic
        assert!(decode_startup_approved(&RegValue::Binary(vec![0x02, 0, 0, 0])));
        assert!(!decode_startup_approved(&RegValue::Binary(vec![0x03, 0, 0, 0])));
        assert!(decode_startup_approved(&RegValue::Binary(vec![0x06, 0, 0, 0, 0, 0, 0, 0])));
        assert!(!decode_startup_approved(&RegValue::Binary(vec![0x07, 0, 0, 0, 0, 0, 0, 0])));
        assert!(decode_startup_approved(&RegValue::Binary(vec![0x02; 20])));
        assert!(!decode_startup_approved(&RegValue::Binary(vec![0x03; 20])));

        assert_eq!(
            encode_startup_approved(true),
            vec![0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            encode_startup_approved(false),
            vec![0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn classifier_protects_anticheats_defender_audio_and_tags_bloat() {
        // Hard-protected
        for (name, cmd) in [
            ("Riot Vanguard", r#""C:\Program Files\Riot Vanguard\vgtray.exe""#),
            ("FACEIT AC", r#""C:\Program Files\FACEIT AC\faceitclient.exe""#),
            ("EasyAntiCheat", r#""C:\Program Files (x86)\EasyAntiCheat\EasyAntiCheat.exe""#),
            ("BattlEye", r#""C:\Program Files (x86)\Common Files\BattlEye\BEService.exe""#),
            ("SecurityHealth", r"%windir%\system32\SecurityHealthSystray.exe"),
            ("Windows Defender", r#""C:\Program Files\Windows Defender\MSASCuiL.exe""#),
            ("RtkAudUService", r#""C:\Windows\System32\RtkAudUService64.exe" -background"#),
        ] {
            let (tag, _, _) = classify_startup(name, cmd);
            assert_eq!(tag, StartupTag::Protected, "must protect {name}");
            assert!(is_protected_startup(name, cmd));
        }

        // Known frame-time / overlay / RGB bloat
        for (name, cmd) in [
            ("RazerSynapse", r#""C:\Program Files (x86)\Razer\Synapse3\WPFUI\Framework\Razer Synapse 3 Host\Razer Synapse 3.exe""#),
            ("RazerCortex", r#""C:\Program Files (x86)\Razer\Razer Cortex\CortexLauncher.exe""#),
            ("ArmouryCrate", r#""C:\Program Files\ASUS\Armoury Crate\ArmouryCrate.exe""#),
            ("iCUE", r#""C:\Program Files\Corsair\Corsair iCUE5 Software\iCUE Launcher.exe""#),
            ("SteelSeriesGG", r#""C:\Program Files\SteelSeries\GG\SteelSeriesGG.exe""#),
            ("Overwolf", r#""C:\Program Files (x86)\Overwolf\OverwolfLauncher.exe""#),
            ("MSI Center", r#""C:\Program Files (x86)\MSI\MSI Center\MSI Center.exe""#),
            ("NZXT CAM", r#""C:\Program Files\NZXT CAM\NZXT CAM.exe""#),
            ("GCC", r#""C:\Program Files\GIGABYTE\Control Center\GCC.exe""#),
        ] {
            let (tag, label, reason) = classify_startup(name, cmd);
            assert_eq!(tag, StartupTag::Bloat, "must tag bloat: {name}");
            assert!(label.is_some() && reason.is_some());
        }

        // Logitech G HUB is tagged as optional PeripheralSuite
        let (ghub_tag, ghub_label, _) =
            classify_startup("LGHUB", r#""C:\Program Files\LGHUB\system_tray\lghub_system_tray.exe""#);
        assert_eq!(ghub_tag, StartupTag::PeripheralSuite);
        assert_eq!(ghub_label, Some("Peripheral Suite"));

        // Normal user app stays untagged
        let (norm_tag, _, _) = classify_startup("Discord", r#""C:\Users\me\AppData\Local\Discord\Update.exe""#);
        assert_eq!(norm_tag, StartupTag::Normal);
    }

    #[test]
    fn hard_protected_startup_entries_are_refused_with_zero_writes() {
        let tmp = tempfile::tempdir().unwrap();
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();

        store.seed(
            RegHive::Hklm,
            RUN_KEY_PATH,
            "Riot Vanguard",
            RegValue::String(r#""C:\Program Files\Riot Vanguard\vgtray.exe""#.into()),
        );
        store.seed(
            RegHive::Hklm,
            RUN_KEY_PATH,
            "SecurityHealth",
            RegValue::String(r"%windir%\system32\SecurityHealthSystray.exe".into()),
        );
        store.seed(
            RegHive::Hklm,
            RUN_KEY_PATH,
            "RtkAudUService",
            RegValue::String(r#""C:\Windows\System32\RtkAudUService64.exe""#.into()),
        );

        for name in ["Riot Vanguard", "SecurityHealth", "RtkAudUService"] {
            let edits = vec![StartupEdit {
                scope: StartupScope::HklmRun,
                name: name.to_string(),
                enabled: false,
            }];
            assert!(preview_startup_edits(&store, &edits).is_err());
            assert!(apply_startup_edits(&store, &mgr, "Blocked", &edits).is_err());
            assert_eq!(
                store
                    .read_reg(RegHive::Hklm, STARTUP_APPROVED_RUN_PATH, name)
                    .unwrap(),
                RegValue::NotPresent
            );
        }
        assert!(mgr.list_snapshots().unwrap().is_empty());
    }

    #[test]
    fn hard_protection_resists_case_quoting_turkish_and_crafted_payloads() {
        let tmp = tempfile::tempdir().unwrap();
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();

        // Adversarial variants: quote-splitting, 8.3 short paths, Turkish dotted-İ, hyphen/space
        for (name, cmd) in [
            ("AudioTray", r#"C:\Windows\System32\Rtk"AudU"Service64.exe"#),
            ("WinSec", r#"C:\PROGRA~1\WINDOW~1\MSASCuiL.exe"#),
            ("DefTray", r#""C:\Program Files\Windows" "Defender\tray.exe""#),
            ("EAC", r#""C:\Games\Easy Anti-Cheat\launcher.exe""#),
            ("BE", r#""C:\Program Files\Common Files\BEService.exe""#),
            ("SecurİtyHealth", r"%windir%\system32\tray.exe"),
            ("Rİot Vanguard", r#""C:\Program Files\vg"tray".exe""#),
        ] {
            assert!(
                is_protected_startup(name, cmd),
                "must protect adversarial variant {name} -> {cmd}"
            );
        }

        // Seed real protected entry under HKLM and try crafted frontend payloads:
        // 1) lowercase name, 2) spoofed HKCU scope, 3) quoted name, 4) empty name
        store.seed(
            RegHive::Hklm,
            RUN_KEY_PATH,
            "SecurityHealth",
            RegValue::String(r"%windir%\system32\SecurityHealthSystray.exe".into()),
        );
        store.seed(
            RegHive::Hklm,
            RUN_KEY_PATH,
            "CustomAudio",
            RegValue::String(r#"C:\Windows\System32\Rtk"AudU"Service64.exe"#.into()),
        );
        for edit in [
            StartupEdit {
                scope: StartupScope::HklmRun,
                name: "securityhealth".to_string(),
                enabled: false,
            },
            StartupEdit {
                scope: StartupScope::HkcuRun,
                name: "SecurityHealth".to_string(),
                enabled: false,
            },
            StartupEdit {
                scope: StartupScope::HklmRun,
                name: "\"SecurityHealth\"".to_string(),
                enabled: false,
            },
            StartupEdit {
                scope: StartupScope::HklmRun,
                name: "customaudio".to_string(),
                enabled: false,
            },
            StartupEdit {
                scope: StartupScope::HkcuRun,
                name: "   ".to_string(),
                enabled: false,
            },
            StartupEdit {
                scope: StartupScope::HkcuRun,
                name: "bad\0name".to_string(),
                enabled: false,
            },
        ] {
            assert!(
                preview_startup_edits(&store, std::slice::from_ref(&edit)).is_err(),
                "must reject crafted edit: {edit:?}"
            );
            assert!(
                apply_startup_edits(&store, &mgr, "Blocked", std::slice::from_ref(&edit)).is_err(),
                "must reject crafted apply: {edit:?}"
            );
        }
        assert!(mgr.list_snapshots().unwrap().is_empty());
    }

    #[test]
    fn non_destructive_disable_preserves_run_path_and_reverts_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();

        let ow_cmd = r#""C:\Program Files (x86)\Overwolf\OverwolfLauncher.exe" -launchapp"#;
        let icue_cmd = r#""C:\Program Files\Corsair\Corsair iCUE5 Software\iCUE Launcher.exe""#;
        store.seed(RegHive::Hkcu, RUN_KEY_PATH, "Overwolf", RegValue::String(ow_cmd.into()));
        store.seed(RegHive::Hklm, RUN_WOW64_KEY_PATH, "iCUE", RegValue::String(icue_cmd.into()));
        store.seed(
            RegHive::Hklm,
            STARTUP_APPROVED_RUN32_PATH,
            "iCUE",
            RegValue::Binary(vec![0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
        );

        let entries = read_startup_entries(&store).expect("scan");
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|e| e.enabled && e.tag == StartupTag::Bloat));

        let edits = vec![
            StartupEdit {
                scope: StartupScope::HkcuRun,
                name: "Overwolf".to_string(),
                enabled: false,
            },
            StartupEdit {
                scope: StartupScope::HklmRun32,
                name: "iCUE".to_string(),
                enabled: false,
            },
        ];

        let diffs = preview_startup_edits(&store, &edits).expect("preview");
        assert_eq!(diffs.len(), 2);
        // Dry run must not mutate store
        assert_eq!(
            store.read_reg(RegHive::Hkcu, STARTUP_APPROVED_RUN_PATH, "Overwolf").unwrap(),
            RegValue::NotPresent
        );

        let (snap_id, results) = apply_startup_edits(&store, &mgr, "Disable Overlays", &edits)
            .expect("apply");
        let snap_id = snap_id.expect("snapshot created");
        assert!(results.iter().all(|r| r.ok));

        // Original Run command paths MUST remain intact!
        assert_eq!(
            store.read_reg(RegHive::Hkcu, RUN_KEY_PATH, "Overwolf").unwrap(),
            RegValue::String(ow_cmd.into())
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, RUN_WOW64_KEY_PATH, "iCUE").unwrap(),
            RegValue::String(icue_cmd.into())
        );

        // StartupApproved binaries written as canonical disabled [0x03, 0, ...]
        assert_eq!(
            store.read_reg(RegHive::Hkcu, STARTUP_APPROVED_RUN_PATH, "Overwolf").unwrap(),
            RegValue::Binary(STARTUP_DISABLED_BYTES.to_vec())
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, STARTUP_APPROVED_RUN32_PATH, "iCUE").unwrap(),
            RegValue::Binary(STARTUP_DISABLED_BYTES.to_vec())
        );

        let after = read_startup_entries(&store).expect("re-scan");
        assert!(after.iter().all(|e| !e.enabled));

        // Revert restores absent Overwolf (pruning newly created StartupApproved\Run key) and iCUE's original 0x06 bytes
        let report = mgr.revert_snapshot(&store, &snap_id).expect("revert");
        assert!(report.all_verified, "{report:?}");
        assert_eq!(
            store.read_reg(RegHive::Hkcu, STARTUP_APPROVED_RUN_PATH, "Overwolf").unwrap(),
            RegValue::NotPresent
        );
        assert!(
            !store.key_exists(RegHive::Hkcu, STARTUP_APPROVED_RUN_PATH).unwrap(),
            "newly created StartupApproved\\Run subkey must be removed on revert"
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, STARTUP_APPROVED_RUN32_PATH, "iCUE").unwrap(),
            RegValue::Binary(vec![0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])
        );
        assert_eq!(
            store.read_reg(RegHive::Hkcu, RUN_KEY_PATH, "Overwolf").unwrap(),
            RegValue::String(ow_cmd.into())
        );
    }
}
