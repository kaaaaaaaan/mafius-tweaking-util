//! Read-only Windows observations. Only reboot() launches shutdown.exe.
use mafius_core::{
    bios::{acpi_present, allocated_bytes, audit, parse_dimms, BiosInputs},
    BiosAuditReport, RegHive, RegValue, SystemStore, WindowsSystemStore,
};
use std::{
    mem::size_of,
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Devices::DeviceAndDriverInstallation::*,
    Foundation::TBS_E_TPM_NOT_FOUND,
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

// Present class instances supply real PnP IDs, unlike historical driver class keys.
fn started(class: &str) -> Option<Vec<(String, u32)>> {
    let filter: Vec<_> = class.encode_utf16().chain([0]).collect();
    let flags = CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT;
    let mut len = 0;
    let mut devices = vec![];
    unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut len, filter.as_ptr(), flags) != CR_SUCCESS
            || !(1..=1048576).contains(&len)
        {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        if CM_Get_Device_ID_ListW(filter.as_ptr(), buf.as_mut_ptr(), len, flags) != CR_SUCCESS {
            return None;
        }
        for part in buf.split(|c| *c == 0).take_while(|p| !p.is_empty()) {
            let mut id = part.to_vec();
            id.push(0);
            let (mut node, mut status, mut problem) = (0, 0, 0);
            if CM_Locate_DevNodeW(&mut node, id.as_ptr(), 0) != CR_SUCCESS
                || CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) != CR_SUCCESS
            {
                return None;
            }
            if status & DN_STARTED != 0 {
                devices.push((String::from_utf16(part).ok()?.to_ascii_uppercase(), node))
            }
        }
    }
    Some(devices)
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

fn bitlocker() -> Option<bool> {
    let mut child=system_command(r"WindowsPowerShell\v1.0\powershell.exe")?
 .args(["-NoProfile","-NonInteractive","-Command",r#"$ErrorActionPreference='Stop'; $p=(Get-BitLockerVolume -MountPoint C:).ProtectionStatus; if ($p -eq 'On') {exit 10}; if ($p -eq 'Off') {exit 11}; exit 12"#]).spawn().ok()?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(4) {
        match child.try_wait() {
            Ok(Some(exit)) => {
                return match exit.code() {
                    Some(10) => Some(true),
                    Some(11) => Some(false),
                    _ => None,
                }
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break,
        }
    }
    if child.kill().is_ok() {
        let _ = child.wait();
    }
    None
}

pub fn collect() -> Result<BiosAuditReport, String> {
    let uefi = uefi()?;
    let p = crate::scanner::scan_system_profile();
    let mut power = unsafe { std::mem::zeroed() };
    let laptop = p.memory.is_mobile_platform
        || (unsafe { GetSystemPowerStatus(&mut power) } != 0
            && !matches!(power.BatteryFlag, 128 | 255));
    let secure = match WindowsSystemStore::new().read_reg(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\SecureBoot\State",
        "UEFISecureBootEnabled",
    ) {
        Ok(RegValue::Dword(v)) if v <= 1 => Some(v == 1),
        _ => None,
    };
    let acpi =
        read_firmware(|ptr, len| unsafe { EnumSystemFirmwareTables(ACPI_PROVIDER, ptr, len) })
            .unwrap_or_default();
    let dimms =
        read_firmware(|ptr, len| unsafe { GetSystemFirmwareTable(RSMB_PROVIDER, 0, ptr, len) })
            .and_then(|bytes| parse_dimms(&bytes));
    let mut i = BiosInputs {
        dimms,
        board: p.motherboard,
        memory: p.memory,
        cores: p.cpu.physical_cores,
        threads: p.cpu.logical_threads,
        iommu: if p.cpu.name.to_ascii_lowercase().contains("amd") {
            acpi_present(&acpi, *b"IVRS")
        } else if p.cpu.name.to_ascii_lowercase().contains("intel") {
            acpi_present(&acpi, *b"DMAR")
        } else {
            None
        },
        cpu: p.cpu.name,
        uefi,
        laptop,
        secure,
        tpm: tpm(&acpi),
        virtualization: unsafe { IsProcessorFeaturePresent(21) != 0 },
        anti_cheat: p
            .anti_cheats
            .iter()
            .any(|a| matches!(a.id.as_str(), "vanguard" | "eac" | "faceit")),
        bluetooth: started("{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}").map(|list| {
            list.iter().any(|(id, _)| {
                id.starts_with("USB\\")
                    || id.starts_with("PCI\\")
                    || id.starts_with("UART\\")
                    || id.starts_with("ACPI\\")
            })
        }),
        audio: started("{4d36e96c-e325-11ce-bfc1-08002be10318}").map(|list| {
            list.iter().any(|(id, _)| {
                (id.starts_with("HDAUDIO\\") || id.starts_with("INTELAUDIO\\"))
                    && id.contains("FUNC_01")
                    && !["VEN_10DE", "VEN_1002", "VEN_8086"]
                        .iter()
                        .any(|v| id.contains(v))
            })
        }),
        bitlocker: bitlocker(),
        ..Default::default()
    };
    if let Some(mut displays) = started("{4d36e968-e325-11ce-bfc1-08002be10318}") {
        // Preserve the scanner's preference for a discrete GPU with live telemetry.
        displays.sort_by_key(|(id, _)| {
            p.gpus
                .iter()
                .position(|g| {
                    g.pnp_device_id
                        .as_ref()
                        .is_some_and(|s| !s.is_empty() && id.starts_with(&s.to_ascii_uppercase()))
                })
                .unwrap_or(usize::MAX)
        });
        let mut unknown = false;
        for (id, node) in displays {
            if !id.starts_with("PCI\\") {
                continue;
            }
            let Some(g) = p
                .gpus
                .iter()
                .filter(|g| {
                    g.pnp_device_id
                        .as_ref()
                        .is_some_and(|s| !s.is_empty() && id.starts_with(&s.to_ascii_uppercase()))
                })
                .max_by_key(|g| g.pnp_device_id.as_ref().map(String::len))
            else {
                unknown = true;
                continue;
            };
            let n = g.name.to_ascii_lowercase();
            if n.contains("basic display") {
                continue;
            }
            if id.contains("VEN_10DE")
                || n.contains("radeon rx")
                || n.contains("radeon pro w")
                || ["arc(tm) a", "arc(tm) b", "arc a", "arc b"]
                    .iter()
                    .any(|prefix| {
                        n.split_once(prefix)
                            .is_some_and(|(_, tail)| tail.starts_with(|c: char| c.is_ascii_digit()))
                    })
            {
                if !i.discrete {
                    i.discrete = true;
                    i.max_bar_bytes = largest_bar(node);
                    i.link = g
                        .pcie_current_speed
                        .zip(g.pcie_max_speed)
                        .zip(g.pcie_current_width.zip(g.pcie_max_width))
                        .map(|((a, b), (c, d))| (a, b, c, d));
                }
            } else if (id.contains("VEN_8086") || id.contains("VEN_1002"))
                && (n.contains("graphics") || n.contains("radeon") && n.ends_with('m'))
            {
                i.integrated = Some(true)
            } else {
                unknown = true
            }
        }
        if !unknown && i.integrated.is_none() {
            i.integrated = Some(false)
        }
    }
    let mut unknown_wifi = false;
    for nic in &p.active_nics {
        let name = format!(
            "{} {}",
            nic.name,
            nic.interface_description.as_deref().unwrap_or("")
        )
        .to_ascii_lowercase();
        let up = nic.status.as_deref() == Some("Up");
        if ["wi-fi", "wifi", "wireless", "802.11", "wlan"]
            .iter()
            .any(|s| name.contains(s))
        {
            i.wifi = Some(true);
            if up {
                i.wifi_up = Some(true)
            } else if nic.status.as_deref() != Some("Disconnected") {
                unknown_wifi = true
            }
        } else if up
            && ["ethernet", "gbe", "lan", " gigabit"]
                .iter()
                .any(|s| name.contains(s))
        {
            i.wired = true
        }
    }
    if i.wifi.is_none() && !p.active_nics.is_empty() {
        i.wifi = Some(false)
    }
    if i.wifi_up.is_none() && !unknown_wifi {
        i.wifi_up = Some(false)
    }
    Ok(audit(i))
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
