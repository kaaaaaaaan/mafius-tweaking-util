use mafius_core::audits::is_pcie_link_width_warning;
use mafius_core::tweaks::irq::{AttachedUsbDevice, IrqDevice, PeripheralKind};
use mafius_core::types::GpuInfo;
use std::collections::{HashMap, HashSet};

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy)]
struct DevPropKey {
    fmtid: Guid,
    pid: u32,
}

#[cfg(windows)]
const DEVPKEY_DEVICE_BUS_REPORTED_DEVICE_DESC: DevPropKey = DevPropKey {
    // {540B947E-8B40-45BC-A8A2-6A0B894CBDA2}, pid 4
    fmtid: Guid {
        data1: 0x540B_947E,
        data2: 0x8B40,
        data3: 0x45BC,
        data4: [0xA8, 0xA2, 0x6A, 0x0B, 0x89, 0x4C, 0xBD, 0xA2],
    },
    pid: 4,
};

#[cfg(windows)]
const DEVPKEY_DEVICE_BUS_NUMBER: DevPropKey = DevPropKey {
    // {A45C254E-DF1C-4EFD-8020-67D146A850E0}, pid 23
    fmtid: Guid {
        data1: 0xA45C_254E,
        data2: 0xDF1C,
        data3: 0x4EFD,
        data4: [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0],
    },
    pid: 23,
};

#[cfg(windows)]
const DEVPKEY_DEVICE_ADDRESS: DevPropKey = DevPropKey {
    // {A45C254E-DF1C-4EFD-8020-67D146A850E0}, pid 30
    fmtid: Guid {
        data1: 0xA45C_254E,
        data2: 0xDF1C,
        data3: 0x4EFD,
        data4: [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0],
    },
    pid: 30,
};

#[cfg(windows)]
const PCI_DEVICE_PROP_GUID: Guid = Guid {
    // {3AB22E31-8264-4B4E-9AF5-A8D2D8E33E62}
    data1: 0x3AB2_2E31,
    data2: 0x8264,
    data3: 0x4B4E,
    data4: [0x9A, 0xF5, 0xA8, 0xD2, 0xD8, 0xE3, 0x3E, 0x62],
};

#[cfg(windows)]
const DEVPKEY_PCI_DEVICE_CURRENT_LINK_SPEED: DevPropKey = DevPropKey {
    fmtid: PCI_DEVICE_PROP_GUID,
    pid: 9,
};

#[cfg(windows)]
const DEVPKEY_PCI_DEVICE_CURRENT_LINK_WIDTH: DevPropKey = DevPropKey {
    fmtid: PCI_DEVICE_PROP_GUID,
    pid: 10,
};

#[cfg(windows)]
const DEVPKEY_PCI_DEVICE_MAX_LINK_SPEED: DevPropKey = DevPropKey {
    fmtid: PCI_DEVICE_PROP_GUID,
    pid: 11,
};

#[cfg(windows)]
const DEVPKEY_PCI_DEVICE_MAX_LINK_WIDTH: DevPropKey = DevPropKey {
    fmtid: PCI_DEVICE_PROP_GUID,
    pid: 12,
};

#[cfg(windows)]
const DEVPKEY_PCI_DEVICE_INTERRUPT_SUPPORT: DevPropKey = DevPropKey {
    // {3AB22E31-8264-4B4E-9AF5-A8D2D8E33E62}, pid 14
    fmtid: PCI_DEVICE_PROP_GUID,
    pid: 14,
};

/// `InterruptSupport` flag bits: Msi = 0x2, MsiX = 0x4 (0x1 is line-based).
#[cfg(windows)]
const PCI_INTERRUPT_MSI_MASK: u32 = 0x6;

#[cfg(windows)]
const DEVPROP_TYPE_UINT32: u32 = 0x0000_0007;
#[cfg(windows)]
const DEVPROP_TYPE_STRING: u32 = 0x0000_0012;
#[cfg(windows)]
const CR_SUCCESS: u32 = 0;
#[cfg(windows)]
const CM_LOCATE_DEVNODE_NORMAL: u32 = 0;

#[cfg(windows)]
#[link(name = "cfgmgr32")]
extern "system" {
    fn CM_Locate_DevNodeW(
        pdn_dev_inst: *mut u32,
        p_device_id: *const u16,
        ul_flags: u32,
    ) -> u32;
    fn CM_Get_Parent(pdn_dev_inst: *mut u32, dn_dev_inst: u32, ul_flags: u32) -> u32;
    fn CM_Get_Device_IDW(
        dn_dev_inst: u32,
        buffer: *mut u16,
        buffer_len: u32,
        ul_flags: u32,
    ) -> u32;
    fn CM_Get_DevNode_PropertyW(
        dn_dev_inst: u32,
        property_key: *const DevPropKey,
        property_type: *mut u32,
        property_buffer: *mut u8,
        property_buffer_size: *mut u32,
        ul_flags: u32,
    ) -> u32;
}

#[cfg(windows)]
fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn clean_device_desc(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('@') || trimmed.contains("%;") {
        if let Some(pos) = trimmed.rfind(';') {
            let after = trimmed[pos + 1..].trim();
            if !after.is_empty() {
                return after.to_string();
            }
        }
    }
    trimmed.to_string()
}

#[cfg(windows)]
fn get_devnode_string_prop(dev_inst: u32, key: &DevPropKey) -> Option<String> {
    let mut prop_type: u32 = 0;
    let mut buf = [0u16; 256];
    let mut buf_size: u32 = (buf.len() * std::mem::size_of::<u16>()) as u32;

    let rc = unsafe {
        CM_Get_DevNode_PropertyW(
            dev_inst,
            key,
            &mut prop_type,
            buf.as_mut_ptr() as *mut u8,
            &mut buf_size,
            0,
        )
    };
    if rc != CR_SUCCESS || prop_type != DEVPROP_TYPE_STRING || buf_size < 2 {
        return None;
    }
    let u16_count = (buf_size as usize / 2).min(buf.len());
    let slice = &buf[..u16_count];
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    let s = String::from_utf16_lossy(&slice[..end]).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(windows)]
fn get_devnode_u32_prop(dev_inst: u32, key: &DevPropKey) -> Option<u32> {
    let mut prop_type: u32 = 0;
    let mut value: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;

    let rc = unsafe {
        CM_Get_DevNode_PropertyW(
            dev_inst,
            key,
            &mut prop_type,
            &mut value as *mut u32 as *mut u8,
            &mut size,
            0,
        )
    };
    if rc != CR_SUCCESS || prop_type != DEVPROP_TYPE_UINT32 || size < 4 {
        return None;
    }
    Some(value)
}

#[cfg(windows)]
fn get_devnode_id(dev_inst: u32, id_buf: &mut [u16; 512]) -> Option<String> {
    let rc = unsafe { CM_Get_Device_IDW(dev_inst, id_buf.as_mut_ptr(), id_buf.len() as u32, 0) };
    if rc != CR_SUCCESS {
        return None;
    }
    let end = id_buf.iter().position(|&c| c == 0).unwrap_or(id_buf.len());
    let s = String::from_utf16_lossy(&id_buf[..end]).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(windows)]
fn read_reg_friendly_or_desc(
    store: &mafius_core::store::WindowsSystemStore,
    instance_id: &str,
) -> Option<String> {
    use mafius_core::store::SystemStore;
    use mafius_core::types::{RegHive, RegValue};

    let enum_path = format!(r"SYSTEM\CurrentControlSet\Enum\{instance_id}");
    if let Ok(RegValue::String(s)) = store.read_reg(RegHive::Hklm, &enum_path, "FriendlyName") {
        let cleaned = clean_device_desc(&s);
        if !cleaned.is_empty() {
            return Some(cleaned);
        }
    }
    if let Ok(RegValue::String(s)) = store.read_reg(RegHive::Hklm, &enum_path, "DeviceDesc") {
        let cleaned = clean_device_desc(&s);
        if !cleaned.is_empty() {
            return Some(cleaned);
        }
    }
    None
}

#[cfg(windows)]
fn fallback_label_for_kind(kind: PeripheralKind) -> &'static str {
    match kind {
        PeripheralKind::Mouse => "USB Mouse",
        PeripheralKind::Keyboard => "USB Keyboard",
        PeripheralKind::Audio => "USB Audio",
        PeripheralKind::Usb => "USB Device",
    }
}

/// Fast native `cfgmgr32.dll` USB peripheral discovery (<15 ms, zero PowerShell spawn).
/// Enumerates live mice (`mouhid\Enum`), keyboards (`kbdhid\Enum`), and USB audio/headsets
/// (`usbaudio\Enum`, `usbaudio2\Enum`), walks `CM_Get_Parent` to the owning `PCI\...` xHCI
/// controller, prefers `DEVPKEY_Device_BusReportedDeviceDesc` along the USB/HID chain,
/// extracts `VID:PID`, and deduplicates multiple `MI_XX` interfaces under one clean entry.
#[cfg(windows)]
pub fn detect_attached_usb_peripherals() -> HashMap<String, Vec<AttachedUsbDevice>> {
    use mafius_core::store::{SystemStore, WindowsSystemStore};
    use mafius_core::tweaks::irq::{
        deduplicate_by_composite_parent, extract_mi_index, extract_vid_pid, is_generic_usb_name,
    };
    use mafius_core::types::{RegHive, RegValue};

    let store = WindowsSystemStore::new();
    let sources: &[(&str, PeripheralKind)] = &[
        (
            r"SYSTEM\CurrentControlSet\Services\mouhid\Enum",
            PeripheralKind::Mouse,
        ),
        (
            r"SYSTEM\CurrentControlSet\Services\kbdhid\Enum",
            PeripheralKind::Keyboard,
        ),
        (
            r"SYSTEM\CurrentControlSet\Services\usbaudio\Enum",
            PeripheralKind::Audio,
        ),
        (
            r"SYSTEM\CurrentControlSet\Services\usbaudio2\Enum",
            PeripheralKind::Audio,
        ),
    ];

    // Controller -> (parent USB composite instance ID, interface).
    let mut raw_map: HashMap<String, Vec<(Option<String>, AttachedUsbDevice)>> = HashMap::new();
    let mut id_buf = [0u16; 512];

    for &(enum_key, kind) in sources {
        let Ok(values) = store.list_values(RegHive::Hklm, enum_key) else {
            continue;
        };
        for (val_name, val) in values {
            if val_name.is_empty() || !val_name.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let RegValue::String(raw_id) = val else {
                continue;
            };
            let leaf_id = raw_id.trim();
            if leaf_id.is_empty() {
                continue;
            }

            let wide_id = to_wide_null(leaf_id);
            let mut dev_inst: u32 = 0;
            let locate_rc =
                unsafe { CM_Locate_DevNodeW(&mut dev_inst, wide_id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) };
            if locate_rc != CR_SUCCESS || dev_inst == 0 {
                continue;
            }

            let mut seen_nodes = HashSet::new();
            seen_nodes.insert(dev_inst);
            let mut found_pci: Option<String> = None;
            let mut vid_pid: Option<String> = extract_vid_pid(leaf_id);
            let mut mi_index: Option<u8> = extract_mi_index(leaf_id);
            let mut usb_mi_index: Option<u8> = None;
            let mut composite_parent: Option<String> = None;

            // Track best hardware name candidates (lower priority number = stronger match).
            // 0 = USB composite/parent BusReportedDeviceDesc (non-generic)
            // 1 = USB interface (MI_XX) BusReportedDeviceDesc (non-generic)
            // 2 = HID/leaf BusReportedDeviceDesc (non-generic)
            // 3 = Registry FriendlyName / DeviceDesc (non-generic)
            // 4 = Any non-empty cleaned string
            let mut best_name: Option<(u8, String)> = None;
            let consider = |best: &mut Option<(u8, String)>, prio: u8, candidate: String| {
                let cleaned = clean_device_desc(&candidate);
                if cleaned.is_empty() {
                    return;
                }
                let effective_prio = if is_generic_usb_name(&cleaned) {
                    4
                } else {
                    prio
                };
                match best {
                    None => *best = Some((effective_prio, cleaned)),
                    Some((cur_p, cur_s)) => {
                        if effective_prio < *cur_p
                            || (effective_prio == *cur_p && cleaned.len() > cur_s.len())
                        {
                            *best = Some((effective_prio, cleaned));
                        }
                    }
                }
            };

            let mut cur_inst = dev_inst;
            let mut cur_id_upper = leaf_id.to_ascii_uppercase();
            let mut hit_root_hub = false;

            for depth in 0..14 {
                if !hit_root_hub && !cur_id_upper.starts_with("PCI\\") {
                    if cur_id_upper.contains("ROOT_HUB") {
                        hit_root_hub = true;
                    } else {
                        if cur_id_upper.starts_with("USB\\VID_") {
                            // First USB ancestor without MI_xx is the composite device itself.
                            if composite_parent.is_none() && !cur_id_upper.contains("&MI_") {
                                composite_parent = Some(cur_id_upper.clone());
                            }
                            if let Some(vp) = extract_vid_pid(&cur_id_upper) {
                                vid_pid = Some(vp);
                            }
                            if usb_mi_index.is_none() {
                                if let Some(mi) = extract_mi_index(&cur_id_upper) {
                                    usb_mi_index = Some(mi);
                                }
                            }
                            if let Some(bus_desc) = get_devnode_string_prop(
                                cur_inst,
                                &DEVPKEY_DEVICE_BUS_REPORTED_DEVICE_DESC,
                            ) {
                                let prio = if cur_id_upper.contains("&MI_") { 1 } else { 0 };
                                consider(&mut best_name, prio, bus_desc);
                            }
                        } else if let Some(bus_desc) = get_devnode_string_prop(
                            cur_inst,
                            &DEVPKEY_DEVICE_BUS_REPORTED_DEVICE_DESC,
                        ) {
                            consider(&mut best_name, 2, bus_desc);
                        }

                        if depth <= 2 {
                            if let Some(reg_name) = read_reg_friendly_or_desc(&store, &cur_id_upper)
                            {
                                consider(&mut best_name, 3, reg_name);
                            }
                        }
                    }
                }

                let mut parent_inst: u32 = 0;
                let parent_rc = unsafe { CM_Get_Parent(&mut parent_inst, cur_inst, 0) };
                if parent_rc != CR_SUCCESS || parent_inst == 0 || !seen_nodes.insert(parent_inst) {
                    break;
                }

                let Some(parent_id) = get_devnode_id(parent_inst, &mut id_buf) else {
                    break;
                };
                let parent_upper = parent_id.to_ascii_uppercase();
                if parent_upper.starts_with("PCI\\") {
                    found_pci = Some(parent_upper);
                    break;
                }

                cur_inst = parent_inst;
                cur_id_upper = parent_upper;
            }

            if let Some(pci_key) = found_pci {
                let final_name = best_name
                    .and_then(|(prio, s)| {
                        if prio < 4 {
                            Some(s)
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| fallback_label_for_kind(kind).to_string());

                if usb_mi_index.is_some() {
                    mi_index = usb_mi_index;
                }
                let interface = AttachedUsbDevice {
                    kind,
                    name: final_name,
                    vid_pid,
                    mi_index,
                };
                raw_map
                    .entry(pci_key)
                    .or_default()
                    .push((composite_parent, interface));
            }
        }
    }

    let mut out = HashMap::with_capacity(raw_map.len());
    for (k, v) in raw_map {
        out.insert(k, deduplicate_by_composite_parent(v));
    }
    out
}

#[cfg(windows)]
fn infer_bus_type_from_parent_bridge(dev_inst: u32) -> Option<&'static str> {
    let mut id_buf = [0u16; 512];
    let mut cur = dev_inst;
    let mut seen = HashSet::new();
    seen.insert(cur);
    let mut bridge_depth = 0u32;

    for _ in 0..6 {
        let mut parent: u32 = 0;
        let rc = unsafe { CM_Get_Parent(&mut parent, cur, 0) };
        if rc != CR_SUCCESS || parent == 0 || !seen.insert(parent) {
            break;
        }
        let Some(pid) = get_devnode_id(parent, &mut id_buf) else {
            break;
        };
        let upper = pid.to_ascii_uppercase();
        if !upper.starts_with("PCI\\") {
            break;
        }
        bridge_depth += 1;

        // AMD Promontory / X670 / B650 / B850 / X870 / B550 chipset PCIe switches
        let chipset_bridges = [
            "VEN_1022&DEV_43F4",
            "VEN_1022&DEV_43F5",
            "VEN_1022&DEV_43F6",
            "VEN_1022&DEV_43C6",
            "VEN_1022&DEV_43C7",
            "VEN_1022&DEV_43C8",
            "VEN_1022&DEV_43EA",
            "VEN_1022&DEV_43B0",
            "VEN_1022&DEV_43B1",
            "VEN_1022&DEV_43B2",
        ];
        if chipset_bridges.iter().any(|p| upper.contains(p)) {
            return Some("CHIPSET");
        }
        cur = parent;
    }

    if bridge_depth >= 3 {
        Some("CHIPSET")
    } else if bridge_depth == 1 {
        Some("CPU DIRECT")
    } else {
        None
    }
}

pub use mafius_core::tweaks::irq::retain_present_irq_devices;

/// Enumerates all currently present (`DIGCF_PRESENT`) PCI PnP device instance IDs via
/// `SetupDiGetClassDevsW` + `CM_Get_DevNode_Status`, matching `bios_win.rs` so BIOS-disabled
/// or phantom controllers left in `HKLM\...\Enum\PCI` are strictly excluded.
#[cfg(windows)]
pub fn enumerate_present_pci_instance_ids() -> Option<HashSet<String>> {
    use std::mem::size_of;
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_DevNode_Status, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo,
        SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW, DIGCF_ALLCLASSES, DIGCF_PRESENT,
        HDEVINFO, SP_DEVINFO_DATA,
    };

    struct DevInfoGuard(HDEVINFO);
    impl Drop for DevInfoGuard {
        fn drop(&mut self) {
            unsafe {
                SetupDiDestroyDeviceInfoList(self.0);
            }
        }
    }

    let pci_wide = to_wide_null("PCI");
    let handle = unsafe {
        SetupDiGetClassDevsW(
            std::ptr::null(),
            pci_wide.as_ptr(),
            std::ptr::null_mut(),
            DIGCF_ALLCLASSES | DIGCF_PRESENT,
        )
    };
    if handle == -1isize {
        return None;
    }
    let set = DevInfoGuard(handle);
    let mut present = HashSet::new();
    let mut index: u32 = 0;

    loop {
        let mut info: SP_DEVINFO_DATA = unsafe { std::mem::zeroed() };
        info.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
        if unsafe { SetupDiEnumDeviceInfo(set.0, index, &mut info) } == 0 {
            break;
        }
        index = index.saturating_add(1);

        let (mut status, mut problem) = (0u32, 0u32);
        if unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, info.DevInst, 0) } != CR_SUCCESS
        {
            continue;
        }

        let mut required: u32 = 0;
        unsafe {
            SetupDiGetDeviceInstanceIdW(set.0, &info, std::ptr::null_mut(), 0, &mut required);
        }
        if !(1..=4096).contains(&required) {
            continue;
        }
        let mut buf = vec![0u16; required as usize];
        let ok = unsafe {
            SetupDiGetDeviceInstanceIdW(set.0, &info, buf.as_mut_ptr(), required, &mut required)
        };
        if ok == 0 {
            continue;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let id = String::from_utf16_lossy(&buf[..end])
            .trim()
            .to_ascii_uppercase();
        if !id.is_empty() {
            present.insert(id);
        }
    }

    Some(present)
}

/// Filters scanned PCI `IrqDevice` entries strictly to currently present (`DIGCF_PRESENT`)
/// hardware and enriches them with live `cfgmgr32.dll` PCI `B:D:F` location, MSI capability,
/// and parent-bridge topology classification for USB xHCI controllers.
#[cfg(windows)]
pub fn enrich_irq_devices(devices: &mut Vec<IrqDevice>) {
    use mafius_core::tweaks::irq::IrqCategory;

    if let Some(present_ids) = enumerate_present_pci_instance_ids() {
        retain_present_irq_devices(devices, &present_ids);
    }

    for dev in devices.iter_mut() {
        let wide_id = to_wide_null(&dev.instance_id);
        let mut dev_inst: u32 = 0;
        let rc =
            unsafe { CM_Locate_DevNodeW(&mut dev_inst, wide_id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) };
        if rc != CR_SUCCESS || dev_inst == 0 {
            continue;
        }

        // Keeps the registry-based fallback from the scan when the property is unavailable.
        if let Some(flags) =
            get_devnode_u32_prop(dev_inst, &DEVPKEY_PCI_DEVICE_INTERRUPT_SUPPORT)
        {
            dev.msi_supported = flags & PCI_INTERRUPT_MSI_MASK != 0;
        }

        if let (Some(bus), Some(addr)) = (
            get_devnode_u32_prop(dev_inst, &DEVPKEY_DEVICE_BUS_NUMBER),
            get_devnode_u32_prop(dev_inst, &DEVPKEY_DEVICE_ADDRESS),
        ) {
            let device = addr >> 16;
            let function = addr & 0xFFFF;
            dev.pci_location = Some(format!("{bus}:{device}:{function}"));
        }

        if dev.category == IrqCategory::UsbXhci && dev.controller_bus_type.is_none() {
            dev.controller_bus_type =
                infer_bus_type_from_parent_bridge(dev_inst).map(|s| s.to_string());
        }
    }
}

/// Queries live PCIe Link Speed (Gen) and Link Width (lanes) on display adapter devnodes
/// via `cfgmgr32.dll` (`{3AB22E31-8264-4B4E-9AF5-A8D2D8E33E62}` pids 9..12).
/// Flags `pcie_width_warning` ONLY on `CurrentLinkWidth < MaxLinkWidth` (never on idle Gen drop).
#[cfg(windows)]
pub fn enrich_gpus_pcie_link(gpus: &mut [GpuInfo]) {
    use mafius_core::store::{SystemStore, WindowsSystemStore};
    use mafius_core::types::{RegHive, RegValue};

    if gpus.is_empty() {
        return;
    }

    const DISPLAY_CLASS_GUID: &str = "{4d36e968-e325-11ce-bfc1-08002be10318}";
    let store = WindowsSystemStore::new();
    let pci_root = r"SYSTEM\CurrentControlSet\Enum\PCI";
    let Ok(hw_keys) = store.list_subkeys(RegHive::Hklm, pci_root) else {
        return;
    };

    struct LiveGpuLink {
        hw_upper: String,
        desc_lower: String,
        cur_speed: Option<u32>,
        max_speed: Option<u32>,
        cur_width: Option<u32>,
        max_width: Option<u32>,
    }

    let mut live_links = Vec::new();
    for hw in hw_keys {
        let hw_path = format!(r"{pci_root}\{hw}");
        let Ok(instances) = store.list_subkeys(RegHive::Hklm, &hw_path) else {
            continue;
        };
        for inst in instances {
            let inst_path = format!(r"{hw_path}\{inst}");
            let class_ok = match store.read_reg(RegHive::Hklm, &inst_path, "ClassGUID") {
                Ok(RegValue::String(s)) => s.trim().eq_ignore_ascii_case(DISPLAY_CLASS_GUID),
                _ => false,
            };
            if !class_ok {
                continue;
            }

            let instance_id = format!(r"PCI\{hw}\{inst}");
            let wide_id = to_wide_null(&instance_id);
            let mut dev_inst: u32 = 0;
            let rc = unsafe {
                CM_Locate_DevNodeW(&mut dev_inst, wide_id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL)
            };
            if rc != CR_SUCCESS || dev_inst == 0 {
                continue;
            }

            let cur_speed = get_devnode_u32_prop(dev_inst, &DEVPKEY_PCI_DEVICE_CURRENT_LINK_SPEED)
                .filter(|&v| v > 0 && v <= 8);
            let max_speed = get_devnode_u32_prop(dev_inst, &DEVPKEY_PCI_DEVICE_MAX_LINK_SPEED)
                .filter(|&v| v > 0 && v <= 8);
            let cur_width = get_devnode_u32_prop(dev_inst, &DEVPKEY_PCI_DEVICE_CURRENT_LINK_WIDTH)
                .filter(|&v| v > 0 && v <= 32);
            let max_width = get_devnode_u32_prop(dev_inst, &DEVPKEY_PCI_DEVICE_MAX_LINK_WIDTH)
                .filter(|&v| v > 0 && v <= 32);

            if cur_width.is_none() && max_width.is_none() && cur_speed.is_none() && max_speed.is_none()
            {
                continue;
            }

            let desc_lower = read_reg_friendly_or_desc(&store, &instance_id)
                .unwrap_or_default()
                .to_ascii_lowercase();
            live_links.push(LiveGpuLink {
                hw_upper: format!(r"PCI\{}", hw.to_ascii_uppercase()),
                desc_lower,
                cur_speed,
                max_speed,
                cur_width,
                max_width,
            });
        }
    }

    if live_links.is_empty() {
        return;
    }

    for gpu in gpus.iter_mut() {
        let pnp_upper = gpu
            .pnp_device_id
            .as_deref()
            .map(|s| s.trim().to_ascii_uppercase());
        let name_lower = gpu.name.trim().to_ascii_lowercase();

        let matched = live_links
            .iter()
            .find(|l| {
                pnp_upper
                    .as_deref()
                    .map(|p| l.hw_upper.starts_with(p) || p.starts_with(&l.hw_upper))
                    .unwrap_or(false)
            })
            .or_else(|| {
                live_links.iter().find(|l| {
                    !l.desc_lower.is_empty()
                        && (l.desc_lower == name_lower
                            || l.desc_lower.contains(&name_lower)
                            || name_lower.contains(&l.desc_lower))
                })
            });

        if let Some(link) = matched {
            gpu.pcie_current_speed = link.cur_speed;
            gpu.pcie_max_speed = link.max_speed;
            gpu.pcie_current_width = link.cur_width;
            gpu.pcie_max_width = link.max_width;
            gpu.pcie_width_warning = is_pcie_link_width_warning(link.cur_width, link.max_width);
        }
    }
}

/// Queries `DEVPKEY_Device_BusReportedDeviceDesc` for a live `DEVINST`.
#[cfg(windows)]
pub(crate) fn query_devnode_bus_reported_desc(dev_inst: u32) -> Option<String> {
    get_devnode_string_prop(dev_inst, &DEVPKEY_DEVICE_BUS_REPORTED_DEVICE_DESC)
        .map(|s| clean_device_desc(&s))
        .filter(|s| !s.is_empty())
}

/// Queries `(bus_number, pci_address)` for a live PCI `DEVINST`.
#[cfg(windows)]
pub(crate) fn query_devnode_pci_bus_addr(dev_inst: u32) -> (Option<u32>, Option<u32>) {
    (
        get_devnode_u32_prop(dev_inst, &DEVPKEY_DEVICE_BUS_NUMBER),
        get_devnode_u32_prop(dev_inst, &DEVPKEY_DEVICE_ADDRESS),
    )
}

/// Queries `(cur_speed, max_speed, cur_width, max_width)` directly on a live PCI GPU `DEVINST`.
#[cfg(windows)]
pub(crate) fn query_devnode_pcie_link(dev_inst: u32) -> Option<(u32, u32, u32, u32)> {
    let cur_speed = get_devnode_u32_prop(dev_inst, &DEVPKEY_PCI_DEVICE_CURRENT_LINK_SPEED)
        .filter(|&v| v > 0 && v <= 8)?;
    let max_speed = get_devnode_u32_prop(dev_inst, &DEVPKEY_PCI_DEVICE_MAX_LINK_SPEED)
        .filter(|&v| v > 0 && v <= 8)?;
    let cur_width = get_devnode_u32_prop(dev_inst, &DEVPKEY_PCI_DEVICE_CURRENT_LINK_WIDTH)
        .filter(|&v| v > 0 && v <= 32)?;
    let max_width = get_devnode_u32_prop(dev_inst, &DEVPKEY_PCI_DEVICE_MAX_LINK_WIDTH)
        .filter(|&v| v > 0 && v <= 32)?;
    Some((cur_speed, max_speed, cur_width, max_width))
}

#[cfg(not(windows))]
pub fn enrich_gpus_pcie_link(_gpus: &mut [GpuInfo]) {}

#[cfg(not(windows))]
pub fn detect_attached_usb_peripherals() -> HashMap<String, Vec<AttachedUsbDevice>> {
    HashMap::new()
}

#[cfg(not(windows))]
pub fn enrich_irq_devices(_devices: &mut Vec<IrqDevice>) {}

#[cfg(test)]
mod tests {
    use super::*;
    use mafius_core::tweaks::irq::{IrqAffinityMode, IrqCategory};

    fn fake_irq_dev(instance_id: &str, name: &str, category: IrqCategory) -> IrqDevice {
        IrqDevice {
            instance_id: instance_id.to_string(),
            hardware_id: "VEN_10EC&DEV_8125".to_string(),
            instance_subkey: "0000".to_string(),
            reg_base_path: format!(r"SYSTEM\CurrentControlSet\Enum\{instance_id}"),
            display_name: name.to_string(),
            category,
            service: "rt640x64".to_string(),
            class_name: "Net".to_string(),
            class_guid: "{4d36e972-e325-11ce-bfc1-08002be10318}".to_string(),
            msi_supported_raw: Some(1),
            msi_enabled: true,
            msi_supported: true,
            device_policy_raw: None,
            affinity_mode: IrqAffinityMode::Default,
            affinity_raw_bytes: None,
            affinity_mask: None,
            affinity_cpus: Vec::new(),
            attached_peripherals: Vec::new(),
            controller_bus_type: None,
            pci_location: None,
            vid_pid: None,
        }
    }

    #[test]
    fn retain_present_irq_devices_excludes_bios_disabled_phantom_wifi() {
        let mut devices = vec![
            fake_irq_dev(
                r"PCI\VEN_10DE&DEV_2702&SUBSYS_89341043&REV_A1\4&1111&0&0008",
                "NVIDIA GeForce RTX 4080 SUPER",
                IrqCategory::Gpu,
            ),
            fake_irq_dev(
                r"PCI\VEN_10EC&DEV_8125&SUBSYS_88E11043&REV_0C\01000000684CE00000",
                "Realtek PCIe 2.5GbE Family Controller",
                IrqCategory::Nic,
            ),
            fake_irq_dev(
                r"PCI\VEN_14C3&DEV_0616&SUBSYS_E0CD105B&REV_00\6&769BCDD&0&00580011",
                "MediaTek Wi-Fi 6E MT7922 (RZ616) 160MHz Wireless LAN Card",
                IrqCategory::Nic,
            ),
        ];

        let present: HashSet<String> = [
            r"PCI\VEN_10DE&DEV_2702&SUBSYS_89341043&REV_A1\4&1111&0&0008".to_string(),
            r"PCI\VEN_10EC&DEV_8125&SUBSYS_88E11043&REV_0C\01000000684CE00000".to_string(),
        ]
        .into_iter()
        .collect();

        retain_present_irq_devices(&mut devices, &present);

        assert_eq!(devices.len(), 2);
        assert!(devices.iter().all(|d| !d.display_name.contains("MediaTek")));
        assert!(devices.iter().any(|d| d.display_name.contains("Realtek")));
        assert!(devices.iter().any(|d| d.display_name.contains("NVIDIA")));
    }
}
