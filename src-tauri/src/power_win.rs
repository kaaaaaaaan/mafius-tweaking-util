use mafius_core::store::{StoreError, SystemStore, WindowsSystemStore};
use mafius_core::tweaks::power::{
    classify_powercfg_error, extract_guids, parse_powercfg_active_scheme, parse_powercfg_list,
    parse_powercfg_query_ac_index, read_ac_from_registry, PowerControl, PowerSchemeInfo,
    MAFIUS_PLAN_DESC, POWER_USER_SCHEMES_PATH,
};
use mafius_core::types::{RegHive, RegValue};

/// Reads a power scheme's `Description` from
/// `HKLM\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes\<GUID>`
/// (REG_SZ / REG_EXPAND_SZ) — locale-independent across all Windows builds.
fn read_scheme_description(store: &dyn SystemStore, guid: &str) -> Option<String> {
    let path = format!(r"{POWER_USER_SCHEMES_PATH}\{}", guid.trim());
    match store.read_reg(RegHive::Hklm, &path, "Description") {
        Ok(RegValue::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    }
}

#[cfg(windows)]
mod native_power {
    use super::read_scheme_description;
    use mafius_core::store::WindowsSystemStore;
    use mafius_core::tweaks::power::PowerSchemeInfo;
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows_sys::core::GUID;
    use windows_sys::Win32::Foundation::{
        ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS,
    };
    use windows_sys::Win32::System::Power::{
        PowerEnumerate, PowerGetActiveScheme, PowerReadACValueIndex, PowerReadFriendlyName,
        ACCESS_SCHEME,
    };

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    }

    pub(super) fn parse_guid_str(raw: &str) -> Option<GUID> {
        let s = raw.trim().trim_matches('{').trim_matches('}');
        if !s.is_ascii() {
            return None;
        }
        let parts: Vec<&str> = s.split('-').collect();
        if parts.len() != 5
            || parts[0].len() != 8
            || parts[1].len() != 4
            || parts[2].len() != 4
            || parts[3].len() != 4
            || parts[4].len() != 12
            || !parts
                .iter()
                .all(|p| p.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return None;
        }
        let data1 = u32::from_str_radix(parts[0], 16).ok()?;
        let data2 = u16::from_str_radix(parts[1], 16).ok()?;
        let data3 = u16::from_str_radix(parts[2], 16).ok()?;
        let mut data4 = [0u8; 8];
        data4[0] = u8::from_str_radix(&parts[3][0..2], 16).ok()?;
        data4[1] = u8::from_str_radix(&parts[3][2..4], 16).ok()?;
        for i in 0..6 {
            data4[2 + i] = u8::from_str_radix(&parts[4][i * 2..i * 2 + 2], 16).ok()?;
        }
        Some(GUID {
            data1,
            data2,
            data3,
            data4,
        })
    }

    pub(super) fn format_guid_lower(g: &GUID) -> String {
        format!(
            "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            g.data1,
            g.data2,
            g.data3,
            g.data4[0],
            g.data4[1],
            g.data4[2],
            g.data4[3],
            g.data4[4],
            g.data4[5],
            g.data4[6],
            g.data4[7],
        )
    }

    fn read_friendly_name(scheme: &GUID) -> Option<String> {
        let mut buf_size: u32 = 0;
        let rc = unsafe {
            PowerReadFriendlyName(
                std::ptr::null_mut(),
                scheme,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
                &mut buf_size,
            )
        };
        if (rc != ERROR_SUCCESS && rc != ERROR_MORE_DATA) || !(2..=65536).contains(&buf_size) {
            return None;
        }
        let mut buf = vec![0u8; buf_size as usize];
        let rc2 = unsafe {
            PowerReadFriendlyName(
                std::ptr::null_mut(),
                scheme,
                std::ptr::null(),
                std::ptr::null(),
                buf.as_mut_ptr(),
                &mut buf_size,
            )
        };
        if rc2 != ERROR_SUCCESS {
            return None;
        }
        let used = (buf_size as usize).min(buf.len());
        let units: Vec<u16> = buf[..used]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
        let s = String::from_utf16_lossy(&units[..end]).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }

    pub(super) fn active_scheme_guid() -> Option<GUID> {
        let mut ptr: *mut GUID = std::ptr::null_mut();
        let rc = unsafe { PowerGetActiveScheme(std::ptr::null_mut(), &mut ptr) };
        if rc != ERROR_SUCCESS || ptr.is_null() {
            return None;
        }
        let guid = unsafe { *ptr };
        unsafe {
            let _ = LocalFree(ptr as *mut c_void);
        }
        Some(guid)
    }

    pub(super) fn get_active_scheme() -> Option<PowerSchemeInfo> {
        let g = active_scheme_guid()?;
        let guid_str = format_guid_lower(&g);
        let name = read_friendly_name(&g).unwrap_or_else(|| guid_str.clone());
        let store = WindowsSystemStore::new();
        let description = read_scheme_description(&store, &guid_str);
        Some(PowerSchemeInfo {
            guid: guid_str,
            name,
            is_active: true,
            description,
        })
    }

    pub(super) fn list_schemes() -> Option<Vec<PowerSchemeInfo>> {
        let active_str = active_scheme_guid().map(|g| format_guid_lower(&g));
        let store = WindowsSystemStore::new();
        let mut schemes = Vec::new();
        let mut index: u32 = 0;

        loop {
            let mut g: GUID = unsafe { std::mem::zeroed() };
            let mut size: u32 = size_of::<GUID>() as u32;
            let rc = unsafe {
                PowerEnumerate(
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    std::ptr::null(),
                    ACCESS_SCHEME,
                    index,
                    &mut g as *mut GUID as *mut u8,
                    &mut size,
                )
            };
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            if rc != ERROR_SUCCESS {
                if schemes.is_empty() {
                    return None;
                }
                break;
            }
            index = index.saturating_add(1);
            let guid_str = format_guid_lower(&g);
            let name = read_friendly_name(&g).unwrap_or_else(|| guid_str.clone());
            let is_active = active_str
                .as_deref()
                .map(|a| a.eq_ignore_ascii_case(&guid_str))
                .unwrap_or(false);
            let description = read_scheme_description(&store, &guid_str);
            schemes.push(PowerSchemeInfo {
                guid: guid_str,
                name,
                is_active,
                description,
            });
            if index > 512 {
                break;
            }
        }

        if schemes.is_empty() {
            None
        } else {
            Some(schemes)
        }
    }

    pub(super) fn read_ac_value_index(
        scheme_guid: &str,
        subgroup_guid: &str,
        setting_guid: &str,
    ) -> Option<u32> {
        let scheme = parse_guid_str(scheme_guid)?;
        let subgroup = parse_guid_str(subgroup_guid)?;
        let setting = parse_guid_str(setting_guid)?;
        let mut val: u32 = 0;
        let rc = unsafe {
            PowerReadACValueIndex(
                std::ptr::null_mut(),
                &scheme,
                &subgroup,
                &setting,
                &mut val,
            )
        };
        if rc == ERROR_SUCCESS {
            Some(val)
        } else {
            None
        }
    }
}

#[derive(Default)]
pub struct WindowsPowerControl;

impl WindowsPowerControl {
    pub fn new() -> Self {
        Self
    }

    #[cfg(windows)]
    fn run_powercfg(&self, args: &[&str]) -> Result<String, StoreError> {
        use std::os::windows::process::CommandExt;
        use std::process::Command;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let powercfg = crate::system32_exe("powercfg.exe");
        let output = Command::new(powercfg)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| StoreError::Io(format!("Failed to execute powercfg: {e}")))?;

        let stdout = crate::decode_oem_output(&output.stdout);
        let stderr = crate::decode_oem_output(&output.stderr);

        if !output.status.success() {
            return Err(classify_powercfg_error(
                output.status.code(),
                &output.status.to_string(),
                &stdout,
                &stderr,
            ));
        }

        Ok(stdout)
    }

    #[cfg(not(windows))]
    fn run_powercfg(&self, _args: &[&str]) -> Result<String, StoreError> {
        Err(StoreError::Unsupported(
            "WindowsPowerControl is only supported on Windows".to_string(),
        ))
    }
}

impl PowerControl for WindowsPowerControl {
    fn list_schemes(&self) -> Result<Vec<PowerSchemeInfo>, StoreError> {
        #[cfg(windows)]
        if let Some(schemes) = native_power::list_schemes() {
            return Ok(schemes);
        }

        let out = self.run_powercfg(&["/list"])?;
        let store = WindowsSystemStore::new();
        let mut schemes = parse_powercfg_list(&out);
        for s in &mut schemes {
            s.description = read_scheme_description(&store, &s.guid);
        }
        Ok(schemes)
    }

    fn get_active_scheme(&self) -> Result<PowerSchemeInfo, StoreError> {
        #[cfg(windows)]
        if let Some(active) = native_power::get_active_scheme() {
            return Ok(active);
        }

        let out = self.run_powercfg(&["/getactivescheme"])?;
        let mut active = parse_powercfg_active_scheme(&out)
            .ok_or_else(|| StoreError::Io(format!("Unable to parse active scheme from: {out}")))?;
        let store = WindowsSystemStore::new();
        active.description = read_scheme_description(&store, &active.guid);
        Ok(active)
    }

    fn set_active_scheme(&self, scheme_guid: &str) -> Result<(), StoreError> {
        self.run_powercfg(&["/setactive", scheme_guid])?;
        Ok(())
    }

    fn duplicate_scheme(
        &self,
        source_guid: &str,
        new_name: &str,
    ) -> Result<PowerSchemeInfo, StoreError> {
        let out = self.run_powercfg(&["/duplicatescheme", source_guid])?;
        let new_guid = extract_guids(&out).into_iter().next().ok_or_else(|| {
            StoreError::Io(format!(
                "powercfg /duplicatescheme did not return a GUID: {out}"
            ))
        })?;

        self.run_powercfg(&["/changename", &new_guid, new_name, MAFIUS_PLAN_DESC])?;
        Ok(PowerSchemeInfo {
            guid: new_guid,
            name: new_name.to_string(),
            is_active: false,
            description: Some(MAFIUS_PLAN_DESC.to_string()),
        })
    }

    fn delete_scheme(&self, scheme_guid: &str) -> Result<(), StoreError> {
        self.run_powercfg(&["/delete", scheme_guid])?;
        Ok(())
    }

    fn read_ac_value(
        &self,
        store: &dyn SystemStore,
        scheme_guid: &str,
        subgroup_guid: &str,
        setting_guid: &str,
    ) -> Result<Option<u32>, StoreError> {
        // Prefer direct registry ACSettingIndex override when present.
        if let Some(val) = read_ac_from_registry(store, scheme_guid, subgroup_guid, setting_guid) {
            return Ok(Some(val));
        }

        // Fast native Win32 powrprof.dll read (<0.05 ms, zero subprocess spawn).
        #[cfg(windows)]
        if let Some(val) = native_power::read_ac_value_index(scheme_guid, subgroup_guid, setting_guid)
        {
            return Ok(Some(val));
        }

        // Fall back to locale-resilient hex parsing of `powercfg /query` (and `/qh` for hidden settings).
        if let Ok(out) = self.run_powercfg(&["/query", scheme_guid, subgroup_guid, setting_guid]) {
            if let Some(val) = parse_powercfg_query_ac_index(&out) {
                return Ok(Some(val));
            }
        }
        if let Ok(out) = self.run_powercfg(&["/qh", scheme_guid, subgroup_guid, setting_guid]) {
            if let Some(val) = parse_powercfg_query_ac_index(&out) {
                return Ok(Some(val));
            }
        }

        Ok(None)
    }

    fn set_ac_value(
        &self,
        scheme_guid: &str,
        subgroup_guid: &str,
        setting_guid: &str,
        value: u32,
    ) -> Result<(), StoreError> {
        let val_str = value.to_string();
        self.run_powercfg(&[
            "/setacvalueindex",
            scheme_guid,
            subgroup_guid,
            setting_guid,
            &val_str,
        ])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_powercfg_error_handles_exit_codes_and_localized_access_denied() {
        assert!(matches!(
            classify_powercfg_error(Some(5), "exit code: 5", "", ""),
            StoreError::AccessDenied(_)
        ));
        assert!(matches!(
            classify_powercfg_error(Some(1314), "exit code: 1314", "", ""),
            StoreError::AccessDenied(_)
        ));
        assert!(matches!(
            classify_powercfg_error(Some(1), "exit code: 1", "Zugriff verweigert", ""),
            StoreError::AccessDenied(_)
        ));
        assert!(matches!(
            classify_powercfg_error(Some(1), "exit code: 1", "", "Erişim engellendi"),
            StoreError::AccessDenied(_)
        ));
        assert!(matches!(
            classify_powercfg_error(Some(1), "exit code: 1", "", "ERİŞİM ENGELLENDİ"),
            StoreError::AccessDenied(_)
        ));
        assert!(matches!(
            classify_powercfg_error(Some(1), "exit code: 1", "Invalid Parameters", ""),
            StoreError::Io(_)
        ));
    }

    #[cfg(windows)]
    #[test]
    fn native_guid_roundtrip_parses_canonical_power_guids() {
        let g = native_power::parse_guid_str("381b4222-f694-41f0-9685-ff5bb260df2e")
            .expect("balanced GUID should parse");
        assert_eq!(
            native_power::format_guid_lower(&g),
            "381b4222-f694-41f0-9685-ff5bb260df2e"
        );
        assert!(native_power::parse_guid_str("not-a-guid").is_none());
    }
}
