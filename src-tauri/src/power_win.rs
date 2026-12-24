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
        let output = Command::new("powercfg.exe")
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| StoreError::Io(format!("Failed to execute powercfg: {e}")))?;

        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();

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
        let out = self.run_powercfg(&["/list"])?;
        let store = WindowsSystemStore::new();
        let mut schemes = parse_powercfg_list(&out);
        for s in &mut schemes {
            s.description = read_scheme_description(&store, &s.guid);
        }
        Ok(schemes)
    }

    fn get_active_scheme(&self) -> Result<PowerSchemeInfo, StoreError> {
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
}
