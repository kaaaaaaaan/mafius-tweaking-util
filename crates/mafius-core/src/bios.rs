use crate::{
    BiosAuditReport, BiosCategory, BiosHealthStatus, BiosSettingItem, BiosVerdict, MemoryInfo,
    MotherboardInfo,
};
use BiosCategory::{OnboardHardware, Performance, Security};
use BiosHealthStatus::{Attention, Info, Optimal};
use BiosVerdict::*;

/// Firmware directory entries are little-endian DWORDs, unlike provider signatures.
pub fn acpi_present(directory: &[u8], signature: [u8; 4]) -> Option<bool> {
    if directory.is_empty() || directory.len() % 4 != 0 {
        return None;
    }
    let id = u32::from_le_bytes(signature);
    Some(
        directory
            .chunks_exact(4)
            .any(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) == id),
    )
}

#[derive(Default, Debug)]
pub struct DimmSummary {
    pub count: usize,
    pub generation: Option<&'static str>,
    pub speed: Option<u32>,
    pub channels: Option<usize>,
}

// DIMM numbers alone identify slots, not channels. Prefer explicit channel
// labels and recognize common slot names such as DIMM_A2 and B1.
fn channel(label: &str) -> Option<u8> {
    let compact: String = label
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let key = |c: u8| match c {
        b'A'..=b'H' => Some(c - b'A'),
        b'0'..=b'7' => Some(c - b'0'),
        _ => None,
    };
    for prefix in ["CHANNEL", "CHAN", "CH"] {
        if let Some((_, tail)) = compact.split_once(prefix) {
            let (&first, rest) = tail.as_bytes().split_first()?;
            if rest.is_empty() || rest.starts_with(b"DIMM") || rest.starts_with(b"SLOT") {
                return key(first);
            }
        }
    }
    let slot = compact
        .rsplit_once("DIMM")
        .map_or(compact.as_str(), |(_, s)| s);
    match slot.as_bytes() {
        [letter @ b'A'..=b'H', b'0'..=b'9'] => key(*letter),
        _ => None,
    }
}

fn word(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn dimm_speed(data: &[u8]) -> Option<u32> {
    let speed = match word(data, 0x20).unwrap_or(0) {
        0xffff => data
            .get(0x58..0x5c)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
            .filter(|&v| v != u32::MAX)
            .unwrap_or(0),
        n => u32::from(n),
    };
    if speed != 0 {
        return Some(speed);
    }
    word(data, 0x15)
        .filter(|v| !matches!(v, 0 | 0xffff))
        .map(u32::from)
}

/// Parse RawSMBIOSData without reading past the declared table or a record's
/// formatted section. Never infer dual-channel from module count alone.
pub fn parse_dimms(raw: &[u8]) -> Option<DimmSummary> {
    let length = u32::from_le_bytes(raw.get(4..8)?.try_into().ok()?) as usize;
    let mut table = raw.get(8..8usize.checked_add(length)?)?;
    let mut summary = DimmSummary::default();
    let mut populated = 0u8;
    let mut all_known = true;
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
        let label = |offset: usize| {
            let index = data.get(offset)?.checked_sub(1)?;
            let bytes = strings.split(|&b| b == 0).nth(index as usize)?;
            channel(std::str::from_utf8(bytes).ok()?)
        };
        match label(0x10).or_else(|| label(0x11)) {
            Some(id) => populated |= 1 << id,
            None => all_known = false,
        }
        summary.count += 1;
        if let Some(speed) = dimm_speed(data) {
            summary.speed = Some(summary.speed.map_or(speed, |old| old.min(speed)));
        }
        summary.generation = match data.get(0x12) {
            Some(0x1a) => Some("DDR4"),
            Some(0x22) => Some("DDR5"),
            _ => summary.generation,
        };
    }
    if all_known && summary.count > 0 {
        summary.channels = Some(populated.count_ones() as usize);
    }
    (summary.count > 0).then_some(summary)
}

pub fn allocated_bytes(base: u64, end: u64) -> Option<u64> {
    (end >= base).then(|| end.saturating_sub(base).saturating_add(1))
}

fn bar_state(bytes: Option<u64>) -> (BiosHealthStatus, String) {
    let Some(bytes) = bytes else {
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
    pub uefi: bool,
    pub laptop: bool,
    pub bitlocker: Option<bool>,
    pub max_bar_bytes: Option<u64>,
    /// Current and maximum generation, then current and maximum lane count.
    pub link: Option<(u32, u32, u32, u32)>,
    pub wifi: Option<bool>,
    pub wifi_up: Option<bool>,
    pub wired: bool,
    pub bluetooth: Option<bool>,
    pub integrated: Option<bool>,
    pub discrete: bool,
    pub audio: Option<bool>,
    pub virtualization: bool,
    pub iommu: Option<bool>,
    pub secure: Option<bool>,
    pub tpm: Option<bool>,
    pub anti_cheat: bool,
}

fn vendor(name: &str) -> &'static str {
    let n = name.to_ascii_lowercase();
    if n.contains("asus") {
        "ASUS"
    } else if n.contains("micro-star") || n.contains("msi") {
        "MSI"
    } else if n.contains("gigabyte") {
        "Gigabyte"
    } else if n.contains("asrock") {
        "ASRock"
    } else {
        "Generic"
    }
}

fn path(board: &str, cpu: &str, id: &str) -> String {
    let (oc, pci, devices, processor, security, boot) = match board {
        "ASUS" => (
            "Ai Tweaker",
            "Advanced > PCI Subsystem Settings",
            "Advanced > Onboard Devices Configuration",
            "Advanced > CPU Configuration",
            "Advanced > Trusted Computing",
            "Boot",
        ),
        "MSI" => (
            "OC",
            "Settings > Advanced > PCIe/PCI Sub-system Settings",
            "Settings > Advanced > Integrated Peripherals",
            "OC > Advanced CPU Configuration",
            "Settings > Security > Trusted Computing",
            "Settings > Boot",
        ),
        "Gigabyte" => (
            "Tweaker",
            "Settings > IO Ports",
            "Settings > IO Ports",
            "Tweaker > Advanced CPU Settings",
            "Settings > Miscellaneous",
            "Boot",
        ),
        "ASRock" => (
            "OC Tweaker",
            "Advanced > PCI Configuration",
            "Advanced > Onboard Devices Configuration",
            "Advanced > CPU Configuration",
            "Advanced > Trusted Computing",
            "Boot",
        ),
        _ => (
            "Memory / OC",
            "Advanced > PCIe",
            "Advanced > Integrated Peripherals",
            "Advanced > CPU",
            "Security",
            "Boot",
        ),
    };
    let amd = cpu == "AMD";
    let (menu, setting) = match id {
        "ram" => (oc, if amd { "EXPO / A-XMP / DOCP" } else { "XMP" }),
        "rebar" => (pci, "Above 4G Decoding + Re-Size BAR"),
        "csm" => (boot, "CSM / Legacy Support"),
        "link" => (pci, "PCIe x16 Link Speed > Auto"),
        "smt" => (
            processor,
            if amd {
                "SMT Control"
            } else {
                "Hyper-Threading"
            },
        ),
        "wifi" => (devices, "Wi-Fi Controller"),
        "bt" => (devices, "Bluetooth Controller"),
        "igpu" => (
            match board {
                "ASUS" if amd => "Advanced > NB Configuration",
                "ASUS" => "Advanced > System Agent > Graphics Configuration",
                "MSI" => "Settings > Advanced > Integrated Graphics Configuration",
                "ASRock" => "Advanced > Chipset Configuration",
                _ => devices,
            },
            "Integrated Graphics",
        ),
        "audio" => (devices, "HD Audio Controller"),
        "virt" => (
            processor,
            if amd {
                "SVM Mode"
            } else {
                "Intel Virtualization Technology"
            },
        ),
        "iommu" if amd => ("Advanced > AMD CBS > NBIO Common Options", "IOMMU"),
        "iommu" => (
            if board == "ASUS" {
                "Advanced > System Agent"
            } else {
                processor
            },
            "VT-d",
        ),
        "secure" => (
            match board {
                "MSI" => "Settings > Security",
                "ASRock" => "Security",
                _ => boot,
            },
            "Secure Boot",
        ),
        "tpm" => (
            security,
            if amd {
                "AMD fTPM / Security Device Support"
            } else {
                "PTT / Security Device Support"
            },
        ),
        "tsme" => ("Advanced > AMD CBS > UMC Common Options", "TSME"),
        "spread" => (oc, "BCLK / SB Spread Spectrum"),
        "mcr" => (
            oc,
            "DRAM Timing > Power Down Enable + Memory Context Restore",
        ),
        "states" => (
            processor,
            if amd {
                "Global C-State Control"
            } else {
                "CPU C States"
            },
        ),
        _ => (processor, "NX Mode / Execute Disable Bit"),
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
    let board = vendor(i.board.manufacturer.as_deref().unwrap_or_default());
    let model = i.board.product.unwrap_or_else(|| "Unknown board".into());
    let name = i.cpu.to_ascii_lowercase();
    let cpu = if name.contains("amd") || name.contains("ryzen") {
        "AMD"
    } else if name.contains("intel") {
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
            Enable => "ENABLE",
            Disable if id == "csm" => "DISABLE CSM",
            Disable => "DISABLE",
            DisableIfUnused => "DISABLE IF UNUSED",
            KeepOn if id == "igpu" && i.laptop => "Keep ON — Laptop / Optimus display routing",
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
            bios_path: path(board, cpu, id),
        });
    };
    let ram = &i.memory;
    let (kind, speed, count, channels) = match &i.dimms {
        Some(d) => (d.generation.unwrap_or(""), d.speed, d.count, d.channels),
        None => (
            ram.memory_type.as_deref().unwrap_or(""),
            ram.speed_mts,
            ram.stick_count,
            None,
        ),
    };
    let limit = match kind {
        "DDR4" => 2666,
        "DDR5" => 4800,
        _ => 0,
    };
    let single =
        channels == Some(1) || (channels.is_none() && count == 1 && !ram.is_mobile_platform);
    let speed = speed.filter(|s| *s > 0);
    let state = if single || speed.is_some_and(|s| s <= limit) {
        Attention
    } else if speed.is_none() || limit == 0 || channels.is_none() {
        Info
    } else {
        Optimal
    };
    let mut value = speed.map_or_else(
        || {
            if kind.is_empty() {
                "Unverified".into()
            } else {
                kind.into()
            }
        },
        |s| format!("{kind} {s} MT/s").trim().to_owned(),
    );
    match channels {
        Some(1) => value.push_str(" · Single-Channel"),
        Some(2) => value.push_str(" · Dual-Channel"),
        Some(n) => value.push_str(&format!(" · {n} channels")),
        None if single => value.push_str(" · likely single-channel"),
        None if count > 0 => value.push_str(&format!(" · {count} DIMMs · channels unknown")),
        None => (),
    }
    add(
        "ram",
        "XMP / EXPO / DOCP & Dual-Channel",
        Performance,
        Enable,
        (state, value),
        "Faster memory and paired channels can improve frame lows. Slot labels show populated channels. Speed alone cannot confirm an active profile.",
        "Use matched modules in the recommended slots. Check kit ratings and stability before enabling a profile.",
    );
    add(
        "rebar",
        "Resizable BAR & Above 4G Decoding",
        Performance,
        Enable,
        bar_state(i.max_bar_bytes),
        "Lets the CPU address more VRAM at once. A large PCI allocation suggests support, but drivers determine game use.",
        "Requires compatible GPU firmware and native UEFI with CSM off. Confirm in the GPU driver.",
    );
    add(
        "csm",
        "UEFI Native Mode (CSM)",
        Performance,
        Disable,
        if i.uefi {
            (Optimal, "UEFI Native · CSM unnecessary".into())
        } else {
            (Attention, "Legacy / CSM".into())
        },
        "Disable legacy CSM for native UEFI boot, Secure Boot and Resizable BAR.",
        "Legacy installs may stop booting. Back up first and convert an MBR system disk to GPT before switching.",
    );
    let link = match i.link {
        Some((g, m, w, x)) => (
            if g < m || w < x { Attention } else { Optimal },
            format!("Gen {g} ×{w} / max Gen {m} ×{x}"),
        ),
        None => (Info, "Unverified".into()),
    };
    add(
        "link",
        "GPU PCIe Link Speed & Width",
        Performance,
        Enable,
        link,
        "Link generation and lanes set GPU bandwidth. Idle cards often downshift automatically.",
        "Recheck under load. Use Auto and the primary slot. Shared lanes or a riser can limit speed.",
    );
    add(
        "smt",
        "SMT / Hyper-Threading",
        Performance,
        KeepOn,
        if i.cores == 0 || i.threads == 0 {
            (Info, "Unverified".into())
        } else {
            let active = i.threads > i.cores;
            (
                if active { Optimal } else { Info },
                format!("{}C / {}T ({})", i.cores, i.threads, if active { "Active" } else { "No extra threads" }),
            )
        },
        "Extra logical threads help games share CPU time with background tasks.",
        "Keep enabled for streaming and multitasking. Some CPUs, including Core Ultra 200S, have no SMT.",
    );
    let wifi = match (i.wifi, i.wifi_up, i.wired) {
        (Some(false), _, _) => (Optimal, "Disabled / not present"),
        (Some(true), Some(true), _) => (Info, "In use — keep ON"),
        (Some(true), Some(false), true) => {
            (Attention, "Active in BIOS while Ethernet is connected")
        }
        (Some(true), _, _) => (Info, "Present · check usage"),
        _ => (Info, "Unverified"),
    };
    add(
        "wifi",
        "Onboard Wi-Fi Controller",
        OnboardHardware,
        DisableIfUnused,
        (wifi.0, wifi.1.into()),
        "Windows sees a wireless adapter when its controller is available. Verify it is onboard.",
        "Keep for wireless networking or hotspots. Combo Wi-Fi + Bluetooth cards may lose both radios.",
    );
    add(
        "bt",
        "Onboard Bluetooth Controller",
        OnboardHardware,
        DisableIfUnused,
        binary(i.bluetooth, Info, Optimal),
        "An active radio connects nearby wireless peripherals. Check whether it is a USB dongle.",
        "Keep for wireless controllers, Bluetooth headphones, earbuds, keyboards and mice.",
    );
    add(
        "igpu",
        "Integrated Graphics (iGPU)",
        OnboardHardware,
        if i.laptop || !i.discrete {
            KeepOn
        } else {
            DisableIfUnused
        },
        binary(i.integrated, Info, if i.laptop { Info } else { Optimal }),
        "The integrated GPU can drive displays and offload video encoding.",
        if i.laptop {
            "Keep ON — Laptop / Optimus display routing may depend on it. Disabling can blank the internal screen."
        } else {
            "Keep for motherboard display outputs, Quick Sync or iGPU encoding. Verify all displays use the discrete GPU first."
        },
    );
    add(
        "audio",
        "Onboard HD Audio",
        OnboardHardware,
        DisableIfUnused,
        binary(i.audio, Info, Optimal),
        "The motherboard codec handles analog and optical sound independently of GPU audio.",
        "Keep for front/rear 3.5 mm jacks and optical S/PDIF. Disable only for exclusive USB headset, DAC or HDMI/DP audio.",
    );
    add(
        "virt",
        "CPU Virtualization (SVM / VT-x)",
        Security,
        Optional,
        binary(Some(i.virtualization), Info, Info),
        "Hardware virtualization alone adds negligible overhead. VBS and HVCI can affect performance.",
        "Disable only if unused. Keep for WSL2, Docker, VirtualBox, VMware, Android emulators and Vanguard or FACEIT requiring HVCI.",
    );
    add(
        "iommu",
        "IOMMU (AMD-Vi / Intel VT-d)",
        Security,
        KeepOn,
        binary(i.iommu, Info, if i.anti_cheat { Attention } else { Info }),
        "Restricts PCIe DMA access to RAM. ACPI tables indicate firmware exposure, not enforcement.",
        "FACEIT and Riot Vanguard VAN: RESTRICTION can require DMA protection to block external PCIe cheats.",
    );
    add(
        "secure",
        "Secure Boot",
        Security,
        KeepOn,
        binary(i.secure, Optimal, Attention),
        "Checks boot signatures before Windows starts, with no in-game FPS cost.",
        "Required by Vanguard on Windows 11 and FACEIT. Check bootloader compatibility and keep your recovery key handy.",
    );
    add(
        "tpm",
        "TPM 2.0 (fTPM / dTPM)",
        Security,
        KeepOn,
        binary(i.tpm, Optimal, Attention),
        "Provides hardware-backed keys and boot measurements. Presence alone cannot confirm readiness.",
        "Required for Windows 11, Vanguard on Windows 11 and FACEIT. Never clear the TPM for tuning. BitLocker may need its recovery key.",
    );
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
            "Inline AES-128 XTS memory encryption may add roughly 1.5–2.5 ns of latency, depending on platform.",
            "Keep for physical cold-boot or DIMM theft protection and security policies. Anti-cheat does not require TSME.",
        );
    }
    manual(
        "spread",
        "Spread Spectrum (BCLK / SB)",
        Disable,
        "Modulates BCLK near 100 MHz (e.g. 99.8 MHz) to reduce EMI. Disabling targets a steady 100 MHz.",
        "Keep for FCC/CE emissions compliance or nearby AM/FM interference.",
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
            "Disabling Power Down may save roughly 4–6 ns of DRAM latency. Results vary.",
            "AM5 BSOD risk — match both settings. Disable both for latency and longer cold boots or keep both ON/Auto for fast boots. Never use MCR ON with Power Down OFF.",
        );
    }
    manual(
        "states",
        "Global C-State Control",
        KeepOn,
        "Sleeping idle cores leave power and thermal headroom for active cores to boost.",
        "Keep for boost and idle efficiency. The OS power plan manages active latency.",
    );
    manual(
        "nx",
        "NX Mode / Execute Disable Bit",
        KeepOn,
        "Blocks execution from data pages. Disabling offers no FPS benefit on Windows 11.",
        "Keep enabled for FACEIT, Windows memory protection and Linux dual-boot compatibility.",
    );
    BiosAuditReport {
        motherboard_vendor: board.into(),
        motherboard_model: model,
        bios_version: i.board.bios_version.unwrap_or_else(|| "Unknown".into()),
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
    fn raw_dimms(slots: &[(&str, &str)]) -> Vec<u8> {
        let mut raw = vec![0; 8];
        for &(slot, bank) in slots {
            let mut record = [0u8; 0x5c];
            record[0] = 17;
            record[1] = record.len() as u8;
            record[0x0d] = 64;
            record[0x10..=0x12].copy_from_slice(&[1, 2, 0x22]);
            record[0x15..0x17].copy_from_slice(&4800u16.to_le_bytes());
            record[0x20..0x22].copy_from_slice(&6000u16.to_le_bytes());
            raw.extend(record);
            raw.extend(format!("{slot}\0{bank}\0\0").as_bytes());
        }
        let length = raw.len() as u32 - 8;
        raw[4..8].copy_from_slice(&length.to_le_bytes());
        raw
    }

    #[test]
    fn populated_channels_from_slots_and_banks() {
        for slots in [
            [("DIMM_A2", "BANK 0"), ("DIMM_B2", "BANK 1")],
            [("DIMM 0", "P0 CHANNEL 0"), ("DIMM 1", "P0 CHANNEL 1")],
            [("ChannelA-DIMM0", "unknown"), ("ChannelB-DIMM0", "unknown")],
        ] {
            let r = audit(BiosInputs {
                dimms: parse_dimms(&raw_dimms(&slots)),
                ..Default::default()
            });
            assert_eq!(item(&r, "ram").live_value, "DDR5 6000 MT/s · Dual-Channel");
            assert_eq!(item(&r, "ram").status, Optimal);
        }
    }

    #[test]
    fn same_channel_and_unknown_slots() {
        let dimms = parse_dimms(&raw_dimms(&[("A1", "BANK 0"), ("A2", "BANK 1")]));
        let r = audit(BiosInputs {
            dimms,
            ..Default::default()
        });
        assert_eq!(
            item(&r, "ram").live_value,
            "DDR5 6000 MT/s · Single-Channel"
        );
        assert_eq!(item(&r, "ram").status, Attention);
        let d = parse_dimms(&raw_dimms(&[("DIMM0", "BANK 0"), ("DIMM1", "BANK 1")])).unwrap();
        assert_eq!(d.channels, None);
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
            bar_state(allocated_bytes(base, base + threshold - 1)).0,
            Attention
        );
        assert_eq!(
            bar_state(allocated_bytes(base, base + threshold)).0,
            Optimal
        );
        assert_eq!(
            bar_state(Some(16u64 << 30)).1,
            "Enabled · 16 GB Large Memory Range"
        );
        assert_eq!(bar_state(allocated_bytes(base, base - 1)).1, "Unverified");
        assert_eq!(allocated_bytes(0, u64::MAX), Some(u64::MAX));
    }

    fn item<'a>(r: &'a BiosAuditReport, id: &str) -> &'a BiosSettingItem {
        r.live_items
            .iter()
            .chain(&r.manual_items)
            .find(|s| s.id == id)
            .unwrap()
    }
    #[test]
    fn amd_desktop() {
        let r = audit(BiosInputs {
            cpu: "AMD".into(),
            board: MotherboardInfo {
                product: Some("B850".into()),
                ..Default::default()
            },
            wifi: Some(true),
            wifi_up: Some(false),
            wired: true,
            integrated: Some(true),
            discrete: true,
            ..Default::default()
        });
        assert_eq!(r.live_items.len(), 13);
        assert_eq!(r.manual_items.len(), 5);
        for id in ["tsme", "mcr"] {
            assert!(!item(&r, id).is_live_verified)
        }
        assert_eq!(item(&r, "wifi").status, Attention);
        for id in ["wifi", "igpu"] {
            assert_eq!(item(&r, id).verdict, DisableIfUnused)
        }
    }
    #[test]
    fn intel_without_ht() {
        let r = audit(BiosInputs {
            cpu: "Intel Core Ultra".into(),
            cores: 24,
            threads: 24,
            ..Default::default()
        });
        assert_eq!(r.manual_items.len(), 3);
        assert!(r
            .manual_items
            .iter()
            .all(|s| s.id != "tsme" && s.id != "mcr"));
        assert_eq!(item(&r, "smt").status, Info);
    }
    #[test]
    fn laptop_routing() {
        let r = audit(BiosInputs {
            laptop: true,
            discrete: true,
            integrated: Some(true),
            wifi: Some(true),
            wifi_up: Some(true),
            wired: true,
            ..Default::default()
        });
        assert_eq!(item(&r, "igpu").verdict, KeepOn);
        assert_eq!(item(&r, "wifi").status, Info);
    }
    #[test]
    fn security() {
        let r = audit(BiosInputs {
            anti_cheat: true,
            iommu: Some(false),
            secure: Some(false),
            tpm: Some(false),
            ..Default::default()
        });
        for id in ["iommu", "secure", "tpm", "nx"] {
            assert_eq!(item(&r, id).verdict, KeepOn);
            if id != "nx" {
                assert_eq!(item(&r, id).status, Attention)
            }
        }
        assert!(!item(&r, "rebar").is_live_verified);
    }
    #[test]
    fn menu_paths() {
        for (raw, v, menu) in [
            ("ASUSTeK", "ASUS", "Ai Tweaker"),
            ("Micro-Star", "MSI", "OC"),
            ("Gigabyte", "Gigabyte", "Tweaker"),
            ("ASRock", "ASRock", "OC Tweaker"),
            ("OEM", "Generic", "Memory / OC"),
        ] {
            assert_eq!(vendor(raw), v);
            assert_eq!(path(v, "Intel", "ram"), format!("{v} › {menu} > XMP"));
        }
    }
}
