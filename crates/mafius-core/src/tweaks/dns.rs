use crate::snapshot::SnapshotManager;
use crate::types::{ApplyItemResult, RevertOperation, SnapshotEntry};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DNS_BENCHMARK_DOMAIN: &str = "example.com";
pub const DNS_PROBE_COUNT: u8 = 3;
pub const DNS_PROBE_TIMEOUT_MS: u64 = 1200;
const DNS_RESOLVER_BUDGET_MS: u64 = 1350;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DnsPresetInfo {
    pub id: String,
    pub name: String,
    pub short_label: String,
    pub ipv4: Vec<String>,
    pub ipv6: Vec<String>,
    pub doh_template: Option<String>,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterDnsSnapshot {
    pub interface_index: u32,
    pub interface_guid: String,
    pub adapter_name: String,
    pub ipv4_servers: Vec<String>,
    pub ipv6_servers: Vec<String>,
    pub ipv4_dhcp: bool,
    pub ipv6_dhcp: bool,
    pub doh_enabled: bool,
    #[serde(default)]
    pub link_up: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterDnsConfig {
    pub interface_index: u32,
    pub interface_guid: String,
    pub adapter_name: String,
    pub ipv4_servers: Vec<String>,
    pub ipv6_servers: Vec<String>,
    pub ipv4_dhcp: bool,
    pub ipv6_dhcp: bool,
    pub doh_enabled: bool,
    #[serde(default)]
    pub link_up: Option<bool>,
    pub active_preset_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DnsState {
    pub adapters: Vec<AdapterDnsConfig>,
    pub presets: Vec<DnsPresetInfo>,
    pub doh_supported: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DnsBenchmarkItem {
    pub id: String,
    pub name: String,
    pub server_ip: String,
    pub median_ms: Option<f64>,
    pub min_ms: Option<f64>,
    pub probes_ok: u8,
    pub probes_sent: u8,
    pub is_current_dns: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DnsBenchmarkResult {
    pub domain: String,
    pub results: Vec<DnsBenchmarkItem>,
    pub fastest_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyDnsResult {
    pub snapshot_id: Option<String>,
    pub snapshot_label: String,
    pub results: Vec<ApplyItemResult>,
    pub all_verified: bool,
    pub doh_warning: Option<String>,
    pub updated_state: DnsState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlushDnsResult {
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DnsResponseHeader {
    pub txid: u16,
    pub is_response: bool,
    pub rcode: u8,
    pub qdcount: u16,
    pub ancount: u16,
}

/// Platform abstraction for reading, applying, and flushing adapter DNS settings.
/// Keeps `mafius-core` pure Rust and unit-testable with an in-memory mock.
pub trait DnsControl {
    fn list_adapters_dns(&self) -> Result<Vec<AdapterDnsSnapshot>, String>;
    fn read_adapter_dns(&self, interface_index: u32) -> Result<AdapterDnsSnapshot, String>;
    /// Applies DNS configuration to `interface_index`.
    /// Empty `ipv4_servers` resets IPv4 DNS to DHCP; empty `ipv6_servers` resets IPv6 DNS to DHCP.
    /// Returns `Ok(Some(warning))` if static DNS succeeded but DoH registration returned a non-fatal warning.
    fn apply_adapter_dns(
        &self,
        interface_index: u32,
        ipv4_servers: &[String],
        ipv6_servers: &[String],
        doh_template: Option<&str>,
    ) -> Result<Option<String>, String>;
    fn flush_dns_cache(&self) -> Result<FlushDnsResult, String>;
    fn doh_supported(&self) -> bool {
        true
    }
}

/// Canonical built-in DNS presets.
pub fn dns_presets() -> Vec<DnsPresetInfo> {
    vec![
        DnsPresetInfo {
            id: "dhcp".to_string(),
            name: "Automatic (DHCP / ISP)".to_string(),
            short_label: "Auto / DHCP".to_string(),
            ipv4: Vec::new(),
            ipv6: Vec::new(),
            doh_template: None,
            description: "Resets IPv4 & IPv6 DNS to router / ISP DHCP defaults.".to_string(),
        },
        DnsPresetInfo {
            id: "cloudflare".to_string(),
            name: "Cloudflare (1.1.1.1)".to_string(),
            short_label: "Cloudflare".to_string(),
            ipv4: vec!["1.1.1.1".to_string(), "1.0.0.1".to_string()],
            ipv6: vec![
                "2606:4700:4700::1111".to_string(),
                "2606:4700:4700::1001".to_string(),
            ],
            doh_template: Some("https://cloudflare-dns.com/dns-query".to_string()),
            description: "Fast global anycast resolver focused on lowest lookup latency."
                .to_string(),
        },
        DnsPresetInfo {
            id: "cloudflare_security".to_string(),
            name: "Cloudflare Security (1.1.1.2)".to_string(),
            short_label: "Cloudflare Sec".to_string(),
            ipv4: vec!["1.1.1.2".to_string(), "1.0.0.2".to_string()],
            ipv6: vec![
                "2606:4700:4700::1112".to_string(),
                "2606:4700:4700::1002".to_string(),
            ],
            doh_template: Some("https://security.cloudflare-dns.com/dns-query".to_string()),
            description: "Cloudflare anycast DNS with automatic malware domain blocking."
                .to_string(),
        },
        DnsPresetInfo {
            id: "google".to_string(),
            name: "Google (8.8.8.8)".to_string(),
            short_label: "Google".to_string(),
            ipv4: vec!["8.8.8.8".to_string(), "8.8.4.4".to_string()],
            ipv6: vec![
                "2001:4860:4860::8888".to_string(),
                "2001:4860:4860::8844".to_string(),
            ],
            doh_template: Some("https://dns.google/dns-query".to_string()),
            description: "Google Public DNS with broad EDNS Client Subnet CDN routing."
                .to_string(),
        },
        DnsPresetInfo {
            id: "quad9".to_string(),
            name: "Quad9 (9.9.9.9)".to_string(),
            short_label: "Quad9".to_string(),
            ipv4: vec!["9.9.9.9".to_string(), "149.112.112.112".to_string()],
            ipv6: vec!["2620:fe::fe".to_string(), "2620:fe::9".to_string()],
            doh_template: Some("https://dns.quad9.net/dns-query".to_string()),
            description: "Privacy-first non-profit resolver with threat-intelligence filtering."
                .to_string(),
        },
    ]
}

pub fn find_preset(preset_id: &str) -> Option<DnsPresetInfo> {
    dns_presets()
        .into_iter()
        .find(|p| p.id.eq_ignore_ascii_case(preset_id.trim()))
}

/// Identifies which preset (if any) matches an adapter's active DNS configuration.
pub fn match_active_preset(snap: &AdapterDnsSnapshot) -> Option<String> {
    if snap.ipv4_dhcp && snap.ipv6_dhcp {
        return Some("dhcp".to_string());
    }
    for preset in dns_presets() {
        if preset.id == "dhcp" {
            continue;
        }
        let v4_matches = !snap.ipv4_dhcp
            && !snap.ipv4_servers.is_empty()
            && snap
                .ipv4_servers
                .first()
                .map(|s| s.eq_ignore_ascii_case(&preset.ipv4[0]))
                .unwrap_or(false)
            && snap
                .ipv4_servers
                .iter()
                .all(|s| preset.ipv4.iter().any(|p| p.eq_ignore_ascii_case(s)));
        if v4_matches {
            return Some(preset.id);
        }
    }
    None
}

/// Returns the known DoH template URL for a static resolver IP if it belongs to a preset.
pub fn lookup_preset_doh_template_for_ip(ip: &str) -> Option<String> {
    let trimmed = ip.trim();
    for preset in dns_presets() {
        if preset
            .ipv4
            .iter()
            .chain(preset.ipv6.iter())
            .any(|p| p.eq_ignore_ascii_case(trimmed))
        {
            return preset.doh_template;
        }
    }
    None
}

/// Parses comma- or whitespace-separated DNS server strings from Windows registry values.
pub fn parse_registry_dns_list(raw: &str) -> Vec<String> {
    raw.split(|c: char| c == ',' || c == ';' || c.is_ascii_whitespace())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.parse::<IpAddr>().is_ok())
        .map(ToString::to_string)
        .collect()
}

pub fn read_dns_state(ctl: &dyn DnsControl) -> Result<DnsState, String> {
    let snaps = ctl.list_adapters_dns()?;
    let adapters = snaps
        .into_iter()
        .map(|s| {
            let active_preset_id = match_active_preset(&s);
            AdapterDnsConfig {
                interface_index: s.interface_index,
                interface_guid: s.interface_guid,
                adapter_name: s.adapter_name,
                ipv4_servers: s.ipv4_servers,
                ipv6_servers: s.ipv6_servers,
                ipv4_dhcp: s.ipv4_dhcp,
                ipv6_dhcp: s.ipv6_dhcp,
                doh_enabled: s.doh_enabled,
                link_up: s.link_up,
                active_preset_id,
            }
        })
        .collect();

    Ok(DnsState {
        adapters,
        presets: dns_presets(),
        doh_supported: ctl.doh_supported(),
    })
}

/// Applies a DNS preset to a specific adapter (`interface_index`), capturing its exact
/// previous IPv4/IPv6 static or DHCP configuration in a JSON snapshot before mutating.
pub fn apply_dns_preset(
    ctl: &dyn DnsControl,
    snapshots: &SnapshotManager,
    interface_index: u32,
    preset_id: &str,
    enable_doh: bool,
    label: &str,
) -> Result<ApplyDnsResult, String> {
    let preset = find_preset(preset_id)
        .ok_or_else(|| format!("Unknown DNS preset '{preset_id}'."))?;
    let previous = ctl.read_adapter_dns(interface_index)?;

    let desired_dhcp = preset.id == "dhcp";
    let desired_v4 = if desired_dhcp {
        Vec::new()
    } else {
        preset.ipv4.clone()
    };
    let desired_v6 = if desired_dhcp {
        Vec::new()
    } else {
        preset.ipv6.clone()
    };
    let desired_doh = if desired_dhcp || !enable_doh {
        None
    } else {
        preset.doh_template.clone()
    };

    // Infer prior DoH template so rollback can restore DoH if it was active on a preset.
    let previous_doh_template = if previous.doh_enabled && !previous.ipv4_dhcp {
        previous
            .ipv4_servers
            .first()
            .and_then(|ip| lookup_preset_doh_template_for_ip(ip))
    } else {
        None
    };

    let revert_op = RevertOperation::DnsConfigRestore {
        interface_index: previous.interface_index,
        interface_guid: previous.interface_guid.clone(),
        adapter_name: previous.adapter_name.clone(),
        previous_ipv4: if previous.ipv4_dhcp {
            Vec::new()
        } else {
            previous.ipv4_servers.clone()
        },
        previous_ipv6: if previous.ipv6_dhcp {
            Vec::new()
        } else {
            previous.ipv6_servers.clone()
        },
        previous_ipv4_dhcp: previous.ipv4_dhcp,
        previous_ipv6_dhcp: previous.ipv6_dhcp,
        previous_doh_template,
    };

    let snap_label = if label.trim().is_empty() {
        format!("DNS: {} ({})", preset.name, previous.adapter_name)
    } else {
        label.trim().to_string()
    };
    let snap: SnapshotEntry = snapshots
        .record_snapshot(&snap_label, vec![revert_op])
        .map_err(|e| e.to_string())?;

    let target = format!(
        "DNS::ifIndex={} ({})",
        previous.interface_index, previous.adapter_name
    );
    let expected_display = if desired_dhcp {
        "DHCP (Automatic)".to_string()
    } else {
        format!(
            "{}{}",
            desired_v4.join(", "),
            if desired_doh.is_some() {
                " [DoH + UDP fallback]"
            } else {
                ""
            }
        )
    };

    let doh_warning = match ctl.apply_adapter_dns(
        interface_index,
        &desired_v4,
        &desired_v6,
        desired_doh.as_deref(),
    ) {
        Ok(warn) => warn,
        Err(err) => {
            let updated_state = read_dns_state(ctl).map_err(|re| {
                format!("{err} (snapshot '{}' saved; state reload failed: {re})", snap.id)
            })?;
            return Ok(ApplyDnsResult {
                snapshot_id: Some(snap.id),
                snapshot_label: snap.label,
                results: vec![ApplyItemResult {
                    tweak_label: format!("DNS Preset: {}", preset.name),
                    target,
                    status: "write_failed".to_string(),
                    expected: expected_display,
                    verified: "<UNVERIFIED>".to_string(),
                    ok: false,
                    requires_reboot: false,
                    message: Some(err),
                }],
                all_verified: false,
                doh_warning: None,
                updated_state,
            });
        }
    };

    // Best-effort flush resolver cache immediately after switching DNS.
    let _ = ctl.flush_dns_cache();

    // Read-after-write verification
    let verify_item = match ctl.read_adapter_dns(interface_index) {
        Ok(actual) => {
            let v4_ok = if desired_dhcp {
                actual.ipv4_dhcp
            } else {
                !actual.ipv4_dhcp && actual.ipv4_servers == desired_v4
            };
            let doh_ok = if desired_doh.is_some() && doh_warning.is_none() {
                actual.doh_enabled
            } else {
                true
            };
            let verified_ok = v4_ok && doh_ok;
            let verified_display = if actual.ipv4_dhcp {
                if actual.ipv4_servers.is_empty() {
                    "DHCP (Automatic)".to_string()
                } else {
                    format!("DHCP ({})", actual.ipv4_servers.join(", "))
                }
            } else {
                format!(
                    "{}{}",
                    actual.ipv4_servers.join(", "),
                    if actual.doh_enabled { " [DoH]" } else { "" }
                )
            };
            ApplyItemResult {
                tweak_label: format!("DNS Preset: {}", preset.name),
                target,
                status: if verified_ok {
                    "applied_verified".to_string()
                } else {
                    "verify_mismatch".to_string()
                },
                expected: expected_display,
                verified: verified_display,
                ok: verified_ok,
                requires_reboot: false,
                message: doh_warning.clone(),
            }
        }
        Err(err) => ApplyItemResult {
            tweak_label: format!("DNS Preset: {}", preset.name),
            target,
            status: "verify_failed".to_string(),
            expected: expected_display,
            verified: "<READ_ERROR>".to_string(),
            ok: false,
            requires_reboot: false,
            message: Some(err),
        },
    };

    let all_verified = verify_item.ok;
    let updated_state = read_dns_state(ctl).map_err(|re| {
        format!(
            "DNS settings were applied (snapshot '{}' saved), but reloading DNS state failed: {re}",
            snap.id
        )
    })?;

    Ok(ApplyDnsResult {
        snapshot_id: Some(snap.id),
        snapshot_label: snap.label,
        results: vec![verify_item],
        all_verified,
        doh_warning,
        updated_state,
    })
}

/// Builds a minimal RFC 1035 DNS A-record query packet (12-byte header + QNAME + QTYPE=A + QCLASS=IN).
pub fn build_dns_a_query(txid: u16, domain: &str) -> Result<Vec<u8>, String> {
    let trimmed = domain.trim().trim_end_matches('.');
    if trimmed.is_empty() || trimmed.len() > 253 {
        return Err("Invalid DNS domain name length.".to_string());
    }

    let mut packet = Vec::with_capacity(12 + trimmed.len() + 6);
    // 12-byte RFC 1035 header
    packet.extend_from_slice(&txid.to_be_bytes()); // ID
    packet.extend_from_slice(&[0x01, 0x00]); // Flags: standard query, RD = 1
    packet.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT = 1
    packet.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT = 0
    packet.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT = 0
    packet.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT = 0

    for label in trimmed.split('.') {
        if label.is_empty() || label.len() > 63 || !label.is_ascii() {
            return Err(format!("Invalid DNS label '{label}'."));
        }
        packet.push(label.len() as u8);
        packet.extend_from_slice(label.as_bytes());
    }
    packet.push(0x00); // Root label terminator
    packet.extend_from_slice(&1u16.to_be_bytes()); // QTYPE = A (1)
    packet.extend_from_slice(&1u16.to_be_bytes()); // QCLASS = IN (1)

    Ok(packet)
}

/// Decodes and validates a DNS response packet header against `expected_txid`.
pub fn validate_dns_response(
    packet: &[u8],
    expected_txid: u16,
) -> Result<DnsResponseHeader, String> {
    if packet.len() < 12 {
        return Err(format!(
            "Truncated DNS response: {} bytes (minimum 12).",
            packet.len()
        ));
    }
    let txid = u16::from_be_bytes([packet[0], packet[1]]);
    if txid != expected_txid {
        return Err(format!(
            "DNS TXID mismatch: expected 0x{expected_txid:04X}, got 0x{txid:04X}."
        ));
    }
    let is_response = (packet[2] & 0x80) != 0;
    if !is_response {
        return Err("DNS packet QR bit is 0 (query, not response).".to_string());
    }
    let rcode = packet[3] & 0x0F;
    let qdcount = u16::from_be_bytes([packet[4], packet[5]]);
    let ancount = u16::from_be_bytes([packet[6], packet[7]]);

    if rcode != 0 {
        return Err(format!("DNS resolver returned non-zero RCODE {rcode}."));
    }

    Ok(DnsResponseHeader {
        txid,
        is_response,
        rcode,
        qdcount,
        ancount,
    })
}

fn generate_txid(salt: u64) -> u16 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let mut x = nanos ^ salt.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    let id = (x & 0xFFFF) as u16;
    if id == 0 {
        1
    } else {
        id
    }
}

fn round_tenth(ms: f64) -> f64 {
    (ms * 10.0).round() / 10.0
}

pub fn compute_median_ms(samples: &[f64]) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid = sorted.len() / 2;
    let median = if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    };
    Some(round_tenth(median))
}

fn probe_connected_socket(
    socket: &UdpSocket,
    slot_idx: u64,
    domain: &str,
    probe_timeout_limit: Duration,
    resolver_budget: Duration,
) -> (Vec<f64>, u8) {
    let deadline = Instant::now() + resolver_budget;
    let mut samples = Vec::with_capacity(DNS_PROBE_COUNT as usize);
    let mut probes_sent: u8 = 0;
    let mut buf = [0u8; 512];

    for probe in 0..DNS_PROBE_COUNT {
        let now = Instant::now();
        if probe > 0 && now >= deadline {
            break;
        }
        let remaining = deadline.saturating_duration_since(now);
        let probe_timeout = if probe == 0 {
            probe_timeout_limit
        } else {
            probe_timeout_limit.min(remaining.max(Duration::from_millis(100)))
        };
        let _ = socket.set_read_timeout(Some(probe_timeout));

        let txid = generate_txid((slot_idx + 1) * 131 + probe as u64);
        let Ok(query) = build_dns_a_query(txid, domain) else {
            break;
        };

        probes_sent += 1;
        let t0 = Instant::now();
        if socket.send(&query).is_err() {
            continue;
        }

        // Loop briefly to ignore any stale packet with a mismatched TXID without
        // amplifying the per-probe timeout budget.
        let mut rejected_packets = 0u8;
        loop {
            let elapsed = t0.elapsed();
            if elapsed >= probe_timeout || rejected_packets >= 8 {
                break;
            }
            let remaining_probe = probe_timeout.saturating_sub(elapsed);
            let _ = socket.set_read_timeout(Some(remaining_probe.max(Duration::from_millis(1))));
            match socket.recv(&mut buf) {
                Ok(n) => {
                    if validate_dns_response(&buf[..n], txid).is_ok() {
                        let rtt_ms = t0.elapsed().as_secs_f64() * 1000.0;
                        samples.push(rtt_ms);
                        break;
                    }
                    rejected_packets += 1;
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }

    (samples, probes_sent)
}

fn probe_single_resolver(
    id: String,
    name: String,
    server_ip: String,
    is_current_dns: bool,
    slot_idx: u64,
    domain: &str,
) -> DnsBenchmarkItem {
    let Ok(ip) = server_ip.parse::<Ipv4Addr>() else {
        return DnsBenchmarkItem {
            id,
            name,
            server_ip,
            median_ms: None,
            min_ms: None,
            probes_ok: 0,
            probes_sent: 0,
            is_current_dns,
        };
    };

    let Ok(socket) = UdpSocket::bind("0.0.0.0:0") else {
        return DnsBenchmarkItem {
            id,
            name,
            server_ip,
            median_ms: None,
            min_ms: None,
            probes_ok: 0,
            probes_sent: 0,
            is_current_dns,
        };
    };

    let timeout = Duration::from_millis(DNS_PROBE_TIMEOUT_MS);
    let _ = socket.set_read_timeout(Some(timeout));
    let _ = socket.set_write_timeout(Some(timeout));
    let target = SocketAddr::from((ip, 53));
    if socket.connect(target).is_err() {
        return DnsBenchmarkItem {
            id,
            name,
            server_ip,
            median_ms: None,
            min_ms: None,
            probes_ok: 0,
            probes_sent: 0,
            is_current_dns,
        };
    }

    let (samples, probes_sent) = probe_connected_socket(
        &socket,
        slot_idx,
        domain,
        timeout,
        Duration::from_millis(DNS_RESOLVER_BUDGET_MS),
    );

    let median_ms = compute_median_ms(&samples);
    let min_ms = samples
        .iter()
        .copied()
        .reduce(f64::min)
        .map(round_tenth);

    DnsBenchmarkItem {
        id,
        name,
        server_ip,
        median_ms,
        min_ms,
        probes_ok: samples.len() as u8,
        probes_sent,
        is_current_dns,
    }
}

/// Runs a concurrent pure-Rust UDP DNS latency benchmark across all static presets
/// (plus the adapter's current IPv4 resolver if not already covered). Finishes in <1.5s.
pub fn benchmark_dns_resolvers(current_ipv4_dns: Option<&str>) -> DnsBenchmarkResult {
    let current_clean = current_ipv4_dns
        .map(str::trim)
        .filter(|s| s.parse::<Ipv4Addr>().is_ok())
        .map(ToString::to_string);

    let mut targets: Vec<(String, String, String, bool)> = Vec::new();
    let mut current_matched = false;

    for preset in dns_presets() {
        let Some(primary_v4) = preset.ipv4.first() else {
            continue;
        };
        let is_cur = current_clean
            .as_deref()
            .map(|c| c.eq_ignore_ascii_case(primary_v4))
            .unwrap_or(false);
        if is_cur {
            current_matched = true;
        }
        targets.push((preset.id, preset.name, primary_v4.clone(), is_cur));
    }

    if let Some(cur_ip) = current_clean {
        if !current_matched {
            targets.push((
                "current".to_string(),
                format!("Current DNS ({cur_ip})"),
                cur_ip,
                true,
            ));
        }
    }

    let mut results: Vec<DnsBenchmarkItem> = std::thread::scope(|s| {
        let handles: Vec<_> = targets
            .into_iter()
            .enumerate()
            .map(|(idx, (id, name, ip, is_cur))| {
                s.spawn(move || {
                    probe_single_resolver(id, name, ip, is_cur, idx as u64, DNS_BENCHMARK_DOMAIN)
                })
            })
            .collect();

        handles
            .into_iter()
            .filter_map(|h| h.join().ok())
            .collect()
    });

    // Determine fastest reachable resolver.
    let fastest_id = results
        .iter()
        .filter_map(|r| r.median_ms.map(|ms| (&r.id, ms)))
        .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(id, _)| id.clone());

    // Keep deterministic order (preset order, with current at end if custom).
    // No re-sorting needed, UI highlights fastest via `fastest_id`.
    if results.is_empty() {
        results = Vec::new();
    }

    DnsBenchmarkResult {
        domain: DNS_BENCHMARK_DOMAIN.to_string(),
        results,
        fastest_id,
    }
}

/// In-memory `DnsControl` mock for pure-Rust unit tests (apply + snapshot revert).
#[derive(Default)]
pub struct MockDnsControl {
    adapters: std::sync::Mutex<Vec<AdapterDnsSnapshot>>,
    pub flush_count: std::sync::atomic::AtomicUsize,
}

impl MockDnsControl {
    pub fn new(adapters: Vec<AdapterDnsSnapshot>) -> Self {
        Self {
            adapters: std::sync::Mutex::new(adapters),
            flush_count: std::sync::atomic::AtomicUsize::new(0),
        }
    }
}

impl DnsControl for MockDnsControl {
    fn list_adapters_dns(&self) -> Result<Vec<AdapterDnsSnapshot>, String> {
        Ok(self.adapters.lock().unwrap().clone())
    }

    fn read_adapter_dns(&self, interface_index: u32) -> Result<AdapterDnsSnapshot, String> {
        self.adapters
            .lock()
            .unwrap()
            .iter()
            .find(|a| a.interface_index == interface_index)
            .cloned()
            .ok_or_else(|| format!("Adapter ifIndex={interface_index} not found."))
    }

    fn apply_adapter_dns(
        &self,
        interface_index: u32,
        ipv4_servers: &[String],
        ipv6_servers: &[String],
        doh_template: Option<&str>,
    ) -> Result<Option<String>, String> {
        let mut guard = self.adapters.lock().unwrap();
        let adapter = guard
            .iter_mut()
            .find(|a| a.interface_index == interface_index)
            .ok_or_else(|| format!("Adapter ifIndex={interface_index} not found."))?;
        adapter.ipv4_dhcp = ipv4_servers.is_empty();
        adapter.ipv4_servers = ipv4_servers.to_vec();
        adapter.ipv6_dhcp = ipv6_servers.is_empty();
        adapter.ipv6_servers = ipv6_servers.to_vec();
        adapter.doh_enabled = !adapter.ipv4_dhcp && doh_template.is_some();
        Ok(None)
    }

    fn flush_dns_cache(&self) -> Result<FlushDnsResult, String> {
        self.flush_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(FlushDnsResult {
            ok: true,
            message: "DNS resolver cache flushed (mock).".to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MockSystemStore;
    use tempfile::TempDir;

    #[test]
    fn encodes_and_decodes_rfc1035_dns_a_query_and_response() {
        let txid = 0xBEEF;
        let query = build_dns_a_query(txid, "one.one.one.one").unwrap();
        // Header is 12 bytes
        assert_eq!(&query[0..2], &[0xBE, 0xEF]);
        assert_eq!(&query[2..4], &[0x01, 0x00]); // RD=1
        assert_eq!(&query[4..6], &[0x00, 0x01]); // QDCOUNT=1
        assert_eq!(&query[6..12], &[0, 0, 0, 0, 0, 0]);
        // QNAME: \x03one\x03one\x03one\x03one\x00 + QTYPE=1 + QCLASS=1
        let expected_q = b"\x03one\x03one\x03one\x03one\x00\x00\x01\x00\x01";
        assert_eq!(&query[12..], expected_q);

        // Valid response header with QR=1, RCODE=0, ANCOUNT=1
        let mut resp = query.clone();
        resp[2] = 0x81; // QR=1, RD=1
        resp[3] = 0x80; // RA=1, RCODE=0
        resp[7] = 0x01; // ANCOUNT=1
        let parsed = validate_dns_response(&resp, txid).unwrap();
        assert_eq!(parsed.txid, txid);
        assert!(parsed.is_response);
        assert_eq!(parsed.rcode, 0);
        assert_eq!(parsed.qdcount, 1);
        assert_eq!(parsed.ancount, 1);

        // Reject wrong TXID
        assert!(validate_dns_response(&resp, 0x1234).is_err());
        // Reject query packet (QR=0)
        assert!(validate_dns_response(&query, txid).is_err());
        // Reject truncated packet
        assert!(validate_dns_response(&resp[..10], txid).is_err());
        // Reject SERVFAIL (RCODE=2)
        resp[3] = 0x82;
        assert!(validate_dns_response(&resp, txid).is_err());
    }

    #[test]
    fn dns_preset_apply_and_snapshot_revert_restores_dhcp_and_static() {
        let tmp = TempDir::new().unwrap();
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();

        // Start on DHCP (ISP DNS 192.168.1.1)
        let ctl = MockDnsControl::new(vec![AdapterDnsSnapshot {
            interface_index: 12,
            interface_guid: "{11111111-2222-3333-4444-555555555555}".to_string(),
            adapter_name: "Realtek 2.5GbE".to_string(),
            ipv4_servers: vec!["192.168.1.1".to_string()],
            ipv6_servers: Vec::new(),
            ipv4_dhcp: true,
            ipv6_dhcp: true,
            doh_enabled: false,
            link_up: Some(true),
        }]);

        // 1. Switch DHCP -> Cloudflare with DoH enabled
        let apply1 = apply_dns_preset(&ctl, &mgr, 12, "cloudflare", true, "DNS Cloudflare").unwrap();
        assert!(apply1.all_verified);
        let snap1 = apply1.snapshot_id.unwrap();
        assert_eq!(apply1.updated_state.adapters[0].active_preset_id.as_deref(), Some("cloudflare"));
        assert!(apply1.updated_state.adapters[0].doh_enabled);
        assert_eq!(apply1.updated_state.adapters[0].ipv4_servers, vec!["1.1.1.1", "1.0.0.1"]);

        // 2. Switch Cloudflare -> Google without DoH
        let apply2 = apply_dns_preset(&ctl, &mgr, 12, "google", false, "DNS Google").unwrap();
        assert!(apply2.all_verified);
        let snap2 = apply2.snapshot_id.unwrap();
        assert_eq!(apply2.updated_state.adapters[0].active_preset_id.as_deref(), Some("google"));
        assert!(!apply2.updated_state.adapters[0].doh_enabled);

        // 3. Revert snap2 -> restores Cloudflare + DoH
        let rep2 = mgr
            .revert_snapshot_all(&store, None, None, None, Some(&ctl), &snap2)
            .unwrap();
        assert!(rep2.all_verified);
        let after_rev2 = ctl.read_adapter_dns(12).unwrap();
        assert!(!after_rev2.ipv4_dhcp);
        assert_eq!(after_rev2.ipv4_servers, vec!["1.1.1.1", "1.0.0.1"]);
        assert!(after_rev2.doh_enabled);

        // 4. Revert snap1 -> restores DHCP cleanly
        let rep1 = mgr
            .revert_snapshot_all(&store, None, None, None, Some(&ctl), &snap1)
            .unwrap();
        assert!(rep1.all_verified);
        let after_rev1 = ctl.read_adapter_dns(12).unwrap();
        assert!(after_rev1.ipv4_dhcp);
        assert!(after_rev1.ipv6_dhcp);
        assert!(!after_rev1.doh_enabled);
    }

    #[test]
    fn compute_median_and_parse_registry_dns_list_handle_edge_cases() {
        assert_eq!(compute_median_ms(&[]), None);
        assert_eq!(compute_median_ms(&[14.24]), Some(14.2));
        assert_eq!(compute_median_ms(&[25.0, 10.0, 15.0]), Some(15.0));
        assert_eq!(compute_median_ms(&[10.0, 20.0]), Some(15.0));

        assert_eq!(
            parse_registry_dns_list("1.1.1.1,1.0.0.1"),
            vec!["1.1.1.1", "1.0.0.1"]
        );
        assert_eq!(
            parse_registry_dns_list("8.8.8.8 8.8.4.4 invalid_host"),
            vec!["8.8.8.8", "8.8.4.4"]
        );
    }

    #[test]
    fn ipv6_disabled_adapter_apply_and_revert_succeed_with_warning() {
        /// Mock simulating an adapter where IPv6 is disabled (returns non-fatal warning).
        struct Ipv4OnlyDnsMock {
            inner: MockDnsControl,
        }
        impl DnsControl for Ipv4OnlyDnsMock {
            fn list_adapters_dns(&self) -> Result<Vec<AdapterDnsSnapshot>, String> {
                self.inner.list_adapters_dns()
            }
            fn read_adapter_dns(&self, interface_index: u32) -> Result<AdapterDnsSnapshot, String> {
                self.inner.read_adapter_dns(interface_index)
            }
            fn apply_adapter_dns(
                &self,
                interface_index: u32,
                ipv4_servers: &[String],
                _ipv6_servers: &[String],
                doh_template: Option<&str>,
            ) -> Result<Option<String>, String> {
                // Ignore IPv6 (simulates disabled IPv6 stack) and return non-fatal warning.
                self.inner
                    .apply_adapter_dns(interface_index, ipv4_servers, &[], doh_template)?;
                Ok(Some("IPv6 DNS skipped (adapter may have IPv6 disabled)".to_string()))
            }
            fn flush_dns_cache(&self) -> Result<FlushDnsResult, String> {
                self.inner.flush_dns_cache()
            }
        }

        let tmp = TempDir::new().unwrap();
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        let ctl = Ipv4OnlyDnsMock {
            inner: MockDnsControl::new(vec![AdapterDnsSnapshot {
                interface_index: 7,
                interface_guid: "{AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE}".to_string(),
                adapter_name: "Intel I226-V".to_string(),
                ipv4_servers: vec!["192.168.1.1".to_string()],
                ipv6_servers: Vec::new(),
                ipv4_dhcp: true,
                ipv6_dhcp: true,
                doh_enabled: false,
                link_up: Some(true),
            }]),
        };

        let applied = apply_dns_preset(&ctl, &mgr, 7, "cloudflare", true, "IPv6 Disabled").unwrap();
        assert!(applied.all_verified, "IPv4 verification must pass even when IPv6 is disabled");
        assert!(applied.doh_warning.is_some());
        assert_eq!(applied.updated_state.adapters[0].active_preset_id.as_deref(), Some("cloudflare"));
        assert!(applied.updated_state.adapters[0].ipv6_servers.is_empty());

        let snap_id = applied.snapshot_id.unwrap();
        let report = mgr
            .revert_snapshot_all(&store, None, None, None, Some(&ctl), &snap_id)
            .unwrap();
        assert!(report.all_verified, "revert to DHCP must verify cleanly when IPv6 is disabled");
        assert!(ctl.read_adapter_dns(7).unwrap().ipv4_dhcp);
    }

    #[test]
    fn udp_probe_rejects_malformed_truncated_and_wrong_txid_without_hanging() {
        // Pure parser stress across every truncated length 0..12 and malformed header flags.
        for len in 0..12usize {
            let truncated = vec![0xAAu8; len];
            assert!(validate_dns_response(&truncated, 0xAAAA).is_err());
        }
        for rcode in 1..=15u8 {
            let mut pkt = [0u8; 12];
            pkt[0] = 0x12;
            pkt[1] = 0x34;
            pkt[2] = 0x81;
            pkt[3] = 0x80 | rcode;
            assert!(validate_dns_response(&pkt, 0x1234).is_err());
        }

        // Live loopback UDP test exercising `probe_connected_socket` directly (skips gracefully
        // if the host sandbox forbids loopback sockets).
        let Ok(server) = UdpSocket::bind("127.0.0.1:0") else {
            return;
        };
        let Ok(server_addr) = server.local_addr() else {
            return;
        };
        let _ = server.set_read_timeout(Some(Duration::from_millis(400)));

        let handle = std::thread::spawn(move || {
            let mut req = [0u8; 512];
            for _ in 0..DNS_PROBE_COUNT {
                let Ok((n, peer)) = server.recv_from(&mut req) else {
                    break;
                };
                if n >= 12 {
                    // Truncated (< 12 bytes)
                    let _ = server.send_to(&[0x00, 0x01, 0x81], peer);
                    // Wrong TXID
                    let mut wrong_txid = req[..n].to_vec();
                    wrong_txid[0] ^= 0xFF;
                    wrong_txid[2] = 0x81;
                    wrong_txid[3] = 0x80;
                    let _ = server.send_to(&wrong_txid, peer);
                    // Query bit QR=0
                    let _ = server.send_to(&req[..n], peer);
                    // SERVFAIL (RCODE=2)
                    let mut servfail = req[..n].to_vec();
                    servfail[2] = 0x81;
                    servfail[3] = 0x82;
                    let _ = server.send_to(&servfail, peer);
                    // Valid matching-TXID response
                    let mut valid = req[..n].to_vec();
                    valid[2] = 0x81;
                    valid[3] = 0x80;
                    valid[7] = 0x01;
                    let _ = server.send_to(&valid, peer);
                }
            }
        });

        let Ok(client) = UdpSocket::bind("127.0.0.1:0") else {
            let _ = handle.join();
            return;
        };
        if client.connect(server_addr).is_err() {
            let _ = handle.join();
            return;
        }
        // Quick loopback connectivity probe: in no-network sandboxes recv/send fails with PermissionDenied.
        let start = Instant::now();
        let (samples, probes_sent) = probe_connected_socket(
            &client,
            0,
            DNS_BENCHMARK_DOMAIN,
            Duration::from_millis(250),
            Duration::from_millis(450),
        );
        let _ = handle.join();
        assert!(
            (1..=DNS_PROBE_COUNT).contains(&probes_sent),
            "probes_sent={probes_sent} must respect resolver budget"
        );
        assert!(start.elapsed() < Duration::from_millis(900), "probe must never hang");
        // When loopback UDP is permitted, all 3 probes must succeed despite malformed prefix packets.
        if !samples.is_empty() {
            assert_eq!(probes_sent, DNS_PROBE_COUNT);
            assert_eq!(samples.len(), DNS_PROBE_COUNT as usize);
        }
    }
}
