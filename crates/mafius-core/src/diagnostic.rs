use crate::audits::BottleneckAuditReport;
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
            && rest[1..6].eq_ignore_ascii_case("users")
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
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn is_hex(b: u8) -> bool {
    b.is_ascii_hexdigit()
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

        let ch = input[i..].chars().next().unwrap();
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
            let bs_pair = format!("\\{u}\\");
            s = replace_ascii_case_insensitive(&s, &bs_pair, "\\<USER>\\");
            let fs_pair = format!("/{u}/");
            s = replace_ascii_case_insensitive(&s, &fs_pair, "/<USER>/");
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
}
