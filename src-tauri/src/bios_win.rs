//! Read-only Windows observations. Only reboot() launches shutdown.exe.
use mafius_core::{
    bios::{
        acpi_present, allocated_bytes, audit, classify_audio_devices, classify_bluetooth_devices,
        classify_display_devices, classify_wifi_devices, parse_dimms, parse_smbios_board_info,
        summarize_core_topology, BiosInputs, CpuTopologySummary, DisplayClassification,
        ObservedPnpDevice,
    },
    BiosAuditReport, RegHive, RegValue, SystemProfile, SystemStore, WindowsSystemStore,
};
use std::{
    collections::HashSet,
    mem::size_of,
    os::windows::process::CommandExt,
    process::{Command, Stdio},
};
use windows_sys::core::GUID;
use windows_sys::Win32::{
    Devices::DeviceAndDriverInstallation::*,
    Foundation::{GetLastError, ERROR_INSUFFICIENT_BUFFER, TBS_E_TPM_NOT_FOUND},
    System::{
        Power::GetSystemPowerStatus,
        SystemInformation::*,
        Threading::{IsProcessorFeaturePresent, CREATE_NO_WINDOW},
        TpmBaseServices::*,
    },
};

fn uefi() -> Result<bool, String> {
    let mut ty = FirmwareTypeUnknown;
    if unsafe { GetFirmwareType(&mut ty) } != 0 {
        if ty == FirmwareTypeUefi {
            return Ok(true);
        }
        if ty == FirmwareTypeBios {
            return Ok(false);
        }
    }
    Err("Windows could not verify firmware mode. Restart is unavailable.".into())
}

const ACPI_PROVIDER: u32 = u32::from_be_bytes(*b"ACPI");
const RSMB_PROVIDER: u32 = u32::from_be_bytes(*b"RSMB");
const _: () = assert!(ACPI_PROVIDER == 0x41435049);

fn read_firmware(query: impl Fn(*mut u8, u32) -> u32) -> Option<Vec<u8>> {
    let mut size = query(std::ptr::null_mut(), 0);
    for _ in 0..3 {
        if !(1..=16 * 1024 * 1024).contains(&size) {
            return None;
        }
        let mut buf = vec![0; size as usize];
        let written = query(buf.as_mut_ptr(), size);
        if written == 0 {
            return None;
        }
        if written <= size {
            buf.truncate(written as usize);
            return Some(buf);
        }
        size = written;
    }
    None
}

fn tpm(acpi: &[u8]) -> Option<bool> {
    if let Some(present) = acpi_present(acpi, *b"TPM2") {
        return Some(present);
    }
    unsafe {
        let mut info: TPM_DEVICE_INFO = std::mem::zeroed();
        let result = Tbsi_GetDeviceInfo(
            size_of::<TPM_DEVICE_INFO>() as u32,
            (&mut info as *mut TPM_DEVICE_INFO).cast(),
        );
        if result == 0 {
            Some(info.tpmVersion == TPM_VERSION_20)
        } else if result == TBS_E_TPM_NOT_FOUND as u32 {
            Some(false)
        } else {
            None
        }
    }
}

struct DevInfoSet(HDEVINFO);
impl Drop for DevInfoSet {
    fn drop(&mut self) {
        unsafe {
            SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}

fn read_dev_registry_bytes(
    set: HDEVINFO,
    info: &SP_DEVINFO_DATA,
    prop: SETUP_DI_REGISTRY_PROPERTY,
) -> Option<Vec<u8>> {
    let mut reg_type: u32 = 0;
    let mut required: u32 = 0;
    unsafe {
        SetupDiGetDeviceRegistryPropertyW(
            set,
            info,
            prop,
            &mut reg_type,
            std::ptr::null_mut(),
            0,
            &mut required,
        );
    }
    if !(1..=65536).contains(&required) {
        return None;
    }
    let mut buf = vec![0u8; required as usize];
    let ok = unsafe {
        SetupDiGetDeviceRegistryPropertyW(
            set,
            info,
            prop,
            &mut reg_type,
            buf.as_mut_ptr(),
            required,
            &mut required,
        )
    };
    if ok == 0 {
        return None;
    }
    buf.truncate((required as usize).min(buf.len()));
    Some(buf)
}

fn read_dev_string(
    set: HDEVINFO,
    info: &SP_DEVINFO_DATA,
    prop: SETUP_DI_REGISTRY_PROPERTY,
) -> String {
    let Some(bytes) = read_dev_registry_bytes(set, info, prop) else {
        return String::new();
    };
    let u16s: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let end = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
    String::from_utf16_lossy(&u16s[..end]).trim().to_string()
}

fn read_dev_multi_sz(
    set: HDEVINFO,
    info: &SP_DEVINFO_DATA,
    prop: SETUP_DI_REGISTRY_PROPERTY,
) -> Vec<String> {
    let Some(bytes) = read_dev_registry_bytes(set, info, prop) else {
        return Vec::new();
    };
    let u16s: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    u16s.split(|&c| c == 0)
        .take_while(|part| !part.is_empty())
        .map(|part| String::from_utf16_lossy(part).trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty())
        .collect()
}

fn read_dev_u32(
    set: HDEVINFO,
    info: &SP_DEVINFO_DATA,
    prop: SETUP_DI_REGISTRY_PROPERTY,
) -> Option<u32> {
    let bytes = read_dev_registry_bytes(set, info, prop)?;
    let arr: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
    Some(u32::from_le_bytes(arr))
}

fn read_dev_instance_id(set: HDEVINFO, info: &SP_DEVINFO_DATA) -> Option<String> {
    let mut required: u32 = 0;
    unsafe {
        SetupDiGetDeviceInstanceIdW(set, info, std::ptr::null_mut(), 0, &mut required);
    }
    if !(1..=4096).contains(&required) {
        return None;
    }
    let mut buf = vec![0u16; required as usize];
    let ok = unsafe {
        SetupDiGetDeviceInstanceIdW(set, info, buf.as_mut_ptr(), required, &mut required)
    };
    if ok == 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..end]).trim().to_ascii_uppercase();
    (!s.is_empty()).then_some(s)
}

/// Enumerates present (`DIGCF_PRESENT`) PnP devices with live `CM_Get_DevNode_Status`
/// flags and problem codes (`CM_PROB_DISABLED == 22`), hardware/compatible IDs, and PCI B:D.
fn enumerate_present_devices(
    class_guid: Option<&GUID>,
    enumerator: Option<&str>,
) -> Option<Vec<(ObservedPnpDevice, u32)>> {
    let enum_wide: Option<Vec<u16>> =
        enumerator.map(|e| e.encode_utf16().chain(std::iter::once(0)).collect());
    let flags = if class_guid.is_some() {
        DIGCF_PRESENT
    } else {
        DIGCF_ALLCLASSES | DIGCF_PRESENT
    };
    let handle = unsafe {
        SetupDiGetClassDevsW(
            class_guid.map_or(std::ptr::null(), |g| g as *const GUID),
            enum_wide
                .as_ref()
                .map_or(std::ptr::null(), |v| v.as_ptr()),
            std::ptr::null_mut(),
            flags,
        )
    };
    if handle == -1isize {
        return None;
    }
    let set = DevInfoSet(handle);
    let mut out = Vec::new();
    let mut index: u32 = 0;

    loop {
        let mut info: SP_DEVINFO_DATA = unsafe { std::mem::zeroed() };
        info.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
        if unsafe { SetupDiEnumDeviceInfo(set.0, index, &mut info) } == 0 {
            break;
        }
        index = index.saturating_add(1);

        let (mut status, mut problem) = (0u32, 0u32);
        if unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, info.DevInst, 0) }
            != CR_SUCCESS
        {
            continue;
        }
        let Some(instance_id) = read_dev_instance_id(set.0, &info) else {
            continue;
        };

        let mut bus_number = read_dev_u32(set.0, &info, SPDRP_BUSNUMBER);
        let mut pci_address = read_dev_u32(set.0, &info, SPDRP_ADDRESS);
        if bus_number.is_none() || pci_address.is_none() {
            let (cm_bus, cm_addr) = crate::irq_win::query_devnode_pci_bus_addr(info.DevInst);
            bus_number = bus_number.or(cm_bus);
            pci_address = pci_address.or(cm_addr);
        }

        let dev = ObservedPnpDevice {
            instance_id,
            hardware_ids: read_dev_multi_sz(set.0, &info, SPDRP_HARDWAREID),
            compatible_ids: read_dev_multi_sz(set.0, &info, SPDRP_COMPATIBLEIDS),
            description: read_dev_string(set.0, &info, SPDRP_DEVICEDESC),
            friendly_name: read_dev_string(set.0, &info, SPDRP_FRIENDLYNAME),
            bus_reported_desc: crate::irq_win::query_devnode_bus_reported_desc(info.DevInst)
                .unwrap_or_default(),
            enumerator: read_dev_string(set.0, &info, SPDRP_ENUMERATOR_NAME),
            service: read_dev_string(set.0, &info, SPDRP_SERVICE),
            bus_number,
            pci_address,
            devnode_status: status,
            problem_code: problem,
        };
        out.push((dev, info.DevInst));
    }

    Some(out)
}

/// Queries `GetLogicalProcessorInformationEx(RelationProcessorCore)` to classify
/// P-core vs E-core efficiency classes and exact per-core SMT/HT thread counts.
fn query_cpu_core_topology() -> Option<CpuTopologySummary> {
    const _: () = assert!(
        std::mem::align_of::<u64>()
            >= std::mem::align_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>()
    );

    let mut byte_len: u32 = 0;
    let mut raw: Option<(Vec<u64>, usize)> = None;
    for _ in 0..3 {
        let ok = unsafe {
            GetLogicalProcessorInformationEx(
                RelationProcessorCore,
                std::ptr::null_mut(),
                &mut byte_len,
            )
        };
        if ok != 0 {
            return None;
        }
        if unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER || byte_len == 0 {
            return None;
        }
        let words = (byte_len as usize).saturating_add(7) / 8;
        let mut buf = vec![0u64; words];
        let mut actual = (buf.len() * size_of::<u64>()) as u32;
        let ok2 = unsafe {
            GetLogicalProcessorInformationEx(
                RelationProcessorCore,
                buf.as_mut_ptr() as *mut SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
                &mut actual,
            )
        };
        if ok2 != 0 && actual > 0 {
            let clamped = (actual as usize).min(buf.len() * size_of::<u64>());
            raw = Some((buf, clamped));
            break;
        }
        if unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
            return None;
        }
        byte_len = actual;
    }

    let (buf, total_bytes) = raw?;
    let base = buf.as_ptr() as *const u8;
    let header_min = size_of::<u32>() * 2;
    let union_offset = std::mem::offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous);
    let group_mask_offset = std::mem::offset_of!(PROCESSOR_RELATIONSHIP, GroupMask);
    let ga_size = size_of::<GROUP_AFFINITY>();

    let mut cores: Vec<(u32, u8)> = Vec::new();
    let mut offset = 0usize;
    while offset.saturating_add(header_min) <= total_bytes {
        let rec_ptr =
            unsafe { base.add(offset) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX };
        let rel = unsafe { std::ptr::read_unaligned(std::ptr::addr_of!((*rec_ptr).Relationship)) };
        let size =
            unsafe { std::ptr::read_unaligned(std::ptr::addr_of!((*rec_ptr).Size)) } as usize;
        if size == 0 || offset.saturating_add(size) > total_bytes {
            break;
        }
        if rel == RelationProcessorCore && size >= union_offset.saturating_add(group_mask_offset) {
            let proc_ptr =
                unsafe { base.add(offset + union_offset) as *const PROCESSOR_RELATIONSHIP };
            let eff_class =
                unsafe { std::ptr::read_unaligned(std::ptr::addr_of!((*proc_ptr).EfficiencyClass)) };
            let group_count =
                unsafe { std::ptr::read_unaligned(std::ptr::addr_of!((*proc_ptr).GroupCount)) }
                    as usize;
            let masks_start = union_offset.saturating_add(group_mask_offset);
            let max_groups = size.saturating_sub(masks_start) / ga_size;
            let safe_groups = group_count.min(max_groups);
            let mut threads_on_core = 0u32;
            for g in 0..safe_groups {
                let ga_ptr =
                    unsafe { base.add(offset + masks_start + g * ga_size) as *const GROUP_AFFINITY };
                let ga = unsafe { std::ptr::read_unaligned(ga_ptr) };
                threads_on_core = threads_on_core.saturating_add(ga.Mask.count_ones());
            }
            if threads_on_core > 0 {
                cores.push((threads_on_core, eff_class));
            }
        }
        offset = offset.saturating_add(size);
    }

    summarize_core_topology(&cores)
}

struct LogConf(usize);
impl Drop for LogConf {
    fn drop(&mut self) {
        unsafe {
            CM_Free_Log_Conf_Handle(self.0);
        }
    }
}
struct Resource(usize);
impl Drop for Resource {
    fn drop(&mut self) {
        unsafe {
            CM_Free_Res_Des_Handle(self.0);
        }
    }
}

// cfgmgr32.h packs both descriptors at one-byte alignment. The allocated
// interval follows Count and Type and precedes Flags and Reserved.
const _: () = {
    assert!(size_of::<MEM_DES>() == 32);
    assert!(size_of::<MEM_LARGE_DES>() == 32);
    assert!(std::mem::offset_of!(MEM_DES, MD_Alloc_Base) == 8);
    assert!(std::mem::offset_of!(MEM_DES, MD_Alloc_End) == 16);
    assert!(std::mem::offset_of!(MEM_LARGE_DES, MLD_Alloc_Base) == 8);
    assert!(std::mem::offset_of!(MEM_LARGE_DES, MLD_Alloc_End) == 16);
};

fn range_size(resource: &Resource, kind: u32) -> Option<u64> {
    // DevicePrivate (0x8001) would otherwise alias Mem after masking.
    if kind == ResType_DevicePrivate {
        return None;
    }
    let ty = kind & 0x0000_001f;
    if ty != ResType_Mem && ty != ResType_MemLarge {
        return None;
    }
    unsafe {
        let mut len = 0;
        if CM_Get_Res_Des_Data_Size(&mut len, resource.0, 0) != CR_SUCCESS
            || !(32..=65536).contains(&len)
        {
            return None;
        }
        let mut bytes = vec![0u8; len as usize];
        if CM_Get_Res_Des_Data(resource.0, bytes.as_mut_ptr().cast(), len, 0) != CR_SUCCESS {
            return None;
        }
        // Both packed headers fit the checked buffer. Ignore trailing ranges.
        if ty == ResType_MemLarge {
            let d = bytes.as_ptr().cast::<MEM_LARGE_DES>().read_unaligned();
            allocated_bytes(d.MLD_Alloc_Base, d.MLD_Alloc_End)
        } else {
            let d = bytes.as_ptr().cast::<MEM_DES>().read_unaligned();
            allocated_bytes(d.MD_Alloc_Base, d.MD_Alloc_End)
        }
    }
}

fn largest_bar(node: u32) -> Option<u64> {
    unsafe {
        let mut handle = 0;
        if CM_Get_First_Log_Conf(&mut handle, node, ALLOC_LOG_CONF) != CR_SUCCESS {
            return None;
        }
        let conf = LogConf(handle);
        let mut prev: Option<Resource> = None;
        let mut largest = None;
        loop {
            let (mut next, mut kind) = (0, 0);
            let current = prev.as_ref().map_or(conf.0, |r| r.0);
            if CM_Get_Next_Res_Des(&mut next, current, ResType_All, &mut kind, 0) != CR_SUCCESS {
                break;
            }
            let resource = Resource(next);
            largest = largest.max(range_size(&resource, kind));
            prev = Some(resource);
        }
        largest
    }
}

fn system_command(exe: &str) -> Option<Command> {
    let mut buf = [0u16; 512];
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    let mut cmd = Command::new(format!(
        r"{}\{}",
        String::from_utf16(&buf[..len]).ok()?,
        exe
    ));
    cmd.creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Some(cmd)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PropertyKey {
    fmtid: GUID,
    pid: u32,
}

const IID_ISHELLITEM2: GUID = GUID {
    data1: 0x7E9F_B0D3,
    data2: 0x919F,
    data3: 0x4307,
    data4: [0xAB, 0x2E, 0x9B, 0x18, 0x60, 0x31, 0x0C, 0x93],
};

const COINIT_APARTMENTTHREADED: u32 = 0x2;
const COINIT_DISABLE_OLE1DDE: u32 = 0x4;
const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const RPC_E_CHANGED_MODE: i32 = 0x8001_0106u32 as i32;

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(pv_reserved: *mut core::ffi::c_void, dw_co_init: u32) -> i32;
    fn CoUninitialize();
}

#[link(name = "propsys")]
extern "system" {
    fn PSGetPropertyKeyFromName(psz_name: *const u16, ppropkey: *mut PropertyKey) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn SHCreateItemFromParsingName(
        psz_path: *const u16,
        pbc: *mut core::ffi::c_void,
        riid: *const GUID,
        ppv: *mut *mut core::ffi::c_void,
    ) -> i32;
}

struct ComGuard(bool);
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// Instant (~1 ms), pure user-mode BitLocker protection check on `C:\` via the Windows
/// Shell Property `System.Volume.BitLockerProtection` (`SHCreateItemFromParsingName` +
/// `PSGetPropertyKeyFromName` + `IShellItem2::GetInt32`). Spawns zero subprocesses.
///
/// Called lazily only when the user clicks `Reboot to BIOS`.
pub fn query_bitlocker_status() -> Option<bool> {
    let hr_init = unsafe {
        CoInitializeEx(
            std::ptr::null_mut(),
            COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
        )
    };
    let needs_uninit = hr_init == S_OK || hr_init == S_FALSE;
    if !needs_uninit && hr_init != RPC_E_CHANGED_MODE {
        return None;
    }
    let _com = ComGuard(needs_uninit);

    let prop_name: Vec<u16> = "System.Volume.BitLockerProtection"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut pkey = PropertyKey {
        fmtid: GUID {
            data1: 0,
            data2: 0,
            data3: 0,
            data4: [0; 8],
        },
        pid: 0,
    };
    if unsafe { PSGetPropertyKeyFromName(prop_name.as_ptr(), &mut pkey) } < 0 {
        return None;
    }

    let sys_drive = std::env::var("SystemDrive")
        .ok()
        .map(|s| s.trim().trim_end_matches(['\\', '/']).to_string())
        .filter(|s| s.len() == 2 && s.as_bytes()[0].is_ascii_alphabetic() && s.as_bytes()[1] == b':')
        .unwrap_or_else(|| "C:".to_string());
    let drive_root = format!(r"{sys_drive}\");
    let drive_path: Vec<u16> = drive_root
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut item: *mut core::ffi::c_void = std::ptr::null_mut();
    let hr_item = unsafe {
        SHCreateItemFromParsingName(
            drive_path.as_ptr(),
            std::ptr::null_mut(),
            &IID_ISHELLITEM2,
            &mut item,
        )
    };
    if hr_item < 0 || item.is_null() {
        return None;
    }

    let protection_code = unsafe {
        let vtbl = *(item as *const *const *const core::ffi::c_void);
        let release: unsafe extern "system" fn(*mut core::ffi::c_void) -> u32 =
            std::mem::transmute(*vtbl.add(2));
        let get_int32: unsafe extern "system" fn(
            *mut core::ffi::c_void,
            *const PropertyKey,
            *mut i32,
        ) -> i32 = std::mem::transmute(*vtbl.add(16));
        let get_uint32: unsafe extern "system" fn(
            *mut core::ffi::c_void,
            *const PropertyKey,
            *mut u32,
        ) -> i32 = std::mem::transmute(*vtbl.add(18));

        let mut val_i32: i32 = 0;
        let result = if get_int32(item, &pkey, &mut val_i32) >= 0 {
            Some(val_i32)
        } else {
            let mut val_u32: u32 = 0;
            if get_uint32(item, &pkey, &mut val_u32) >= 0 {
                Some(val_u32 as i32)
            } else {
                None
            }
        };
        let _ = release(item);
        result
    }?;

    // Windows System.Volume.BitLockerProtection enum:
    // 1 = On, 2 = Off (unencrypted), 3 = Encrypting, 4 = Decrypting, 5 = Suspended, 6 = Locked.
    match protection_code {
        1 | 3 | 4 | 5 | 6 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

pub fn collect() -> Result<BiosAuditReport, String> {
    collect_with_profile(None)
}

pub fn collect_with_profile(cached: Option<SystemProfile>) -> Result<BiosAuditReport, String> {
    let uefi = uefi()?;

    let (
        hw,
        (acpi, rsmb, secure, battery_laptop, cpu_topology),
        (pci_present, display_enum),
        (net_enum, bluetooth_enum),
        (media_enum, usb_enum),
    ) = std::thread::scope(|s| {
        let h_hw = s.spawn(|| match cached {
            Some(p) => crate::scanner::BiosHardwareSnapshot {
                cpu: p.cpu,
                gpus: p.gpus,
                memory: p.memory,
                motherboard: p.motherboard,
                active_nics: p.active_nics,
                anti_cheats: p.anti_cheats,
            },
            None => crate::scanner::scan_bios_hardware_snapshot(),
        });

        let h_fw = s.spawn(|| {
            let acpi = read_firmware(|ptr, len| unsafe {
                EnumSystemFirmwareTables(ACPI_PROVIDER, ptr, len)
            })
            .unwrap_or_default();
            let rsmb = read_firmware(|ptr, len| unsafe {
                GetSystemFirmwareTable(RSMB_PROVIDER, 0, ptr, len)
            });
            let secure = match WindowsSystemStore::new().read_reg(
                RegHive::Hklm,
                r"SYSTEM\CurrentControlSet\Control\SecureBoot\State",
                "UEFISecureBootEnabled",
            ) {
                Ok(RegValue::Dword(v)) if v <= 1 => Some(v == 1),
                _ => None,
            };
            let mut power = unsafe { std::mem::zeroed() };
            let battery_laptop = unsafe { GetSystemPowerStatus(&mut power) } != 0
                && !matches!(power.BatteryFlag, 128 | 255);
            let cpu_topology = query_cpu_core_topology();
            (acpi, rsmb, secure, battery_laptop, cpu_topology)
        });

        let h_pci_disp = s.spawn(|| {
            let pci = enumerate_present_devices(None, Some("PCI"));
            let disp = enumerate_present_devices(Some(&GUID_DEVCLASS_DISPLAY), None);
            (pci, disp)
        });

        let h_net_bt = s.spawn(|| {
            let net = enumerate_present_devices(Some(&GUID_DEVCLASS_NET), None);
            let bt = enumerate_present_devices(Some(&GUID_DEVCLASS_BLUETOOTH), None);
            (net, bt)
        });

        let h_media_usb = s.spawn(|| {
            let media = enumerate_present_devices(Some(&GUID_DEVCLASS_MEDIA), None);
            let usb = enumerate_present_devices(Some(&GUID_DEVCLASS_USB), None);
            (media, usb)
        });

        (
            h_hw.join().map_err(|_| "BIOS hardware snapshot thread panicked.".to_string()),
            h_fw.join().unwrap_or_else(|_| (Vec::new(), None, None, false, None)),
            h_pci_disp.join().unwrap_or_default(),
            h_net_bt.join().unwrap_or_default(),
            h_media_usb.join().unwrap_or_default(),
        )
    });
    let hw = hw?;

    let mut board = hw.motherboard;
    let laptop = hw.memory.is_mobile_platform || battery_laptop;

    let dimms = rsmb.as_deref().and_then(parse_dimms);
    if let Some(raw_rsmb) = rsmb.as_deref() {
        let (smbios_mfg, smbios_prod) = parse_smbios_board_info(raw_rsmb);
        if board.manufacturer.is_none() {
            board.manufacturer = smbios_mfg;
        }
        if board.product.is_none() {
            board.product = smbios_prod;
        }
    }

    let cpu_lower = hw.cpu.name.to_ascii_lowercase();
    let iommu = if cpu_lower.contains("amd")
        || cpu_lower.contains("ryzen")
        || cpu_lower.contains("epyc")
        || cpu_lower.contains("threadripper")
        || cpu_lower.contains("athlon")
    {
        acpi_present(&acpi, *b"IVRS")
    } else if cpu_lower.contains("intel")
        || cpu_lower.contains("core")
        || cpu_lower.contains("xeon")
        || cpu_lower.contains("pentium")
        || cpu_lower.contains("celeron")
    {
        acpi_present(&acpi, *b"DMAR")
    } else {
        acpi_present(&acpi, *b"IVRS").or_else(|| acpi_present(&acpi, *b"DMAR"))
    };

    // 1. Display adapters (GUID_DEVCLASS_DISPLAY) — primary discrete GPU + 3-state iGPU.
    let mut display_cls = DisplayClassification::default();
    let mut integrated = None;
    let mut max_bar_bytes = None;
    let mut link = None;
    if let Some(mut disp_entries) = display_enum {
        // Order to align with scanner's discrete-first GPU preference when multiple dGPUs exist.
        disp_entries.sort_by_key(|(dev, _)| {
            let id = dev.instance_id.to_ascii_uppercase();
            hw.gpus
                .iter()
                .position(|g| {
                    g.pnp_device_id
                        .as_ref()
                        .is_some_and(|s| !s.is_empty() && id.starts_with(&s.to_ascii_uppercase()))
                })
                .unwrap_or(usize::MAX)
        });
        let disp_devs: Vec<ObservedPnpDevice> =
            disp_entries.iter().map(|(d, _)| d.clone()).collect();
        display_cls = classify_display_devices(&disp_devs, &hw.cpu.name);
        integrated = Some(display_cls.igpu_state);

        if let Some(primary_idx) = display_cls.primary_discrete_index {
            let (ref primary_dev, primary_node) = disp_entries[primary_idx];
            max_bar_bytes = largest_bar(primary_node);
            link = crate::irq_win::query_devnode_pcie_link(primary_node).or_else(|| {
                let id = primary_dev.instance_id.to_ascii_uppercase();
                hw.gpus
                    .iter()
                    .find(|g| {
                        g.pnp_device_id.as_ref().is_some_and(|s| {
                            !s.is_empty() && id.starts_with(&s.to_ascii_uppercase())
                        })
                    })
                    .and_then(|g| {
                        g.pcie_current_speed
                            .zip(g.pcie_max_speed)
                            .zip(g.pcie_current_width.zip(g.pcie_max_width))
                            .map(|((a, b), (c, d))| (a, b, c, d))
                    })
            });
        }
    }

    // 2. Onboard Wi-Fi (GUID_DEVCLASS_NET + PCI CC_0280 / CC_0200) cross-referenced with active_nics.
    let (wifi, wired) = if net_enum.is_some() || pci_present.is_some() {
        let mut combined: Vec<ObservedPnpDevice> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        if let Some(net_list) = net_enum {
            for (d, _) in net_list {
                if seen.insert(d.instance_id.clone()) {
                    combined.push(d);
                }
            }
        }
        if let Some(ref pci_list) = pci_present {
            for (d, _) in pci_list {
                let is_net_pci = d.compatible_ids.iter().any(|c| {
                    c.contains("CC_0280") || c.contains("CC_0200")
                }) || d.hardware_ids.iter().any(|h| {
                    h.contains("CC_0280") || h.contains("CC_0200")
                });
                if is_net_pci && seen.insert(d.instance_id.clone()) {
                    combined.push(d.clone());
                }
            }
        }
        let (wifi_state, wired_up) = classify_wifi_devices(&combined, &hw.active_nics);
        (Some(wifi_state), wired_up)
    } else {
        (None, false)
    };

    // 3. Onboard Bluetooth radios (GUID_DEVCLASS_BLUETOOTH, excluding paired BTHENUM/BTHLE children).
    let bluetooth = bluetooth_enum.map(|list| {
        let devs: Vec<ObservedPnpDevice> = list.into_iter().map(|(d, _)| d).collect();
        classify_bluetooth_devices(&devs)
    });

    // 4. Onboard HD Audio (PCI CC_0403/CC_0401 chipset HDA + MEDIA HDAUDIO/USB ALC4080 + USB fallback).
    let audio = if pci_present.is_some() || media_enum.is_some() {
        let pci_audio: Vec<ObservedPnpDevice> = pci_present
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(|(d, _)| d)
            .filter(|d| {
                d.compatible_ids
                    .iter()
                    .any(|c| c.contains("CC_0403") || c.contains("CC_0401"))
                    || d.hardware_ids
                        .iter()
                        .any(|h| h.contains("CC_0403") || h.contains("CC_0401"))
            })
            .cloned()
            .collect();
        let media_devs: Vec<ObservedPnpDevice> = media_enum
            .unwrap_or_default()
            .into_iter()
            .map(|(d, _)| d)
            .collect();
        let usb_devs: Vec<ObservedPnpDevice> = usb_enum
            .unwrap_or_default()
            .into_iter()
            .map(|(d, _)| d)
            .collect();
        Some(classify_audio_devices(
            &pci_audio,
            &media_devs,
            &usb_devs,
            &display_cls,
        ))
    } else {
        None
    };

    let inputs = BiosInputs {
        dimms,
        board,
        memory: hw.memory,
        cores: hw.cpu.physical_cores,
        threads: hw.cpu.logical_threads,
        cpu_topology,
        cpu: hw.cpu.name,
        uefi,
        laptop,
        // BitLocker is intentionally excluded from the initial BIOS audit critical path
        // and queried lazily in ~1 ms via native Shell Property only on "Reboot to BIOS".
        bitlocker: None,
        max_bar_bytes,
        link,
        wifi,
        wired,
        bluetooth,
        integrated,
        discrete: display_cls.has_discrete,
        audio,
        virtualization: unsafe { IsProcessorFeaturePresent(21) != 0 },
        iommu,
        secure,
        tpm: tpm(&acpi),
        anti_cheat: hw
            .anti_cheats
            .iter()
            .any(|a| matches!(a.id.as_str(), "vanguard" | "eac" | "faceit")),
    };

    Ok(audit(inputs))
}

pub fn reboot() -> Result<(), String> {
    if !uefi()? {
        return Err("Legacy/CSM boot detected. Restart to firmware requires UEFI.".into());
    }
    let status = system_command("shutdown.exe")
        .ok_or("Cannot locate Windows system directory")?
        .args(["/r", "/fw", "/t", "0"])
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "Firmware restart failed ({status}). Check administrator rights and firmware support."
        ))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Standalone read-only live Windows hardware smoke test (never invokes reboot).
    #[test]
    #[ignore]
    fn live_windows_smoke_audit() {
        let report = collect().expect("live BIOS audit should succeed on Windows");
        println!(
            "=== LIVE BIOS AUDIT ===\nBoard: {} | {} | BIOS {} | Search: {:?}\nCPU Vendor: {} | UEFI: {} | Laptop: {} | BitLocker: {:?}",
            report.motherboard_vendor,
            report.motherboard_model,
            report.bios_version,
            report.bios_search_hint,
            report.cpu_vendor,
            report.is_uefi,
            report.is_laptop,
            report.bitlocker_active_on_os
        );
        println!("\n--- LIVE ITEMS ({}) ---", report.live_items.len());
        for item in &report.live_items {
            println!(
                "  [{:?}] {:<6} | {:<36} | {:<18} | {} | path: {}",
                item.status,
                item.id,
                item.name,
                item.verdict_label,
                item.live_value,
                item.bios_path
            );
        }
        println!("\n--- MANUAL ITEMS ({}) ---", report.manual_items.len());
        for item in &report.manual_items {
            println!(
                "  [{:?}] {:<12} | {:<42} | {:<10} | path: {}",
                item.status, item.id, item.name, item.verdict_label, item.bios_path
            );
        }

        assert_eq!(report.live_items.len(), 13);
        for id in ["ram", "rebar", "iommu"] {
            let row = report
                .live_items
                .iter()
                .find(|r| r.id == id)
                .unwrap_or_else(|| panic!("missing live item {id}"));
            assert_ne!(
                row.live_value, "Unverified",
                "live item `{id}` must not be Unverified on real hardware"
            );
            assert!(
                row.is_live_verified,
                "live item `{id}` must have is_live_verified = true"
            );
        }
    }
}
