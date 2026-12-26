use crate::audits::BottleneckAuditReport;
use crate::repair::{BcdTimerAudit, PendingRebootAudit, SystemProtectionAudit};
use crate::tweaks::dns::DnsState;
use crate::types::{AntiCheatInfo, SystemProfile};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IrqDiagnosticItem {
    pub display_name: String,
    pub category: String,
    pub service: String,
    pub msi_enabled: bool,
    pub msi_supported: bool,
    pub affinity_mode: String,
    pub affinity_cpus: Vec<u32>,
    pub pci_location: Option<String>,
    pub controller_bus_type: Option<String>,
    pub vid_pid: Option<String>,
    pub attached_peripherals: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NicNdiParamDiagnostic {
    pub key: String,
    pub display_name: String,
    pub current_value: String,
    pub default_value: Option<String>,
    pub from_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NicNdiDiagnosticItem {
    pub name: String,
    pub driver_version: String,
    pub component_id: String,
    pub link_up: Option<bool>,
    pub params: Vec<NicNdiParamDiagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputGuardrailsDiagnostic {
    pub mouse_accel_off: bool,
    pub sticky_keys_hotkey_off: bool,
    pub sticky_keys_flags_raw: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NvidiaComponentDiagnostic {
    pub essential_locked_count: usize,
    pub optional_component_names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticBundle {
    pub schema_version: String,
    pub app_version: String,
    pub exported_at_utc: String,
    pub sanitized: bool,
    pub system_profile: SystemProfile,
    pub bottleneck_audits: BottleneckAuditReport,
    pub irq_summary: Vec<IrqDiagnosticItem>,
    pub nic_ndi_summary: Vec<NicNdiDiagnosticItem>,
    pub dns_state: Option<DnsState>,
    pub anti_cheats: Vec<AntiCheatInfo>,
    #[serde(default)]
    pub pending_reboot: Option<PendingRebootAudit>,
    #[serde(default)]
    pub system_protection: Option<SystemProtectionAudit>,
    #[serde(default)]
    pub bcd_timers: Option<BcdTimerAudit>,
    #[serde(default)]
    pub input_guardrails: Option<InputGuardrailsDiagnostic>,
    #[serde(default)]
    pub nvidia_components: Option<NvidiaComponentDiagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticExportResult {
    pub file_path: String,
    pub file_name: String,
    pub byte_len: usize,
    pub summary: String,
}

fn replace_ascii_case_insensitive(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() || haystack.len() < needle.len() {
        return haystack.to_string();
    }
    let hay_lower = haystack.to_ascii_lowercase();
    let needle_lower = needle.to_ascii_lowercase();
    if hay_lower.len() != haystack.len() {
        // Fallback safe path if non-ASCII case folding changed byte length.
        return haystack.replace(needle, replacement);
    }

    let mut out = String::with_capacity(haystack.len());
    let mut cursor = 0usize;
    while let Some(rel) = hay_lower[cursor..].find(&needle_lower) {
        let idx = cursor + rel;
        out.push_str(&haystack[cursor..idx]);
        out.push_str(replacement);
        cursor = idx + needle.len();
    }
    out.push_str(&haystack[cursor..]);
    out
}

/// Replaces any `\Users\<segment>` or `/Users/<segment>` path component with `<USER>`.
fn redact_windows_users_paths(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        let rest = &input[i..];
        let matched_prefix = if rest.len() >= 7
            && (rest.as_bytes()[0] == b'\\' || rest.as_bytes()[0] == b'/')
            && rest.as_bytes()[1..6].eq_ignore_ascii_case(b"users")
            && (rest.as_bytes()[6] == b'\\' || rest.as_bytes()[6] == b'/')
        {
            Some((&rest[..7], rest.as_bytes()[6]))
        } else {
            None
        };

        if let Some((prefix, _sep)) = matched_prefix {
            let seg_start = i + 7;
            let mut seg_end = seg_start;
            while seg_end < bytes.len() {
                let b = bytes[seg_end];
                if b == b'\\'
                    || b == b'/'
                    || b == b'"'
                    || b == b'\''
                    || b == b'\r'
                    || b == b'\n'
                    || b == b'\t'
                    || b == b','
                    || b == b';'
                {
                    break;
                }
                seg_end += 1;
            }
            let seg = &input[seg_start..seg_end];
            out.push_str(prefix);
            if !seg.is_empty()
                && !seg.eq_ignore_ascii_case("public")
                && !seg.eq_ignore_ascii_case("default")
                && !seg.eq_ignore_ascii_case("<user>")
            {
                out.push_str("<USER>");
            } else {
                out.push_str(seg);
            }
            i = seg_end;
            continue;
        }

        // Advance one UTF-8 character safely.
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn is_hex(b: u8) -> bool {
    b.is_ascii_hexdigit()
}

fn redact_delimited_username(input: &str, username: &str, sep: char) -> String {
    if username.is_empty() || input.len() < username.len() + 1 {
        return input.to_string();
    }
    let sep_u8 = sep as u8;
    let needle = format!("{sep}{username}");
    let needle_lower = needle.to_ascii_lowercase();
    let input_lower = input.to_ascii_lowercase();
    if input_lower.len() != input.len() || needle_lower.len() != needle.len() {
        let with_trail = format!("{sep}{username}{sep}");
        let repl_trail = format!("{sep}<USER>{sep}");
        return input.replace(&with_trail, &repl_trail);
    }

    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    let bytes = input.as_bytes();
    while let Some(rel) = input_lower[cursor..].find(&needle_lower) {
        let idx = cursor + rel;
        let end = idx + needle.len();
        let next_is_boundary = end == bytes.len()
            || matches!(
                bytes[end],
                b'\\' | b'/' | b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'' | b',' | b';' | b')' | b']' | b'}' | b':' | b'|'
            );
        if next_is_boundary && bytes[idx] == sep_u8 {
            out.push_str(&input[cursor..idx]);
            out.push(sep);
            out.push_str("<USER>");
            cursor = end;
        } else {
            out.push_str(&input[cursor..idx + 1]);
            cursor = idx + 1;
        }
    }
    out.push_str(&input[cursor..]);
    out
}

/// Redacts standard 6-octet MAC addresses (`AA:BB:CC:DD:EE:FF` or `AA-BB-CC-DD-EE-FF`)
/// without disturbing Windows GUIDs (`{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}`),
/// dates, or PCI hardware IDs.
pub fn redact_mac_addresses(input: &str) -> String {
    let bytes = input.as_bytes();
    if bytes.len() < 17 {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;

    while i < bytes.len() {
        if i + 17 <= bytes.len() {
            let sep = bytes[i + 2];
            if (sep == b':' || sep == b'-')
                && bytes[i + 5] == sep
                && bytes[i + 8] == sep
                && bytes[i + 11] == sep
                && bytes[i + 14] == sep
                && is_hex(bytes[i])
                && is_hex(bytes[i + 1])
                && is_hex(bytes[i + 3])
                && is_hex(bytes[i + 4])
                && is_hex(bytes[i + 6])
                && is_hex(bytes[i + 7])
                && is_hex(bytes[i + 9])
                && is_hex(bytes[i + 10])
                && is_hex(bytes[i + 12])
                && is_hex(bytes[i + 13])
                && is_hex(bytes[i + 15])
                && is_hex(bytes[i + 16])
            {
                let left_ok = i == 0 || (!is_hex(bytes[i - 1]) && bytes[i - 1] != sep);
                let right_ok =
                    i + 17 == bytes.len() || (!is_hex(bytes[i + 17]) && bytes[i + 17] != sep);
                if left_ok && right_ok {
                    out.push_str("<REDACTED_MAC>");
                    i += 17;
                    continue;
                }
            }
        }

        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

/// Strips `%USERPROFILE%`, explicit username paths, generic `\Users\<name>` paths,
/// and MAC addresses from a diagnostic text string.
pub fn sanitize_diagnostic_text(
    input: &str,
    user_profile: Option<&str>,
    username: Option<&str>,
) -> String {
    let mut s = input.to_string();

    if let Some(profile) = user_profile {
        let trimmed = profile.trim().trim_end_matches(['\\', '/']);
        if trimmed.len() >= 4 {
            let replacement = if let Some(pos) = trimmed.rfind(['\\', '/']) {
                format!("{}\\<USER>", &trimmed[..pos])
            } else {
                "<USER>".to_string()
            };
            s = replace_ascii_case_insensitive(&s, trimmed, &replacement);
            let fwd = trimmed.replace('\\', "/");
            if fwd != trimmed {
                let fwd_repl = replacement.replace('\\', "/");
                s = replace_ascii_case_insensitive(&s, &fwd, &fwd_repl);
            }
        }
    }

    s = redact_windows_users_paths(&s);

    if let Some(user) = username {
        let u = user.trim();
        if u.len() >= 2 && !u.eq_ignore_ascii_case("<user>") {
            // Redact explicit backslash/slash username tokens (e.g. `DESKTOP\Alice` or `\Alice\`)
            s = redact_delimited_username(&s, u, '\\');
            s = redact_delimited_username(&s, u, '/');
        }
    }

    redact_mac_addresses(&s)
}

/// Recursively sanitizes every string value in a JSON tree before writing a diagnostic bundle.
pub fn sanitize_diagnostic_json(
    value: &mut Value,
    user_profile: Option<&str>,
    username: Option<&str>,
) {
    match value {
        Value::String(s) => {
            *s = sanitize_diagnostic_text(s, user_profile, username);
        }
        Value::Array(items) => {
            for item in items {
                sanitize_diagnostic_json(item, user_profile, username);
            }
        }
        Value::Object(map) => {
            for (_, v) in map.iter_mut() {
                sanitize_diagnostic_json(v, user_profile, username);
            }
        }
        _ => {}
    }
}

/// Serializes and sanitizes a `DiagnosticBundle` into pretty-printed JSON.
pub fn serialize_sanitized_bundle(
    bundle: &DiagnosticBundle,
    user_profile: Option<&str>,
    username: Option<&str>,
) -> Result<String, String> {
    let mut val = serde_json::to_value(bundle).map_err(|e| e.to_string())?;
    sanitize_diagnostic_json(&mut val, user_profile, username);
    serde_json::to_string_pretty(&val).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sanitizes_userprofile_paths_and_mac_addresses_without_corrupting_guids() {
        let raw = r"Exported from C:\Users\Alice\Desktop\log.txt and C:/Users/Alice/AppData | NIC MAC 00:1A:2B:3C:4D:5E / aa-bb-cc-dd-ee-ff | GUID {4d36e972-e325-11ce-bfc1-08002be10318}";
        let clean = sanitize_diagnostic_text(raw, Some(r"C:\Users\Alice"), Some("Alice"));
        assert!(!clean.contains("Alice"));
        assert!(clean.contains(r"C:\Users\<USER>\Desktop\log.txt"));
        assert!(clean.contains("C:/Users/<USER>/AppData"));
        assert!(!clean.contains("00:1A:2B:3C:4D:5E"));
        assert!(!clean.contains("aa-bb-cc-dd-ee-ff"));
        assert_eq!(clean.matches("<REDACTED_MAC>").count(), 2);
        // GUID must stay intact
        assert!(clean.contains("{4d36e972-e325-11ce-bfc1-08002be10318}"));
    }

    #[test]
    fn sanitizes_nested_json_tree_recursively() {
        let mut doc = json!({
            "snapshot_dir": "C:\\Users\\Bob\\AppData\\Roaming\\MafiusTweakingUtil\\snapshots",
            "nics": [
                {
                    "name": "Ethernet",
                    "mac": "DE:AD:BE:EF:01:23",
                    "guid": "{11111111-2222-3333-4444-555555555555}"
                }
            ],
            "other_path": "D:\\Users\\Charlie\\Documents\\trace.etl"
        });
        sanitize_diagnostic_json(&mut doc, Some(r"C:\Users\Bob"), Some("Bob"));
        assert_eq!(
            doc["snapshot_dir"],
            r"C:\Users\<USER>\AppData\Roaming\MafiusTweakingUtil\snapshots"
        );
        assert_eq!(doc["nics"][0]["mac"], "<REDACTED_MAC>");
        assert_eq!(
            doc["nics"][0]["guid"],
            "{11111111-2222-3333-4444-555555555555}"
        );
        assert_eq!(doc["other_path"], r"D:\Users\<USER>\Documents\trace.etl");
    }

    #[test]
    fn redact_windows_users_paths_handles_multibyte_utf8_without_panicking() {
        let input = r"C:\abcdéx\foo /wxyzü/bar \Users\Alice\notes.txt";
        let clean = sanitize_diagnostic_text(input, Some(r"C:\Users\Alice"), Some("Alice"));
        assert!(clean.contains(r"\Users\<USER>\notes.txt"));
        assert!(clean.contains(r"C:\abcdéx\foo"));
        assert!(clean.contains("/wxyzü/bar"));
    }

    #[test]
    fn sanitizes_domain_slash_username_at_end_or_before_whitespace() {
        let raw = r"Owner: GAMING-PC\Alice | Path: D:\Logs\alice\run.log | Tail: CORP\ALICE";
        let clean = sanitize_diagnostic_text(raw, Some(r"C:\Users\Alice"), Some("Alice"));
        assert!(!clean.to_ascii_lowercase().contains("alice"));
        assert!(clean.contains(r"GAMING-PC\<USER>"));
        assert!(clean.contains(r"D:\Logs\<USER>\run.log"));
        assert!(clean.contains(r"CORP\<USER>"));
    }

    #[test]
    fn diagnostic_bundle_v13_roundtrips_sanitizes_new_fields_and_loads_v12() {
        let raw_v13 = json!({
            "schema_version": "1.3",
            "app_version": "1.3.0",
            "exported_at_utc": "2026-12-26T12:00:00Z",
            "sanitized": true,
            "system_profile": {
                "scan_timestamp_utc": "2026-12-26T12:00:00Z",
                "is_admin": true,
                "cpu": {
                    "name": "Ryzen 7 9800X3D",
                    "physical_cores": 8,
                    "logical_threads": 16,
                    "topology_hint": "single_ccd_or_uniform",
                    "topology_label": "Single-CCD",
                    "primary_gaming_cores": [2, 4, 6]
                },
                "gpus": [],
                "memory": {
                    "total_gb": 32,
                    "speed_mts": 6000,
                    "memory_type": "DDR5",
                    "stick_count": 2,
                    "stick_size_gb": 16,
                    "part_number": null,
                    "form_factor": "DIMM",
                    "is_mobile_platform": false,
                    "xmp_warning": false
                },
                "motherboard": {
                    "manufacturer": "ASUSTeK",
                    "product": "X870E",
                    "bios_version": "1001",
                    "bios_date": "2026-01-01"
                },
                "displays": [],
                "active_nics": [],
                "windows": {
                    "product_name": "Windows 11 Pro",
                    "display_version": "25H2",
                    "build_number": 26200,
                    "ubr": 1000,
                    "edition": "Professional"
                },
                "anti_cheats": [],
                "vbs_hvci": {
                    "vbs_enabled_reg": false,
                    "hvci_enabled_reg": false,
                    "vbs_running_cim": false,
                    "hvci_running_cim": false,
                    "status_label": "VBS + HVCI OFF",
                    "source": "mock"
                },
                "timer_resolution": {
                    "coarsest_100ns": 156250,
                    "finest_100ns": 5000,
                    "current_100ns": 10000,
                    "coarsest_ms": 15.625,
                    "finest_ms": 0.5,
                    "current_ms": 1.0
                },
                "quick_status": {
                    "power_plan_name": "Mafius Performance",
                    "game_mode_enabled": true,
                    "game_dvr_off": true,
                    "hags_enabled": true,
                    "windowed_opt_enabled": true,
                    "priority_separation_hex": "0x26",
                    "memory_integrity_on": false,
                    "gpu_irq_cpus": [],
                    "mouse_device_name": null,
                    "mouse_controller_bus": null,
                    "mouse_irq_cpus": [],
                    "keyboard_device_name": null,
                    "core0_free": true
                },
                "scan_notes": []
            },
            "bottleneck_audits": {
                "display_refresh_traps": [],
                "ram_xmp_warning": false,
                "ram_summary": "32 GB DDR5",
                "gpu_pcie_warnings": [],
                "timer_resolution": null,
                "warning_count": 0
            },
            "irq_summary": [],
            "nic_ndi_summary": [],
            "dns_state": null,
            "anti_cheats": [],
            "pending_reboot": {
                "reboot_pending": false,
                "cbs_reboot_pending": false,
                "cbs_packages_pending": false,
                "wu_reboot_required": false,
                "computer_rename_pending": false,
                "pending_file_rename_count": 3,
                "markers": [r"C:\Users\Alice\AppData\Temp\leak.tmp"]
            },
            "system_protection": {
                "enabled": true,
                "disabled_by_policy": false,
                "rp_session_interval_raw": 1,
                "disable_sr_policy_raw": null,
                "detail": r"Owned by WORKSTATION\Alice"
            },
            "bcd_timers": {
                "read_ok": true,
                "source": "bcdedit",
                "status": "stock",
                "headline": "Stock",
                "detail": "Stock",
                "useplatformclock": null,
                "useplatformtick": null,
                "disabledynamictick": null,
                "tscsyncpolicy": null,
                "flags": [],
                "removable_flags": []
            },
            "input_guardrails": {
                "mouse_accel_off": true,
                "sticky_keys_hotkey_off": true,
                "sticky_keys_flags_raw": "58"
            },
            "nvidia_components": {
                "essential_locked_count": 3,
                "optional_component_names": [
                    r"NVIDIA Telemetry C:\Users\Alice\pkg 00:1A:2B:3C:4D:5E"
                ]
            }
        });

        let bundle: DiagnosticBundle = serde_json::from_value(raw_v13.clone()).unwrap();
        let serialized =
            serialize_sanitized_bundle(&bundle, Some(r"C:\Users\Alice"), Some("Alice")).unwrap();
        assert!(!serialized.contains("Alice"));
        assert!(!serialized.contains("00:1A:2B:3C:4D:5E"));
        assert!(serialized.contains("<USER>"));
        assert!(serialized.contains("<REDACTED_MAC>"));

        let roundtripped: DiagnosticBundle = serde_json::from_str(&serialized).unwrap();
        assert_eq!(roundtripped.pending_reboot.unwrap().pending_file_rename_count, 3);
        assert!(roundtripped.system_protection.unwrap().enabled);
        assert_eq!(roundtripped.bcd_timers.unwrap().status, "stock");
        assert!(roundtripped.input_guardrails.unwrap().mouse_accel_off);
        assert_eq!(roundtripped.nvidia_components.unwrap().essential_locked_count, 3);

        // Backward compatibility: older v1.2 bundle missing new fields deserializes cleanly.
        let mut v12 = raw_v13;
        let obj = v12.as_object_mut().unwrap();
        obj.insert("schema_version".into(), json!("1.2"));
        obj.remove("pending_reboot");
        obj.remove("system_protection");
        obj.remove("bcd_timers");
        obj.remove("input_guardrails");
        obj.remove("nvidia_components");
        let parsed_v12: DiagnosticBundle = serde_json::from_value(v12).unwrap();
        assert!(parsed_v12.pending_reboot.is_none());
        assert!(parsed_v12.system_protection.is_none());
        assert!(parsed_v12.bcd_timers.is_none());
        assert!(parsed_v12.input_guardrails.is_none());
        assert!(parsed_v12.nvidia_components.is_none());
    }
}
