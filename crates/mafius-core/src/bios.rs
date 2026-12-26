use crate::{
    clean_oem_placeholder, BiosAuditReport, BiosCategory, BiosHealthStatus, BiosSettingItem,
    BiosVerdict, MemoryInfo, MotherboardInfo, NicInfo,
};
use std::collections::BTreeSet;
use BiosCategory::{OnboardHardware, Performance, Security};
use BiosHealthStatus::{Attention, Info, Optimal};
use BiosVerdict::*;

pub const DN_STARTED_FLAG: u32 = 0x0000_0008;
pub const DN_HAS_PROBLEM_FLAG: u32 = 0x0000_0400;
pub const CM_PROB_DISABLED_CODE: u32 = 22;

/// Three-state (plus active/idle split) hardware presence from Windows PnP enumeration.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HardwarePresenceState {
    /// Not present on the bus (disabled in BIOS or hardware not equipped).
    #[default]
    NotPresent,
    /// Present on the bus (`DIGCF_PRESENT`), but soft-disabled in Windows (`CM_PROB_DISABLED == 22`).
    DisabledInWindows,
    /// Present and enumerated by firmware, but currently disconnected/idle.
    PresentIdle,
    /// Present, enabled, and actively running/connected.
    PresentActive,
}

impl HardwarePresenceState {
    fn rank(self) -> u8 {
        match self {
            Self::NotPresent => 0,
            Self::DisabledInWindows => 1,
            Self::PresentIdle => 2,
            Self::PresentActive => 3,
        }
    }

    pub fn merge(self, other: Self) -> Self {
        if other.rank() > self.rank() {
            other
        } else {
            self
        }
    }
}

/// Platform-neutral snapshot of a present Windows PnP device node (`DIGCF_PRESENT`).
#[derive(Debug, Clone, Default)]
pub struct ObservedPnpDevice {
    pub instance_id: String,
    pub hardware_ids: Vec<String>,
    pub compatible_ids: Vec<String>,
    pub description: String,
    pub friendly_name: String,
    pub bus_reported_desc: String,
    pub enumerator: String,
    pub service: String,
    pub bus_number: Option<u32>,
    pub pci_address: Option<u32>,
    pub devnode_status: u32,
    pub problem_code: u32,
}

impl ObservedPnpDevice {
    pub fn is_disabled_in_windows(&self) -> bool {
        (self.devnode_status & DN_HAS_PROBLEM_FLAG) != 0
            && self.problem_code == CM_PROB_DISABLED_CODE
    }

    pub fn is_started(&self) -> bool {
        (self.devnode_status & DN_STARTED_FLAG) != 0
    }

    pub fn pci_bus_device(&self) -> Option<(u32, u32)> {
        Some((self.bus_number?, self.pci_address? >> 16))
    }

    fn presence_state(&self) -> HardwarePresenceState {
        if self.is_disabled_in_windows() {
            HardwarePresenceState::DisabledInWindows
        } else {
            HardwarePresenceState::PresentActive
        }
    }

    fn upper_id(&self) -> String {
        self.instance_id.to_ascii_uppercase()
    }

    fn has_id_token(&self, token_upper: &str) -> bool {
        self.instance_id.to_ascii_uppercase().contains(token_upper)
            || self
                .hardware_ids
                .iter()
                .any(|s| s.to_ascii_uppercase().contains(token_upper))
            || self
                .compatible_ids
                .iter()
                .any(|s| s.to_ascii_uppercase().contains(token_upper))
    }

    fn combined_text_lower(&self) -> String {
        normalize_brand_text(&format!(
            "{} {} {}",
            self.friendly_name, self.bus_reported_desc, self.description
        ))
    }

    fn is_pci(&self) -> bool {
        self.enumerator.eq_ignore_ascii_case("PCI")
            || self.instance_id.to_ascii_uppercase().starts_with("PCI\\")
    }
}

pub fn normalize_brand_text(s: &str) -> String {
    s.to_ascii_lowercase()
        .replace("(r)", " ")
        .replace("(tm)", " ")
        .replace(['\u{00ae}', '\u{2122}'], " ")
        .replace('\u{0307}', "")
        .replace('ı', "i")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn has_word(haystack: &str, needle: &str) -> bool {
    haystack
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| tok == needle)
}

fn is_virtual_network_text(text: &str, service_lower: &str) -> bool {
    const EXCLUDED: &[&str] = &[
        "virtual",
        "vpn",
        "tap-",
        "tap0",
        "tap windows",
        "wintun",
        "wireguard",
        "tailscale",
        "zerotier",
        "openvpn",
        "nordlynx",
        "hyper-v",
        "vethernet",
        "wan miniport",
        "loopback",
        "vmware",
        "virtualbox",
        "bluetooth",
        "kdnic",
        "kernel debug",
        "wi-fi direct",
        "wifi direct",
        "hosted network",
        "remote ndis",
        "rndis",
        "hamachi",
        "radmin",
        "cloudflare warp",
        "npcap",
        "pcap",
        "tunnel",
        "teredo",
        "isatap",
        "6to4",
    ];
    EXCLUDED.iter().any(|k| text.contains(k))
        || matches!(
            service_lower,
            "kdnic" | "rasl2tp" | "raspppoe" | "ndiswan" | "vwifimp" | "vmsmp" | "wintun"
        )
}

fn is_wired_ethernet_text(text: &str) -> bool {
    [
        "ethernet",
        "gbe",
        "gigabit",
        "10gbase",
        "2.5g",
        "5gbe",
        "10gbe",
        "i219",
        "i225",
        "i226",
        "i211",
        "rtl8125",
        "rtl8126",
        "rtl8168",
        "rtl8111",
        "killer e2",
        "killer e3",
        "killer e5",
        "aqtion",
        "family controller",
        "network connection",
        "lan controller",
    ]
    .iter()
    .any(|k| text.contains(k))
        || has_word(text, "lan")
}

fn is_wifi_text(text: &str) -> bool {
    [
        "wi-fi",
        "wifi",
        "wireless",
        "802.11",
        "wlan",
        "cnvi",
        "fastconnect",
        "centrino",
        "killer wi-fi",
        "killer wireless",
    ]
    .iter()
    .any(|k| text.contains(k))
}

fn is_onboard_wifi_device(dev: &ObservedPnpDevice) -> bool {
    let id = dev.upper_id();
    let enumerator = dev.enumerator.to_ascii_uppercase();
    if id.starts_with("ROOT\\")
        || id.starts_with("SWD\\")
        || id.starts_with("BTH\\")
        || id.starts_with("BTHENUM\\")
        || id.starts_with("USB\\")
        || matches!(
            enumerator.as_str(),
            "ROOT" | "SWD" | "BTH" | "BTHENUM" | "USB" | "UMB" | "COMPOSITEBUS"
        )
    {
        return false;
    }

    let text = dev.combined_text_lower();
    let svc = dev.service.to_ascii_lowercase();
    if is_virtual_network_text(&text, &svc) {
        return false;
    }

    // PCI Ethernet class (02:00) is wired Ethernet, never Wi-Fi.
    if dev.has_id_token("CC_0200") && !dev.has_id_token("CC_0280") {
        return false;
    }

    // Primary standard PCI/CNVi Wi-Fi class code: Network Controller / Other (02:80).
    if dev.is_pci() && dev.has_id_token("CC_0280") {
        return true;
    }

    // Only allow physical bus enumerators for onboard/integrated Wi-Fi controllers.
    let physical_bus = dev.is_pci()
        || id.starts_with("ACPI\\")
        || id.starts_with("SD\\")
        || matches!(enumerator.as_str(), "ACPI" | "SD");
    if !physical_bus {
        return false;
    }

    if is_wifi_text(&text) {
        return true;
    }

    // Vendor-specific Wi-Fi hardware ID / model fallbacks when description is generic.
    let intel_wifi = dev.has_id_token("VEN_8086")
        && [
            "ax200", "ax201", "ax210", "ax211", "ax411", "be200", "be201", "be202", "ac 9",
            "ac-9", "dual band", "cnvi",
        ]
        .iter()
        .any(|k| text.contains(k));
    let mediatek_wifi = dev.has_id_token("VEN_14C3")
        && (["mt79", "mt76", "rz6", "rz7"]
            .iter()
            .any(|k| text.contains(k))
            || dev.has_id_token("DEV_79")
            || dev.has_id_token("DEV_06"));
    let realtek_wifi = dev.has_id_token("VEN_10EC")
        && [
            "8821", "8822", "8851", "8852", "8922", "8812", "8811", "rtl88", "rtl89",
        ]
        .iter()
        .any(|k| text.contains(k) || dev.has_id_token(&format!("DEV_{}", k.to_ascii_uppercase())));
    let qualcomm_atheros_wifi = (dev.has_id_token("VEN_17CB") || dev.has_id_token("VEN_168C"))
        && (["fastconnect", "wcn", "qca", "qcn", "atheros", "killer"]
            .iter()
            .any(|k| text.contains(k))
            || dev.has_id_token("DEV_1103")
            || dev.has_id_token("DEV_1107"));
    let broadcom_wifi = dev.has_id_token("VEN_14E4")
        && (["bcm43", "bcm44", "broadcom 802"]
            .iter()
            .any(|k| text.contains(k))
            || dev.has_id_token("DEV_43")
            || dev.has_id_token("DEV_44"));

    (intel_wifi || mediatek_wifi || realtek_wifi || qualcomm_atheros_wifi || broadcom_wifi)
        && !is_wired_ethernet_text(&text)
}

/// Classifies present Wi-Fi controllers (`GUID_DEVCLASS_NET` + PCI `CC_0280`) and wired Ethernet link state.
pub fn classify_wifi_devices(
    devices: &[ObservedPnpDevice],
    active_nics: &[NicInfo],
) -> (HardwarePresenceState, bool) {
    let pci_ethernet_ids: Vec<String> = devices
        .iter()
        .filter(|d| d.is_pci() && d.has_id_token("CC_0200") && !d.has_id_token("CC_0280"))
        .map(ObservedPnpDevice::upper_id)
        .collect();

    let mut wired_up = false;
    let mut any_wifi_nic_up = false;
    let mut up_nic_pnp_ids: Vec<String> = Vec::new();

    for nic in active_nics {
        let up = nic.status.as_deref() == Some("Up");
        let desc = normalize_brand_text(&format!(
            "{} {}",
            nic.name,
            nic.interface_description.as_deref().unwrap_or("")
        ));
        if is_virtual_network_text(&desc, "") {
            continue;
        }
        let pnp_upper = nic.pnp_device_id.trim().to_ascii_uppercase();
        if up && !pnp_upper.is_empty() && pnp_upper != "UNAVAILABLE" {
            up_nic_pnp_ids.push(pnp_upper.clone());
        }
        let matches_pci_eth = !pnp_upper.is_empty()
            && pci_ethernet_ids
                .iter()
                .any(|id| id == &pnp_upper || id.starts_with(&pnp_upper) || pnp_upper.starts_with(id));

        if is_wifi_text(&desc) {
            if up {
                any_wifi_nic_up = true;
            }
        } else if up && (matches_pci_eth || is_wired_ethernet_text(&desc)) {
            wired_up = true;
        }
    }

    let mut wifi_state = HardwarePresenceState::NotPresent;
    let mut matched_wifi_count = 0usize;

    for dev in devices {
        if !is_onboard_wifi_device(dev) {
            continue;
        }
        matched_wifi_count += 1;
        let state = if dev.is_disabled_in_windows() {
            HardwarePresenceState::DisabledInWindows
        } else if dev.is_started() {
            let dev_id = dev.upper_id();
            let linked_up = up_nic_pnp_ids
                .iter()
                .any(|p| p == &dev_id || dev_id.starts_with(p) || p.starts_with(&dev_id))
                || any_wifi_nic_up;
            if linked_up {
                HardwarePresenceState::PresentActive
            } else {
                HardwarePresenceState::PresentIdle
            }
        } else {
            // Present on PCI/CNVi bus without driver started: enabled in BIOS, idle in OS.
            HardwarePresenceState::PresentIdle
        };
        wifi_state = wifi_state.merge(state);
    }

    let _ = matched_wifi_count;
    (wifi_state, wired_up)
}

/// Classifies present Bluetooth host/radio controllers ONLY (excludes paired child peripherals).
pub fn classify_bluetooth_devices(devices: &[ObservedPnpDevice]) -> HardwarePresenceState {
    let mut state = HardwarePresenceState::NotPresent;
    for dev in devices {
        let id = dev.upper_id();
        let enumerator = dev.enumerator.to_ascii_uppercase();
        if id.starts_with("BTHENUM\\")
            || id.starts_with("BTHLE\\")
            || id.starts_with("BTHLEDEVICE\\")
            || id.starts_with("BTH\\")
            || id.starts_with("SWD\\")
            || id.starts_with("ROOT\\")
            || id.starts_with("HID\\")
            || matches!(
                enumerator.as_str(),
                "BTHENUM" | "BTHLE" | "BTHLEDEVICE" | "BTH" | "SWD" | "ROOT" | "HID"
            )
        {
            continue;
        }
        let is_radio_bus = id.starts_with("USB\\")
            || id.starts_with("PCI\\")
            || id.starts_with("ACPI\\")
            || id.starts_with("UART\\")
            || id.starts_with("SD\\")
            || matches!(enumerator.as_str(), "USB" | "PCI" | "ACPI" | "UART" | "SD");
        if !is_radio_bus {
            continue;
        }
        state = state.merge(dev.presence_state());
    }
    state
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DisplayClassification {
    pub has_discrete: bool,
    pub primary_discrete_index: Option<usize>,
    pub igpu_state: HardwarePresenceState,
    pub all_display_pci_bus_devs: Vec<(u32, u32)>,
    pub amd_display_pci_bus_devs: Vec<(u32, u32)>,
    pub discrete_intel_pci_bus_devs: Vec<(u32, u32)>,
}

fn is_virtual_or_basic_display(dev: &ObservedPnpDevice) -> bool {
    let id = dev.upper_id();
    let enumerator = dev.enumerator.to_ascii_uppercase();
    if !dev.is_pci()
        || id.starts_with("ROOT\\")
        || id.starts_with("SWD\\")
        || id.starts_with("USB\\")
        || matches!(enumerator.as_str(), "ROOT" | "SWD" | "USB" | "DISPLAY")
    {
        return true;
    }
    let text = dev.combined_text_lower();
    const VIRTUAL: &[&str] = &[
        "basic display",
        "basis-anzeigetreiber",
        "temel goruntu",
        "carte video de base",
        "adaptador de pantalla basico",
        "parsec",
        "virtual display",
        "spacedesk",
        "citrix",
        "vmware",
        "virtualbox",
        "luminoncore",
        "amyuni",
        "meta virtual",
        "oculus virtual",
        "remote display",
        "mirror driver",
        "teamviewer",
        "anydesk",
        "sunshine",
        "apollo",
        "idd sample",
        "indirect display",
        "vdd by",
        "mttvdd",
        "dummy display",
    ];
    VIRTUAL.iter().any(|k| text.contains(k))
        || has_word(&text, "vdd")
        || dev.service.eq_ignore_ascii_case("BasicDisplay")
}

pub fn is_discrete_amd_gpu_name(text: &str) -> bool {
    if text.contains("radeon rx")
        || text.contains("radeon pro")
        || text.contains("radeon vii")
        || text.contains("firepro")
        || text.contains("instinct")
        || text.contains("radeon r9")
        || text.contains("radeon vega frontier")
    {
        return true;
    }
    // Workstation W-series (e.g., "AMD Radeon W6800", "Radeon Pro W7900", "WX 7100").
    if text.contains("radeon")
        && text.split_whitespace().any(|tok| {
            let b = tok.as_bytes();
            (b.len() >= 4
                && b[0] == b'w'
                && b[1..4].iter().all(u8::is_ascii_digit))
                || (b.len() >= 5
                    && b.starts_with(b"wx")
                    && b[2..5].iter().all(u8::is_ascii_digit))
        })
    {
        return true;
    }
    // Older discrete R7/R5 200/300 series (e.g. "Radeon R7 370"), excluding APU "Radeon R7 Graphics".
    if (text.contains("radeon r7 ") || text.contains("radeon r5 "))
        && !text.contains("graphics")
        && text
            .split_whitespace()
            .any(|tok| tok.len() >= 3 && tok.as_bytes()[..3].iter().all(u8::is_ascii_digit))
    {
        return true;
    }
    false
}

fn is_integrated_amd_gpu_name(text: &str) -> bool {
    if is_discrete_amd_gpu_name(text) {
        return false;
    }
    if text.contains("radeon graphics")
        || (text.contains("radeon") && text.contains("graphics"))
        || text.contains("vega")
    {
        return true;
    }
    // Mobile/APU integrated RDNA/RDNA3/RDNA3.5 GPUs: Radeon 610M, 660M, 680M, 740M, 760M, 780M, 860M, 880M, 890M.
    text.contains("radeon")
        && text.split_whitespace().any(|tok| {
            let b = tok.as_bytes();
            b.len() == 4
                && b[..3].iter().all(u8::is_ascii_digit)
                && b[3] == b'm'
                && matches!(b[0], b'6' | b'7' | b'8' | b'9')
        })
}

pub fn is_discrete_intel_gpu_name(text: &str) -> bool {
    if text.contains("iris xe max") || has_word(text, "dg1") {
        return true;
    }
    // Discrete Intel Arc desktop/mobile cards: Arc A3xx, A5xx, A7xx, B5xx, B7xx, Arc Pro A/B.
    // Integrated Core Ultra Arc GPUs are named "Intel Arc Graphics", "Intel Arc 140V", "Intel Arc 130T".
    for prefix in ["arc a3", "arc a5", "arc a7", "arc b5", "arc b7", "arc pro a", "arc pro b"] {
        if let Some((_, tail)) = text.split_once(prefix) {
            if tail.starts_with(|c: char| c.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

/// Classifies present physical display adapters into discrete vs integrated GPUs.
pub fn classify_display_devices(
    devices: &[ObservedPnpDevice],
    cpu_name: &str,
) -> DisplayClassification {
    let mut out = DisplayClassification::default();
    let cpu_lower = normalize_brand_text(cpu_name);
    let cpu_is_amd = cpu_lower.contains("amd") || cpu_lower.contains("ryzen") || cpu_lower.contains("athlon");

    // Pass 1: identify unambiguous discrete GPUs and record PCI (bus, dev) locations.
    let mut discrete_indices: Vec<usize> = Vec::new();
    let mut physical_indices: Vec<usize> = Vec::new();

    for (idx, dev) in devices.iter().enumerate() {
        if is_virtual_or_basic_display(dev) {
            continue;
        }
        physical_indices.push(idx);
        if let Some(bd) = dev.pci_bus_device() {
            if !out.all_display_pci_bus_devs.contains(&bd) {
                out.all_display_pci_bus_devs.push(bd);
            }
            if dev.has_id_token("VEN_1002") && !out.amd_display_pci_bus_devs.contains(&bd) {
                out.amd_display_pci_bus_devs.push(bd);
            }
        }

        let text = dev.combined_text_lower();
        let is_discrete = if dev.has_id_token("VEN_10DE") {
            true
        } else if dev.has_id_token("VEN_1002") {
            is_discrete_amd_gpu_name(&text)
        } else if dev.has_id_token("VEN_8086") {
            let d = is_discrete_intel_gpu_name(&text);
            if d {
                if let Some(bd) = dev.pci_bus_device() {
                    if !out.discrete_intel_pci_bus_devs.contains(&bd) {
                        out.discrete_intel_pci_bus_devs.push(bd);
                    }
                }
            }
            d
        } else {
            false
        };

        if is_discrete {
            discrete_indices.push(idx);
        }
    }

    if !discrete_indices.is_empty() {
        out.has_discrete = true;
        // Prefer a started discrete GPU over a Windows-disabled one.
        out.primary_discrete_index = discrete_indices
            .iter()
            .copied()
            .find(|&idx| devices[idx].is_started())
            .or_else(|| discrete_indices.first().copied());
    }

    // Pass 2: classify remaining physical adapters as integrated GPU.
    for idx in physical_indices {
        if discrete_indices.contains(&idx) {
            continue;
        }
        let dev = &devices[idx];
        let text = dev.combined_text_lower();
        let is_igpu = if dev.has_id_token("VEN_8086") {
            // Non-discrete Intel PCI display adapter (UHD, Iris, Intel Graphics, integrated Arc Graphics/140V).
            true
        } else if dev.has_id_token("VEN_1002") {
            is_integrated_amd_gpu_name(&text)
                || (cpu_is_amd && (out.has_discrete || text.contains("radeon")))
        } else {
            false
        };
        if is_igpu {
            out.igpu_state = out.igpu_state.merge(dev.presence_state());
        }
    }

    out
}

fn is_external_usb_audio_peripheral(text: &str) -> bool {
    const EXTERNAL_AUDIO: &[&str] = &[
        "headset",
        "headphone",
        "earbud",
        "microphone",
        "webcam",
        "camera",
        "capture",
        "logitech",
        "hyperx",
        "razer",
        "steelseries",
        "focusrite",
        "scarlett",
        "fiio",
        "corsair",
        "astro",
        "sennheiser",
        "epos",
        "elgato",
        "rode",
        "shure",
        "blue yeti",
        "yeti",
        "schiit",
        "topping",
        "ifi ",
        "sound blaster",
        "creative",
        "goxlr",
        "motu",
        "audient",
        "presonus",
        "behringer",
        "steinberg",
        "yamaha",
        "audio-technica",
        "bose",
        "sony ",
        "jbl",
        "jabra",
        "plantronics",
        "poly ",
        "turtle beach",
        "beyerdynamic",
        "rog delta",
        "rog theta",
        "rog fusion",
        "rog cetra",
        "rog strix go",
        "tuf gaming h",
        "immerse gh",
        "aorus h",
    ];
    EXTERNAL_AUDIO.iter().any(|k| text.contains(k)) || has_word(text, "mic")
}

fn extract_usb_vid_pid(id_upper: &str) -> Option<String> {
    let vid_pos = id_upper.find("VID_")?;
    let vid = id_upper.get(vid_pos + 4..vid_pos + 8)?;
    let pid_pos = id_upper.find("PID_")?;
    let pid = id_upper.get(pid_pos + 4..pid_pos + 8)?;
    if vid.chars().all(|c| c.is_ascii_hexdigit()) && pid.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(format!("{vid}:{pid}"))
    } else {
        None
    }
}

fn is_onboard_usb_alc_codec(dev: &ObservedPnpDevice) -> bool {
    let id = dev.upper_id();
    if !id.starts_with("USB\\") {
        return false;
    }
    let text = dev.combined_text_lower();
    if is_external_usb_audio_peripheral(&text) {
        return false;
    }
    // Motherboard vendor USB VIDs commonly wiring Realtek ALC4080 / ALC4082 internally:
    // 0B05 = ASUS, 0DB0 = MSI, 0414 = Gigabyte, 26CE = ASRock, 0BDA = Realtek.
    let is_mobo_vid = ["VID_0B05", "VID_0DB0", "VID_0414", "VID_26CE"]
        .iter()
        .any(|v| dev.has_id_token(v));
    let is_realtek_vid = dev.has_id_token("VID_0BDA");
    if !is_mobo_vid && !is_realtek_vid {
        return false;
    }

    if text.contains("alc4080") || text.contains("alc4082") || text.contains("alc40") {
        return true;
    }
    if text.contains("realtek") && text.contains("audio") {
        return true;
    }
    if is_mobo_vid
        && (text.contains("usb audio")
            || text.contains("high definition audio")
            || text.contains("sonic studio")
            || text.contains("nahimic"))
    {
        return true;
    }
    false
}

fn is_non_gpu_hda_codec(dev: &ObservedPnpDevice) -> bool {
    let id = dev.upper_id();
    if !(id.starts_with("HDAUDIO\\") || id.starts_with("INTELAUDIO\\")) {
        return false;
    }
    if !id.contains("FUNC_01") {
        return false;
    }
    // Exclude NVIDIA (10DE), AMD/ATI HDMI (1002), and Intel Display Audio (8086) codecs.
    if ["VEN_10DE", "VEN_1002", "VEN_8086"]
        .iter()
        .any(|v| id.contains(v))
    {
        return false;
    }
    true
}

fn is_motherboard_pci_hda_controller(
    dev: &ObservedPnpDevice,
    displays: &DisplayClassification,
) -> bool {
    if !dev.is_pci() {
        return false;
    }
    if !(dev.has_id_token("CC_0403") || dev.has_id_token("CC_0401")) {
        return false;
    }
    // Exclude all NVIDIA GPU HDMI/DP audio controllers.
    if dev.has_id_token("VEN_10DE") {
        return false;
    }
    let text = dev.combined_text_lower();
    let bd = dev.pci_bus_device();

    // Exclude AMD Radeon GPU HDMI/DP audio (same PCI bus/device as an AMD display adapter, or display/HDMI text).
    if dev.has_id_token("VEN_1002") {
        if let Some(bd) = bd {
            if displays.amd_display_pci_bus_devs.contains(&bd)
                || displays.all_display_pci_bus_devs.contains(&bd)
            {
                return false;
            }
        }
        if text.contains("radeon")
            || text.contains("hdmi")
            || text.contains("display audio")
            || text.contains("ati ")
        {
            return false;
        }
        // VEN_1002 is ATI/AMD GPU silicon (motherboard AMD chipset/SoC HDA uses VEN_1022).
        return false;
    }

    // Exclude discrete Intel Arc HDMI audio (same PCI bus/device as discrete Intel Arc display adapter)
    // and dedicated legacy Intel Display Audio controllers.
    if dev.has_id_token("VEN_8086") {
        if let Some(bd) = bd {
            if displays.discrete_intel_pci_bus_devs.contains(&bd)
                || displays.all_display_pci_bus_devs.contains(&bd)
            {
                return false;
            }
        }
        if text.contains("display audio") {
            return false;
        }
        return true;
    }

    // Include AMD FCH / Family 17h/19h/1Ah HD Audio controllers (VEN_1022).
    dev.has_id_token("VEN_1022")
}

/// Classifies motherboard onboard HD Audio across PCI chipset HDA (`CC_0403`/`CC_0401`),
/// non-GPU `HDAUDIO`/`INTELAUDIO` codecs, and onboard internal-USB codecs (`ALC4080`/`ALC4082`).
pub fn classify_audio_devices(
    pci_audio: &[ObservedPnpDevice],
    media_devices: &[ObservedPnpDevice],
    usb_devices: &[ObservedPnpDevice],
    displays: &DisplayClassification,
) -> HardwarePresenceState {
    let mut codec_state = HardwarePresenceState::NotPresent;
    let mut media_usb_vid_pids: BTreeSet<String> = BTreeSet::new();

    for dev in media_devices {
        if is_non_gpu_hda_codec(dev) {
            codec_state = codec_state.merge(dev.presence_state());
        } else if is_onboard_usb_alc_codec(dev) {
            if let Some(vp) = extract_usb_vid_pid(&dev.upper_id()) {
                media_usb_vid_pids.insert(vp);
            }
            codec_state = codec_state.merge(dev.presence_state());
        }
    }

    // Fallback check on USB class devices for onboard ALC4080/4082 whose composite parent was disabled
    // in Device Manager (hiding its child MEDIA audio interface).
    for dev in usb_devices {
        if !is_onboard_usb_alc_codec(dev) {
            continue;
        }
        if let Some(vp) = extract_usb_vid_pid(&dev.upper_id()) {
            if media_usb_vid_pids.contains(&vp) {
                continue;
            }
        }
        codec_state = codec_state.merge(dev.presence_state());
    }

    if codec_state != HardwarePresenceState::NotPresent {
        return codec_state;
    }

    let mut pci_hda_state = HardwarePresenceState::NotPresent;
    for dev in pci_audio {
        if is_motherboard_pci_hda_controller(dev, displays) {
            pci_hda_state = pci_hda_state.merge(dev.presence_state());
        }
    }

    pci_hda_state
}

/// CPU topology summary derived from Win32 `GetLogicalProcessorInformationEx(RelationProcessorCore)`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CpuTopologySummary {
    pub physical_cores: usize,
    pub logical_threads: usize,
    pub p_cores: usize,
    pub e_cores: usize,
    pub p_core_smt_active: Option<bool>,
    pub is_hybrid: bool,
}

/// Summarizes physical core records `(logical_threads_on_core, efficiency_class)`.
pub fn summarize_core_topology(cores: &[(u32, u8)]) -> Option<CpuTopologySummary> {
    let valid: Vec<(u32, u8)> = cores.iter().copied().filter(|&(t, _)| t > 0).collect();
    if valid.is_empty() {
        return None;
    }
    let max_eff = valid.iter().map(|&(_, eff)| eff).max().unwrap_or(0);
    let min_eff = valid.iter().map(|&(_, eff)| eff).min().unwrap_or(0);
    let is_hybrid = max_eff > min_eff;
    let p_cores = valid.iter().filter(|&&(_, eff)| eff == max_eff).count();
    let e_cores = valid.len().saturating_sub(p_cores);
    let logical_threads = valid.iter().map(|&(t, _)| t as usize).sum();
    let p_core_smt_active = Some(valid.iter().any(|&(t, eff)| eff == max_eff && t >= 2));

    Some(CpuTopologySummary {
        physical_cores: valid.len(),
        logical_threads,
        p_cores,
        e_cores,
        p_core_smt_active,
        is_hybrid,
    })
}

/// Detects CPU architectures that physically lack SMT / Hyper-Threading in silicon.
pub fn cpu_lacks_smt(cpu_name: &str) -> bool {
    let n = normalize_brand_text(cpu_name);

    // Intel Core Ultra 200S / 200H / 200HX / 200V (Arrow Lake / Lunar Lake) — no Hyper-Threading.
    if n.contains("core ultra") {
        let is_2xx = n.split(|c: char| !c.is_ascii_alphanumeric()).any(|tok| {
            let b = tok.as_bytes();
            b.len() >= 3
                && b.len() <= 5
                && b[0] == b'2'
                && b[1].is_ascii_digit()
                && b[2].is_ascii_digit()
                && b[3..].iter().all(u8::is_ascii_alphabetic)
        });
        if is_2xx {
            return true;
        }
    }

    // Intel 9th-gen & 8th-gen non-HT desktop/mobile parts (i7-9700*, i5-9xxx, i3-9xxx, i5-8xxx, i3-8xxx).
    if n.contains("i7-9700") {
        return true;
    }
    for prefix in ["i5-9", "i3-9", "i5-8", "i3-8"] {
        if let Some((_, tail)) = n.split_once(prefix) {
            let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
            if digits == 3 {
                return true;
            }
        }
    }

    // Budget families without HT/SMT (only consulted when SMT is not active).
    if n.contains("celeron") || n.contains("pentium") || n.contains("athlon") {
        return true;
    }

    // Non-SMT AMD Ryzen desktop/APU parts (e.g. Ryzen 5 3500/3500X, Ryzen 3 3200G/2200G/2300X/1200/1300X).
    if n.contains("ryzen")
        && n.split(|c: char| !c.is_ascii_alphanumeric()).any(|tok| {
            matches!(
                tok,
                "3500" | "3500x" | "3200g" | "2200g" | "2300x" | "1200" | "1300x"
            )
        })
    {
        return true;
    }

    false
}

/// Firmware directory entries are little-endian DWORDs, unlike provider signatures.
pub fn acpi_present(directory: &[u8], signature: [u8; 4]) -> Option<bool> {
    if directory.is_empty() || !directory.len().is_multiple_of(4) {
        return None;
    }
    let id = u32::from_le_bytes(signature);
    Some(
        directory
            .as_chunks::<4>()
            .0
            .iter()
            .any(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) == id),
    )
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct DimmSummary {
    pub count: usize,
    pub generation: Option<&'static str>,
    pub speed: Option<u32>,
    pub configured_speed: Option<u32>,
    pub rated_speed: Option<u32>,
    pub channels: Option<usize>,
    pub is_soldered_lpddr: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct ChannelKey {
    controller: u8,
    channel: u8,
}

fn parse_controller_prefix(compact: &str) -> (u8, &str) {
    for prefix in ["CONTROLLER", "CTRL", "MC", "NODE", "CPU", "P"] {
        if let Some(rest) = compact.strip_prefix(prefix) {
            if let Some((&digit, tail)) = rest.as_bytes().split_first() {
                if digit.is_ascii_digit() {
                    // Ensure P0 is followed by CHANNEL/CHAN/CH/DIMM (so "P0CHANNELA" matches, not random words).
                    if prefix != "P"
                        || tail.starts_with(b"CHANNEL")
                        || tail.starts_with(b"CHAN")
                        || tail.starts_with(b"CH")
                        || tail.starts_with(b"DIMM")
                    {
                        return (
                            digit - b'0',
                            std::str::from_utf8(tail).unwrap_or(compact),
                        );
                    }
                }
            }
        }
    }
    (0, compact)
}

fn channel_id_byte(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'H' => Some(c - b'A'),
        b'0'..=b'7' => Some(c - b'0'),
        _ => None,
    }
}

/// Parses explicit channel identifiers from SMBIOS Type 17 `DeviceLocator` or `BankLabel`.
/// Handles ASUS (`DIMM_A2`/`P0 CHANNEL A`), MSI (`DIMMA2`), Gigabyte (`Controller0-ChannelA-DIMM1`/`P0 CHANNEL A`),
/// ASRock (`A1_DIMM0`/`B1_DIMM0`/`DDR5_A2`), and Intel OEM (`ChannelA-DIMM0`/`ChannelB-DIMM0`).
fn parse_explicit_channel(label: &str) -> Option<ChannelKey> {
    let compact: String = label
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if compact.is_empty() {
        return None;
    }

    let (controller, body) = parse_controller_prefix(&compact);

    // 1. Explicit CHANNEL / CHAN / CH markers (e.g. "P0 CHANNEL A", "Controller0-ChannelA-DIMM1", "ChannelB-DIMM0", "ChannelA1", "CH_B2").
    for prefix in ["CHANNEL", "CHAN", "CH"] {
        if let Some((_, tail)) = body.split_once(prefix) {
            let Some((&first, rest)) = tail.as_bytes().split_first() else {
                continue;
            };
            if rest.is_empty()
                || rest.starts_with(b"DIMM")
                || rest.starts_with(b"SLOT")
                || rest.starts_with(b"A")
                || rest.starts_with(b"B")
                || rest.iter().all(u8::is_ascii_digit)
            {
                if let Some(ch) = channel_id_byte(first) {
                    return Some(ChannelKey {
                        controller,
                        channel: ch,
                    });
                }
            }
        }
    }

    // 2. ASRock-style prefix before DIMM (e.g. "A1_DIMM0", "B1_DIMM0", "A2_DIMM1").
    if let Some((before, after)) = body.split_once("DIMM") {
        let before_clean = before
            .strip_prefix("DDR5")
            .or_else(|| before.strip_prefix("DDR4"))
            .or_else(|| before.strip_prefix("DDR3"))
            .unwrap_or(before);
        match before_clean.as_bytes() {
            [letter @ b'A'..=b'H', b'0'..=b'9'] | [letter @ b'A'..=b'H'] => {
                return Some(ChannelKey {
                    controller,
                    channel: letter - b'A',
                });
            }
            _ => {}
        }
        // Suffix after DIMM (e.g. "DIMM_A2", "DIMMA2", "DIMM_B1", "DIMM_A").
        match after.as_bytes() {
            [letter @ b'A'..=b'H', b'0'..=b'9'] | [letter @ b'A'..=b'H'] => {
                return Some(ChannelKey {
                    controller,
                    channel: letter - b'A',
                });
            }
            _ => {}
        }
    }

    // 3. Bare slot notation like "A1", "A2", "B1", "B2", "DDR5_A2", "DDR4_B2".
    let bare = body
        .strip_prefix("DDR5")
        .or_else(|| body.strip_prefix("DDR4"))
        .or_else(|| body.strip_prefix("DDR3"))
        .unwrap_or(body);
    match bare.as_bytes() {
        [letter @ b'A'..=b'H', b'0'..=b'9'] => Some(ChannelKey {
            controller,
            channel: letter - b'A',
        }),
        _ => None,
    }
}

/// Parses `BANK <N>` from `BankLabel` (e.g. MSI `BANK 0` vs `BANK 2`).
fn parse_bank_number(label: &str) -> Option<u8> {
    let compact: String = label
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let tail = compact.strip_prefix("BANK")?;
    tail.parse::<u8>().ok()
}

fn word(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn dimm_configured_speed(data: &[u8]) -> Option<u32> {
    let speed = match word(data, 0x20).unwrap_or(0) {
        0xffff => data
            .get(0x58..0x5c)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
            .filter(|&v| v != 0 && v != u32::MAX)
            .unwrap_or(0),
        n => u32::from(n),
    };
    (speed != 0).then_some(speed)
}

fn dimm_rated_speed(data: &[u8]) -> Option<u32> {
    let speed = match word(data, 0x15).unwrap_or(0) {
        0xffff => data
            .get(0x54..0x58)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
            .filter(|&v| v != 0 && v != u32::MAX)
            .unwrap_or(0),
        n => u32::from(n),
    };
    (speed != 0).then_some(speed)
}

fn smbios_string<'a>(strings: &'a [u8], index: Option<&u8>) -> Option<&'a str> {
    let idx = (*index?).checked_sub(1)?;
    let bytes = strings.split(|&b| b == 0).nth(idx as usize)?;
    std::str::from_utf8(bytes).ok().map(str::trim)
}

fn smbios_memory_gen(code: u8) -> Option<(&'static str, bool)> {
    match code {
        0x18 => Some(("DDR3", false)),
        0x1a => Some(("DDR4", false)),
        0x1e => Some(("LPDDR4", true)),
        0x22 => Some(("DDR5", false)),
        0x23 => Some(("LPDDR5", true)),
        0x24 => Some(("LPDDR5X", true)),
        _ => None,
    }
}

/// Parses SMBIOS Type 2 (Baseboard) with fallback to Type 1 (System) Manufacturer & Product.
pub fn parse_smbios_board_info(raw: &[u8]) -> (Option<String>, Option<String>) {
    let Some(length_bytes) = raw.get(4..8) else {
        return (None, None);
    };
    let length = u32::from_le_bytes(length_bytes.try_into().unwrap()) as usize;
    let Some(mut table) = raw.get(8..8usize.saturating_add(length).min(raw.len())) else {
        return (None, None);
    };
    let (mut t2_mfg, mut t2_prod) = (None, None);
    let (mut t1_mfg, mut t1_prod) = (None, None);

    while !table.is_empty() {
        let Some(&kind) = table.first() else { break };
        if kind == 127 {
            break;
        }
        let Some(&len_byte) = table.get(1) else { break };
        let len = usize::from(len_byte);
        if len < 4 || len > table.len() {
            break;
        }
        let data = &table[..len];
        let tail = &table[len..];
        let Some(end) = tail.windows(2).position(|w| w == [0, 0]) else {
            break;
        };
        let strings = &tail[..end];
        table = &tail[end + 2..];

        if kind == 2 && len >= 6 {
            t2_mfg = t2_mfg.or_else(|| {
                clean_oem_placeholder(smbios_string(strings, data.get(0x04)).map(str::to_owned))
            });
            t2_prod = t2_prod.or_else(|| {
                clean_oem_placeholder(smbios_string(strings, data.get(0x05)).map(str::to_owned))
            });
        } else if kind == 1 && len >= 6 {
            t1_mfg = t1_mfg.or_else(|| {
                clean_oem_placeholder(smbios_string(strings, data.get(0x04)).map(str::to_owned))
            });
            t1_prod = t1_prod.or_else(|| {
                clean_oem_placeholder(smbios_string(strings, data.get(0x05)).map(str::to_owned))
            });
        }
    }

    (t2_mfg.or(t1_mfg), t2_prod.or(t1_prod))
}

/// Parse RawSMBIOSData without reading past the declared table or a record's
/// formatted section. Never infer dual-channel from module count alone.
pub fn parse_dimms(raw: &[u8]) -> Option<DimmSummary> {
    let length = u32::from_le_bytes(raw.get(4..8)?.try_into().ok()?) as usize;
    let mut table = raw.get(8..8usize.checked_add(length)?)?;
    let mut summary = DimmSummary::default();
    let mut explicit_channels: BTreeSet<ChannelKey> = BTreeSet::new();
    let mut all_explicit_known = true;
    let mut bank_numbers: Vec<Option<u8>> = Vec::new();
    let mut raw_locators: Vec<(String, String)> = Vec::new();

    while !table.is_empty() {
        let kind = *table.first()?;
        if kind == 127 {
            break;
        }
        let len = usize::from(*table.get(1)?);
        if len < 4 {
            return None;
        }
        let data = table.get(..len)?;
        let tail = table.get(len..)?;
        let end = tail.windows(2).position(|w| w == [0, 0])?;
        let strings = &tail[..end];
        table = &tail[end + 2..];
        if kind != 17 || matches!(word(data, 0x0c), None | Some(0 | 0xffff)) {
            continue;
        }

        let dev_loc = smbios_string(strings, data.get(0x10)).unwrap_or("");
        let bank_lbl = smbios_string(strings, data.get(0x11)).unwrap_or("");
        raw_locators.push((dev_loc.to_ascii_uppercase(), bank_lbl.to_ascii_uppercase()));

        match parse_explicit_channel(dev_loc).or_else(|| parse_explicit_channel(bank_lbl)) {
            Some(ch) => {
                explicit_channels.insert(ch);
            }
            None => {
                all_explicit_known = false;
            }
        }
        bank_numbers.push(parse_bank_number(bank_lbl));

        summary.count += 1;
        if let Some(cfg) = dimm_configured_speed(data) {
            summary.configured_speed = Some(summary.configured_speed.map_or(cfg, |old| old.min(cfg)));
        }
        if let Some(rated) = dimm_rated_speed(data) {
            summary.rated_speed = Some(summary.rated_speed.map_or(rated, |old| old.min(rated)));
        }
        if let Some(effective) = dimm_configured_speed(data).or_else(|| dimm_rated_speed(data)) {
            summary.speed = Some(summary.speed.map_or(effective, |old| old.min(effective)));
        }
        if let Some(&code) = data.get(0x12) {
            if let Some((gen_label, soldered)) = smbios_memory_gen(code) {
                summary.generation = Some(gen_label);
                summary.is_soldered_lpddr |= soldered;
            }
        }
    }

    if summary.count == 0 {
        return None;
    }

    // If >= 2 populated sticks report identical (DeviceLocator, BankLabel) strings,
    // the firmware emitted placeholder strings — never falsely claim Single-Channel.
    let all_identical_locators = summary.count >= 2
        && raw_locators
            .first()
            .is_some_and(|first| raw_locators.iter().all(|loc| loc == first));

    if !all_identical_locators {
        if all_explicit_known {
            summary.channels = Some(explicit_channels.len());
        } else if bank_numbers.iter().all(Option::is_some) {
            // MSI / AMI 4-slot boards: BANK 0/1 = Channel A, BANK 2/3 = Channel B.
            // Only infer multi-channel when >= 2 distinct bank pairs (bank / 2) are populated;
            // never infer Single-Channel from BANK 0 + BANK 1 (ambiguous on 2-slot ITX/laptop boards).
            let bank_groups: BTreeSet<u8> = bank_numbers
                .iter()
                .flatten()
                .map(|&b| b / 2)
                .collect();
            if bank_groups.len() >= 2 {
                summary.channels = Some(bank_groups.len());
            }
        }
    }

    Some(summary)
}

pub fn allocated_bytes(base: u64, end: u64) -> Option<u64> {
    (end >= base).then(|| end.saturating_sub(base).saturating_add(1))
}

fn bar_state(bytes: Option<u64>, discrete: bool, has_igpu: bool) -> (BiosHealthStatus, String) {
    let Some(bytes) = bytes else {
        if !discrete && has_igpu {
            return (Info, "Integrated GPU only (N/A)".into());
        }
        return (Info, "Unverified".into());
    };
    let enabled = bytes > 256 * 1024 * 1024;
    let size = if bytes % (1 << 30) == 0 {
        format!("{} GB", bytes >> 30)
    } else if bytes % (1 << 20) == 0 {
        format!("{} MB", bytes >> 20)
    } else {
        format!("{bytes} bytes")
    };
    if enabled {
        (Optimal, format!("Enabled · {size} Large Memory Range"))
    } else {
        (Attention, format!("Disabled · {size} Memory Range"))
    }
}

#[derive(Default)]
pub struct BiosInputs {
    pub board: MotherboardInfo,
    pub memory: MemoryInfo,
    pub dimms: Option<DimmSummary>,
    pub cpu: String,
    pub cores: usize,
    pub threads: usize,
    pub cpu_topology: Option<CpuTopologySummary>,
    pub uefi: bool,
    pub laptop: bool,
    pub bitlocker: Option<bool>,
    pub max_bar_bytes: Option<u64>,
    /// Current and maximum generation, then current and maximum lane count.
    pub link: Option<(u32, u32, u32, u32)>,
    pub wifi: Option<HardwarePresenceState>,
    pub wired: bool,
    pub bluetooth: Option<HardwarePresenceState>,
    pub integrated: Option<HardwarePresenceState>,
    pub discrete: bool,
    pub audio: Option<HardwarePresenceState>,
    pub virtualization: bool,
    pub iommu: Option<bool>,
    pub secure: Option<bool>,
    pub tpm: Option<bool>,
    pub anti_cheat: bool,
}

fn match_vendor_str(raw: &str) -> Option<&'static str> {
    let n = normalize_brand_text(raw);
    if n.is_empty() {
        return None;
    }
    if n.contains("asustek")
        || n.contains("asus")
        || has_word(&n, "rog")
        || has_word(&n, "tuf")
    {
        return Some("ASUS");
    }
    if n.contains("micro-star") || n.contains("micro star") || has_word(&n, "msi") {
        return Some("MSI");
    }
    if n.contains("gigabyte") || n.contains("aorus") {
        return Some("Gigabyte");
    }
    if n.contains("asrock") {
        return Some("ASRock");
    }
    if n.contains("nzxt") {
        return Some("NZXT");
    }
    if n.contains("biostar") {
        return Some("Biostar");
    }
    if n.contains("evga") {
        return Some("EVGA");
    }
    if n.contains("dell")
        || n.contains("hewlett-packard")
        || n.contains("hewlett packard")
        || has_word(&n, "hp")
        || n.contains("lenovo")
        || n.contains("acer")
        || n.contains("alienware")
        || n.contains("razer")
        || n.contains("framework")
        || n.contains("microsoft")
    {
        return Some("OEM");
    }
    None
}

/// Normalizes SMBIOS Type 2 `Manufacturer` (falling back to Type 1 `Manufacturer` / Board `Product`).
pub fn normalize_board_vendor(manufacturer: Option<&str>, product: Option<&str>) -> &'static str {
    manufacturer
        .and_then(match_vendor_str)
        .or_else(|| product.and_then(match_vendor_str))
        .unwrap_or("Generic")
}

/// Built-in BIOS search shortcut hint for major motherboard UEFI implementations.
pub fn bios_search_hint(board: &str) -> Option<&'static str> {
    match board {
        "ASUS" => Some("BIOS Search: F9"),
        "MSI" => Some("BIOS Search: Ctrl+F"),
        "Gigabyte" => Some("BIOS Search: Alt+F"),
        "ASRock" | "NZXT" => Some("BIOS Search: F4"),
        _ => None,
    }
}

/// Complete `(Motherboard Vendor × CPU Vendor)` BIOS menu path matrix.
pub fn bios_path(board: &str, cpu: &str, id: &str) -> String {
    let amd = cpu == "AMD";
    let (menu, setting): (&str, &str) = match board {
        "ASUS" => match id {
            "ram" => (
                "Ai Tweaker > Ai Overclock Tuner",
                if amd { "EXPO / DOCP" } else { "XMP" },
            ),
            "rebar" => (
                "Advanced > PCI Subsystem Settings",
                "Above 4G Decoding + Re-Size BAR Support",
            ),
            "csm" => ("Boot > CSM", "Launch CSM > Disabled"),
            "link" if amd => (
                "Advanced > Onboard Devices Configuration",
                "PCIEX16_1 Link Mode > Auto",
            ),
            "link" => (
                "Advanced > System Agent (SA) Configuration > PCI Express Configuration",
                "PCIEX16 Link Speed > Auto",
            ),
            "smt" if amd => ("Advanced > AMD CBS > CPU Common Options", "SMT Control"),
            "smt" => ("Advanced > CPU Configuration", "Hyper-Threading"),
            "wifi" => (
                "Advanced > Onboard Devices Configuration",
                "Wi-Fi Controller / Connectivity Mode",
            ),
            "bt" => (
                "Advanced > Onboard Devices Configuration",
                "Bluetooth Controller",
            ),
            "igpu" if amd => ("Advanced > NB Configuration", "Integrated Graphics"),
            "igpu" => (
                "Advanced > System Agent (SA) Configuration > Graphics Configuration",
                "iGPU Multi-Monitor / Primary Display",
            ),
            "audio" => (
                "Advanced > Onboard Devices Configuration",
                "HD Audio Controller",
            ),
            "virt" => (
                "Advanced > CPU Configuration",
                if amd {
                    "SVM Mode"
                } else {
                    "Intel (VMX) Virtualization Technology"
                },
            ),
            "iommu" if amd => ("Advanced > AMD CBS > NBIO Common Options", "IOMMU"),
            "iommu" => ("Advanced > System Agent (SA) Configuration", "VT-d"),
            "secure" => ("Boot > Secure Boot", "OS Type > Windows UEFI Mode"),
            "tpm" if amd => (
                "Advanced > AMD fTPM Configuration",
                "Firmware TPM / Security Device Support",
            ),
            "tpm" => (
                "Advanced > PCH-FW Configuration",
                "PTT / Security Device Support",
            ),
            "tsme" => ("Advanced > AMD CBS > UMC Common Options > DDR Options", "TSME"),
            "mcr" => (
                "Ai Tweaker > DRAM Timing Control",
                "Power Down Enable + Memory Context Restore",
            ),
            "hwp" => (
                "Advanced > CPU Configuration > CPU Power Management Control",
                "Intel(R) Speed Shift Technology",
            ),
            "power_limits" => (
                "Ai Tweaker",
                "Performance Preferences (Intel Default Settings) + Internal CPU Power Management (PL1/PL2)",
            ),
            "spread" => (
                "Ai Tweaker",
                if amd {
                    "SB Clock Spread Spectrum"
                } else {
                    "BCLK Spread Spectrum"
                },
            ),
            "states" if amd => (
                "Advanced > AMD CBS > CPU Common Options",
                "Global C-State Control",
            ),
            "states" => (
                "Advanced > CPU Configuration > CPU Power Management Control",
                "CPU C-states",
            ),
            _ => (
                "Advanced > CPU Configuration",
                if amd { "NX Mode" } else { "Execute Disable Bit" },
            ),
        },
        "MSI" => match id {
            "ram" => ("OC", if amd { "EXPO / A-XMP" } else { "Extreme Memory Profile (XMP)" }),
            "rebar" => (
                "Settings > Advanced > PCIe/PCI Sub-system Settings",
                "Above 4G Memory + Re-Size BAR Support",
            ),
            "csm" => (
                "Settings > Advanced > Windows OS Configuration",
                "BIOS UEFI/CSM Mode > UEFI",
            ),
            "link" => (
                "Settings > Advanced > PCIe/PCI Sub-system Settings",
                "PCI_E1 Gen Switch > Auto",
            ),
            "smt" if amd => ("OC > Advanced CPU Configuration", "SMT Control"),
            "smt" => ("OC > CPU Features", "Hyper-Threading"),
            "wifi" => (
                "Settings > Advanced > Integrated Peripherals",
                "Onboard Wi-Fi/BT Module Control",
            ),
            "bt" => (
                "Settings > Advanced > Integrated Peripherals",
                "Onboard Wi-Fi/BT Module Control / Bluetooth",
            ),
            "igpu" if amd => (
                "Settings > Advanced > Integrated Graphics Configuration",
                "Integrated Graphics",
            ),
            "igpu" => (
                "Settings > Advanced > Integrated Graphics Configuration",
                "IGD Multi-Monitor / Initiate Graphic Adapter",
            ),
            "audio" => (
                "Settings > Advanced > Integrated Peripherals",
                "HD Audio Controller",
            ),
            "virt" => (
                "OC > CPU Features",
                if amd {
                    "SVM Mode"
                } else {
                    "Intel Virtualization Tech"
                },
            ),
            "iommu" if amd => (
                "OC > Advanced CPU Configuration > AMD CBS > NBIO Common Options",
                "IOMMU",
            ),
            "iommu" => ("OC > CPU Features", "Intel VT-D Tech"),
            "secure" => ("Settings > Security", "Secure Boot"),
            "tpm" => (
                "Settings > Security > Trusted Computing",
                if amd {
                    "AMD fTPM Switch"
                } else {
                    "Security Device Support (Intel PTT)"
                },
            ),
            "tsme" => (
                "OC > Advanced CPU Configuration > AMD CBS > UMC Common Options",
                "TSME",
            ),
            "mcr" => (
                "OC",
                "Memory Context Restore + Advanced DRAM Configuration > Power Down Enable",
            ),
            "hwp" => ("OC > CPU Features", "Intel Speed Shift Technology"),
            "power_limits" => (
                "OC",
                "CPU Cooler Tuning (Intel Default Settings) + Advanced CPU Configuration > PL1/PL2",
            ),
            "spread" => (
                "OC",
                if amd {
                    "FCH Spread Spectrum"
                } else {
                    "BCLK Spread Spectrum"
                },
            ),
            "states" if amd => ("OC > Advanced CPU Configuration", "Global C-State Control"),
            "states" => ("OC > CPU Features", "Intel C-State"),
            _ => (
                "OC > CPU Features",
                if amd { "NX Mode" } else { "Execute Disable Bit" },
            ),
        },
        "Gigabyte" => match id {
            "ram" => (
                "Tweaker",
                if amd {
                    "Extreme Memory Profile (X.M.P.) / EXPO"
                } else {
                    "Extreme Memory Profile (X.M.P.)"
                },
            ),
            "rebar" => (
                "Settings > IO Ports",
                "Above 4G Decoding + Re-Size BAR Support",
            ),
            "csm" => ("Boot", "CSM Support > Disabled"),
            "link" => (
                "Settings > Miscellaneous",
                "PCIEX16 Slot Configuration > Auto",
            ),
            "smt" => (
                "Tweaker > Advanced CPU Settings",
                if amd {
                    "SMT Mode"
                } else {
                    "Hyper-Threading Technology"
                },
            ),
            "wifi" => ("Settings > IO Ports", "Onboard Wi-Fi / WLAN Controller"),
            "bt" => ("Settings > IO Ports", "Onboard Bluetooth Controller"),
            "igpu" => (
                "Settings > IO Ports",
                if amd {
                    "Integrated Graphics"
                } else {
                    "Internal Graphics"
                },
            ),
            "audio" => ("Settings > IO Ports", "HD Audio Controller"),
            "virt" => (
                "Tweaker > Advanced CPU Settings",
                if amd {
                    "SVM Mode"
                } else {
                    "Intel Virtualization Technology"
                },
            ),
            "iommu" if amd => ("Settings > AMD CBS > NBIO Common Options", "IOMMU"),
            "iommu" => ("Settings > IO Ports", "VT-d"),
            "secure" => ("Boot", "Secure Boot"),
            "tpm" => (
                "Settings > Miscellaneous",
                if amd {
                    "AMD CPU fTPM"
                } else {
                    "Intel Platform Trust Technology (PTT)"
                },
            ),
            "tsme" => ("Settings > AMD CBS > UMC Common Options", "TSME"),
            "mcr" => (
                "Settings > AMD CBS > UMC Common Options > DDR Options",
                "Memory Context Restore + Power Down Enable",
            ),
            "hwp" => (
                "Tweaker > Advanced CPU Settings",
                "Intel(R) Speed Shift Technology",
            ),
            "power_limits" => (
                "Tweaker",
                "Gigabyte PerfDrive (Intel Default Settings) + Turbo Power Limits (PL1/PL2)",
            ),
            "spread" if amd => (
                "Settings > AMD CBS > FCH Common Options",
                "Spread Spectrum",
            ),
            "spread" => ("Tweaker", "BCLK Spread Spectrum"),
            "states" => (
                "Tweaker > Advanced CPU Settings",
                if amd {
                    "Global C-State Control"
                } else {
                    "CPU C States Control"
                },
            ),
            _ => (
                "Tweaker > Advanced CPU Settings",
                if amd { "NX Mode" } else { "Execute Disable Bit" },
            ),
        },
        "ASRock" | "NZXT" => match id {
            "ram" if amd => ("OC Tweaker > DRAM Profile Configuration", "EXPO / XMP"),
            "ram" => ("OC Tweaker > DRAM Configuration", "Load XMP Setting"),
            "rebar" if amd => (
                "Advanced > PCI Configuration",
                "Above 4G Decoding + Re-Size BAR Support",
            ),
            "rebar" => (
                "Advanced > Chipset Configuration",
                "Above 4G Decoding + C.A.M. (Clever Access Memory) / Re-Size BAR",
            ),
            "csm" => ("Boot", "CSM (Compatibility Support Module) > Disabled"),
            "link" if amd => (
                "Advanced > PCI Configuration",
                "PCIe x16 Link Speed > Auto",
            ),
            "link" => (
                "Advanced > Chipset Configuration",
                "PCIE1 Link Speed > Auto",
            ),
            "smt" if amd => ("Advanced > AMD CBS > CPU Common Options", "SMT Control"),
            "smt" => (
                "Advanced > CPU Configuration",
                "Intel Hyper Threading Technology",
            ),
            "wifi" => (
                "Advanced > Onboard Devices Configuration",
                "WAN Radio / Onboard Wi-Fi",
            ),
            "bt" => ("Advanced > Onboard Devices Configuration", "Bluetooth"),
            "igpu" if amd => (
                "Advanced > AMD CBS > NBIO Common Options > GFX Configuration",
                "iGPU Configuration",
            ),
            "igpu" => (
                "Advanced > Chipset Configuration",
                "IGPU Multi-Monitor / Primary Graphics Adapter",
            ),
            "audio" => (
                "Advanced > Onboard Devices Configuration",
                "Onboard HD Audio",
            ),
            "virt" => (
                "Advanced > CPU Configuration",
                if amd {
                    "SVM Mode"
                } else {
                    "Intel Virtualization Technology"
                },
            ),
            "iommu" if amd => ("Advanced > AMD CBS > NBIO Common Options", "IOMMU"),
            "iommu" => ("Advanced > Chipset Configuration", "VT-d"),
            "secure" => ("Security", "Secure Boot"),
            "tpm" if amd => ("Advanced > CPU Configuration", "AMD fTPM Switch"),
            "tpm" => ("Security", "Intel Platform Trust Technology"),
            "tsme" => ("Advanced > AMD CBS > UMC Common Options", "TSME"),
            "mcr" => (
                "OC Tweaker > DRAM Timing Configuration",
                "Power Down Enable + Memory Context Restore",
            ),
            "hwp" => (
                "Advanced > CPU Configuration",
                "Intel Speed Shift Technology",
            ),
            "power_limits" => (
                "OC Tweaker > CPU Configuration",
                "Intel Default Power Limits (PL1/PL2) / Base Frequency Boost",
            ),
            "spread" => ("OC Tweaker", "Spread Spectrum"),
            "states" if amd => (
                "Advanced > AMD CBS > CPU Common Options",
                "Global C-State Control",
            ),
            "states" => ("Advanced > CPU Configuration", "CPU C States Support"),
            _ => (
                "Advanced > CPU Configuration",
                if amd {
                    "NX Mode"
                } else {
                    "No-Execute Memory Protection"
                },
            ),
        },
        "Biostar" => match id {
            "ram" => (
                "Tweaker",
                if amd {
                    "Memory Clock Mode > EXPO / XMP"
                } else {
                    "Memory Profile > XMP"
                },
            ),
            "rebar" => (
                "Advanced > PCI Subsystem Settings",
                "Above 4G Decoding + Re-Size BAR Support",
            ),
            "csm" => ("Boot", "CSM Support > Disabled"),
            "link" => (
                "Advanced > PCI Subsystem Settings",
                "PCIe Link Speed > Auto",
            ),
            "smt" if amd => ("Advanced > AMD CBS > CPU Common Options", "SMT Control"),
            "smt" => ("Advanced > CPU Configuration", "Hyper-Threading"),
            "wifi" => ("Chipset > Onboard Devices", "Wi-Fi Controller"),
            "bt" => ("Chipset > Onboard Devices", "Bluetooth Controller"),
            "igpu" if amd => (
                "Advanced > AMD CBS > NBIO Common Options > GFX Configuration",
                "Integrated Graphics",
            ),
            "igpu" => (
                "Chipset > System Agent (SA) Configuration > Graphics Configuration",
                "Internal Graphics",
            ),
            "audio" => ("Chipset > Onboard Devices", "HD Audio Controller"),
            "virt" => (
                "Advanced > CPU Configuration",
                if amd {
                    "SVM Mode"
                } else {
                    "Intel Virtualization Technology"
                },
            ),
            "iommu" if amd => ("Advanced > AMD CBS > NBIO Common Options", "IOMMU"),
            "iommu" => ("Chipset > System Agent (SA) Configuration", "VT-d"),
            "secure" => ("Security", "Secure Boot"),
            "tpm" => (
                "Advanced > Trusted Computing",
                if amd {
                    "AMD fTPM / Security Device Support"
                } else {
                    "Intel PTT / Security Device Support"
                },
            ),
            "tsme" => ("Advanced > AMD CBS > UMC Common Options", "TSME"),
            "mcr" => (
                "Tweaker > DRAM Timing",
                "Power Down Enable + Memory Context Restore",
            ),
            "hwp" => (
                "Advanced > CPU Configuration",
                "Intel Speed Shift Technology",
            ),
            "power_limits" => (
                "Tweaker > CPU Power Management",
                "Intel Default Power Limits (PL1/PL2)",
            ),
            "spread" => ("Tweaker", "Spread Spectrum"),
            "states" => (
                "Advanced > CPU Configuration",
                if amd {
                    "Global C-State Control"
                } else {
                    "CPU C States"
                },
            ),
            _ => (
                "Advanced > CPU Configuration",
                if amd { "NX Mode" } else { "Execute Disable Bit" },
            ),
        },
        "EVGA" => match id {
            "ram" => (
                "Memory > Memory Profiles",
                if amd { "EXPO / XMP" } else { "XMP" },
            ),
            "rebar" => (
                "Advanced > PCIe Configuration",
                "Above 4G Decoding + Re-Size BAR Support",
            ),
            "csm" => ("Boot", "CSM Support > Disabled"),
            "link" => (
                "Advanced > PCIe Configuration",
                "PCIe Slot Link Speed > Auto",
            ),
            "smt" => (
                "Advanced > CPU Configuration",
                if amd { "SMT Control" } else { "Hyper-Threading" },
            ),
            "wifi" => (
                "Advanced > Onboard Device Configuration",
                "Wi-Fi Controller",
            ),
            "bt" => (
                "Advanced > Onboard Device Configuration",
                "Bluetooth Controller",
            ),
            "igpu" if amd => ("Advanced > NBIO Configuration", "Integrated Graphics"),
            "igpu" => (
                "Advanced > System Agent > Graphics Configuration",
                "Internal Graphics",
            ),
            "audio" => (
                "Advanced > Onboard Device Configuration",
                "HD Audio Controller",
            ),
            "virt" => (
                "Advanced > CPU Configuration",
                if amd {
                    "SVM Mode"
                } else {
                    "Intel Virtualization Technology"
                },
            ),
            "iommu" if amd => ("Advanced > AMD CBS > NBIO Common Options", "IOMMU"),
            "iommu" => ("Advanced > System Agent", "VT-d"),
            "secure" => ("Boot", "Secure Boot"),
            "tpm" => (
                "Advanced > Trusted Computing",
                if amd {
                    "AMD fTPM / Security Device Support"
                } else {
                    "Intel PTT / Security Device Support"
                },
            ),
            "tsme" => ("Advanced > AMD CBS > UMC Common Options", "TSME"),
            "mcr" => (
                "Memory > DRAM Timing",
                "Power Down Enable + Memory Context Restore",
            ),
            "hwp" => (
                "Advanced > CPU Configuration",
                "Intel Speed Shift Technology",
            ),
            "power_limits" => (
                "CPU > Power Configuration",
                "Long / Short Duration Power Limits (PL1/PL2)",
            ),
            "spread" => ("CPU / Overclock", "BCLK Spread Spectrum"),
            "states" => (
                "Advanced > CPU Configuration",
                if amd {
                    "Global C-State Control"
                } else {
                    "CPU C States"
                },
            ),
            _ => (
                "Advanced > CPU Configuration",
                if amd { "NX Mode" } else { "Execute Disable Bit" },
            ),
        },
        "OEM" => match id {
            "ram" => (
                "Performance / Advanced",
                if amd {
                    "Memory Profile (EXPO / XMP — if exposed)"
                } else {
                    "Memory Profile (XMP — if exposed)"
                },
            ),
            "rebar" => (
                "Configuration / Advanced > PCIe",
                "Above 4G Decoding + Resizable BAR",
            ),
            "csm" => ("Boot", "UEFI Only (Disable Legacy / CSM)"),
            "link" => ("Configuration / Advanced", "PCIe Link Speed > Auto"),
            "smt" => (
                "Performance / Configuration",
                if amd {
                    "Simultaneous Multithreading (SMT)"
                } else {
                    "Hyper-Threading"
                },
            ),
            "wifi" => (
                "Configuration / Security",
                "Wireless LAN (WLAN) Device",
            ),
            "bt" => ("Configuration / Security", "Bluetooth Device"),
            "igpu" => (
                "Configuration / Display",
                "Graphics Device / Switchable Graphics",
            ),
            "audio" => (
                "Configuration / Integrated Devices",
                "Internal Audio Controller",
            ),
            "virt" => (
                "Security / Configuration",
                if amd {
                    "AMD-V / SVM Virtualization"
                } else {
                    "Intel Virtualization Technology (VT-x)"
                },
            ),
            "iommu" => (
                "Security / Virtualization",
                if amd {
                    "AMD-Vi / Kernel DMA Protection"
                } else {
                    "Intel VT-d / Kernel DMA Protection"
                },
            ),
            "secure" => ("Security / Boot", "Secure Boot"),
            "tpm" => (
                "Security",
                if amd {
                    "TPM 2.0 / AMD fTPM"
                } else {
                    "TPM 2.0 / Intel PTT"
                },
            ),
            "tsme" => ("Security / Advanced", "AMD TSME / Memory Encryption"),
            "mcr" => (
                "Performance / Advanced > Memory",
                "Power Down Enable + Memory Context Restore",
            ),
            "hwp" => (
                "Performance / Power",
                "Intel Speed Shift Technology (HWP)",
            ),
            "power_limits" => (
                "Performance / Thermal",
                "Thermal Mode / CPU Power Limits (PL1/PL2)",
            ),
            "spread" => ("Advanced / Performance", "Spread Spectrum"),
            "states" => (
                "Performance / Power",
                if amd {
                    "Global C-State Control"
                } else {
                    "CPU C-States"
                },
            ),
            _ => (
                "Security / CPU",
                if amd { "NX Mode" } else { "Execute Disable Bit" },
            ),
        },
        _ => match id {
            "ram" => ("Memory / OC", if amd { "EXPO / DOCP / XMP" } else { "XMP" }),
            "rebar" => ("Advanced > PCIe", "Above 4G Decoding + Re-Size BAR"),
            "csm" => ("Boot", "CSM / Legacy Support > Disabled"),
            "link" => ("Advanced > PCIe", "PCIe x16 Link Speed > Auto"),
            "smt" => (
                "Advanced > CPU",
                if amd { "SMT Control" } else { "Hyper-Threading" },
            ),
            "wifi" => ("Advanced > Integrated Peripherals", "Wi-Fi Controller"),
            "bt" => ("Advanced > Integrated Peripherals", "Bluetooth Controller"),
            "igpu" => ("Advanced > Integrated Peripherals", "Integrated Graphics"),
            "audio" => ("Advanced > Integrated Peripherals", "HD Audio Controller"),
            "virt" => (
                "Advanced > CPU",
                if amd {
                    "SVM Mode"
                } else {
                    "Intel Virtualization Technology"
                },
            ),
            "iommu" if amd => ("Advanced > AMD CBS > NBIO Common Options", "IOMMU"),
            "iommu" => ("Advanced > System Agent / CPU", "VT-d"),
            "secure" => ("Boot / Security", "Secure Boot"),
            "tpm" => (
                "Security",
                if amd {
                    "AMD fTPM / Security Device Support"
                } else {
                    "Intel PTT / Security Device Support"
                },
            ),
            "tsme" => ("Advanced > AMD CBS > UMC Common Options", "TSME"),
            "mcr" => (
                "Memory / OC > DRAM Timing",
                "Power Down Enable + Memory Context Restore",
            ),
            "hwp" => (
                "Advanced > CPU Power Management",
                "Intel Speed Shift Technology (HWP)",
            ),
            "power_limits" => (
                "Advanced > CPU Power Management",
                "Intel Default Profile / Power Limits (PL1/PL2)",
            ),
            "spread" => ("Memory / OC", "BCLK / SB Spread Spectrum"),
            "states" => (
                "Advanced > CPU",
                if amd {
                    "Global C-State Control"
                } else {
                    "CPU C States"
                },
            ),
            _ => (
                "Advanced > CPU",
                if amd { "NX Mode" } else { "Execute Disable Bit" },
            ),
        },
    };
    format!("{board} › {menu} > {setting}")
}

fn binary(
    value: Option<bool>,
    on: BiosHealthStatus,
    off: BiosHealthStatus,
) -> (BiosHealthStatus, String) {
    match value {
        Some(true) => (on, "Enabled".into()),
        Some(false) => (off, "Disabled".into()),
        None => (Info, "Unverified".into()),
    }
}

pub fn audit(i: BiosInputs) -> BiosAuditReport {
    let board = normalize_board_vendor(i.board.manufacturer.as_deref(), i.board.product.as_deref());
    let search_hint = bios_search_hint(board).map(str::to_owned);
    let model = i.board.product.unwrap_or_else(|| "Unknown board".into());
    let name = normalize_brand_text(&i.cpu);
    let cpu = if name.contains("amd")
        || name.contains("ryzen")
        || name.contains("epyc")
        || name.contains("threadripper")
        || name.contains("athlon")
    {
        "AMD"
    } else if name.contains("intel")
        || name.contains("core ultra")
        || name.contains("xeon")
        || name.contains("pentium")
        || name.contains("celeron")
    {
        "Intel"
    } else {
        "Other"
    };

    let mut live_items = vec![];
    let mut manual_items = vec![];
    let mut add = |id: &str,
                   name: &str,
                   category: BiosCategory,
                   verdict: BiosVerdict,
                   (status, live_value): (BiosHealthStatus, String),
                   what: &str,
                   need: &str| {
        let label = match verdict {
            Enable if id == "link" => "MAX LINK",
            Enable => "ENABLE",
            Disable if id == "csm" => "DISABLE CSM",
            Disable => "DISABLE",
            DisableIfUnused => "DISABLE IF UNUSED",
            KeepOn if matches!(id, "iommu" | "tpm") => "KEEP ON (ANTI-CHEAT)",
            KeepOn => "KEEP ON",
            Optional => "OPTIONAL",
        };
        let manual = category == BiosCategory::Manual;
        let target = if manual {
            &mut manual_items
        } else {
            &mut live_items
        };
        target.push(BiosSettingItem {
            id: id.into(),
            name: name.into(),
            category,
            verdict,
            verdict_label: label.into(),
            status,
            is_live_verified: !manual && live_value != "Unverified",
            live_value,
            what_it_does: what.into(),
            when_needed: need.into(),
            bios_path: bios_path(board, cpu, id),
            bios_search_hint: search_hint.clone(),
        });
    };

    // 1. RAM / XMP / EXPO / Dual-Channel
    let ram = &i.memory;
    let (kind, speed, configured_speed, rated_speed, count, channels, soldered_lpddr) =
        match &i.dimms {
            Some(d) => (
                d.generation.unwrap_or(""),
                d.speed.filter(|&s| s > 0),
                d.configured_speed.filter(|&s| s > 0),
                d.rated_speed.filter(|&s| s > 0),
                d.count,
                d.channels,
                d.is_soldered_lpddr,
            ),
            None => {
                let k = ram.memory_type.as_deref().unwrap_or("");
                let soldered = matches!(k, "LPDDR4" | "LPDDR5" | "LPDDR5X");
                (
                    k,
                    ram.speed_mts.filter(|&s| s > 0),
                    None,
                    None,
                    ram.stick_count,
                    None,
                    soldered,
                )
            }
        };

    let (ram_status, ram_value) = if soldered_lpddr {
        let val = match speed {
            Some(s) => format!("{kind} {s} MT/s · Soldered (no XMP/EXPO needed)"),
            None => format!("{kind} · Soldered (no XMP/EXPO needed)"),
        };
        (Optimal, val)
    } else {
        let jedec_4800_only_kit = kind == "DDR5"
            && speed == Some(4800)
            && configured_speed == Some(4800)
            && rated_speed == Some(4800);
        let speed_attention = match (kind, speed) {
            ("DDR3", Some(s)) => s <= 1333,
            ("DDR4", Some(s)) => s <= 2666,
            ("DDR5", Some(s)) => s <= 4800 && !jedec_4800_only_kit,
            _ => false,
        };
        let known_gen = matches!(kind, "DDR3" | "DDR4" | "DDR5");
        let single_stick = count == 1;
        let single_channel = channels == Some(1);

        let status = if single_stick || single_channel || speed_attention {
            Attention
        } else if speed.is_none() || !known_gen || channels.is_none() || jedec_4800_only_kit {
            Info
        } else {
            Optimal
        };

        let mut value = match speed {
            Some(s) => format!("{kind} {s} MT/s").trim().to_owned(),
            None if !kind.is_empty() => kind.to_owned(),
            None => "Unverified".to_owned(),
        };

        if jedec_4800_only_kit {
            value.push_str(" (4800-rated / JEDEC kit)");
        } else if kind == "DDR5"
            && speed.is_some_and(|s| s <= 4800)
            && rated_speed.is_some_and(|r| r > 4800)
        {
            if let Some(r) = rated_speed {
                value.push_str(&format!(" (rated {r} MT/s)"));
            }
        }

        if single_stick {
            value.push_str(" · Single stick (half memory bandwidth)");
        } else {
            match channels {
                Some(1) => value.push_str(" · Single-Channel"),
                Some(2) => value.push_str(" · Dual-Channel"),
                Some(n) => value.push_str(&format!(" · {n}-Channel")),
                None if count >= 2 => {
                    value.push_str(&format!(" · {count} sticks (channel unverified)"))
                }
                None => (),
            }
        }
        (status, value)
    };

    add(
        "ram",
        "XMP / EXPO / DOCP & Dual-Channel",
        Performance,
        Enable,
        (ram_status, ram_value),
        "Runs memory at its rated XMP/EXPO clock across paired channels, doubling DRAM bandwidth and cutting cache-miss latency—directly lifting 1% and 0.1% FPS lows in CPU-bound games.",
        "Install matched sticks in the primary dual-channel slots (usually A2 + B2), then enable XMP/EXPO/DOCP. Soldered LPDDR laptops run at fixed OEM timings and need no profile.",
    );

    // 2. Resizable BAR & Above 4G Decoding
    let has_igpu = matches!(
        i.integrated,
        Some(HardwarePresenceState::PresentActive | HardwarePresenceState::PresentIdle)
    );
    add(
        "rebar",
        "Resizable BAR & Above 4G Decoding",
        Performance,
        Enable,
        bar_state(i.max_bar_bytes, i.discrete, has_igpu),
        "Exposes the entire discrete GPU VRAM buffer to the CPU over PCIe instead of 256 MB chunks, trimming asset-streaming stalls and draw-call overhead in modern DX12/Vulkan games.",
        "Requires native UEFI (CSM off), Above 4G Decoding, and a supported NVIDIA, AMD (Smart Access Memory), or Intel Arc GPU. Keep enabled globally; drivers whitelist per game.",
    );

    // 3. UEFI Native Mode (CSM)
    add(
        "csm",
        "UEFI Native Mode (CSM)",
        Performance,
        Disable,
        if i.uefi {
            (Optimal, "UEFI Native · CSM off".into())
        } else {
            (Attention, "Legacy / CSM active".into())
        },
        "Boots Windows directly through 64-bit UEFI firmware without legacy BIOS emulation, unlocking Resizable BAR, Secure Boot, and faster POST initialization.",
        "Required for Windows 11, Resizable BAR, and modern anti-cheat. Legacy MBR disks will not boot if CSM is turned off—back up and convert the OS drive to GPT with mbr2gpt first.",
    );

    // 4. GPU PCIe Link Speed & Width
    let link = match i.link {
        Some((g, m, w, x)) => {
            if w < x {
                if i.laptop && w >= 4 {
                    (
                        Info,
                        format!("Gen {g} ×{w} · max Gen {m} ×{x} (laptop slot wiring)"),
                    )
                } else {
                    (
                        Attention,
                        format!("Gen {g} ×{w} · max Gen {m} ×{x} (throttled width)"),
                    )
                }
            } else if g < m {
                if g <= 2 {
                    (
                        Optimal,
                        format!("Gen {g} ×{w} (idle power-saving · max Gen {m} ×{x})"),
                    )
                } else {
                    (
                        Attention,
                        format!("Gen {g} ×{w} · max Gen {m} ×{x} (reduced link speed)"),
                    )
                }
            } else {
                (Optimal, format!("Gen {g} ×{w} · Full link"))
            }
        }
        None if !i.discrete && has_igpu => (Info, "Integrated GPU (no discrete PCIe slot)".into()),
        None => (Info, "Unverified".into()),
    };
    add(
        "link",
        "GPU PCIe Link Speed & Width",
        Performance,
        Enable,
        link,
        "Active PCIe generation and lane width set peak host-to-VRAM bandwidth. Desktop GPUs normally drop to Gen 1 or Gen 2 at idle to save power, but running at ×8 instead of ×16 or stuck at Gen 3 hurts frame consistency.",
        "Seat the GPU in the top CPU-direct ×16 slot with Link Speed set to Auto. Check motherboard manuals for M.2 slots that share lanes and drop the primary ×16 slot to ×8.",
    );

    // 5. SMT / Hyper-Threading
    let smt = {
        let (cores, threads, p_smt, is_hybrid) = match &i.cpu_topology {
            Some(t) => (
                t.physical_cores,
                t.logical_threads,
                t.p_core_smt_active,
                t.is_hybrid,
            ),
            None => (
                i.cores,
                i.threads,
                (i.cores > 0 && i.threads > 0).then_some(i.threads > i.cores),
                false,
            ),
        };
        if cores == 0 || threads == 0 {
            (Info, "Unverified".into())
        } else {
            let active = p_smt.unwrap_or(threads > cores);
            if active {
                let tag = if is_hybrid {
                    "P-Core HT Active"
                } else if cpu == "Intel" {
                    "HT Active"
                } else {
                    "SMT Active"
                };
                (Optimal, format!("{cores}C / {threads}T ({tag})"))
            } else if cpu_lacks_smt(&i.cpu) {
                (
                    Info,
                    format!("{cores}C / {threads}T · Not supported by CPU architecture"),
                )
            } else {
                let tag = if is_hybrid {
                    "P-Core HT Disabled"
                } else if cpu == "Intel" {
                    "HT Disabled"
                } else {
                    "SMT Disabled"
                };
                (Attention, format!("{cores}C / {threads}T ({tag})"))
            }
        }
    };
    add(
        "smt",
        "SMT / Hyper-Threading",
        Performance,
        KeepOn,
        smt,
        "Schedules two hardware threads per physical core (or P-core on Intel Hybrid CPUs), letting game render, audio, and anti-cheat threads share execution pipelines without starving frame pacing.",
        "Keep ON for modern multi-threaded games, voice chat, and background capture. Intel Core Ultra 200S (Arrow Lake) and select non-HT CPUs omit Hyper-Threading by design.",
    );

    // 6. Onboard Wi-Fi Controller (3-state)
    let wifi = match (i.wifi, i.wired) {
        (Some(HardwarePresenceState::NotPresent), _) => {
            (Optimal, "Disabled in BIOS / not present")
        }
        (Some(HardwarePresenceState::DisabledInWindows), _) => {
            (Info, "Enabled in BIOS · Disabled in Windows")
        }
        (Some(HardwarePresenceState::PresentIdle), true) => {
            (Attention, "Active in BIOS · Idle (Ethernet Up)")
        }
        (Some(HardwarePresenceState::PresentIdle), false) => {
            (Info, "Enabled in BIOS · Idle (Disconnected)")
        }
        (Some(HardwarePresenceState::PresentActive), _) => {
            (Info, "In use (Connected) — keep ON")
        }
        (None, _) => (Info, "Unverified"),
    };
    add(
        "wifi",
        "Onboard Wi-Fi Controller",
        OnboardHardware,
        DisableIfUnused,
        (wifi.0, wifi.1.into()),
        "Disabling an unused onboard Wi-Fi controller in BIOS removes its PCIe/CNVi device, IRQ vector, and wireless NDIS/DPC polling completely—whereas disabling it in Windows leaves the radio enumerated and powered on the bus.",
        "Keep ON if you connect over Wi-Fi or use mobile hotspot. On combo M.2 Wi-Fi + Bluetooth modules, some boards expose a single toggle that disables both radios together.",
    );

    // 7. Onboard Bluetooth Controller (3-state)
    let bt = match i.bluetooth {
        Some(HardwarePresenceState::NotPresent) => (Optimal, "Disabled in BIOS / not present"),
        Some(HardwarePresenceState::DisabledInWindows) => {
            (Info, "Enabled in BIOS · Disabled in Windows")
        }
        Some(HardwarePresenceState::PresentIdle | HardwarePresenceState::PresentActive) => {
            (Info, "Enabled in BIOS · Radio active")
        }
        None => (Info, "Unverified"),
    };
    add(
        "bt",
        "Onboard Bluetooth Controller",
        OnboardHardware,
        DisableIfUnused,
        (bt.0, bt.1.into()),
        "An enabled Bluetooth host radio continually services internal USB/PCI HCI interrupts and beacon polling. Turning it off in firmware eliminates background radio wakeups and USB/IRQ overhead.",
        "Keep ON for Bluetooth gamepads (DualSense/Xbox), wireless headphones, earbuds, keyboards, or mice. Disable only if all peripherals use wired cables or dedicated 2.4 GHz dongles.",
    );

    // 8. Integrated Graphics (iGPU) (3-state + mandatory laptop/iGPU-only safety guard)
    let igpu_must_keep = i.laptop || !i.discrete;
    let igpu_verdict = if igpu_must_keep {
        KeepOn
    } else {
        DisableIfUnused
    };
    let igpu_state = if igpu_must_keep {
        match i.integrated {
            Some(HardwarePresenceState::DisabledInWindows) => {
                (Info, "Enabled in BIOS · Disabled in Windows".into())
            }
            Some(HardwarePresenceState::NotPresent) if i.laptop && i.discrete => {
                (Optimal, "Primary display adapter — keep ON".into())
            }
            Some(_) => (Optimal, "Primary display adapter — keep ON".into()),
            None => (Optimal, "Primary display adapter — keep ON".into()),
        }
    } else {
        match i.integrated {
            Some(HardwarePresenceState::NotPresent) => {
                (Optimal, "Disabled in BIOS / not present".into())
            }
            Some(HardwarePresenceState::DisabledInWindows) => {
                (Info, "Enabled in BIOS · Disabled in Windows".into())
            }
            Some(HardwarePresenceState::PresentIdle | HardwarePresenceState::PresentActive) => {
                (Info, "Enabled in BIOS · Discrete GPU present".into())
            }
            None => (Info, "Unverified".into()),
        }
    };
    add(
        "igpu",
        "Integrated Graphics (iGPU)",
        OnboardHardware,
        igpu_verdict,
        igpu_state,
        "Turning off an unused desktop iGPU in BIOS frees reserved UMA system memory, removes an extra WDDM display driver stack and IRQ source, and prevents games or overlays from binding to the wrong adapter.",
        if igpu_must_keep {
            "Mandatory KEEP ON — laptops (Optimus display routing) and iGPU-only builds depend on integrated graphics to drive the screen. Disabling it can cause a black display."
        } else {
            "Keep ON if any monitor plugs into the motherboard, or if you rely on Intel Quick Sync / secondary iGPU video encoding. Confirm every display connects directly to your discrete GPU before disabling."
        },
    );

    // 9. Onboard HD Audio (3-state: PCI Chipset HDA + internal USB ALC4080/4082)
    let audio = match i.audio {
        Some(HardwarePresenceState::NotPresent) => (Optimal, "Disabled in BIOS / not present"),
        Some(HardwarePresenceState::DisabledInWindows) => {
            (Info, "Enabled in BIOS · Disabled in Windows")
        }
        Some(HardwarePresenceState::PresentIdle | HardwarePresenceState::PresentActive) => {
            (Info, "Enabled in BIOS · Controller active")
        }
        None => (Info, "Unverified"),
    };
    add(
        "audio",
        "Onboard HD Audio",
        OnboardHardware,
        DisableIfUnused,
        (audio.0, audio.1.into()),
        "The motherboard audio codec (PCI chipset HDA or internal USB ALC4080/4082) drives analog 3.5 mm jacks and optical S/PDIF. Disabling an unused codec in BIOS removes its driver stack and periodic DMA/IRQ wakeups without affecting USB headsets or GPU HDMI audio.",
        "Keep ON if you use rear/front 3.5 mm headphone/mic jacks or optical S/PDIF. Disable only when all audio runs exclusively over an external USB headset/DAC or DisplayPort/HDMI.",
    );

    // 10. CPU Virtualization (SVM / VT-x)
    add(
        "virt",
        "CPU Virtualization (SVM / VT-x)",
        Security,
        Optional,
        binary(Some(i.virtualization), Info, Info),
        "Exposes hardware virtualization extensions (AMD SVM / Intel VT-x). Enabling the BIOS flag alone costs negligible latency unless Windows VBS / Memory Integrity (HVCI) is actively running a hypervisor on top of it.",
        "Keep ON for WSL2, Docker, VMware/VirtualBox, Android emulators, and anti-cheats (Riot Vanguard / FACEIT) that enforce HVCI. Disable only if unused and not needed by anti-cheat.",
    );

    // 11. IOMMU (AMD-Vi / Intel VT-d) + Anti-Cheat awareness
    let iommu_tag = match cpu {
        "AMD" => "AMD-Vi · IVRS",
        "Intel" => "Intel VT-d · DMAR",
        _ => "ACPI DMA table",
    };
    let iommu = match i.iommu {
        Some(true) => (Optimal, format!("Enabled ({iommu_tag})")),
        Some(false) if i.anti_cheat => (
            Attention,
            "Disabled · Required by detected anti-cheat".into(),
        ),
        Some(false) => (
            Info,
            "Disabled · Enable for Vanguard / FACEIT DMA checks".into(),
        ),
        None => (Info, "Unverified".into()),
    };
    add(
        "iommu",
        "IOMMU (AMD-Vi / Intel VT-d)",
        Security,
        KeepOn,
        iommu,
        "Enables hardware PCIe DMA remapping (AMD-Vi / Intel VT-d) so peripherals cannot read arbitrary system memory, adding negligible overhead on modern kernels.",
        "FACEIT and Riot Vanguard (VAN: RESTRICTION) require IOMMU / Kernel DMA Protection to block external PCIe hardware cheats. Keep ON for competitive play.",
    );

    // 12. Secure Boot
    add(
        "secure",
        "Secure Boot",
        Security,
        KeepOn,
        binary(i.secure, Optimal, Attention),
        "Validates cryptographic signatures on UEFI option ROMs and the Windows bootloader before OS startup—zero runtime CPU, DPC, or FPS cost once Windows boots.",
        "Mandatory for Riot Vanguard on Windows 11 and FACEIT Anti-Cheat. Back up your BitLocker recovery key before modifying Secure Boot state or keys.",
    );

    // 13. TPM 2.0 (fTPM / dTPM)
    add(
        "tpm",
        "TPM 2.0 (fTPM / dTPM)",
        Security,
        KeepOn,
        binary(i.tpm, Optimal, Attention),
        "Provides hardware-backed cryptographic keys and boot attestation via CPU fTPM or a discrete header module, with no frame-rate penalty on updated AGESA/BIOS firmware.",
        "Required for Windows 11, Riot Vanguard, and FACEIT. Never clear or reset TPM keys while tuning—clearing TPM locks out BitLocker volumes and Windows Hello.",
    );

    // Manual BIOS Checklist — Full AMD & Intel Parity
    let mut manual = |id, name, verdict, what, need| {
        add(
            id,
            name,
            BiosCategory::Manual,
            verdict,
            (BiosHealthStatus::Manual, "Manual check".into()),
            what,
            need,
        )
    };

    if cpu == "AMD" {
        manual(
            "tsme",
            "AMD TSME",
            Disable,
            "Transparent Secure Memory Encryption runs inline AES-128 XTS across every DRAM read/write, adding roughly 1.5–2.5 ns of memory latency on Ryzen platforms.",
            "Keep ON only for physical cold-boot / DIMM theft security policies. Competitive anti-cheats (Vanguard, FACEIT, EAC) do not require TSME.",
        );
    }

    if cpu == "Intel" {
        manual(
            "hwp",
            "Intel Speed Shift (HWP)",
            KeepOn,
            "Hands frequency/voltage P-state transitions directly to the CPU's hardware power controller, reacting to sudden frame bursts in under 1 ms instead of waiting for OS polling intervals.",
            "Always keep ON on 10th–14th Gen and Core Ultra CPUs for responsive single-core boost and smooth frame pacing. Manage aggressiveness via Windows EPP rather than disabling HWP.",
        );
        manual(
            "power_limits",
            "Intel Power Limits (PL1/PL2 & Default Profile)",
            Optional,
            "Sets sustained (PL1) and burst (PL2) package watt limits and load-line voltage curves. Uncapped motherboard 'Auto' profiles on 13th/14th Gen can overvolt and thermal-throttle mid-match, while aggressive OEM caps starve boost clocks.",
            "Select the Intel Default Settings profile on 13th/14th Gen desktop boards for stability and voltage safety, or verify PL1/PL2 matches your cooler capacity without hitting 100 °C throttling.",
        );
    }

    manual(
        "spread",
        "Spread Spectrum (BCLK / SB)",
        Disable,
        "Continuously dithers the base clock slightly below 100 MHz (typically ~99.8 MHz) to flatten EMI peaks. Disabling locks a clean, jitter-free 100.0 MHz reference clock.",
        "Keep ON only if required for strict FCC/CE EMI compliance or if nearby radio/audio gear picks up clock interference.",
    );

    if cpu == "AMD"
        && (kind == "DDR5"
            || ["AM5", "A620", "B650", "X670", "B840", "B850", "X870"]
                .iter()
                .any(|s| model.to_uppercase().contains(s)))
    {
        manual(
            "mcr",
            "DRAM Power Down + Memory Context Restore",
            Optional,
            "Disabling DRAM Power Down avoids rank sleep/wake transitions and can trim 4–6 ns of memory access latency on AM5 DDR5 systems, at the cost of longer cold-boot memory training.",
            "AM5 BSOD matching rule: keep BOTH ON/Auto for fast boots, or set BOTH Disabled for minimum latency. Never enable Memory Context Restore with Power Down Disabled—that mismatch causes frequent Windows BSODs.",
        );
    }

    manual(
        "states",
        "Global C-State Control",
        KeepOn,
        "Lets idle CPU cores enter low-power sleep states, freeing power and thermal budget so active game-render cores sustain higher Precision Boost / Turbo clocks.",
        "Keep ON for peak single-core boost clocks and lower VRM/CPU heat. Active in-game scheduling latency is controlled cleanly by the Windows power plan without sacrificing boost.",
    );

    manual(
        "nx",
        "NX Mode / Execute Disable Bit",
        KeepOn,
        "Hardware page-table flag that prevents code execution from data memory pages, with zero measurable FPS or latency penalty on Windows 11.",
        "Always keep ON—required by Windows 11 memory protection, FACEIT Anti-Cheat, and modern OS bootloaders.",
    );

    BiosAuditReport {
        motherboard_vendor: board.into(),
        motherboard_model: model,
        bios_version: i.board.bios_version.unwrap_or_else(|| "Unknown".into()),
        bios_search_hint: search_hint,
        cpu_vendor: cpu.into(),
        is_uefi: i.uefi,
        is_laptop: i.laptop,
        bitlocker_active_on_os: i.bitlocker,
        live_items,
        manual_items,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_dimms_with_cfg(slots: &[(&str, &str, u8, u16, u16)]) -> Vec<u8> {
        let mut raw = vec![0; 8];
        for &(slot, bank, mem_type, rated, configured) in slots {
            let mut record = [0u8; 0x5c];
            record[0] = 17;
            record[1] = record.len() as u8;
            record[0x0d] = 64; // 16 GB
            record[0x10] = 1; // DeviceLocator string 1
            record[0x11] = 2; // BankLabel string 2
            record[0x12] = mem_type;
            record[0x15..0x17].copy_from_slice(&rated.to_le_bytes());
            record[0x20..0x22].copy_from_slice(&configured.to_le_bytes());
            raw.extend(record);
            raw.extend(format!("{slot}\0{bank}\0\0").as_bytes());
        }
        let length = raw.len() as u32 - 8;
        raw[4..8].copy_from_slice(&length.to_le_bytes());
        raw
    }

    fn raw_dimms(slots: &[(&str, &str)]) -> Vec<u8> {
        let specs: Vec<_> = slots
            .iter()
            .map(|&(s, b)| (s, b, 0x22u8, 4800u16, 6000u16))
            .collect();
        raw_dimms_with_cfg(&specs)
    }

    fn item<'a>(r: &'a BiosAuditReport, id: &str) -> &'a BiosSettingItem {
        r.live_items
            .iter()
            .chain(&r.manual_items)
            .find(|s| s.id == id)
            .unwrap()
    }

    fn dev_started(id: &str, desc: &str) -> ObservedPnpDevice {
        ObservedPnpDevice {
            instance_id: id.into(),
            description: desc.into(),
            enumerator: id.split('\\').next().unwrap_or("").into(),
            devnode_status: DN_STARTED_FLAG,
            problem_code: 0,
            ..Default::default()
        }
    }

    fn dev_disabled(id: &str, desc: &str) -> ObservedPnpDevice {
        ObservedPnpDevice {
            instance_id: id.into(),
            description: desc.into(),
            enumerator: id.split('\\').next().unwrap_or("").into(),
            devnode_status: DN_HAS_PROBLEM_FLAG,
            problem_code: CM_PROB_DISABLED_CODE,
            ..Default::default()
        }
    }

    fn nic(name: &str, desc: &str, pnp: &str, status: &str) -> NicInfo {
        NicInfo {
            name: name.into(),
            pnp_device_id: pnp.into(),
            interface_description: Some(desc.into()),
            status: Some(status.into()),
            link_speed: None,
            driver_version: None,
            interface_guid: None,
        }
    }

    // 1. 3-state hardware presence tests: Wi-Fi, Bluetooth, iGPU, Onboard HD Audio (incl. ALC4080 vs headsets)

    #[test]
    fn wifi_three_state_and_virtual_exclusions() {
        let eth_dev = ObservedPnpDevice {
            compatible_ids: vec!["PCI\\CC_020000".into()],
            ..dev_started(
                "PCI\\VEN_10EC&DEV_8125&SUBSYS_0000\\4&1",
                "Realtek Gaming 2.5GbE Family Controller",
            )
        };
        let virtual_vpn = dev_started("ROOT\\NET\\0001", "WireGuard Tunnel Adapter");
        let wifi_direct = dev_started("SWD\\WIFI\\0001", "Microsoft Wi-Fi Direct Virtual Adapter");
        let eth_nic_up = nic(
            "Ethernet",
            "Realtek Gaming 2.5GbE Family Controller",
            "PCI\\VEN_10EC&DEV_8125&SUBSYS_0000\\4&1",
            "Up",
        );

        // NotPresent (only wired Ethernet + virtual VPN + Wi-Fi Direct)
        let (st, wired) = classify_wifi_devices(
            &[eth_dev.clone(), virtual_vpn.clone(), wifi_direct.clone()],
            std::slice::from_ref(&eth_nic_up),
        );
        assert_eq!(st, HardwarePresenceState::NotPresent);
        assert!(wired);
        let r = audit(BiosInputs {
            wifi: Some(st),
            wired,
            ..Default::default()
        });
        assert_eq!(item(&r, "wifi").status, Optimal);
        assert_eq!(item(&r, "wifi").live_value, "Disabled in BIOS / not present");

        // DisabledInWindows (CM_PROB_DISABLED == 22)
        let wifi_disabled = ObservedPnpDevice {
            compatible_ids: vec!["PCI\\CC_028000".into()],
            ..dev_disabled(
                "PCI\\VEN_14C3&DEV_7922&SUBSYS_0000\\4&2",
                "MediaTek Wi-Fi 6E MT7922 160MHz Wireless LAN Card",
            )
        };
        let (st, wired) = classify_wifi_devices(&[eth_dev.clone(), wifi_disabled], std::slice::from_ref(&eth_nic_up));
        assert_eq!(st, HardwarePresenceState::DisabledInWindows);
        let r = audit(BiosInputs {
            wifi: Some(st),
            wired,
            ..Default::default()
        });
        assert_eq!(item(&r, "wifi").status, Info);
        assert_eq!(
            item(&r, "wifi").live_value,
            "Enabled in BIOS · Disabled in Windows"
        );

        // PresentIdle while Ethernet Up -> Attention
        let wifi_started = ObservedPnpDevice {
            compatible_ids: vec!["PCI\\CC_028000".into()],
            ..dev_started(
                "PCI\\VEN_8086&DEV_2725&SUBSYS_0000\\4&2",
                "Intel(R) Wi-Fi 6E AX210 160MHz",
            )
        };
        let wifi_nic_down = nic(
            "Wi-Fi",
            "Intel(R) Wi-Fi 6E AX210 160MHz",
            "PCI\\VEN_8086&DEV_2725&SUBSYS_0000\\4&2",
            "Disconnected",
        );
        let (st, wired) = classify_wifi_devices(
            &[eth_dev.clone(), wifi_started.clone()],
            &[eth_nic_up.clone(), wifi_nic_down],
        );
        assert_eq!(st, HardwarePresenceState::PresentIdle);
        assert!(wired);
        let r = audit(BiosInputs {
            wifi: Some(st),
            wired,
            ..Default::default()
        });
        assert_eq!(item(&r, "wifi").status, Attention);
        assert_eq!(
            item(&r, "wifi").live_value,
            "Active in BIOS · Idle (Ethernet Up)"
        );

        // PresentActive (Wi-Fi Up) -> Info ("In use (Connected) — keep ON")
        let wifi_nic_up = nic(
            "Wi-Fi",
            "Intel(R) Wi-Fi 6E AX210 160MHz",
            "PCI\\VEN_8086&DEV_2725&SUBSYS_0000\\4&2",
            "Up",
        );
        let (st, wired) = classify_wifi_devices(&[wifi_started], &[wifi_nic_up]);
        assert_eq!(st, HardwarePresenceState::PresentActive);
        assert!(!wired);
        let r = audit(BiosInputs {
            wifi: Some(st),
            wired,
            ..Default::default()
        });
        assert_eq!(item(&r, "wifi").status, Info);
        assert_eq!(item(&r, "wifi").live_value, "In use (Connected) — keep ON");
    }

    #[test]
    fn bluetooth_three_state_and_child_peripheral_filtering() {
        let paired_headset = dev_started("BTHENUM\\DEV_AABBCCDDEEFF\\7&1", "WH-1000XM5");
        let ble_mouse = dev_started("BTHLE\\DEV_112233445566\\7&2", "Bluetooth LE Mouse");
        let gatt = dev_started("BTHLEDEVICE\\{00001800}\\8&1", "Generic Access Profile");
        let bth_proto = dev_started("BTH\\MS_RFCOMM\\6&1", "Bluetooth Device (RFCOMM)");

        // Only child/protocol devices -> NotPresent
        assert_eq!(
            classify_bluetooth_devices(&[
                paired_headset.clone(),
                ble_mouse.clone(),
                gatt.clone(),
                bth_proto.clone(),
            ]),
            HardwarePresenceState::NotPresent
        );

        // Radio disabled in Windows -> DisabledInWindows
        let radio_disabled = dev_disabled(
            "USB\\VID_8087&PID_0032\\5&1",
            "Intel(R) Wireless Bluetooth(R)",
        );
        let st = classify_bluetooth_devices(&[paired_headset.clone(), radio_disabled]);
        assert_eq!(st, HardwarePresenceState::DisabledInWindows);
        let r = audit(BiosInputs {
            bluetooth: Some(st),
            ..Default::default()
        });
        assert_eq!(item(&r, "bt").status, Info);
        assert_eq!(
            item(&r, "bt").live_value,
            "Enabled in BIOS · Disabled in Windows"
        );

        // Radio active -> PresentActive
        let radio_active = dev_started(
            "USB\\VID_0E8D&PID_0616\\5&2",
            "MediaTek Bluetooth Adapter",
        );
        assert_eq!(
            classify_bluetooth_devices(&[paired_headset, radio_active]),
            HardwarePresenceState::PresentActive
        );
    }

    #[test]
    fn audio_three_state_gpu_hdmi_exclusion_and_alc4080_vs_external_headsets() {
        // NVIDIA RTX 4090 (bus 1, dev 0) + AMD RX 7900 XTX (bus 3, dev 0) + Intel Arc A770 (bus 5, dev 0)
        let displays = DisplayClassification {
            has_discrete: true,
            primary_discrete_index: Some(0),
            igpu_state: HardwarePresenceState::NotPresent,
            all_display_pci_bus_devs: vec![(1, 0), (3, 0), (5, 0)],
            amd_display_pci_bus_devs: vec![(3, 0)],
            discrete_intel_pci_bus_devs: vec![(5, 0)],
        };

        let nv_hdmi_pci = ObservedPnpDevice {
            compatible_ids: vec!["PCI\\CC_040300".into()],
            bus_number: Some(1),
            pci_address: Some(1), // dev 0, func 1
            ..dev_started("PCI\\VEN_10DE&DEV_22BA\\4&1", "High Definition Audio Controller")
        };
        let amd_hdmi_pci = ObservedPnpDevice {
            compatible_ids: vec!["PCI\\CC_040300".into()],
            bus_number: Some(3),
            pci_address: Some(1), // dev 0, func 1
            ..dev_started("PCI\\VEN_1002&DEV_AB30\\4&2", "High Definition Audio Controller")
        };
        let arc_hdmi_pci = ObservedPnpDevice {
            compatible_ids: vec!["PCI\\CC_040300".into()],
            bus_number: Some(5),
            pci_address: Some(1), // dev 0, func 1
            ..dev_started("PCI\\VEN_8086&DEV_4F90\\4&3", "High Definition Audio Controller")
        };
        let nv_codec = dev_started(
            "HDAUDIO\\FUNC_01&VEN_10DE&DEV_00A4\\5&1",
            "NVIDIA High Definition Audio",
        );
        let amd_codec = dev_started(
            "HDAUDIO\\FUNC_01&VEN_1002&DEV_AA01\\5&2",
            "AMD High Definition Audio Device",
        );

        // External gaming USB headsets & DACs must NEVER count as onboard audio
        let external_usb = vec![
            dev_started("USB\\VID_046D&PID_0AB7&MI_00\\6&1", "Logitech PRO X Wireless Gaming Headset"),
            dev_started("USB\\VID_0951&PID_16A4&MI_00\\6&2", "HyperX Cloud II Wireless"),
            dev_started("USB\\VID_1532&PID_0532&MI_00\\6&3", "Razer BlackShark V2 Pro"),
            dev_started("USB\\VID_1038&PID_2202&MI_00\\6&4", "SteelSeries Arctis Nova Pro"),
            dev_started("USB\\VID_1235&PID_8210&MI_00\\6&5", "Focusrite Scarlett 2i2 USB"),
            dev_started("USB\\VID_2972&PID_0047&MI_00\\6&6", "FiiO K7"),
            dev_started("USB\\VID_0B05&PID_18F0&MI_00\\6&7", "ROG Delta S Gaming Headset"),
        ];

        // Onboard disabled in BIOS: only GPU HDMI audio + external USB headsets/DACs exist -> NotPresent
        let st = classify_audio_devices(
            &[nv_hdmi_pci.clone(), amd_hdmi_pci.clone(), arc_hdmi_pci.clone()],
            &[vec![nv_codec.clone(), amd_codec.clone()], external_usb.clone()].concat(),
            &[],
            &displays,
        );
        assert_eq!(st, HardwarePresenceState::NotPresent);

        // Onboard ASUS/MSI/Gigabyte/ASRock ALC4080 USB audio active -> PresentActive
        for (id, desc) in [
            ("USB\\VID_0B05&PID_1996&MI_00\\7&1", "Realtek USB Audio"),
            ("USB\\VID_0DB0&PID_A74B&MI_00\\7&2", "Realtek USB Audio"),
            ("USB\\VID_0414&PID_A014&MI_00\\7&3", "Realtek USB Audio"),
            ("USB\\VID_26CE&PID_0A06&MI_00\\7&4", "Realtek USB Audio"),
            ("USB\\VID_0BDA&PID_402E&MI_00\\7&5", "Realtek ALC4080 USB Audio"),
        ] {
            let alc = dev_started(id, desc);
            assert_eq!(
                classify_audio_devices(std::slice::from_ref(&nv_hdmi_pci), &[alc], &[], &displays),
                HardwarePresenceState::PresentActive,
                "failed for {id}"
            );
        }

        // Onboard ALC4080 soft-disabled in Windows -> DisabledInWindows
        let alc_disabled = dev_disabled("USB\\VID_0B05&PID_1996&MI_00\\7&1", "Realtek USB Audio");
        assert_eq!(
            classify_audio_devices(std::slice::from_ref(&nv_hdmi_pci), &[alc_disabled], &[], &displays),
            HardwarePresenceState::DisabledInWindows
        );

        // Motherboard AMD FCH PCI HDA active, Realtek HDAUDIO codec disabled in Windows -> DisabledInWindows
        let amd_fch_hda = ObservedPnpDevice {
            compatible_ids: vec!["PCI\\CC_040300".into()],
            bus_number: Some(12),
            pci_address: Some(4),
            ..dev_started("PCI\\VEN_1022&DEV_15E3\\4&4", "High Definition Audio Controller")
        };
        let realtek_disabled = dev_disabled(
            "HDAUDIO\\FUNC_01&VEN_10EC&DEV_1220\\5&3",
            "Realtek(R) Audio",
        );
        assert_eq!(
            classify_audio_devices(std::slice::from_ref(&amd_fch_hda), &[realtek_disabled], &[], &displays),
            HardwarePresenceState::DisabledInWindows
        );

        // Intel PCH HDA (bus 0, dev 31, func 3) active with no codec yet -> PresentActive
        let intel_pch_hda = ObservedPnpDevice {
            compatible_ids: vec!["PCI\\CC_040380".into()],
            bus_number: Some(0),
            pci_address: Some((31 << 16) | 3),
            ..dev_started("PCI\\VEN_8086&DEV_7AD0\\3&1", "Intel(R) Smart Sound Technology BUS")
        };
        assert_eq!(
            classify_audio_devices(&[intel_pch_hda], &[], &[], &displays),
            HardwarePresenceState::PresentActive
        );
    }

    // 2. Desktop iGPU-only and Laptop safety guard + multi-vendor display classification

    #[test]
    fn igpu_mandatory_safety_guard_and_vendor_classification() {
        // Desktop iGPU-only (AMD Ryzen 8700G APU, no dGPU) -> ALWAYS KeepOn + Optimal
        let apu_devs = vec![
            dev_started("PCI\\VEN_1002&DEV_15BF\\4&1", "AMD Radeon(TM) 780M Graphics"),
            dev_started("ROOT\\BASICDISPLAY\\0000", "Microsoft Basic Display Adapter"),
            dev_started("ROOT\\PARSEC\\0000", "Parsec Virtual Display Adapter"),
        ];
        let cls = classify_display_devices(&apu_devs, "AMD Ryzen 7 8700G");
        assert!(!cls.has_discrete);
        assert_eq!(cls.igpu_state, HardwarePresenceState::PresentActive);

        let r_apu = audit(BiosInputs {
            cpu: "AMD Ryzen 7 8700G".into(),
            laptop: false,
            discrete: cls.has_discrete,
            integrated: Some(cls.igpu_state),
            ..Default::default()
        });
        assert_eq!(item(&r_apu, "igpu").verdict, KeepOn);
        assert_eq!(item(&r_apu, "igpu").verdict_label, "KEEP ON");
        assert_eq!(item(&r_apu, "igpu").status, Optimal);
        assert_eq!(
            item(&r_apu, "igpu").live_value,
            "Primary display adapter — keep ON"
        );

        // Laptop with NVIDIA dGPU + Intel UHD iGPU -> ALWAYS KeepOn + Optimal
        let laptop_devs = vec![
            dev_started("PCI\\VEN_10DE&DEV_28E0\\4&1", "NVIDIA GeForce RTX 4070 Laptop GPU"),
            dev_started("PCI\\VEN_8086&DEV_A788\\3&1", "Intel(R) UHD Graphics"),
        ];
        let cls_lap = classify_display_devices(&laptop_devs, "Intel Core i9-14900HX");
        assert!(cls_lap.has_discrete);
        assert_eq!(cls_lap.igpu_state, HardwarePresenceState::PresentActive);
        let r_lap = audit(BiosInputs {
            laptop: true,
            discrete: cls_lap.has_discrete,
            integrated: Some(cls_lap.igpu_state),
            ..Default::default()
        });
        assert_eq!(item(&r_lap, "igpu").verdict, KeepOn);
        assert_eq!(item(&r_lap, "igpu").verdict_label, "KEEP ON");
        assert_eq!(item(&r_lap, "igpu").status, Optimal);

        // Desktop with discrete Intel Arc B580 + Intel integrated Arc Graphics (soft-disabled in Windows)
        let intel_combo = vec![
            dev_started("PCI\\VEN_8086&DEV_E20B\\4&1", "Intel(R) Arc(TM) B580 Graphics"),
            dev_disabled("PCI\\VEN_8086&DEV_7D67\\3&1", "Intel(R) Graphics"),
        ];
        let cls_intel = classify_display_devices(&intel_combo, "Intel Core Ultra 7 265K");
        assert!(cls_intel.has_discrete);
        assert_eq!(cls_intel.primary_discrete_index, Some(0));
        assert_eq!(cls_intel.igpu_state, HardwarePresenceState::DisabledInWindows);
        let r_desk = audit(BiosInputs {
            laptop: false,
            discrete: cls_intel.has_discrete,
            integrated: Some(cls_intel.igpu_state),
            ..Default::default()
        });
        assert_eq!(item(&r_desk, "igpu").verdict, DisableIfUnused);
        assert_eq!(item(&r_desk, "igpu").status, Info);
        assert_eq!(
            item(&r_desk, "igpu").live_value,
            "Enabled in BIOS · Disabled in Windows"
        );

        // Desktop with AMD RX 7900 XTX (dGPU) + Ryzen 9800X3D iGPU
        let amd_combo = vec![
            dev_started("PCI\\VEN_1002&DEV_744C\\4&1", "AMD Radeon RX 7900 XTX"),
            dev_started("PCI\\VEN_1002&DEV_164E\\4&2", "AMD Radeon(TM) Graphics"),
        ];
        let cls_amd = classify_display_devices(&amd_combo, "AMD Ryzen 7 9800X3D");
        assert!(cls_amd.has_discrete);
        assert_eq!(cls_amd.primary_discrete_index, Some(0));
        assert_eq!(cls_amd.igpu_state, HardwarePresenceState::PresentActive);
    }

    // 3. Intel Arrow Lake (Core Ultra 200S, no HT) and Intel 14900K (8P+16E hybrid 24C/32T) SMT tests

    #[test]
    fn smt_arrow_lake_no_ht_and_intel_14900k_hybrid() {
        // Intel Core Ultra 9 285K (Arrow Lake: 8P+16E, 24C/24T, no HT in silicon)
        let mut arrow_cores = vec![(1u32, 1u8); 8];
        arrow_cores.extend(vec![(1u32, 0u8); 16]);
        let topo_arrow = summarize_core_topology(&arrow_cores).unwrap();
        assert_eq!(topo_arrow.physical_cores, 24);
        assert_eq!(topo_arrow.logical_threads, 24);
        assert_eq!(topo_arrow.p_core_smt_active, Some(false));
        assert!(topo_arrow.is_hybrid);

        let r_arrow = audit(BiosInputs {
            cpu: "Intel(R) Core(TM) Ultra 9 285K".into(),
            cpu_topology: Some(topo_arrow),
            ..Default::default()
        });
        assert_eq!(item(&r_arrow, "smt").status, Info);
        assert!(item(&r_arrow, "smt")
            .live_value
            .contains("Not supported by CPU architecture"));

        // Intel Core i9-14900K (8P with HT + 16E without HT = 24C/32T)
        let mut raptor_cores = vec![(2u32, 1u8); 8];
        raptor_cores.extend(vec![(1u32, 0u8); 16]);
        let topo_14900k = summarize_core_topology(&raptor_cores).unwrap();
        assert_eq!(topo_14900k.physical_cores, 24);
        assert_eq!(topo_14900k.logical_threads, 32);
        assert_eq!(topo_14900k.p_core_smt_active, Some(true));
        assert!(topo_14900k.is_hybrid);

        let r_14900k = audit(BiosInputs {
            cpu: "Intel(R) Core(TM) i9-14900K".into(),
            cpu_topology: Some(topo_14900k),
            ..Default::default()
        });
        assert_eq!(item(&r_14900k, "smt").status, Optimal);
        assert_eq!(
            item(&r_14900k, "smt").live_value,
            "24C / 32T (P-Core HT Active)"
        );

        // Intel i9-14900K with HT disabled in BIOS -> Attention (CPU supports HT!)
        let mut raptor_no_ht = vec![(1u32, 1u8); 8];
        raptor_no_ht.extend(vec![(1u32, 0u8); 16]);
        let r_14900k_off = audit(BiosInputs {
            cpu: "Intel(R) Core(TM) i9-14900K".into(),
            cpu_topology: summarize_core_topology(&raptor_no_ht),
            ..Default::default()
        });
        assert_eq!(item(&r_14900k_off, "smt").status, Attention);
        assert_eq!(
            item(&r_14900k_off, "smt").live_value,
            "24C / 24T (P-Core HT Disabled)"
        );

        // Intel i7-9700K (8C/8T, non-HT silicon) -> Info, no false Attention
        let r_9700k = audit(BiosInputs {
            cpu: "Intel(R) Core(TM) i7-9700K CPU @ 3.60GHz".into(),
            cores: 8,
            threads: 8,
            ..Default::default()
        });
        assert_eq!(item(&r_9700k, "smt").status, Info);
    }

    // 4. PCIe link idle Gen 1/2 at full ×16 (Optimal) vs downgraded ×8 (Attention) + MAX LINK label

    #[test]
    fn pcie_link_idle_downclock_vs_throttled_width() {
        // Desktop idle Gen 1 ×16 on Gen 5 ×16 GPU -> Optimal (no false positive!)
        let r_idle = audit(BiosInputs {
            discrete: true,
            link: Some((1, 5, 16, 16)),
            ..Default::default()
        });
        assert_eq!(item(&r_idle, "link").status, Optimal);
        assert_eq!(item(&r_idle, "link").verdict_label, "MAX LINK");
        assert_eq!(
            item(&r_idle, "link").live_value,
            "Gen 1 ×16 (idle power-saving · max Gen 5 ×16)"
        );

        // Desktop idle Gen 2 ×16 on Gen 4 ×16 GPU -> Optimal
        let r_idle2 = audit(BiosInputs {
            discrete: true,
            link: Some((2, 4, 16, 16)),
            ..Default::default()
        });
        assert_eq!(item(&r_idle2, "link").status, Optimal);

        // Desktop downgraded ×8 width -> Attention
        let r_x8 = audit(BiosInputs {
            discrete: true,
            link: Some((4, 4, 8, 16)),
            ..Default::default()
        });
        assert_eq!(item(&r_x8, "link").status, Attention);
        assert_eq!(
            item(&r_x8, "link").live_value,
            "Gen 4 ×8 · max Gen 4 ×16 (throttled width)"
        );

        // Desktop stuck at Gen 3 on Gen 5 card while active -> Attention
        let r_gen3 = audit(BiosInputs {
            discrete: true,
            link: Some((3, 5, 16, 16)),
            ..Default::default()
        });
        assert_eq!(item(&r_gen3, "link").status, Attention);

        // Laptop hard-wired ×8 -> Info (not Attention)
        let r_lap_x8 = audit(BiosInputs {
            laptop: true,
            discrete: true,
            link: Some((4, 4, 8, 16)),
            ..Default::default()
        });
        assert_eq!(item(&r_lap_x8, "link").status, Info);
    }

    // 5. SMBIOS Type 17 parsing across ASUS/MSI/Gigabyte/ASRock/OEM, identical fallback, single stick, LPDDR5

    #[test]
    fn smbios_dimm_parsing_across_vendors_and_edge_cases() {
        // ASUS, MSI, Gigabyte (incl. dual-controller DDR5), ASRock, Intel OEM
        for slots in [
            [("DIMM_A2", "P0 CHANNEL A"), ("DIMM_B2", "P0 CHANNEL B")],
            [("DIMMA2", "BANK 0"), ("DIMMB2", "BANK 2")],
            [("DIMM 0", "BANK 0"), ("DIMM 2", "BANK 2")],
            [
                ("Controller0-ChannelA-DIMM1", "BANK 0"),
                ("Controller1-ChannelA-DIMM1", "BANK 0"),
            ],
            [
                ("Controller0-ChannelA-DIMM1", "P0 CHANNEL A"),
                ("Controller0-ChannelB-DIMM1", "P0 CHANNEL B"),
            ],
            [("A1_DIMM0", "BANK 0"), ("B1_DIMM0", "BANK 1")],
            [("ChannelA-DIMM0", "BANK 0"), ("ChannelB-DIMM0", "BANK 2")],
        ] {
            let r = audit(BiosInputs {
                dimms: parse_dimms(&raw_dimms(&slots)),
                ..Default::default()
            });
            assert_eq!(
                item(&r, "ram").live_value,
                "DDR5 6000 MT/s · Dual-Channel",
                "failed for {slots:?}"
            );
            assert_eq!(item(&r, "ram").status, Optimal, "failed for {slots:?}");
        }

        // Same channel (A1 + A2) -> Single-Channel (Attention)
        let r_same = audit(BiosInputs {
            dimms: parse_dimms(&raw_dimms(&[("A1", "BANK 0"), ("A2", "BANK 1")])),
            ..Default::default()
        });
        assert_eq!(item(&r_same, "ram").live_value, "DDR5 6000 MT/s · Single-Channel");
        assert_eq!(item(&r_same, "ram").status, Attention);

        // Identical firmware placeholder locators on 2 sticks -> channel unverified (Info, NOT Single-Channel)
        let r_ident = audit(BiosInputs {
            dimms: parse_dimms(&raw_dimms(&[("DIMM_A1", "BANK 0"), ("DIMM_A1", "BANK 0")])),
            ..Default::default()
        });
        assert_eq!(
            item(&r_ident, "ram").live_value,
            "DDR5 6000 MT/s · 2 sticks (channel unverified)"
        );
        assert_eq!(item(&r_ident, "ram").status, Info);

        // Generic ambiguous locators (DIMM0/BANK 0 + DIMM1/BANK 1) -> channel unverified (Info)
        let d_gen = parse_dimms(&raw_dimms(&[("DIMM0", "BANK 0"), ("DIMM1", "BANK 1")])).unwrap();
        assert_eq!(d_gen.channels, None);
        let r_gen = audit(BiosInputs {
            dimms: Some(d_gen),
            ..Default::default()
        });
        assert_eq!(
            item(&r_gen, "ram").live_value,
            "DDR5 6000 MT/s · 2 sticks (channel unverified)"
        );
        assert_eq!(item(&r_gen, "ram").status, Info);

        // Single stick -> Single stick (half memory bandwidth) (Attention)
        let r_one = audit(BiosInputs {
            dimms: parse_dimms(&raw_dimms(&[("DIMM_A2", "P0 CHANNEL A")])),
            ..Default::default()
        });
        assert_eq!(
            item(&r_one, "ram").live_value,
            "DDR5 6000 MT/s · Single stick (half memory bandwidth)"
        );
        assert_eq!(item(&r_one, "ram").status, Attention);

        // Soldered LPDDR5 (0x23) on laptop -> Optimal, no XMP/EXPO nag
        let lpddr5 = raw_dimms_with_cfg(&[("Controller0-ChannelA", "BANK 0", 0x23, 6400, 6400)]);
        let r_lp = audit(BiosInputs {
            laptop: true,
            dimms: parse_dimms(&lpddr5),
            ..Default::default()
        });
        assert_eq!(item(&r_lp, "ram").status, Optimal);
        assert_eq!(
            item(&r_lp, "ram").live_value,
            "LPDDR5 6400 MT/s · Soldered (no XMP/EXPO needed)"
        );

        // DDR4 JEDEC <= 2666 -> Attention; DDR4 3600 -> Optimal
        let ddr4_jedec = raw_dimms_with_cfg(&[
            ("DIMM_A2", "BANK 0", 0x1a, 2400, 2400),
            ("DIMM_B2", "BANK 2", 0x1a, 2400, 2400),
        ]);
        assert_eq!(
            item(
                &audit(BiosInputs {
                    dimms: parse_dimms(&ddr4_jedec),
                    ..Default::default()
                }),
                "ram"
            )
            .status,
            Attention
        );
        let ddr4_xmp = raw_dimms_with_cfg(&[
            ("DIMM_A2", "BANK 0", 0x1a, 2133, 3600),
            ("DIMM_B2", "BANK 2", 0x1a, 2133, 3600),
        ]);
        assert_eq!(
            item(
                &audit(BiosInputs {
                    dimms: parse_dimms(&ddr4_xmp),
                    ..Default::default()
                }),
                "ram"
            )
            .status,
            Optimal
        );

        // DDR5 4800-only kit (Configured == Speed == 4800) -> Info (clear note) vs DDR5 4800 on 6000 kit -> Attention
        let ddr5_4800_kit = raw_dimms_with_cfg(&[
            ("DIMM_A2", "BANK 0", 0x22, 4800, 4800),
            ("DIMM_B2", "BANK 2", 0x22, 4800, 4800),
        ]);
        let r_4800_kit = audit(BiosInputs {
            dimms: parse_dimms(&ddr5_4800_kit),
            ..Default::default()
        });
        assert_eq!(item(&r_4800_kit, "ram").status, Info);
        assert!(item(&r_4800_kit, "ram").live_value.contains("4800-rated"));

        let ddr5_no_expo = raw_dimms_with_cfg(&[
            ("DIMM_A2", "BANK 0", 0x22, 6000, 4800),
            ("DIMM_B2", "BANK 2", 0x22, 6000, 4800),
        ]);
        let r_no_expo = audit(BiosInputs {
            dimms: parse_dimms(&ddr5_no_expo),
            ..Default::default()
        });
        assert_eq!(item(&r_no_expo, "ram").status, Attention);
    }

    #[test]
    fn extended_speed_empty_slots_and_truncation() {
        let mut raw = raw_dimms(&[("A2", "BANK 0")]);
        raw[8 + 0x20..8 + 0x22].fill(0xff);
        raw[8 + 0x58..8 + 0x5c].copy_from_slice(&7200u32.to_le_bytes());
        assert_eq!(parse_dimms(&raw).unwrap().speed, Some(7200));
        raw[8 + 0x20..8 + 0x22].fill(0);
        raw[8 + 0x12] = 0x1a;
        let d = parse_dimms(&raw).unwrap();
        assert_eq!(d.speed, Some(4800));
        assert_eq!(d.generation, Some("DDR4"));
        for len in 0..raw.len() {
            assert!(parse_dimms(&raw[..len]).is_none());
        }
        for size in [0, 0xff] {
            raw[8 + 0x0c..8 + 0x0e].fill(size);
            assert!(parse_dimms(&raw).is_none());
        }
        raw.pop();
        raw[4] -= 1;
        assert!(parse_dimms(&raw).is_none());
    }

    // 6. Complete (Board Vendor × CPU Vendor) BIOS path matrix + AMD/Intel manual parity

    #[test]
    fn board_cpu_path_matrix_and_manual_parity() {
        // Vendor normalization across all supported vendors + product fallback
        for (mfg, prod, expected) in [
            (Some("ASUSTeK COMPUTER INC."), None, "ASUS"),
            (None, Some("ROG STRIX B650E-F GAMING WIFI"), "ASUS"),
            (None, Some("TUF GAMING X670E-PLUS"), "ASUS"),
            (Some("Micro-Star International Co., Ltd."), None, "MSI"),
            (Some("Gigabyte Technology Co., Ltd."), None, "Gigabyte"),
            (None, Some("X870E AORUS MASTER"), "Gigabyte"),
            (Some("ASRock"), None, "ASRock"),
            (Some("NZXT"), Some("N7 B650E"), "NZXT"),
            (Some("BIOSTAR Group"), None, "Biostar"),
            (Some("EVGA"), Some("Z790 CLASSIFIED"), "EVGA"),
            (Some("Dell Inc."), None, "OEM"),
            (Some("Hewlett-Packard"), None, "OEM"),
            (Some("LENOVO"), Some("Legion Pro 7"), "OEM"),
            (Some("Framework"), Some("Laptop 16"), "OEM"),
            (Some("Razer"), Some("Blade 16"), "OEM"),
            (Some("Unknown Corp"), None, "Generic"),
        ] {
            assert_eq!(
                normalize_board_vendor(mfg, prod),
                expected,
                "failed for mfg={mfg:?}, prod={prod:?}"
            );
        }

        // ASUS Intel gets VT-d + XMP (NOT AMD CBS / EXPO), plus F9 search hint and Intel manual items
        let r_asus_intel = audit(BiosInputs {
            cpu: "Intel(R) Core(TM) i9-14900K".into(),
            board: MotherboardInfo {
                manufacturer: Some("ASUSTeK COMPUTER INC.".into()),
                product: Some("ROG MAXIMUS Z790 HERO".into()),
                ..Default::default()
            },
            ..Default::default()
        });
        assert_eq!(r_asus_intel.motherboard_vendor, "ASUS");
        assert_eq!(
            r_asus_intel.bios_search_hint.as_deref(),
            Some("BIOS Search: F9")
        );
        assert!(item(&r_asus_intel, "iommu").bios_path.contains("VT-d"));
        assert!(!item(&r_asus_intel, "iommu").bios_path.contains("AMD CBS"));
        assert!(item(&r_asus_intel, "ram").bios_path.contains("XMP"));
        assert!(!item(&r_asus_intel, "ram").bios_path.contains("EXPO"));
        // Intel manual list: hwp + power_limits + spread + states + nx (5 items, NO tsme/mcr)
        assert_eq!(r_asus_intel.manual_items.len(), 5);
        assert!(r_asus_intel.manual_items.iter().any(|s| s.id == "hwp"));
        assert!(r_asus_intel
            .manual_items
            .iter()
            .any(|s| s.id == "power_limits"));
        assert!(r_asus_intel
            .manual_items
            .iter()
            .all(|s| s.id != "tsme" && s.id != "mcr"));

        // ASUS AMD gets AMD CBS + EXPO + TSME + MCR (no Intel HWP/power_limits)
        let r_asus_amd = audit(BiosInputs {
            cpu: "AMD Ryzen 7 9800X3D".into(),
            board: MotherboardInfo {
                manufacturer: Some("ASUSTeK COMPUTER INC.".into()),
                product: Some("ROG STRIX X870E-E GAMING WIFI".into()),
                ..Default::default()
            },
            ..Default::default()
        });
        assert!(item(&r_asus_amd, "iommu").bios_path.contains("AMD CBS"));
        assert!(item(&r_asus_amd, "ram").bios_path.contains("EXPO"));
        assert_eq!(r_asus_amd.manual_items.len(), 5);
        assert!(r_asus_amd.manual_items.iter().any(|s| s.id == "tsme"));
        assert!(r_asus_amd.manual_items.iter().any(|s| s.id == "mcr"));
        assert!(r_asus_amd
            .manual_items
            .iter()
            .all(|s| s.id != "hwp" && s.id != "power_limits"));

        // ASRock AMD vs ASRock Intel (and NZXT) ReBAR path difference
        assert!(bios_path("ASRock", "AMD", "rebar").contains("PCI Configuration"));
        assert!(bios_path("ASRock", "Intel", "rebar").contains("Chipset Configuration"));
        assert!(bios_path("NZXT", "Intel", "rebar").contains("Chipset Configuration"));
        assert_eq!(bios_search_hint("MSI"), Some("BIOS Search: Ctrl+F"));
        assert_eq!(bios_search_hint("Gigabyte"), Some("BIOS Search: Alt+F"));
        assert_eq!(bios_search_hint("ASRock"), Some("BIOS Search: F4"));
        assert_eq!(bios_search_hint("NZXT"), Some("BIOS Search: F4"));
    }

    #[test]
    fn acpi_directory_presence_and_failure() {
        let ids = b"FACPAPICIVRSTPM2";
        assert_eq!(acpi_present(ids, *b"IVRS"), Some(true));
        assert_eq!(acpi_present(ids, *b"TPM2"), Some(true));
        assert_eq!(acpi_present(ids, *b"DMAR"), Some(false));
        assert_eq!(acpi_present(b"APICDMAR", *b"DMAR"), Some(true));
        assert_eq!(acpi_present(b"", *b"IVRS"), None);
        assert_eq!(acpi_present(b"FACPIV", *b"IVRS"), None);
    }

    #[test]
    fn bar_threshold_is_strict_and_inclusive_of_end_address() {
        let base = 1u64 << 36;
        let threshold = 256u64 << 20;
        assert_eq!(
            bar_state(allocated_bytes(base, base + threshold - 1), true, false).0,
            Attention
        );
        assert_eq!(
            bar_state(allocated_bytes(base, base + threshold), true, false).0,
            Optimal
        );
        assert_eq!(
            bar_state(Some(16u64 << 30), true, false).1,
            "Enabled · 16 GB Large Memory Range"
        );
        assert_eq!(
            bar_state(allocated_bytes(base, base - 1), true, false).1,
            "Unverified"
        );
        assert_eq!(allocated_bytes(0, u64::MAX), Some(u64::MAX));
    }

    #[test]
    fn security_and_anti_cheat_severity() {
        let r_ac = audit(BiosInputs {
            cpu: "AMD Ryzen 7 9800X3D".into(),
            anti_cheat: true,
            iommu: Some(false),
            secure: Some(false),
            tpm: Some(false),
            ..Default::default()
        });
        assert_eq!(r_ac.live_items.len(), 13);
        for id in ["iommu", "secure", "tpm", "nx"] {
            assert_eq!(item(&r_ac, id).verdict, KeepOn);
            if id != "nx" {
                assert_eq!(item(&r_ac, id).status, Attention);
            }
        }
        assert!(!item(&r_ac, "rebar").is_live_verified);

        // IOMMU disabled without anti-cheat -> Info (not Attention)
        let r_no_ac = audit(BiosInputs {
            cpu: "Intel Core i7-14700K".into(),
            anti_cheat: false,
            iommu: Some(false),
            ..Default::default()
        });
        assert_eq!(item(&r_no_ac, "iommu").status, Info);
    }

    #[test]
    fn parse_explicit_channel_accepts_digit_tails_and_trailing_ch() {
        assert!(parse_explicit_channel("ChannelA1").is_some());
        assert_eq!(parse_explicit_channel("ChannelA1").unwrap().channel, 0);
        assert_eq!(parse_explicit_channel("ChannelB2").unwrap().channel, 1);
        assert_eq!(parse_explicit_channel("CH_A1").unwrap().channel, 0);
        assert_eq!(parse_explicit_channel("CH_B2").unwrap().channel, 1);
        // Trailing "CH" must not abort before fallback parser handles DIMM_B2
        let trailing = parse_explicit_channel("PCH_DIMM_B2");
        assert_eq!(trailing.map(|c| c.channel), Some(1));
    }
}
