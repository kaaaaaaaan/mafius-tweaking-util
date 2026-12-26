//! Native user-mode Win32 backend for the **App Uninstaller** module (Pass 2).
//!
//! Covers:
//! * Fast parallel inventory (Win32 Uninstall hives, Steam VDF/ACF enrichment,
//!   and AppX registry packages with zero PowerShell on read paths).
//! * Lazy native icon extraction (`ExtractIconExW` / `SHGetFileInfoW` /
//!   `GetDIBits`) with pure-Rust 32x32 RGBA PNG + base64 encoding and caching.
//! * Native uninstaller execution (Steam URI, AppX, MSI, EXE).
//! * Parallel multi-tier leftover scanner (`Safe` / `Moderate` / `Advanced`)
//!   with MSI shared-component protection, pure-Rust `.lnk` parsing, and
//!   Restart Manager lock detection (`rstrtmgr.dll`).
//! * Transactional cleanup with double-enforced `validate_leftover_safe_to_delete`,
//!   native UTF-16LE `.reg` backup & restore, Recycle Bin (`SHFileOperationW`),
//!   `MoveFileExW` reboot scheduling, least-privilege SCM, and `schtasks.exe`.

use mafius_core::uninstaller::{
    CleanupOptions, CleanupReport, InstalledApp, LeftoverItem, LeftoverScanResult, ScanDepth,
    UninstallerBackupSummary,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UninstallLaunchResult {
    pub restore_point_message: Option<String>,
    pub mode: String,
    pub launched: bool,
    pub waited_for_exit: bool,
    pub exit_code: Option<i32>,
    pub message: String,
}

#[cfg(windows)]
pub fn list_installed_apps() -> Result<Vec<InstalledApp>, String> {
    win_impl::list_installed_apps()
}

#[cfg(not(windows))]
pub fn list_installed_apps() -> Result<Vec<InstalledApp>, String> {
    Err("App Uninstaller requires Windows.".to_string())
}

#[cfg(windows)]
pub fn get_app_icons(
    requests: Vec<(String, Option<String>, Option<String>)>,
) -> HashMap<String, String> {
    win_impl::get_app_icons(requests)
}

#[cfg(not(windows))]
pub fn get_app_icons(
    _requests: Vec<(String, Option<String>, Option<String>)>,
) -> HashMap<String, String> {
    HashMap::new()
}

#[cfg(windows)]
pub fn run_native_uninstaller(
    app: InstalledApp,
    create_restore_point_first: bool,
    use_quiet: bool,
) -> Result<UninstallLaunchResult, String> {
    win_impl::run_native_uninstaller(app, create_restore_point_first, use_quiet)
}

#[cfg(not(windows))]
pub fn run_native_uninstaller(
    _app: InstalledApp,
    _create_restore_point_first: bool,
    _use_quiet: bool,
) -> Result<UninstallLaunchResult, String> {
    Err("App Uninstaller requires Windows.".to_string())
}

#[cfg(windows)]
pub fn scan_app_leftovers(
    app: InstalledApp,
    depth: ScanDepth,
    all_apps: Vec<InstalledApp>,
) -> Result<LeftoverScanResult, String> {
    win_impl::scan_app_leftovers(app, depth, all_apps)
}

#[cfg(not(windows))]
pub fn scan_app_leftovers(
    _app: InstalledApp,
    _depth: ScanDepth,
    _all_apps: Vec<InstalledApp>,
) -> Result<LeftoverScanResult, String> {
    Err("App Uninstaller requires Windows.".to_string())
}

#[cfg(windows)]
pub fn clean_app_leftovers(
    app: InstalledApp,
    selected_items: Vec<LeftoverItem>,
    all_apps: Vec<InstalledApp>,
    options: CleanupOptions,
) -> Result<CleanupReport, String> {
    win_impl::clean_app_leftovers(app, selected_items, all_apps, options)
}

#[cfg(not(windows))]
pub fn clean_app_leftovers(
    _app: InstalledApp,
    _selected_items: Vec<LeftoverItem>,
    _all_apps: Vec<InstalledApp>,
    _options: CleanupOptions,
) -> Result<CleanupReport, String> {
    Err("App Uninstaller requires Windows.".to_string())
}

#[cfg(windows)]
pub fn list_uninstaller_backups() -> Result<Vec<UninstallerBackupSummary>, String> {
    win_impl::list_uninstaller_backups()
}

#[cfg(not(windows))]
pub fn list_uninstaller_backups() -> Result<Vec<UninstallerBackupSummary>, String> {
    Ok(Vec::new())
}

#[cfg(windows)]
pub fn restore_uninstaller_registry_backup(backup_id: String) -> Result<String, String> {
    win_impl::restore_uninstaller_registry_backup(backup_id)
}

#[cfg(not(windows))]
pub fn restore_uninstaller_registry_backup(_backup_id: String) -> Result<String, String> {
    Err("App Uninstaller requires Windows.".to_string())
}

#[cfg(windows)]
mod win_impl {
    use super::UninstallLaunchResult;
    use chrono::Utc;
    use mafius_core::snapshot::create_restore_point;
    use mafius_core::tweaks::services::ensure_service_not_protected;
    use mafius_core::types::RegHive;
    use mafius_core::uninstaller::{
        build_app_id, build_match_fingerprints, classify_app_risk,
        derive_effective_install_location, encode_utf16le_with_bom, extract_msi_product_code,
        finalize_leftover_scan, is_valid_exe_stem, normalize_app_name,
        normalize_install_date, parse_display_icon_spec, parse_lnk_target_path,
        parse_steam_app_manifest_acf, parse_steam_library_folders_vdf, parse_uninstall_command,
        render_windows_reg_backup, validate_leftover_safe_to_delete, AppSource, CleanupFailure,
        CleanupOptions, CleanupReport, Confidence, InstalledApp, LeftoverItem, LeftoverKind,
        LeftoverScanResult, ParsedUninstallCommand, RegBackupKey, RegBackupValue, ScanDepth,
        SteamAppManifest, UninstallerBackupSummary,
    };
    use std::collections::{HashMap, HashSet};
    use std::ffi::{c_char, c_void, OsStr};
    use std::fs;
    use std::mem::{size_of, transmute, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::MetadataExt;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::ptr::{null, null_mut};
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_LOCK_VIOLATION, ERROR_MORE_DATA,
        ERROR_NO_MORE_ITEMS, ERROR_SHARING_VIOLATION, ERROR_SUCCESS, FILETIME,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC,
    };
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW,
        RegQueryValueExW, HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
        HKEY_USERS, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE, KEY_READ, KEY_SET_VALUE,
        KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_MULTI_SZ,
        REG_QWORD, REG_SZ,
    };
    use windows_sys::Win32::System::Services::{
        CloseServiceHandle, ControlService, DeleteService, OpenSCManagerW, OpenServiceW,
        QueryServiceStatus, SC_HANDLE, SC_MANAGER_CONNECT, SERVICE_CONTROL_STOP,
        SERVICE_QUERY_STATUS, SERVICE_STATUS, SERVICE_STOP, SERVICE_STOPPED,
    };
    use windows_sys::Win32::UI::Shell::{
        ExtractIconExW, SHFileOperationW, SHGetFileInfoW, ShellExecuteW, FOF_ALLOWUNDO,
        FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEINFOW, SHFILEOPSTRUCTW,
        SHGFI_ICON, SHGFI_LARGEICON,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, GetIconInfo, HICON, ICONINFO, SW_SHOWNORMAL,
    };

    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    const DELETE_ACCESS: u32 = 0x0001_0000;
    const MAX_ICON_BATCH: usize = 256;
    const ICON_SIZE: usize = 32;
    const MAX_BACKUP_DEPTH: usize = 12;
    const MAX_BACKUP_KEYS: usize = 5_000;
    const MAX_RM_FILES: usize = 64;
    const MAX_TEXT_FILE_BYTES: u64 = 256 * 1024;
    const ERROR_ELEVATION_REQUIRED_CODE: i32 = 740;
    const INSTALLSTATE_UNKNOWN: i32 = -1;
    const INSTALLSTATE_ABSENT: i32 = 2;
    const INSTALLSTATE_LOCAL: i32 = 3;
    const INSTALLSTATE_SOURCE: i32 = 4;

    const UNINSTALL_SUBKEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    const UNINSTALL_WOW32_SUBKEY: &str =
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
    const APPX_PACKAGES_SUBKEY: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
    const BACKUPS_REL_DIR: &str = r"MafiusTweakingUtil\uninstaller-backups";

    const PROTECTED_APPX_EXACT: &[&str] = &[
        "microsoft.windows.shellexperiencehost",
        "microsoft.windows.startmenuexperiencehost",
        "microsoft.windows.search",
        "microsoft.sechealthui",
        "microsoft.lockapp",
        "microsoft.aad.brokerplugin",
        "microsoft.accountscontrol",
        "microsoft.creddialoghost",
        "microsoft.desktopappinstaller",
        "microsoft.storepurchaseapp",
        "microsoft.windowsstore",
        "microsoft.windows.cloudexperiencehost",
        "microsoft.windows.contentdeliverymanager",
        "microsoft.windows.oobenetworkcaptiveportal",
        "microsoft.windows.oobenetworkconnectionflow",
        "microsoft.windows.parentalcontrols",
        "microsoft.windows.peopleexperiencehost",
        "microsoft.windows.pinningconfirmationdialog",
        "microsoft.windows.printqueueactioncenter",
        "microsoft.windows.xgpuejectdialog",
        "microsoft.windows.narratorquickstart",
        "microsoft.windows.assignedaccesslockapp",
        "microsoft.windows.capturepicker",
        "microsoft.windows.apprep.chxapp",
        "microsoft.windows.callingshellapp",
        "microsoft.windows.augloop",
        "microsoft.xboxgamecallableui",
        "microsoft.bioenrollment",
        "microsoft.ecapp",
        "microsoft.asynctextservice",
        "microsoft.win32webviewhost",
        "microsoft.microsoftedgedevtoolsclient",
        "microsoftwindows.undockeddevkit",
        "windows.cbspreview",
        "windows.printdialog",
        "ncsiuwpapp",
        "f46d4000-fd22-4db4-ac8e-4e1ddde828fe",
        "1527c705-839a-4832-9118-54d4bd6a0c89",
        "c5e2524a-ea46-4f67-841f-6a9465d9d515",
        "e2a4f912-2574-4a75-9bb0-0d023378592b",
    ];

    const PROTECTED_APPX_PREFIXES: &[&str] = &[
        "microsoft.vclibs",
        "microsoft.ui.xaml",
        "microsoft.net.native",
        "microsoft.windowsappruntime",
        "microsoft.directxruntime",
        "microsoft.services.store.engagement",
        "microsoft.languageexperiencepack",
        "microsoft.winjs",
        "microsoft.advertising",
        "microsoft.edgedevtoolsplugin",
        "microsoftwindows.client.",
    ];

    const MAX_PNG_ASSET_BYTES: u64 = 512 * 1024;
    const DIR_MEASURE_TIMEOUT_MS: u64 = 150;
    const CLASSES_SCAN_TIMEOUT_MS: u64 = 450;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(
            lp_lib_file_name: *const u16,
            h_file: *mut c_void,
            dw_flags: u32,
        ) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const c_char) -> *mut c_void;
        fn FreeLibrary(h_lib_module: *mut c_void) -> i32;
        fn ExpandEnvironmentStringsW(
            lp_src: *const u16,
            lp_dst: *mut u16,
            n_size: u32,
        ) -> u32;
    }

    // -----------------------------------------------------------------------
    // RAII Handle Guards
    // -----------------------------------------------------------------------

    struct RegKeyGuard(HKEY);
    impl RegKeyGuard {
        fn open(root: HKEY, subkey: &str, access: u32) -> Option<Self> {
            let wide = wide_null(subkey);
            let mut hkey: HKEY = null_mut();
            let rc = unsafe { RegOpenKeyExW(root, wide.as_ptr(), 0, access, &mut hkey) };
            if rc == ERROR_SUCCESS && !hkey.is_null() {
                Some(Self(hkey))
            } else {
                None
            }
        }
        fn as_raw(&self) -> HKEY {
            self.0
        }
    }
    impl Drop for RegKeyGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    RegCloseKey(self.0);
                }
            }
        }
    }

    struct LibraryGuard(*mut c_void);
    impl LibraryGuard {
        /// Always loads strictly from `System32` to prevent DLL hijacking.
        fn load_system32(dll_name: &str) -> Option<Self> {
            let wide = wide_null(dll_name);
            let handle = unsafe { LoadLibraryExW(wide.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
            if handle.is_null() {
                None
            } else {
                Some(Self(handle))
            }
        }
        fn proc_addr(&self, name: &[u8]) -> Option<*mut c_void> {
            if name.last() != Some(&0) {
                return None;
            }
            let addr = unsafe { GetProcAddress(self.0, name.as_ptr() as *const c_char) };
            if addr.is_null() {
                None
            } else {
                Some(addr)
            }
        }
    }
    impl Drop for LibraryGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    FreeLibrary(self.0);
                }
            }
        }
    }

    struct IconGuard(HICON);
    impl Drop for IconGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    DestroyIcon(self.0);
                }
            }
        }
    }

    struct BitmapGuard(HBITMAP);
    impl Drop for BitmapGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    DeleteObject(self.0);
                }
            }
        }
    }

    struct DcGuard(HDC);
    impl Drop for DcGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    DeleteDC(self.0);
                }
            }
        }
    }

    struct ScHandleGuard(SC_HANDLE);
    impl Drop for ScHandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseServiceHandle(self.0);
                }
            }
        }
    }

    type RmEndSessionFn = unsafe extern "system" fn(u32) -> u32;
    struct RmSessionGuard {
        handle: u32,
        end_fn: RmEndSessionFn,
        active: bool,
    }
    impl Drop for RmSessionGuard {
        fn drop(&mut self) {
            if self.active {
                unsafe {
                    (self.end_fn)(self.handle);
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // String, Path & Registry Helpers
    // -----------------------------------------------------------------------

    fn wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn wide_double_null(s: &str) -> Vec<u16> {
        let mut out: Vec<u16> = OsStr::new(s).encode_wide().collect();
        out.push(0);
        out.push(0);
        out
    }

    fn utf16_slice_to_string(buf: &[u16]) -> String {
        let nul_pos = buf.iter().position(|&u| u == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..nul_pos])
    }

    fn expand_env_vars(raw: &str) -> String {
        if !raw.contains('%') {
            return raw.to_string();
        }
        let wide = wide_null(raw);
        let needed = unsafe { ExpandEnvironmentStringsW(wide.as_ptr(), null_mut(), 0) };
        if needed == 0 || needed > 32_768 {
            return raw.to_string();
        }
        let mut out = vec![0u16; needed as usize];
        let written =
            unsafe { ExpandEnvironmentStringsW(wide.as_ptr(), out.as_mut_ptr(), needed) };
        if written == 0 || written > needed {
            return raw.to_string();
        }
        utf16_slice_to_string(&out[..written as usize])
    }

    fn is_reparse_point(meta: &fs::Metadata) -> bool {
        meta.file_type().is_symlink() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }

    fn env_dir(name: &str) -> Option<PathBuf> {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    }

    fn hive_root(hive: RegHive) -> HKEY {
        match hive {
            RegHive::Hklm => HKEY_LOCAL_MACHINE,
            RegHive::Hkcu => HKEY_CURRENT_USER,
            RegHive::Hkcr => HKEY_CLASSES_ROOT,
            RegHive::Hku => HKEY_USERS,
        }
    }

    fn hive_wow64_read_flag(hive: RegHive) -> u32 {
        match hive {
            RegHive::Hklm => KEY_READ | KEY_WOW64_64KEY,
            _ => KEY_READ,
        }
    }

    fn normalize_reg_rel_path(path: &str) -> String {
        path.trim()
            .replace('/', "\\")
            .trim_matches('\\')
            .to_string()
    }

    fn enum_subkeys(hkey: HKEY, max_count: usize) -> Vec<String> {
        let mut out = Vec::new();
        let mut buf = vec![0u16; 512];
        let mut idx = 0u32;
        while out.len() < max_count {
            let mut len = buf.len() as u32;
            let rc = unsafe {
                RegEnumKeyExW(
                    hkey,
                    idx,
                    buf.as_mut_ptr(),
                    &mut len,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            if rc == ERROR_MORE_DATA {
                if buf.len() >= 4096 {
                    idx = idx.saturating_add(1);
                    continue;
                }
                buf.resize(buf.len() * 2, 0);
                continue;
            }
            if rc != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
            idx = idx.saturating_add(1);
        }
        out
    }

    fn reg_query_raw(hkey: HKEY, value_name: &str) -> Option<(u32, Vec<u8>)> {
        let wide_name = wide_null(value_name);
        let name_ptr = if value_name.is_empty() {
            null()
        } else {
            wide_name.as_ptr()
        };
        let mut reg_type = 0u32;
        let mut data_len = 0u32;
        let rc = unsafe {
            RegQueryValueExW(
                hkey,
                name_ptr,
                null(),
                &mut reg_type,
                null_mut(),
                &mut data_len,
            )
        };
        if rc != ERROR_SUCCESS || data_len > 4 * 1024 * 1024 {
            return None;
        }
        let mut data = vec![0u8; data_len as usize];
        let mut actual_len = data_len;
        let rc2 = unsafe {
            RegQueryValueExW(
                hkey,
                name_ptr,
                null(),
                &mut reg_type,
                if data.is_empty() {
                    null_mut()
                } else {
                    data.as_mut_ptr()
                },
                &mut actual_len,
            )
        };
        if rc2 != ERROR_SUCCESS {
            return None;
        }
        data.truncate(actual_len as usize);
        Some((reg_type, data))
    }

    fn decode_utf16_bytes(bytes: &[u8]) -> String {
        let mut units = Vec::with_capacity(bytes.len() / 2);
        let mut i = 0usize;
        while i + 1 < bytes.len() {
            units.push(u16::from_le_bytes([bytes[i], bytes[i + 1]]));
            i += 2;
        }
        utf16_slice_to_string(&units)
    }

    fn decode_multi_sz_bytes(bytes: &[u8]) -> Vec<String> {
        let mut units = Vec::with_capacity(bytes.len() / 2);
        let mut i = 0usize;
        while i + 1 < bytes.len() {
            units.push(u16::from_le_bytes([bytes[i], bytes[i + 1]]));
            i += 2;
        }
        let mut out = Vec::new();
        let mut cur = Vec::new();
        for u in units {
            if u == 0 {
                if cur.is_empty() {
                    break;
                }
                out.push(String::from_utf16_lossy(&cur));
                cur.clear();
            } else {
                cur.push(u);
            }
        }
        if !cur.is_empty() {
            out.push(String::from_utf16_lossy(&cur));
        }
        out
    }

    fn reg_read_string(hkey: HKEY, name: &str, expand: bool) -> Option<String> {
        let (reg_type, data) = reg_query_raw(hkey, name)?;
        match reg_type {
            REG_SZ => {
                let s = decode_utf16_bytes(&data).trim().to_string();
                (!s.is_empty()).then_some(s)
            }
            REG_EXPAND_SZ => {
                let s = decode_utf16_bytes(&data);
                let val = if expand { expand_env_vars(&s) } else { s };
                let trimmed = val.trim().to_string();
                (!trimmed.is_empty()).then_some(trimmed)
            }
            _ => None,
        }
    }

    fn reg_read_dword(hkey: HKEY, name: &str) -> Option<u32> {
        let (reg_type, data) = reg_query_raw(hkey, name)?;
        if reg_type == REG_DWORD && data.len() >= 4 {
            let arr: [u8; 4] = data.get(..4)?.try_into().ok()?;
            Some(u32::from_le_bytes(arr))
        } else {
            None
        }
    }

    fn raw_to_backup_value(reg_type: u32, data: &[u8]) -> Option<RegBackupValue> {
        match reg_type {
            REG_SZ => Some(RegBackupValue::String(decode_utf16_bytes(data))),
            REG_EXPAND_SZ => Some(RegBackupValue::ExpandString(decode_utf16_bytes(data))),
            REG_MULTI_SZ => Some(RegBackupValue::MultiString(decode_multi_sz_bytes(data))),
            REG_DWORD => {
                let arr: [u8; 4] = data.get(..4)?.try_into().ok()?;
                Some(RegBackupValue::Dword(u32::from_le_bytes(arr)))
            }
            REG_QWORD => {
                let arr: [u8; 8] = data.get(..8)?.try_into().ok()?;
                Some(RegBackupValue::Qword(u64::from_le_bytes(arr)))
            }
            REG_BINARY => Some(RegBackupValue::Binary(data.to_vec())),
            _ => None,
        }
    }

    fn enum_reg_values(hkey: HKEY, max_count: usize) -> Vec<(String, u32, Vec<u8>)> {
        let mut out = Vec::new();
        let mut name_buf = vec![0u16; 1024];
        let mut data_buf = vec![0u8; 4096];
        let mut idx = 0u32;
        while out.len() < max_count {
            let mut name_len = name_buf.len() as u32;
            let mut data_len = data_buf.len() as u32;
            let mut reg_type = 0u32;
            let rc = unsafe {
                RegEnumValueW(
                    hkey,
                    idx,
                    name_buf.as_mut_ptr(),
                    &mut name_len,
                    null(),
                    &mut reg_type,
                    data_buf.as_mut_ptr(),
                    &mut data_len,
                )
            };
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            if rc == ERROR_MORE_DATA {
                let grew_name = (name_len as usize).saturating_add(16);
                let grew_data = (data_len as usize).saturating_add(16);
                if grew_name > 32_768 || grew_data > 1024 * 1024 {
                    idx = idx.saturating_add(1);
                    continue;
                }
                if grew_name > name_buf.len() {
                    name_buf.resize(grew_name, 0);
                }
                if grew_data > data_buf.len() {
                    data_buf.resize(grew_data, 0);
                }
                continue;
            }
            if rc != ERROR_SUCCESS {
                break;
            }
            let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let data = data_buf[..data_len as usize].to_vec();
            out.push((name, reg_type, data));
            idx = idx.saturating_add(1);
        }
        out
    }

    fn reg_key_exists(hive: RegHive, path: &str) -> bool {
        let rel = normalize_reg_rel_path(path);
        RegKeyGuard::open(hive_root(hive), &rel, hive_wow64_read_flag(hive)).is_some()
    }

    // -----------------------------------------------------------------------
    // 1. Fast Native App Inventory
    // -----------------------------------------------------------------------

    fn parse_steam_app_id_from_subkey(subkey: &str) -> Option<u32> {
        let trimmed = subkey.trim();
        let prefix = "steam app ";
        if trimmed.len() <= prefix.len() {
            return None;
        }
        let head = trimmed.get(..prefix.len())?;
        if !head.eq_ignore_ascii_case(prefix) {
            return None;
        }
        let id: u32 = trimmed.get(prefix.len()..)?.trim().parse().ok()?;
        (id > 0).then_some(id)
    }

    fn read_uninstall_hive(
        root: HKEY,
        hive: RegHive,
        open_subkey: &str,
        recorded_prefix: &str,
        access: u32,
        default_source: AppSource,
    ) -> Vec<InstalledApp> {
        let Some(guard) = RegKeyGuard::open(root, open_subkey, access) else {
            return Vec::new();
        };
        let subkeys = enum_subkeys(guard.as_raw(), 4_000);
        let mut apps = Vec::new();

        for subkey in subkeys {
            let Some(item_key) = RegKeyGuard::open(guard.as_raw(), &subkey, access) else {
                continue;
            };
            let h = item_key.as_raw();

            if reg_read_dword(h, "SystemComponent") == Some(1) {
                continue;
            }
            if let Some(parent) = reg_read_string(h, "ParentKeyName", false) {
                if !parent.trim().is_empty() {
                    continue;
                }
            }
            if let Some(rel_type) = reg_read_string(h, "ReleaseType", false) {
                let lower = rel_type.trim().to_ascii_lowercase();
                if matches!(lower.as_str(), "update" | "security update" | "hotfix") {
                    continue;
                }
            }
            let Some(display_name) = reg_read_string(h, "DisplayName", false) else {
                continue;
            };
            let publisher = reg_read_string(h, "Publisher", false);
            let display_version = reg_read_string(h, "DisplayVersion", false);
            let install_date = reg_read_string(h, "InstallDate", false)
                .as_deref()
                .and_then(normalize_install_date);
            let estimated_size_kb = reg_read_dword(h, "EstimatedSize")
                .filter(|&v| v > 0)
                .map(u64::from);
            let install_location = reg_read_string(h, "InstallLocation", true)
                .map(|p| p.trim_matches('"').trim().to_string())
                .filter(|p| !p.is_empty());
            let uninstall_string = reg_read_string(h, "UninstallString", true);
            let quiet_uninstall_string = reg_read_string(h, "QuietUninstallString", true);
            let display_icon = reg_read_string(h, "DisplayIcon", true);

            let parsed_uninstall = uninstall_string
                .as_deref()
                .and_then(parse_uninstall_command);
            let is_windows_installer = reg_read_dword(h, "WindowsInstaller") == Some(1)
                || matches!(parsed_uninstall, Some(ParsedUninstallCommand::MsiExec { .. }));
            let msi_product_code = if is_windows_installer {
                extract_msi_product_code(&subkey)
                    .or_else(|| uninstall_string.as_deref().and_then(extract_msi_product_code))
            } else {
                None
            };
            let steam_app_id = parse_steam_app_id_from_subkey(&subkey).or_else(|| {
                parsed_uninstall.and_then(|cmd| match cmd {
                    ParsedUninstallCommand::SteamUri { app_id } => Some(app_id),
                    _ => None,
                })
            });

            let source = if steam_app_id.is_some() {
                AppSource::Steam
            } else {
                default_source
            };
            let full_key_path = format!(r"{recorded_prefix}\{subkey}");
            let id = if let Some(appid) = steam_app_id {
                build_app_id(AppSource::Steam, &appid.to_string())
            } else {
                build_app_id(source, &format!("{}\\{}", hive.as_str(), full_key_path))
            };

            let mut app = InstalledApp {
                id,
                display_name,
                publisher,
                display_version,
                install_date,
                estimated_size_kb,
                install_location,
                uninstall_string,
                quiet_uninstall_string,
                display_icon,
                source,
                registry_hive: Some(hive),
                registry_key_path: Some(full_key_path),
                msi_product_code,
                steam_app_id,
                appx_package_full_name: None,
                risk_warning: None,
            };
            app.risk_warning = classify_app_risk(&app);
            apps.push(app);
        }

        apps
    }

    fn detect_steam_root() -> Option<PathBuf> {
        let candidates: &[(HKEY, &str, &str, u32)] = &[
            (HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath", KEY_READ),
            (
                HKEY_LOCAL_MACHINE,
                r"SOFTWARE\WOW6432Node\Valve\Steam",
                "InstallPath",
                KEY_READ | KEY_WOW64_64KEY,
            ),
            (
                HKEY_LOCAL_MACHINE,
                r"SOFTWARE\Valve\Steam",
                "InstallPath",
                KEY_READ | KEY_WOW64_64KEY,
            ),
        ];
        for &(root, subkey, val_name, access) in candidates {
            if let Some(guard) = RegKeyGuard::open(root, subkey, access) {
                if let Some(raw) = reg_read_string(guard.as_raw(), val_name, true) {
                    let norm = raw.replace('/', "\\");
                    let p = PathBuf::from(norm);
                    if p.is_dir() {
                        return Some(p);
                    }
                }
            }
        }
        None
    }

    fn collect_steam_manifests() -> Vec<(PathBuf, SteamAppManifest)> {
        let Some(steam_root) = detect_steam_root() else {
            return Vec::new();
        };
        let mut libraries: Vec<PathBuf> = Vec::new();
        let mut seen_libs: HashSet<String> = HashSet::new();

        let mut push_lib = |raw: &Path| {
            let key = raw
                .to_string_lossy()
                .replace('/', "\\")
                .trim_end_matches('\\')
                .to_ascii_lowercase();
            if !key.is_empty() && seen_libs.insert(key) {
                libraries.push(raw.to_path_buf());
            }
        };

        push_lib(&steam_root);
        let vdf_path = steam_root.join("steamapps").join("libraryfolders.vdf");
        if let Ok(meta) = fs::symlink_metadata(&vdf_path) {
            if !is_reparse_point(&meta) && meta.len() <= 2 * 1024 * 1024 {
                if let Ok(contents) = fs::read_to_string(&vdf_path) {
                    for lib_str in parse_steam_library_folders_vdf(&contents) {
                        push_lib(Path::new(&lib_str.replace('/', "\\")));
                    }
                }
            }
        }

        let mut manifests = Vec::new();
        let mut seen_app_ids = HashSet::new();

        for lib in libraries {
            let steamapps = lib.join("steamapps");
            let Ok(meta) = fs::symlink_metadata(&steamapps) else {
                continue;
            };
            if is_reparse_point(&meta) || !meta.is_dir() {
                continue;
            }
            let Ok(entries) = fs::read_dir(&steamapps) else {
                continue;
            };
            for entry in entries.flatten() {
                let fname = entry.file_name().to_string_lossy().to_string();
                let lower = fname.to_ascii_lowercase();
                if !lower.starts_with("appmanifest_") || !lower.ends_with(".acf") {
                    continue;
                }
                let path = entry.path();
                let Ok(fmeta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if is_reparse_point(&fmeta) || !fmeta.is_file() || fmeta.len() > MAX_TEXT_FILE_BYTES {
                    continue;
                }
                let Ok(contents) = fs::read_to_string(&path) else {
                    continue;
                };
                if let Some(m) = parse_steam_app_manifest_acf(&contents) {
                    if seen_app_ids.insert(m.app_id) {
                        manifests.push((steamapps.join("common").join(&m.install_dir), m));
                    }
                }
            }
        }

        manifests
    }

    type ShLoadIndirectStringFn =
        unsafe extern "system" fn(*const u16, *mut u16, u32, *mut *mut c_void) -> i32;

    fn resolve_indirect_display_name(
        raw: &str,
        full_name: &str,
        loader: Option<ShLoadIndirectStringFn>,
    ) -> Option<String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let lower = trimmed.to_ascii_lowercase();
        let query = if trimmed.starts_with("@{") {
            trimmed.to_string()
        } else if lower.starts_with("ms-resource:") {
            format!("@{{{full_name}?{trimmed}}}")
        } else {
            return Some(trimmed.to_string());
        };
        let func = loader?;
        let wide_in = wide_null(&query);
        let mut out_buf = [0u16; 512];
        let hr = unsafe { func(wide_in.as_ptr(), out_buf.as_mut_ptr(), out_buf.len() as u32, null_mut()) };
        if hr == 0 {
            let resolved = utf16_slice_to_string(&out_buf).trim().to_string();
            let res_lower = resolved.to_ascii_lowercase();
            if !resolved.is_empty()
                && !resolved.starts_with("@{")
                && !res_lower.starts_with("ms-resource:")
            {
                return Some(resolved);
            }
        }
        None
    }

    fn parse_appx_package_parts(full_name: &str) -> (String, Option<String>, Option<String>) {
        let parts: Vec<&str> = full_name.split('_').collect();
        let pkg_name = parts.first().copied().unwrap_or(full_name).to_string();
        let version = parts
            .get(1)
            .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
            .map(|v| (*v).to_string());
        let family_name = full_name
            .rsplit_once("__")
            .map(|(_, pub_id)| format!("{pkg_name}_{pub_id}"));
        (pkg_name, version, family_name)
    }

    fn is_filtered_appx_package(full_name: &str, pkg_name: &str) -> bool {
        let full_lower = full_name.to_ascii_lowercase();
        let name_lower = pkg_name.to_ascii_lowercase();

        if full_lower.contains("_neutral_")
            || full_lower.contains(".split.")
            || name_lower.contains(".resource")
            || name_lower.contains(".cbs.")
            || name_lower.ends_with(".cbs")
            || name_lower.starts_with("microsoftwindows.")
        {
            return true;
        }
        if PROTECTED_APPX_EXACT.contains(&name_lower.as_str()) {
            return true;
        }
        if PROTECTED_APPX_PREFIXES
            .iter()
            .any(|p| name_lower.starts_with(p))
        {
            return true;
        }
        false
    }

    fn read_appx_packages() -> Vec<InstalledApp> {
        let Some(root_guard) = RegKeyGuard::open(HKEY_CURRENT_USER, APPX_PACKAGES_SUBKEY, KEY_READ)
        else {
            return Vec::new();
        };
        let _shlwapi = LibraryGuard::load_system32("shlwapi.dll");
        let load_indirect: Option<ShLoadIndirectStringFn> = _shlwapi
            .as_ref()
            .and_then(|lib| lib.proc_addr(b"SHLoadIndirectString\0"))
            .map(|ptr| unsafe { transmute::<*mut c_void, ShLoadIndirectStringFn>(ptr) });

        let subkeys = enum_subkeys(root_guard.as_raw(), 2_500);
        let mut out = Vec::new();

        for full_name in subkeys {
            if full_name.is_empty()
                || full_name.len() > 255
                || !full_name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
            {
                continue;
            }
            let (pkg_name, version, family_name) = parse_appx_package_parts(&full_name);
            if is_filtered_appx_package(&full_name, &pkg_name) {
                continue;
            }
            let Some(item_key) = RegKeyGuard::open(root_guard.as_raw(), &full_name, KEY_READ) else {
                continue;
            };
            let h = item_key.as_raw();
            let raw_display = reg_read_string(h, "DisplayName", false);
            let display_name = raw_display
                .as_deref()
                .and_then(|s| resolve_indirect_display_name(s, &full_name, load_indirect))
                .or(family_name.clone())
                .unwrap_or_else(|| pkg_name.clone());
            let install_location = reg_read_string(h, "PackageRootFolder", true)
                .filter(|p| !p.is_empty());
            let publisher = if pkg_name.starts_with("Microsoft.") {
                Some("Microsoft Corporation".to_string())
            } else {
                None
            };

            let mut app = InstalledApp {
                id: build_app_id(AppSource::WindowsApp, &full_name),
                display_name,
                publisher,
                display_version: version,
                install_date: None,
                estimated_size_kb: None,
                install_location,
                uninstall_string: Some(format!("appx:{full_name}")),
                quiet_uninstall_string: None,
                display_icon: None,
                source: AppSource::WindowsApp,
                registry_hive: Some(RegHive::Hkcu),
                registry_key_path: Some(format!(r"{APPX_PACKAGES_SUBKEY}\{full_name}")),
                msi_product_code: None,
                steam_app_id: None,
                appx_package_full_name: Some(full_name),
                risk_warning: None,
            };
            app.risk_warning = classify_app_risk(&app);
            out.push(app);
        }

        out
    }

    fn app_richness_score(app: &InstalledApp) -> u8 {
        let mut s = 0u8;
        if app.install_location.is_some() {
            s += 2;
        }
        if app.estimated_size_kb.is_some() {
            s += 2;
        }
        if app.display_icon.is_some() {
            s += 1;
        }
        if app.publisher.is_some() {
            s += 1;
        }
        if app.uninstall_string.is_some() {
            s += 1;
        }
        s
    }

    pub(super) fn list_installed_apps() -> Result<Vec<InstalledApp>, String> {
        let (hklm64, hklm32, hkcu64, hkcu32, appx, steam_manifests) = std::thread::scope(|s| {
            let h1 = s.spawn(|| {
                read_uninstall_hive(
                    HKEY_LOCAL_MACHINE,
                    RegHive::Hklm,
                    UNINSTALL_SUBKEY,
                    UNINSTALL_SUBKEY,
                    KEY_READ | KEY_WOW64_64KEY,
                    AppSource::Win32Machine,
                )
            });
            let h2 = s.spawn(|| {
                read_uninstall_hive(
                    HKEY_LOCAL_MACHINE,
                    RegHive::Hklm,
                    UNINSTALL_SUBKEY,
                    UNINSTALL_WOW32_SUBKEY,
                    KEY_READ | KEY_WOW64_32KEY,
                    AppSource::Win32Machine,
                )
            });
            let h3 = s.spawn(|| {
                read_uninstall_hive(
                    HKEY_CURRENT_USER,
                    RegHive::Hkcu,
                    UNINSTALL_SUBKEY,
                    UNINSTALL_SUBKEY,
                    KEY_READ | KEY_WOW64_64KEY,
                    AppSource::Win32User,
                )
            });
            let h3b = s.spawn(|| {
                read_uninstall_hive(
                    HKEY_CURRENT_USER,
                    RegHive::Hkcu,
                    UNINSTALL_WOW32_SUBKEY,
                    UNINSTALL_WOW32_SUBKEY,
                    KEY_READ | KEY_WOW64_32KEY,
                    AppSource::Win32User,
                )
            });
            let h4 = s.spawn(read_appx_packages);
            let h5 = s.spawn(collect_steam_manifests);

            (
                h1.join().unwrap_or_default(),
                h2.join().unwrap_or_default(),
                h3.join().unwrap_or_default(),
                h3b.join().unwrap_or_default(),
                h4.join().unwrap_or_default(),
                h5.join().unwrap_or_default(),
            )
        });

        let mut all: Vec<InstalledApp> = Vec::with_capacity(
            hklm64.len()
                + hklm32.len()
                + hkcu64.len()
                + hkcu32.len()
                + appx.len()
                + steam_manifests.len(),
        );
        all.extend(hklm64);
        all.extend(hklm32);
        all.extend(hkcu64);
        all.extend(hkcu32);
        all.extend(appx);

        // Steam enrichment
        let mut steam_idx_by_id: HashMap<u32, usize> = HashMap::new();
        for (idx, app) in all.iter().enumerate() {
            if let Some(appid) = app.steam_app_id {
                steam_idx_by_id.entry(appid).or_insert(idx);
            }
        }
        for (install_path, manifest) in steam_manifests {
            let install_str = install_path.to_string_lossy().to_string();
            let size_kb = (manifest.size_on_disk > 0).then_some(manifest.size_on_disk / 1024);
            if let Some(&idx) = steam_idx_by_id.get(&manifest.app_id) {
                if let Some(existing) = all.get_mut(idx) {
                    existing.source = AppSource::Steam;
                    existing.install_location = Some(install_str);
                    if size_kb.is_some() {
                        existing.estimated_size_kb = size_kb;
                    }
                    if existing.uninstall_string.is_none() {
                        existing.uninstall_string =
                            Some(format!("steam://uninstall/{}", manifest.app_id));
                    }
                    existing.risk_warning = classify_app_risk(existing);
                }
            } else {
                let mut app = InstalledApp {
                    id: build_app_id(AppSource::Steam, &manifest.app_id.to_string()),
                    display_name: manifest.name,
                    publisher: None,
                    display_version: None,
                    install_date: None,
                    estimated_size_kb: size_kb,
                    install_location: Some(install_str),
                    uninstall_string: Some(format!("steam://uninstall/{}", manifest.app_id)),
                    quiet_uninstall_string: None,
                    display_icon: None,
                    source: AppSource::Steam,
                    registry_hive: None,
                    registry_key_path: None,
                    msi_product_code: None,
                    steam_app_id: Some(manifest.app_id),
                    appx_package_full_name: None,
                    risk_warning: None,
                };
                app.risk_warning = classify_app_risk(&app);
                all.push(app);
            }
        }

        // Deduplicate by normalized id, then by (source, msi_product_code), then by identical name+version+location.
        let mut by_id: HashMap<String, InstalledApp> = HashMap::new();
        for app in all {
            match by_id.get(&app.id) {
                Some(prev) if app_richness_score(&app) <= app_richness_score(prev) => {}
                _ => {
                    by_id.insert(app.id.clone(), app);
                }
            }
        }

        let mut deduped: Vec<InstalledApp> = Vec::with_capacity(by_id.len());
        let mut seen_msi: HashMap<String, usize> = HashMap::new();
        let mut seen_sig: HashMap<String, usize> = HashMap::new();
        for app in by_id.into_values() {
            if let Some(ref code) = app.msi_product_code {
                if let Some(&prev_idx) = seen_msi.get(code) {
                    if app_richness_score(&app) > app_richness_score(&deduped[prev_idx]) {
                        deduped[prev_idx] = app;
                    }
                    continue;
                }
                seen_msi.insert(code.clone(), deduped.len());
            }
            if let Some(ref loc) = app.install_location {
                let sig = format!(
                    "{}|{}|{}|{}",
                    app.source.as_str(),
                    app.display_name.trim().to_ascii_lowercase(),
                    app.display_version
                        .as_deref()
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase(),
                    loc.trim().trim_end_matches('\\').to_ascii_lowercase()
                );
                if let Some(&prev_idx) = seen_sig.get(&sig) {
                    if app_richness_score(&app) > app_richness_score(&deduped[prev_idx]) {
                        deduped[prev_idx] = app;
                    }
                    continue;
                }
                seen_sig.insert(sig, deduped.len());
            }
            deduped.push(app);
        }

        deduped.sort_by(|a, b| {
            a.display_name
                .to_ascii_lowercase()
                .cmp(&b.display_name.to_ascii_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });

        Ok(deduped)
    }

    // -----------------------------------------------------------------------
    // 2. Lazy Native Icon Extractor + Pure-Rust 32x32 PNG & Base64 Encoder
    // -----------------------------------------------------------------------

    fn icon_cache() -> &'static Mutex<HashMap<String, Option<String>>> {
        static CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
        CACHE.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn find_best_exe_in_dir(dir: &Path) -> Option<PathBuf> {
        let meta = fs::symlink_metadata(dir).ok()?;
        if is_reparse_point(&meta) || !meta.is_dir() {
            return None;
        }
        let entries = fs::read_dir(dir).ok()?;
        let mut best: Option<(u64, PathBuf)> = None;
        for entry in entries.take(64).flatten() {
            let p = entry.path();
            let Ok(m) = fs::symlink_metadata(&p) else {
                continue;
            };
            if is_reparse_point(&m) || !m.is_file() {
                continue;
            }
            let Some(ext) = p.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !ext.eq_ignore_ascii_case("exe") {
                continue;
            }
            let stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if stem.starts_with("unins")
                || stem.starts_with("uninstall")
                || stem.starts_with("crash")
                || stem.starts_with("vc_redist")
                || stem.starts_with("unitycrashhandler")
                || stem == "dxsetup"
                || stem == "helper"
                || stem.starts_with("update")
            {
                continue;
            }
            let len = m.len();
            if best.as_ref().is_none_or(|(b_len, _)| len > *b_len) {
                best = Some((len, p));
            }
        }
        best.map(|(_, p)| p)
    }

    fn extract_hicon(path: &str, icon_index: i32) -> Option<IconGuard> {
        let expanded = expand_env_vars(path);
        let p = Path::new(&expanded);
        if !p.is_file() {
            return None;
        }
        let wide = wide_null(&expanded);
        let mut large: HICON = null_mut();
        let count = unsafe { ExtractIconExW(wide.as_ptr(), icon_index, &mut large, null_mut(), 1) };
        if count > 0 && !large.is_null() {
            return Some(IconGuard(large));
        }
        if !large.is_null() {
            let _ = IconGuard(large);
        }
        let mut shfi: SHFILEINFOW = unsafe { zeroed() };
        let res = unsafe {
            SHGetFileInfoW(
                wide.as_ptr(),
                0,
                &mut shfi,
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            )
        };
        if res != 0 && !shfi.hIcon.is_null() {
            Some(IconGuard(shfi.hIcon))
        } else {
            if !shfi.hIcon.is_null() {
                let _ = IconGuard(shfi.hIcon);
            }
            None
        }
    }

    fn read_bitmap_bgra(hdc: HDC, hbm: HBITMAP, w: i32, h: i32) -> Option<Vec<u8>> {
        if w <= 0 || h <= 0 || w > 512 || h > 512 {
            return None;
        }
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [unsafe { zeroed() }],
        };
        let byte_count = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
        let mut buf = vec![0u8; byte_count];
        let lines = unsafe {
            GetDIBits(
                hdc,
                hbm,
                0,
                h as u32,
                buf.as_mut_ptr() as *mut c_void,
                &mut bmi,
                DIB_RGB_COLORS,
            )
        };
        if lines == 0 {
            None
        } else {
            Some(buf)
        }
    }

    fn resize_rgba_bilinear(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<u8> {
        if sw == dw && sh == dh {
            return src.to_vec();
        }
        let mut dst = vec![0u8; dw * dh * 4];
        for dy in 0..dh {
            let fy = ((dy as f64 + 0.5) * (sh as f64 / dh as f64)) - 0.5;
            let fy = fy.clamp(0.0, (sh.saturating_sub(1)) as f64);
            let y0 = fy.floor() as usize;
            let y1 = (y0 + 1).min(sh.saturating_sub(1));
            let ty = fy - y0 as f64;
            for dx in 0..dw {
                let fx = ((dx as f64 + 0.5) * (sw as f64 / dw as f64)) - 0.5;
                let fx = fx.clamp(0.0, (sw.saturating_sub(1)) as f64);
                let x0 = fx.floor() as usize;
                let x1 = (x0 + 1).min(sw.saturating_sub(1));
                let tx = fx - x0 as f64;

                let idx00 = (y0 * sw + x0) * 4;
                let idx10 = (y0 * sw + x1) * 4;
                let idx01 = (y1 * sw + x0) * 4;
                let idx11 = (y1 * sw + x1) * 4;
                let out_idx = (dy * dw + dx) * 4;

                for c in 0..4 {
                    let v00 = src.get(idx00 + c).copied().unwrap_or(0) as f64;
                    let v10 = src.get(idx10 + c).copied().unwrap_or(0) as f64;
                    let v01 = src.get(idx01 + c).copied().unwrap_or(0) as f64;
                    let v11 = src.get(idx11 + c).copied().unwrap_or(0) as f64;
                    let top = v00 + (v10 - v00) * tx;
                    let bot = v01 + (v11 - v01) * tx;
                    let val = (top + (bot - top) * ty).round().clamp(0.0, 255.0) as u8;
                    if let Some(slot) = dst.get_mut(out_idx + c) {
                        *slot = val;
                    }
                }
            }
        }
        dst
    }

    fn hicon_to_rgba32(hicon: HICON) -> Option<Vec<u8>> {
        let mut info: ICONINFO = unsafe { zeroed() };
        let ok = unsafe { GetIconInfo(hicon, &mut info) };
        if ok == 0 {
            return None;
        }
        let color_guard = BitmapGuard(info.hbmColor);
        let mask_guard = BitmapGuard(info.hbmMask);

        let hdc = unsafe { CreateCompatibleDC(null_mut()) };
        if hdc.is_null() {
            return None;
        }
        let dc_guard = DcGuard(hdc);

        let (w, h, mut rgba) = if !color_guard.0.is_null() {
            let mut bm: BITMAP = unsafe { zeroed() };
            let got = unsafe {
                GetObjectW(
                    color_guard.0,
                    size_of::<BITMAP>() as i32,
                    &mut bm as *mut _ as *mut c_void,
                )
            };
            if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 || bm.bmWidth > 512 || bm.bmHeight > 512 {
                return None;
            }
            let w = bm.bmWidth;
            let h = bm.bmHeight;
            let mut bgra = read_bitmap_bgra(dc_guard.0, color_guard.0, w, h)?;

            let any_alpha = bgra.as_chunks::<4>().0.iter().any(|px| px[3] != 0);
            if !any_alpha && !mask_guard.0.is_null() {
                if let Some(mask) = read_bitmap_bgra(dc_guard.0, mask_guard.0, w, h) {
                    for (px, mpx) in bgra
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .zip(mask.as_chunks::<4>().0.iter())
                    {
                        let is_transparent = mpx[0] != 0 || mpx[1] != 0 || mpx[2] != 0;
                        px[3] = if is_transparent { 0 } else { 255 };
                    }
                } else {
                    for px in bgra.as_chunks_mut::<4>().0 {
                        px[3] = 255;
                    }
                }
            }
            for px in bgra.as_chunks_mut::<4>().0 {
                px.swap(0, 2); // BGRA -> RGBA
            }
            (w as usize, h as usize, bgra)
        } else if !mask_guard.0.is_null() {
            let mut bm: BITMAP = unsafe { zeroed() };
            let got = unsafe {
                GetObjectW(
                    mask_guard.0,
                    size_of::<BITMAP>() as i32,
                    &mut bm as *mut _ as *mut c_void,
                )
            };
            if got == 0 || bm.bmWidth <= 0 || bm.bmHeight < 2 || bm.bmWidth > 512 || bm.bmHeight > 1024 {
                return None;
            }
            let w = bm.bmWidth;
            let h = bm.bmHeight / 2;
            let full_mask = read_bitmap_bgra(dc_guard.0, mask_guard.0, w, bm.bmHeight)?;
            let half_bytes = (w as usize) * (h as usize) * 4;
            let and_mask = full_mask.get(..half_bytes)?;
            let xor_mask = full_mask.get(half_bytes..half_bytes * 2)?;
            let mut rgba = vec![0u8; half_bytes];
            for ((out, a), x) in rgba
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(and_mask.as_chunks::<4>().0.iter())
                .zip(xor_mask.as_chunks::<4>().0.iter())
            {
                let transparent = a[0] != 0;
                let bright = x[0] != 0;
                let c = if bright { 255 } else { 0 };
                out[0] = c;
                out[1] = c;
                out[2] = c;
                out[3] = if transparent { 0 } else { 255 };
            }
            (w as usize, h as usize, rgba)
        } else {
            return None;
        };

        if !rgba.as_chunks::<4>().0.iter().any(|px| px[3] != 0) {
            return None;
        }
        if w != ICON_SIZE || h != ICON_SIZE {
            rgba = resize_rgba_bilinear(&rgba, w, h, ICON_SIZE, ICON_SIZE);
        }
        Some(rgba)
    }

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }

    fn adler32(bytes: &[u8]) -> u32 {
        const MOD: u32 = 65_521;
        let mut a = 1u32;
        let mut b = 0u32;
        for &byte in bytes {
            a = (a + u32::from(byte)) % MOD;
            b = (b + a) % MOD;
        }
        (b << 16) | a
    }

    fn push_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let crc_start = out.len();
        out.extend_from_slice(chunk_type);
        out.extend_from_slice(data);
        let crc = crc32(&out[crc_start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }

    fn encode_rgba_png(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
        let w = width as usize;
        let h = height as usize;
        let row_bytes = w * 4;
        let mut scanlines = Vec::with_capacity(h * (row_bytes + 1));
        for y in 0..h {
            scanlines.push(0u8); // filter type 0 (None)
            let start = y * row_bytes;
            if let Some(row) = rgba.get(start..start + row_bytes) {
                scanlines.extend_from_slice(row);
            }
        }

        // Single uncompressed stored zlib block (32x32x4 + 32 = 4128 bytes <= 65535).
        let raw_len = scanlines.len() as u16;
        let nlen = !raw_len;
        let mut zlib = Vec::with_capacity(2 + 5 + scanlines.len() + 4);
        zlib.extend_from_slice(&[0x78, 0x01]); // CMF, FLG (no preset dict, fastest)
        zlib.push(0x01); // BFINAL=1, BTYPE=00 (stored)
        zlib.extend_from_slice(&raw_len.to_le_bytes());
        zlib.extend_from_slice(&nlen.to_le_bytes());
        zlib.extend_from_slice(&scanlines);
        zlib.extend_from_slice(&adler32(&scanlines).to_be_bytes());

        let mut ihdr = [0u8; 13];
        ihdr[0..4].copy_from_slice(&width.to_be_bytes());
        ihdr[4..8].copy_from_slice(&height.to_be_bytes());
        ihdr[8] = 8; // bit depth
        ihdr[9] = 6; // RGBA
        ihdr[10] = 0; // compression
        ihdr[11] = 0; // filter
        ihdr[12] = 0; // interlace

        let mut png = Vec::with_capacity(8 + 25 + 12 + zlib.len() + 12);
        png.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        push_png_chunk(&mut png, b"IHDR", &ihdr);
        push_png_chunk(&mut png, b"IDAT", &zlib);
        push_png_chunk(&mut png, b"IEND", &[]);
        png
    }

    fn base64_encode(bytes: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let b0 = u32::from(chunk[0]);
            let b1 = u32::from(chunk.get(1).copied().unwrap_or(0));
            let b2 = u32::from(chunk.get(2).copied().unwrap_or(0));
            let triple = (b0 << 16) | (b1 << 8) | b2;
            out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
            if chunk.len() > 1 {
                out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
            } else {
                out.push('=');
            }
            if chunk.len() > 2 {
                out.push(TABLE[(triple & 0x3F) as usize] as char);
            } else {
                out.push('=');
            }
        }
        out
    }

    fn is_safe_rel_asset_path(rel: &str) -> bool {
        let trimmed = rel.trim().replace('/', "\\");
        if trimmed.is_empty() || trimmed.starts_with('\\') || trimmed.contains(':') {
            return false;
        }
        if trimmed.chars().any(char::is_control) {
            return false;
        }
        !trimmed
            .split('\\')
            .any(|seg| seg.is_empty() || seg == "." || seg == "..")
    }

    fn extract_xml_tag_value(xml: &str, tag_local: &str) -> Option<String> {
        let lower = xml.to_ascii_lowercase();
        let target_lower = tag_local.to_ascii_lowercase();
        let open_needle = format!("<{target_lower}>");
        let close_needle = format!("</{target_lower}>");
        let pos = lower.find(&open_needle)?;
        let start = pos + open_needle.len();
        let end_rel = lower.get(start..)?.find(&close_needle)?;
        let raw = unescape_xml(xml.get(start..start + end_rel)?.trim());
        (!raw.is_empty()).then_some(raw)
    }

    fn extract_xml_attr_value(xml: &str, attr_name: &str) -> Option<String> {
        let lower = xml.to_ascii_lowercase();
        let needle = format!("{}=", attr_name.to_ascii_lowercase());
        let mut search_from = 0usize;
        while let Some(rel) = lower.get(search_from..).and_then(|s| s.find(&needle)) {
            let pos = search_from + rel;
            let prev_ok = pos == 0
                || lower
                    .as_bytes()
                    .get(pos - 1)
                    .is_some_and(|b| b.is_ascii_whitespace());
            if prev_ok {
                let after_eq = xml.get(pos + needle.len()..)?;
                let mut chars = after_eq.chars();
                let quote = chars.next()?;
                if quote == '"' || quote == '\'' {
                    let rest = chars.as_str();
                    if let Some(close) = rest.find(quote) {
                        let val = unescape_xml(rest.get(..close)?.trim());
                        if !val.is_empty() {
                            return Some(val);
                        }
                    }
                }
            }
            search_from = pos + needle.len();
        }
        None
    }

    fn score_appx_png_candidate(file_name_lower: &str, stem_lower: &str) -> Option<i32> {
        if !file_name_lower.ends_with(".png") {
            return None;
        }
        let matches_stem = file_name_lower == format!("{stem_lower}.png")
            || file_name_lower.starts_with(&format!("{stem_lower}."));
        if !matches_stem {
            return None;
        }
        let mut score = 50i32;
        if file_name_lower.contains("contrast-white") || file_name_lower.contains("contrast-black")
        {
            score -= 40;
        }
        if file_name_lower.contains("targetsize-32") {
            score += 40;
        } else if file_name_lower.contains("targetsize-44")
            || file_name_lower.contains("targetsize-48")
        {
            score += 36;
        } else if file_name_lower.contains("targetsize-64")
            || file_name_lower.contains("targetsize-36")
            || file_name_lower.contains("targetsize-30")
            || file_name_lower.contains("targetsize-24")
        {
            score += 30;
        } else if file_name_lower.contains("scale-100") {
            score += 28;
        } else if file_name_lower.contains("scale-125") || file_name_lower.contains("scale-150") {
            score += 24;
        } else if file_name_lower.contains("scale-200") {
            score += 20;
        } else if file_name_lower == format!("{stem_lower}.png") {
            score += 25;
        }
        if file_name_lower.contains("altform-unplated") {
            score += 6;
        }
        Some(score)
    }

    fn read_png_as_data_url(path: &Path) -> Option<String> {
        let meta = fs::symlink_metadata(path).ok()?;
        if is_reparse_point(&meta) || !meta.is_file() {
            return None;
        }
        let len = meta.len();
        if !(8..=MAX_PNG_ASSET_BYTES).contains(&len) {
            return None;
        }
        let bytes = fs::read(path).ok()?;
        if !bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
            return None;
        }
        Some(format!("data:image/png;base64,{}", base64_encode(&bytes)))
    }

    fn pick_best_appx_png_variant(pkg_root: &Path, rel_path: &str) -> Option<PathBuf> {
        if !is_safe_rel_asset_path(rel_path) {
            return None;
        }
        let norm_rel = rel_path.trim().replace('/', "\\");
        let exact = pkg_root.join(&norm_rel);
        if let Ok(meta) = fs::symlink_metadata(&exact) {
            if !is_reparse_point(&meta)
                && meta.is_file()
                && meta.len() >= 8
                && meta.len() <= MAX_PNG_ASSET_BYTES
                && exact
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("png"))
            {
                return Some(exact);
            }
        }
        let parent = exact.parent()?;
        let stem = exact
            .file_stem()
            .and_then(|s| s.to_str())?
            .to_ascii_lowercase();
        let pmeta = fs::symlink_metadata(parent).ok()?;
        if is_reparse_point(&pmeta) || !pmeta.is_dir() {
            return None;
        }
        let rd = fs::read_dir(parent).ok()?;
        let mut best: Option<(i32, PathBuf)> = None;
        for entry in rd.take(256).flatten() {
            let p = entry.path();
            let Ok(m) = fs::symlink_metadata(&p) else {
                continue;
            };
            if is_reparse_point(&m)
                || !m.is_file()
                || m.len() < 8
                || m.len() > MAX_PNG_ASSET_BYTES
            {
                continue;
            }
            let fname_lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let Some(score) = score_appx_png_candidate(&fname_lower, &stem) else {
                continue;
            };
            if best.as_ref().is_none_or(|(b_score, _)| score > *b_score) {
                best = Some((score, p));
            }
        }
        best.map(|(_, p)| p)
    }

    fn find_appx_icon_png(app_id: &str, install_location: Option<&str>) -> Option<PathBuf> {
        let pkg_root = install_location
            .map(expand_env_vars)
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(|| {
                let pfn = app_id.strip_prefix("windows_app:")?;
                if !is_valid_appx_pfn(pfn) {
                    return None;
                }
                let subkey = format!(r"{APPX_PACKAGES_SUBKEY}\{pfn}");
                let k = RegKeyGuard::open(HKEY_CURRENT_USER, &subkey, KEY_READ)?;
                let folder = reg_read_string(k.as_raw(), "PackageRootFolder", true)?;
                let pb = PathBuf::from(folder);
                pb.is_dir().then_some(pb)
            })?;
        let root_meta = fs::symlink_metadata(&pkg_root).ok()?;
        if is_reparse_point(&root_meta) || !root_meta.is_dir() {
            return None;
        }

        let manifest_path = pkg_root.join("AppxManifest.xml");
        if let Ok(mm) = fs::symlink_metadata(&manifest_path) {
            if !is_reparse_point(&mm) && mm.is_file() && mm.len() <= MAX_TEXT_FILE_BYTES {
                if let Ok(raw_bytes) = fs::read(&manifest_path) {
                    let xml = decode_xml_text(&raw_bytes);
                    let candidates = [
                        extract_xml_attr_value(&xml, "Square44x44Logo"),
                        extract_xml_attr_value(&xml, "Square150x150Logo"),
                        extract_xml_tag_value(&xml, "Logo"),
                    ];
                    for rel_opt in candidates.into_iter().flatten() {
                        if let Some(png) = pick_best_appx_png_variant(&pkg_root, &rel_opt) {
                            return Some(png);
                        }
                    }
                }
            }
        }

        // Fallback: check Assets\ and Images\ for Square44x44Logo / StoreLogo PNGs.
        let mut best: Option<(i32, PathBuf)> = None;
        for dir_name in ["Assets", "Images"] {
            let dir = pkg_root.join(dir_name);
            let Ok(dm) = fs::symlink_metadata(&dir) else {
                continue;
            };
            if is_reparse_point(&dm) || !dm.is_dir() {
                continue;
            }
            let Ok(rd) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in rd.take(256).flatten() {
                let p = entry.path();
                let Ok(m) = fs::symlink_metadata(&p) else {
                    continue;
                };
                if is_reparse_point(&m)
                    || !m.is_file()
                    || m.len() < 8
                    || m.len() > MAX_PNG_ASSET_BYTES
                {
                    continue;
                }
                let fname = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if !fname.ends_with(".png") {
                    continue;
                }
                let base_score = if fname.contains("square44x44logo") {
                    100
                } else if fname.contains("storelogo") {
                    80
                } else {
                    continue;
                };
                let mut score = base_score;
                if fname.contains("contrast-white") || fname.contains("contrast-black") {
                    score -= 40;
                }
                if fname.contains("targetsize-32") || fname.contains("scale-100") {
                    score += 20;
                } else if fname.contains("targetsize-44") || fname.contains("targetsize-48") {
                    score += 15;
                }
                if best.as_ref().is_none_or(|(b_score, _)| score > *b_score) {
                    best = Some((score, p));
                }
            }
        }
        best.map(|(_, p)| p)
    }

    fn extract_icon_data_url(
        app_id: &str,
        display_icon: Option<&str>,
        install_location: Option<&str>,
    ) -> Option<String> {
        if let Some((path, idx)) = display_icon.and_then(parse_display_icon_spec) {
            if let Some(hicon) = extract_hicon(&path, idx) {
                if let Some(rgba) = hicon_to_rgba32(hicon.0) {
                    let png = encode_rgba_png(&rgba, ICON_SIZE as u32, ICON_SIZE as u32);
                    return Some(format!("data:image/png;base64,{}", base64_encode(&png)));
                }
            }
        }

        let is_appx = app_id.starts_with("windows_app:")
            || install_location.is_some_and(|loc| {
                Path::new(&expand_env_vars(loc))
                    .join("AppxManifest.xml")
                    .is_file()
            });
        if is_appx {
            if let Some(png_path) = find_appx_icon_png(app_id, install_location) {
                if let Some(url) = read_png_as_data_url(&png_path) {
                    return Some(url);
                }
            }
        }

        let loc = install_location?;
        let exe = find_best_exe_in_dir(Path::new(&expand_env_vars(loc)))?;
        let exe_str = exe.to_string_lossy();
        let hicon = extract_hicon(&exe_str, 0)?;
        let rgba = hicon_to_rgba32(hicon.0)?;
        let png = encode_rgba_png(&rgba, ICON_SIZE as u32, ICON_SIZE as u32);
        Some(format!("data:image/png;base64,{}", base64_encode(&png)))
    }

    pub(super) fn get_app_icons(
        requests: Vec<(String, Option<String>, Option<String>)>,
    ) -> HashMap<String, String> {
        let mut results = HashMap::new();
        let mut missing = Vec::new();

        if let Ok(cache) = icon_cache().lock() {
            for (app_id, display_icon, install_location) in requests.into_iter().take(MAX_ICON_BATCH) {
                if let Some(cached) = cache.get(&app_id) {
                    if let Some(url) = cached {
                        results.insert(app_id, url.clone());
                    }
                } else {
                    missing.push((app_id, display_icon, install_location));
                }
            }
        } else {
            missing.extend(requests.into_iter().take(MAX_ICON_BATCH));
        }

        if missing.is_empty() {
            return results;
        }

        let mut newly_extracted = Vec::with_capacity(missing.len());
        for (app_id, display_icon, install_location) in missing {
            let url = extract_icon_data_url(
                &app_id,
                display_icon.as_deref(),
                install_location.as_deref(),
            );
            newly_extracted.push((app_id, url));
        }

        if let Ok(mut cache) = icon_cache().lock() {
            for (app_id, url_opt) in newly_extracted {
                if let Some(ref url) = url_opt {
                    results.insert(app_id.clone(), url.clone());
                }
                cache.insert(app_id, url_opt);
            }
        } else {
            for (app_id, url_opt) in newly_extracted {
                if let Some(url) = url_opt {
                    results.insert(app_id, url);
                }
            }
        }

        results
    }

    // -----------------------------------------------------------------------
    // 3. Native Uninstaller Runner
    // -----------------------------------------------------------------------

    fn is_valid_appx_pfn(pfn: &str) -> bool {
        !pfn.is_empty()
            && pfn.len() <= 255
            && pfn
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    }

    fn shell_open_uri(uri: &str) -> Result<(), String> {
        let verb = wide_null("open");
        let target = wide_null(uri);
        let rc = unsafe {
            ShellExecuteW(
                null_mut(),
                verb.as_ptr(),
                target.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        };
        if (rc as isize) > 32 {
            Ok(())
        } else {
            Err(format!(
                "ShellExecuteW failed to launch URI (code {}).",
                rc as isize
            ))
        }
    }

    pub(super) fn run_native_uninstaller(
        app: InstalledApp,
        create_restore_point_first: bool,
        use_quiet: bool,
    ) -> Result<UninstallLaunchResult, String> {
        let restore_point_message = if create_restore_point_first {
            let rp = create_restore_point(&format!("Before uninstalling {}", app.display_name));
            Some(rp.message)
        } else {
            None
        };

        let parsed = if app.source == AppSource::WindowsApp {
            let pfn = app
                .appx_package_full_name
                .clone()
                .or_else(|| {
                    app.uninstall_string
                        .as_deref()
                        .and_then(|s| s.strip_prefix("appx:"))
                        .map(str::to_string)
                })
                .ok_or_else(|| "Windows Store package is missing its PackageFullName.".to_string())?;
            ParsedUninstallCommand::AppX {
                package_full_name: pfn,
            }
        } else {
            let raw = if use_quiet {
                app.quiet_uninstall_string
                    .as_deref()
                    .or(app.uninstall_string.as_deref())
            } else {
                app.uninstall_string.as_deref()
            }
            .ok_or_else(|| format!("No uninstall command is registered for '{}'.", app.display_name))?;

            if let Some(pfn) = raw.strip_prefix("appx:") {
                ParsedUninstallCommand::AppX {
                    package_full_name: pfn.to_string(),
                }
            } else {
                parse_uninstall_command(raw)
                    .ok_or_else(|| format!("Could not safely parse uninstall command: {raw}"))?
            }
        };

        match parsed {
            ParsedUninstallCommand::SteamUri { app_id } => {
                if app_id == 0 {
                    return Err("Invalid Steam AppID (0).".to_string());
                }
                shell_open_uri(&format!("steam://uninstall/{app_id}"))?;
                Ok(UninstallLaunchResult {
                    restore_point_message,
                    mode: "steam".to_string(),
                    launched: true,
                    waited_for_exit: false,
                    exit_code: None,
                    message: "Steam uninstall dialog opened. Complete it in Steam, then click Scan Leftovers."
                        .to_string(),
                })
            }
            ParsedUninstallCommand::AppX { package_full_name } => {
                if !is_valid_appx_pfn(&package_full_name) {
                    return Err("Blocked: invalid AppX PackageFullName characters.".to_string());
                }
                let ps_exe = crate::system32_exe(r"WindowsPowerShell\v1.0\powershell.exe");
                let script = format!(
                    "Remove-AppxPackage -Package '{package_full_name}' -ErrorAction Stop"
                );
                let output = Command::new(ps_exe)
                    .args(["-NoProfile", "-NonInteractive", "-Command", &script])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    .map_err(|e| format!("Failed to invoke Remove-AppxPackage: {e}"))?;
                let code = output.status.code();
                if output.status.success() {
                    Ok(UninstallLaunchResult {
                        restore_point_message,
                        mode: "appx".to_string(),
                        launched: true,
                        waited_for_exit: true,
                        exit_code: code,
                        message: format!(
                            "Removed Windows app package '{package_full_name}'. Click Scan Leftovers to check remnants."
                        ),
                    })
                } else {
                    let stderr = crate::decode_oem_output(&output.stderr);
                    let detail = stderr.trim();
                    Ok(UninstallLaunchResult {
                        restore_point_message,
                        mode: "appx".to_string(),
                        launched: true,
                        waited_for_exit: true,
                        exit_code: code,
                        message: if detail.is_empty() {
                            format!(
                                "Remove-AppxPackage exited with code {}.",
                                code.map(|c| c.to_string()).unwrap_or_else(|| "unknown".into())
                            )
                        } else {
                            format!("Remove-AppxPackage failed: {detail}")
                        },
                    })
                }
            }
            ParsedUninstallCommand::MsiExec {
                product_code,
                extra_args,
            } => {
                let code = extract_msi_product_code(&product_code)
                    .ok_or_else(|| "Invalid MSI product code GUID.".to_string())?;
                let msiexec = crate::system32_exe("msiexec.exe");
                let mut cmd = Command::new(msiexec);
                cmd.arg("/x").arg(&code);
                let mut has_quiet_flag = false;
                for arg in extra_args {
                    let lower = arg.to_ascii_lowercase();
                    let is_quiet = lower.starts_with("/q") || lower.starts_with("-q");
                    if is_quiet {
                        if !use_quiet {
                            continue;
                        }
                        has_quiet_flag = true;
                    }
                    cmd.arg(arg);
                }
                if use_quiet && !has_quiet_flag {
                    cmd.arg("/qn");
                }
                if use_quiet {
                    cmd.creation_flags(CREATE_NO_WINDOW);
                }
                let status = cmd
                    .status()
                    .map_err(|e| format!("Failed to launch msiexec.exe: {e}"))?;
                let exit_code = status.code();
                let msg = match exit_code {
                    Some(0) => "MSI uninstaller finished successfully. Click Scan Leftovers to review remnants.".to_string(),
                    Some(3010) => "MSI uninstaller succeeded (reboot recommended to finish removing files).".to_string(),
                    Some(1602) => "MSI uninstall was canceled by the user.".to_string(),
                    Some(c) => format!("MSI uninstaller exited with code {c}. Click Scan Leftovers when ready."),
                    None => "MSI uninstaller terminated without an exit code.".to_string(),
                };
                Ok(UninstallLaunchResult {
                    restore_point_message,
                    mode: "msi".to_string(),
                    launched: true,
                    waited_for_exit: true,
                    exit_code,
                    message: msg,
                })
            }
            ParsedUninstallCommand::Executable { program, args } => {
                let expanded_prog = expand_env_vars(&program);
                if (expanded_prog.contains('\\') || expanded_prog.contains('/'))
                    && !Path::new(&expanded_prog).is_file()
                {
                    return Err(format!(
                        "Uninstaller executable not found: '{expanded_prog}'."
                    ));
                }
                let mut cmd = Command::new(&expanded_prog);
                cmd.args(args);
                if use_quiet {
                    cmd.creation_flags(CREATE_NO_WINDOW);
                }
                let mut child = cmd.spawn().map_err(|e| {
                    if e.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED_CODE) {
                        "This uninstaller requires Administrator elevation. Relaunch Mafius Tweaking Util as Administrator."
                            .to_string()
                    } else {
                        format!("Failed to launch uninstaller '{expanded_prog}': {e}")
                    }
                })?;
                let status = child
                    .wait()
                    .map_err(|e| format!("Failed while waiting for uninstaller to exit: {e}"))?;
                let exit_code = status.code();
                let msg = if status.success() {
                    "Uninstaller process exited cleanly. If it opened a helper wizard, finish it first, then click Scan Leftovers."
                        .to_string()
                } else {
                    format!(
                        "Uninstaller exited with code {}. If a helper window is still open, complete it before clicking Scan Leftovers.",
                        exit_code.map(|c| c.to_string()).unwrap_or_else(|| "unknown".into())
                    )
                };
                Ok(UninstallLaunchResult {
                    restore_point_message,
                    mode: "exe".to_string(),
                    launched: true,
                    waited_for_exit: true,
                    exit_code,
                    message: msg,
                })
            }
        }
    }

    // -----------------------------------------------------------------------
    // 4. Parallel Multi-Tier Leftover Scanner + MSI + Restart Manager
    // -----------------------------------------------------------------------

    fn norm_path_cmp(raw: &str) -> Option<String> {
        let trimmed = raw.trim().trim_matches('"').replace('/', "\\");
        let stripped = trimmed
            .strip_prefix(r"\\?\")
            .unwrap_or(&trimmed)
            .trim_end_matches('\\')
            .to_ascii_lowercase();
        if stripped.len() >= 3
            && stripped.as_bytes()[0].is_ascii_alphabetic()
            && stripped.as_bytes()[1] == b':'
            && stripped.as_bytes()[2] == b'\\'
        {
            Some(stripped)
        } else {
            None
        }
    }

    fn path_references_install_loc(text: &str, install_loc_norm: &str) -> bool {
        let expanded = expand_env_vars(text);
        let lower = expanded.replace('/', "\\").to_ascii_lowercase();
        let mut search_from = 0usize;
        while let Some(rel) = lower.get(search_from..).and_then(|sub| sub.find(install_loc_norm)) {
            let start = search_from + rel;
            let end = start + install_loc_norm.len();
            let before_ok = start == 0
                || lower
                    .as_bytes()
                    .get(start - 1)
                    .is_some_and(|&b| matches!(b, b'"' | b'\'' | b' ' | b'\t' | b'=' | b'|' | b',' | b';' | b'('));
            let after_ok = match lower.as_bytes().get(end) {
                None => true,
                Some(&b) => matches!(
                    b,
                    b'\\' | b'"' | b'\'' | b' ' | b'\t' | b',' | b';' | b'|' | b')'
                ),
            };
            if before_ok && after_ok {
                return true;
            }
            search_from = start + install_loc_norm.len();
        }
        false
    }

    fn text_references_any_loc(text: &str, loc_norms: &[String]) -> bool {
        loc_norms
            .iter()
            .any(|loc| path_references_install_loc(text, loc))
    }

    fn text_references_exe_stem(text: &str, exe_stems: &[String]) -> bool {
        if exe_stems.is_empty() {
            return false;
        }
        let lower = expand_env_vars(text).replace('/', "\\").to_ascii_lowercase();
        let bytes = lower.as_bytes();
        for stem in exe_stems {
            if stem.len() < 4 {
                continue;
            }
            let needle = format!("{stem}.exe");
            let mut search_from = 0usize;
            while let Some(rel) = lower.get(search_from..).and_then(|sub| sub.find(&needle)) {
                let start = search_from + rel;
                let end = start + needle.len();
                let before_ok = start == 0
                    || bytes.get(start - 1).is_some_and(|&b| {
                        matches!(
                            b,
                            b'\\' | b'"' | b'\'' | b' ' | b'\t' | b'=' | b'|' | b',' | b';' | b'('
                        )
                    });
                let after_ok = match bytes.get(end) {
                    None => true,
                    Some(&b) => matches!(
                        b,
                        b'"' | b'\'' | b' ' | b'\t' | b',' | b';' | b'|' | b')' | b'\0' | b':'
                    ),
                };
                if before_ok && after_ok {
                    return true;
                }
                search_from = start + needle.len();
            }
        }
        false
    }

    fn feature_usage_matches(
        val_name: &str,
        loc_norms: &[String],
        exe_stems: &[String],
        exact_names: &[String],
    ) -> bool {
        if text_references_any_loc(val_name, loc_norms)
            || text_references_exe_stem(val_name, exe_stems)
        {
            return true;
        }
        let lower = val_name.trim().to_ascii_lowercase();
        if lower.starts_with("com.squirrel.") || lower.starts_with("electron.app.") {
            let parts: Vec<&str> = lower.split('.').collect();
            return parts.iter().skip(2).any(|part| {
                part.len() >= 5
                    && (exe_stems.iter().any(|s| s == part)
                        || exact_names.iter().any(|e| e == part))
            });
        }
        false
    }

    fn measure_dir_timed(
        path: &Path,
        max_files: usize,
        max_depth: usize,
        max_duration: Duration,
    ) -> (u64, u64, bool) {
        let start = Instant::now();
        let mut bytes = 0u64;
        let mut files = 0u64;
        let mut truncated = false;
        let mut stack: Vec<(PathBuf, usize)> = vec![(path.to_path_buf(), 0)];
        while let Some((dir, depth)) = stack.pop() {
            if start.elapsed() >= max_duration {
                return (bytes, files, true);
            }
            let Ok(rd) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in rd.flatten() {
                if (files & 0x7F) == 0 && start.elapsed() >= max_duration {
                    return (bytes, files, true);
                }
                let p = entry.path();
                let Ok(meta) = fs::symlink_metadata(&p) else {
                    continue;
                };
                if is_reparse_point(&meta) {
                    continue;
                }
                if meta.is_dir() {
                    if depth < max_depth {
                        stack.push((p, depth + 1));
                    } else {
                        truncated = true;
                    }
                } else if meta.is_file() {
                    files = files.saturating_add(1);
                    bytes = bytes.saturating_add(meta.len());
                    if files as usize >= max_files {
                        return (bytes, files, true);
                    }
                }
            }
        }
        (bytes, files, truncated)
    }

    fn measure_dir_bounded(path: &Path, max_files: usize, max_depth: usize) -> (u64, u64, bool) {
        measure_dir_timed(
            path,
            max_files,
            max_depth,
            Duration::from_millis(DIR_MEASURE_TIMEOUT_MS),
        )
    }

    fn collect_exe_stems_from_dirs(
        initial_stems: &[String],
        candidate_dirs: &[PathBuf],
        other_blocked_stems: &HashSet<String>,
    ) -> Vec<String> {
        let mut stems: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for s in initial_stems {
            let lower = s.trim().to_ascii_lowercase();
            if is_valid_exe_stem(&lower) && seen.insert(lower.clone()) {
                stems.push(lower);
            }
        }

        let mut push_file = |p: &Path| {
            let Some(ext) = p.extension().and_then(|e| e.to_str()) else {
                return;
            };
            if !ext.eq_ignore_ascii_case("exe") {
                return;
            }
            let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
                return;
            };
            let lower = stem.trim().to_ascii_lowercase();
            if lower.starts_with("crash")
                || lower.starts_with("unitycrashhandler")
                || lower.starts_with("vc_redist")
                || lower == "dxsetup"
            {
                return;
            }
            if is_valid_exe_stem(&lower)
                && !other_blocked_stems.contains(&lower)
                && seen.insert(lower.clone())
            {
                stems.push(lower);
            }
        };

        let mut inspected = 0usize;
        for dir in candidate_dirs {
            if inspected >= 64 {
                break;
            }
            let Ok(meta) = fs::symlink_metadata(dir) else {
                continue;
            };
            if is_reparse_point(&meta) || !meta.is_dir() {
                continue;
            }
            let Ok(rd) = fs::read_dir(dir) else {
                continue;
            };
            for entry in rd.flatten() {
                if inspected >= 64 {
                    break;
                }
                inspected += 1;
                let p = entry.path();
                let Ok(em) = fs::symlink_metadata(&p) else {
                    continue;
                };
                if is_reparse_point(&em) {
                    continue;
                }
                if em.is_file() {
                    push_file(&p);
                } else if em.is_dir() {
                    let dname = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    if dname.starts_with("app-") || dname == "bin" {
                        if let Ok(sub_rd) = fs::read_dir(&p) {
                            for sub_entry in sub_rd.take(24).flatten() {
                                let sp = sub_entry.path();
                                if let Ok(sm) = fs::symlink_metadata(&sp) {
                                    if !is_reparse_point(&sm) && sm.is_file() {
                                        push_file(&sp);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        stems
    }

    fn target_exe_stem(target: &str) -> Option<String> {
        let p = Path::new(target);
        let ext = p.extension().and_then(|e| e.to_str())?;
        if !ext.eq_ignore_ascii_case("exe") {
            return None;
        }
        let stem = p.file_stem().and_then(|s| s.to_str())?;
        let lower = stem.trim().to_ascii_lowercase();
        (lower.len() >= 4).then_some(lower)
    }

    struct NewLeftover {
        id: String,
        kind: LeftoverKind,
        hive: Option<RegHive>,
        path: String,
        value_name: Option<String>,
        size_bytes: Option<u64>,
        file_count: Option<u64>,
        confidence: Confidence,
        reason: String,
    }

    impl NewLeftover {
        fn into_item(self) -> LeftoverItem {
            let default_selected = matches!(self.confidence, Confidence::High | Confidence::Medium);
            LeftoverItem {
                id: self.id,
                kind: self.kind,
                hive: self.hive,
                path: self.path,
                value_name: self.value_name,
                size_bytes: self.size_bytes,
                file_count: self.file_count,
                confidence: self.confidence,
                reason: self.reason,
                default_selected,
                locked_by: Vec::new(),
                risk_note: None,
            }
        }
    }

    fn make_fs_item(
        id: String,
        kind: LeftoverKind,
        path: String,
        size_bytes: Option<u64>,
        file_count: Option<u64>,
        confidence: Confidence,
        reason: String,
    ) -> LeftoverItem {
        NewLeftover {
            id,
            kind,
            hive: None,
            path,
            value_name: None,
            size_bytes,
            file_count,
            confidence,
            reason,
        }
        .into_item()
    }

    fn make_reg_item(
        id: String,
        kind: LeftoverKind,
        hive: RegHive,
        path: String,
        value_name: Option<String>,
        confidence: Confidence,
        reason: String,
    ) -> LeftoverItem {
        NewLeftover {
            id,
            kind,
            hive: Some(hive),
            path,
            value_name,
            size_bytes: None,
            file_count: None,
            confidence,
            reason,
        }
        .into_item()
    }

    // --- MSI Shared-Component Lookup ---

    type MsiQueryProductStateWFn = unsafe extern "system" fn(*const u16) -> i32;
    type MsiEnumComponentsWFn = unsafe extern "system" fn(u32, *mut u16) -> u32;
    type MsiGetComponentPathWFn =
        unsafe extern "system" fn(*const u16, *const u16, *mut u16, *mut u32) -> i32;
    type MsiEnumClientsWFn = unsafe extern "system" fn(*const u16, u32, *mut u16) -> u32;

    fn decode_msi_reg_path(raw: &str) -> Option<(RegHive, String, Option<String>)> {
        // MSI registry key paths begin with "00:\" (HKCR), "01:\" (HKCU), "02:\" (HKLM),
        // or 64-bit equivalents "20:\", "21:\", "22:\".
        let prefix = raw.get(..4)?;
        let hive = match prefix {
            "00:\\" | "20:\\" => RegHive::Hkcr,
            "01:\\" | "21:\\" => RegHive::Hkcu,
            "02:\\" | "22:\\" => RegHive::Hklm,
            _ => return None,
        };
        let rest = raw.get(4..)?.trim_start_matches('\\');
        if rest.is_empty() {
            return None;
        }
        if rest.ends_with('\\') {
            return Some((hive, rest.trim_end_matches('\\').to_string(), None));
        }
        if let Some((parent, leaf)) = rest.rsplit_once('\\') {
            if !parent.is_empty() && !leaf.is_empty() {
                return Some((hive, parent.to_string(), Some(leaf.to_string())));
            }
        }
        Some((hive, rest.to_string(), None))
    }

    fn scan_msi_exclusive_components(product_code: &str) -> (Vec<LeftoverItem>, bool) {
        let Some(lib) = LibraryGuard::load_system32("msi.dll") else {
            return (Vec::new(), false);
        };
        let (Some(p_enum_comp), Some(p_get_path), Some(p_enum_clients)) = (
            lib.proc_addr(b"MsiEnumComponentsW\0"),
            lib.proc_addr(b"MsiGetComponentPathW\0"),
            lib.proc_addr(b"MsiEnumClientsW\0"),
        ) else {
            return (Vec::new(), false);
        };
        let enum_comp: MsiEnumComponentsWFn = unsafe { transmute(p_enum_comp) };
        let get_path: MsiGetComponentPathWFn = unsafe { transmute(p_get_path) };
        let enum_clients: MsiEnumClientsWFn = unsafe { transmute(p_enum_clients) };

        let product_w = wide_null(product_code);
        if let Some(p_query_state) = lib.proc_addr(b"MsiQueryProductStateW\0") {
            let query_state: MsiQueryProductStateWFn = unsafe { transmute(p_query_state) };
            let pstate = unsafe { query_state(product_w.as_ptr()) };
            if pstate == INSTALLSTATE_UNKNOWN || pstate == INSTALLSTATE_ABSENT {
                return (Vec::new(), false);
            }
        }
        let mut comp_buf = [0u16; 40];
        let mut path_buf = vec![0u16; 512];
        let mut client_buf = [0u16; 40];
        let mut items = Vec::new();
        let mut truncated = false;
        let mut idx = 0u32;

        while idx < 25_000 {
            let rc = unsafe { enum_comp(idx, comp_buf.as_mut_ptr()) };
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            if rc != ERROR_SUCCESS {
                break;
            }
            idx = idx.saturating_add(1);

            let mut cch = path_buf.len() as u32;
            let state = unsafe {
                get_path(
                    product_w.as_ptr(),
                    comp_buf.as_ptr(),
                    path_buf.as_mut_ptr(),
                    &mut cch,
                )
            };
            if state != INSTALLSTATE_LOCAL && state != INSTALLSTATE_SOURCE {
                continue;
            }
            if cch as usize >= path_buf.len() && cch <= 4096 {
                path_buf.resize(cch as usize + 4, 0);
                let mut cch2 = path_buf.len() as u32;
                let state2 = unsafe {
                    get_path(
                        product_w.as_ptr(),
                        comp_buf.as_ptr(),
                        path_buf.as_mut_ptr(),
                        &mut cch2,
                    )
                };
                if state2 != INSTALLSTATE_LOCAL && state2 != INSTALLSTATE_SOURCE {
                    continue;
                }
            }

            // Shared-component protection: NEVER emit if more than 1 client owns this component.
            let mut client_count = 0u32;
            let mut sole_client_matches = true;
            for c_idx in 0u32..3 {
                let crc = unsafe { enum_clients(comp_buf.as_ptr(), c_idx, client_buf.as_mut_ptr()) };
                if crc == ERROR_NO_MORE_ITEMS {
                    break;
                }
                if crc != ERROR_SUCCESS {
                    sole_client_matches = false;
                    break;
                }
                client_count += 1;
                if client_count == 1 {
                    let cid = utf16_slice_to_string(&client_buf);
                    if !cid.eq_ignore_ascii_case(product_code) {
                        sole_client_matches = false;
                        break;
                    }
                } else {
                    break;
                }
            }
            if client_count > 1 || !sole_client_matches {
                continue;
            }

            let raw_path = utf16_slice_to_string(&path_buf).trim().to_string();
            if raw_path.is_empty() {
                continue;
            }
            if let Some((hive, key_path, val_opt)) = decode_msi_reg_path(&raw_path) {
                let Some(k) = RegKeyGuard::open(hive_root(hive), &key_path, hive_wow64_read_flag(hive)) else {
                    continue;
                };
                if let Some(val_name) = val_opt {
                    if reg_query_raw(k.as_raw(), &val_name).is_some() {
                        items.push(make_reg_item(
                            format!("msi-regv-{}", items.len()),
                            LeftoverKind::RegistryValue,
                            hive,
                            key_path,
                            Some(val_name),
                            Confidence::High,
                            "Exclusive MSI component registry value (sole client)".to_string(),
                        ));
                    }
                } else {
                    items.push(make_reg_item(
                        format!("msi-regk-{}", items.len()),
                        LeftoverKind::RegistryKey,
                        hive,
                        key_path,
                        None,
                        Confidence::High,
                        "Exclusive MSI component registry key (sole client)".to_string(),
                    ));
                }
                continue;
            }

            let p = Path::new(&raw_path);
            let Ok(meta) = fs::symlink_metadata(p) else {
                continue;
            };
            if is_reparse_point(&meta) {
                continue;
            }
            if meta.is_file() {
                items.push(make_fs_item(
                    format!("msi-file-{}", items.len()),
                    LeftoverKind::File,
                    raw_path,
                    Some(meta.len()),
                    Some(1),
                    Confidence::High,
                    "Exclusive MSI component file (sole client)".to_string(),
                ));
            } else if meta.is_dir() {
                let (bytes, files, dir_trunc) = measure_dir_bounded(p, 5_000, 8);
                if dir_trunc {
                    truncated = true;
                }
                items.push(make_fs_item(
                    format!("msi-dir-{}", items.len()),
                    LeftoverKind::Directory,
                    raw_path,
                    Some(bytes),
                    Some(files),
                    Confidence::High,
                    "Exclusive MSI component directory (sole client)".to_string(),
                ));
            }
            if items.len() >= 500 {
                truncated = true;
                break;
            }
        }
        if idx >= 25_000 {
            truncated = true;
        }
        (items, truncated)
    }

    // --- Restart Manager Lock Detection ---

    const CCH_RM_SESSION_KEY: usize = 32;
    const CCH_RM_MAX_APP_NAME: usize = 255;
    const CCH_RM_MAX_SVC_NAME: usize = 63;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RmUniqueProcess {
        dw_process_id: u32,
        process_start_time: FILETIME,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RmProcessInfo {
        process: RmUniqueProcess,
        str_app_name: [u16; CCH_RM_MAX_APP_NAME + 1],
        str_service_short_name: [u16; CCH_RM_MAX_SVC_NAME + 1],
        application_type: i32,
        app_status: u32,
        ts_session_id: u32,
        b_restartable: i32,
    }

    type RmStartSessionFn = unsafe extern "system" fn(*mut u32, u32, *mut u16) -> u32;
    type RmRegisterResourcesFn = unsafe extern "system" fn(
        u32,
        u32,
        *const *const u16,
        u32,
        *const RmUniqueProcess,
        u32,
        *const *const u16,
    ) -> u32;
    type RmGetListFn =
        unsafe extern "system" fn(u32, *mut u32, *mut u32, *mut RmProcessInfo, *mut u32) -> u32;

    fn collect_lock_probe_files_for_item(item: &LeftoverItem, remaining: usize) -> Vec<String> {
        if remaining == 0 {
            return Vec::new();
        }
        match item.kind {
            LeftoverKind::File | LeftoverKind::Shortcut => {
                let p = Path::new(&item.path);
                if let Ok(m) = fs::symlink_metadata(p) {
                    if !is_reparse_point(&m) && m.is_file() {
                        return vec![item.path.clone()];
                    }
                }
                Vec::new()
            }
            LeftoverKind::Directory => {
                let mut exes_dlls = Vec::new();
                let mut others = Vec::new();
                let mut stack = vec![(PathBuf::from(&item.path), 0usize)];
                while let Some((dir, depth)) = stack.pop() {
                    let Ok(rd) = fs::read_dir(&dir) else {
                        continue;
                    };
                    for entry in rd.flatten() {
                        let p = entry.path();
                        let Ok(m) = fs::symlink_metadata(&p) else {
                            continue;
                        };
                        if is_reparse_point(&m) {
                            continue;
                        }
                        if m.is_dir() && depth < 3 {
                            stack.push((p, depth + 1));
                        } else if m.is_file() {
                            let ext = p
                                .extension()
                                .and_then(|e| e.to_str())
                                .map(|s| s.to_ascii_lowercase())
                                .unwrap_or_default();
                            if matches!(ext.as_str(), "exe" | "dll" | "sys") {
                                exes_dlls.push(p.to_string_lossy().to_string());
                                if exes_dlls.len() >= remaining {
                                    return exes_dlls;
                                }
                            } else if others.len() < 4 {
                                others.push(p.to_string_lossy().to_string());
                            }
                        }
                    }
                }
                if exes_dlls.is_empty() {
                    others.into_iter().take(remaining).collect()
                } else {
                    exes_dlls.into_iter().take(remaining).collect()
                }
            }
            _ => Vec::new(),
        }
    }

    fn query_rm_locks(
        rm_start: RmStartSessionFn,
        rm_reg: RmRegisterResourcesFn,
        rm_get: RmGetListFn,
        rm_end: RmEndSessionFn,
        paths: &[String],
    ) -> Vec<String> {
        if paths.is_empty() {
            return Vec::new();
        }
        let mut session = 0u32;
        let mut key = [0u16; CCH_RM_SESSION_KEY + 1];
        if unsafe { rm_start(&mut session, 0, key.as_mut_ptr()) } != ERROR_SUCCESS {
            return Vec::new();
        }
        let _guard = RmSessionGuard {
            handle: session,
            end_fn: rm_end,
            active: true,
        };
        let wide_paths: Vec<Vec<u16>> = paths.iter().map(|p| wide_null(p)).collect();
        let ptrs: Vec<*const u16> = wide_paths.iter().map(|w| w.as_ptr()).collect();
        if unsafe {
            rm_reg(
                session,
                ptrs.len() as u32,
                ptrs.as_ptr(),
                0,
                null(),
                0,
                null(),
            )
        } != ERROR_SUCCESS
        {
            return Vec::new();
        }
        let mut needed = 0u32;
        let mut count = 0u32;
        let mut reboot_reasons = 0u32;
        let rc = unsafe { rm_get(session, &mut needed, &mut count, null_mut(), &mut reboot_reasons) };
        if rc != ERROR_MORE_DATA || needed == 0 {
            return Vec::new();
        }
        let cap = (needed as usize).min(64);
        let mut procs = vec![unsafe { zeroed::<RmProcessInfo>() }; cap];
        let mut actual = cap as u32;
        let rc2 = unsafe {
            rm_get(
                session,
                &mut needed,
                &mut actual,
                procs.as_mut_ptr(),
                &mut reboot_reasons,
            )
        };
        if rc2 != ERROR_SUCCESS && rc2 != ERROR_MORE_DATA {
            return Vec::new();
        }
        let mut names = Vec::new();
        let mut seen = HashSet::new();
        for p in procs.iter().take(actual as usize) {
            let name = utf16_slice_to_string(&p.str_app_name).trim().to_string();
            if !name.is_empty() && seen.insert(name.to_ascii_lowercase()) {
                names.push(name);
            }
        }
        names
    }

    fn populate_restart_manager_locks(items: &mut [LeftoverItem]) {
        let mut batches: Vec<(usize, Vec<String>)> = Vec::new();
        let mut all_paths: Vec<String> = Vec::new();

        for (idx, item) in items.iter().enumerate() {
            if all_paths.len() >= MAX_RM_FILES {
                break;
            }
            if !matches!(
                item.kind,
                LeftoverKind::Directory | LeftoverKind::File | LeftoverKind::Shortcut
            ) {
                continue;
            }
            let remaining = MAX_RM_FILES.saturating_sub(all_paths.len());
            let files = collect_lock_probe_files_for_item(item, remaining.min(16));
            if !files.is_empty() {
                all_paths.extend(files.iter().cloned());
                batches.push((idx, files));
            }
        }
        if all_paths.is_empty() {
            return;
        }

        let Some(lib) = LibraryGuard::load_system32("rstrtmgr.dll") else {
            return;
        };
        let (Some(p_start), Some(p_reg), Some(p_get), Some(p_end)) = (
            lib.proc_addr(b"RmStartSession\0"),
            lib.proc_addr(b"RmRegisterResources\0"),
            lib.proc_addr(b"RmGetList\0"),
            lib.proc_addr(b"RmEndSession\0"),
        ) else {
            return;
        };
        let rm_start: RmStartSessionFn = unsafe { transmute(p_start) };
        let rm_reg: RmRegisterResourcesFn = unsafe { transmute(p_reg) };
        let rm_get: RmGetListFn = unsafe { transmute(p_get) };
        let rm_end: RmEndSessionFn = unsafe { transmute(p_end) };

        // Fast-path: probe all candidate files in one session first.
        let any_locks = query_rm_locks(rm_start, rm_reg, rm_get, rm_end, &all_paths);
        if any_locks.is_empty() {
            return;
        }
        // Only when something is locked, attribute locks precisely per item.
        for (item_idx, files) in batches {
            let lockers = query_rm_locks(rm_start, rm_reg, rm_get, rm_end, &files);
            if !lockers.is_empty() {
                if let Some(item) = items.get_mut(item_idx) {
                    item.locked_by = lockers;
                }
            }
        }
    }

    // --- XML <Command> extractor for Scheduled Tasks ---

    fn decode_xml_text(bytes: &[u8]) -> String {
        if bytes.starts_with(&[0xFF, 0xFE]) {
            decode_utf16_bytes(&bytes[2..])
        } else if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            String::from_utf8_lossy(&bytes[3..]).to_string()
        } else if bytes.len() >= 4 && bytes[1] == 0 && bytes[3] == 0 {
            decode_utf16_bytes(bytes)
        } else {
            String::from_utf8_lossy(bytes).to_string()
        }
    }

    fn unescape_xml(s: &str) -> String {
        s.replace("&amp;", "&")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
    }

    fn extract_task_commands(xml: &str) -> Vec<String> {
        let lower = xml.to_ascii_lowercase();
        let open_tag = "<command>";
        let close_tag = "</command>";
        let mut out = Vec::new();
        let mut pos = 0usize;
        while let Some(rel) = lower.get(pos..).and_then(|sub| sub.find(open_tag)) {
            let content_start = pos + rel + open_tag.len();
            let Some(end_rel) = lower.get(content_start..).and_then(|sub| sub.find(close_tag)) else {
                break;
            };
            if let Some(raw) = xml.get(content_start..content_start + end_rel) {
                let cmd = unescape_xml(raw.trim());
                if !cmd.is_empty() {
                    out.push(cmd);
                }
            }
            pos = content_start + end_rel + close_tag.len();
        }
        out
    }

    // --- Main Scanner ---

    pub(super) fn scan_app_leftovers(
        app: InstalledApp,
        depth: ScanDepth,
        all_apps: Vec<InstalledApp>,
    ) -> Result<LeftoverScanResult, String> {
        let start = Instant::now();

        let mut effective_app = app.clone();
        effective_app.install_location = app
            .install_location
            .as_deref()
            .map(expand_env_vars)
            .filter(|s| !s.trim().is_empty());
        effective_app.display_icon = app
            .display_icon
            .as_deref()
            .map(expand_env_vars)
            .filter(|s| !s.trim().is_empty());
        effective_app.uninstall_string = app
            .uninstall_string
            .as_deref()
            .map(expand_env_vars)
            .filter(|s| !s.trim().is_empty());
        effective_app.quiet_uninstall_string = app
            .quiet_uninstall_string
            .as_deref()
            .map(expand_env_vars)
            .filter(|s| !s.trim().is_empty());

        let fingerprints = build_match_fingerprints(&effective_app, &all_apps);

        let install_loc_raw = derive_effective_install_location(&effective_app, &all_apps);
        let install_loc_norm = install_loc_raw.as_deref().and_then(norm_path_cmp);
        let install_loc_path = install_loc_raw.as_deref().map(PathBuf::from);
        let derived_from_fallback = app
            .install_location
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_none();

        // Discover exact-name directories under %ProgramFiles%, %ProgramFiles(x86)%,
        // and %LOCALAPPDATA%\Programs before spawning workers so shortcuts, services,
        // tasks, FeatureUsage, and exe_stems can correlate against them.
        let mut discovered_program_dirs: Vec<(PathBuf, String)> = Vec::new();
        if !fingerprints.exact_names.is_empty() {
            let mut prog_roots: Vec<(&str, PathBuf)> = Vec::new();
            if let Some(p) = env_dir("ProgramFiles") {
                prog_roots.push(("Program Files", p));
            }
            if let Some(p) = env_dir("ProgramFiles(x86)") {
                prog_roots.push(("Program Files (x86)", p));
            }
            if let Some(p) = env_dir("LOCALAPPDATA") {
                prog_roots.push(("LocalAppData\\Programs", p.join("Programs")));
            }
            for (label, root) in prog_roots {
                let Ok(rm) = fs::symlink_metadata(&root) else {
                    continue;
                };
                if is_reparse_point(&rm) || !rm.is_dir() {
                    continue;
                }
                let Ok(rd) = fs::read_dir(&root) else {
                    continue;
                };
                for entry in rd.take(2_000).flatten() {
                    let p = entry.path();
                    let Ok(meta) = fs::symlink_metadata(&p) else {
                        continue;
                    };
                    if is_reparse_point(&meta) || !meta.is_dir() {
                        continue;
                    }
                    let name = entry.file_name().to_string_lossy().to_string();
                    if !fingerprints.matches_leaf_exact(&name) {
                        continue;
                    }
                    let path_str = p.to_string_lossy().to_string();
                    if install_loc_norm
                        .as_deref()
                        .is_some_and(|n| norm_path_cmp(&path_str).as_deref() == Some(n))
                    {
                        continue;
                    }
                    let probe = make_fs_item(
                        "probe".to_string(),
                        LeftoverKind::Directory,
                        path_str,
                        None,
                        None,
                        Confidence::Medium,
                        String::new(),
                    );
                    if validate_leftover_safe_to_delete(&probe, &app, &all_apps).is_ok() {
                        discovered_program_dirs.push((p, label.to_string()));
                    }
                }
            }
        }

        let mut candidate_dirs: Vec<PathBuf> = Vec::new();
        let mut candidate_loc_norms: Vec<String> = Vec::new();
        if let Some(ref p) = install_loc_path {
            candidate_dirs.push(p.clone());
        }
        if let Some(ref n) = install_loc_norm {
            candidate_loc_norms.push(n.clone());
        }
        for (p, _) in &discovered_program_dirs {
            candidate_dirs.push(p.clone());
            if let Some(n) = norm_path_cmp(&p.to_string_lossy()) {
                if !candidate_loc_norms.contains(&n) {
                    candidate_loc_norms.push(n);
                }
            }
        }

        // Prevent adopting another installed app's executable or brand stem from a directory peek.
        let mut other_blocked_stems: HashSet<String> = HashSet::new();
        for other in &all_apps {
            if other.id == app.id {
                continue;
            }
            let norm = normalize_app_name(&other.display_name);
            if let Some(first) = norm.split_whitespace().next() {
                if first.len() >= 4 {
                    other_blocked_stems.insert(first.to_string());
                }
            }
            if let Some(icon) = other.display_icon.as_deref() {
                if let Some((ip, _)) = parse_display_icon_spec(&expand_env_vars(icon)) {
                    if let Some(st) = target_exe_stem(&ip) {
                        other_blocked_stems.insert(st);
                    }
                }
            }
        }
        let exe_stems = collect_exe_stems_from_dirs(
            &fingerprints.exe_stems,
            &candidate_dirs,
            &other_blocked_stems,
        );

        let include_moderate = matches!(depth, ScanDepth::Moderate | ScanDepth::Advanced);
        let include_advanced = matches!(depth, ScanDepth::Advanced);

        let (
            (mut safe_a, trunc_a),
            (safe_b, trunc_b),
            (safe_c, upgraded_locs, trunc_c),
            safe_d,
            (mod_items, trunc_m),
            (adv_items, trunc_adv),
        ) = std::thread::scope(|s| {
            // Safe Worker A: Effective InstallLocation + ProgramFiles exact matches + residual Uninstall / Steam keys + exclusive MSI components
            let h_a = s.spawn(|| {
                let mut out = Vec::new();
                let mut truncated = false;
                if let Some(ref loc_str) = install_loc_raw {
                    let p = Path::new(loc_str);
                    if let Ok(meta) = fs::symlink_metadata(p) {
                        if !is_reparse_point(&meta) && meta.is_dir() {
                            let (mut bytes, files, dtrunc) = measure_dir_timed(
                                p,
                                50_000,
                                16,
                                Duration::from_millis(DIR_MEASURE_TIMEOUT_MS),
                            );
                            if dtrunc {
                                truncated = true;
                                if let Some(est_kb) = app.estimated_size_kb {
                                    bytes = bytes.max(est_kb.saturating_mul(1024));
                                }
                            }
                            let reason = if derived_from_fallback {
                                "Matched derived InstallLocation (DisplayIcon/UninstallString)"
                                    .to_string()
                            } else {
                                "Matched InstallLocation".to_string()
                            };
                            out.push(make_fs_item(
                                format!("install-{}", out.len()),
                                LeftoverKind::Directory,
                                loc_str.clone(),
                                Some(bytes),
                                Some(files),
                                Confidence::High,
                                reason,
                            ));
                        }
                    }
                }
                for (prog_dir, label) in &discovered_program_dirs {
                    let (bytes, files, dtrunc) = measure_dir_timed(
                        prog_dir,
                        20_000,
                        12,
                        Duration::from_millis(DIR_MEASURE_TIMEOUT_MS),
                    );
                    if dtrunc {
                        truncated = true;
                    }
                    out.push(make_fs_item(
                        format!("progdir-{}", out.len()),
                        LeftoverKind::Directory,
                        prog_dir.to_string_lossy().to_string(),
                        Some(bytes),
                        Some(files),
                        Confidence::Medium,
                        format!("Exact app folder match in {label}"),
                    ));
                }
                if let (Some(hive), Some(ref key_path)) = (app.registry_hive, &app.registry_key_path)
                {
                    if reg_key_exists(hive, key_path) {
                        out.push(make_reg_item(
                            format!("uninstkey-{}", out.len()),
                            LeftoverKind::RegistryKey,
                            hive,
                            key_path.clone(),
                            None,
                            Confidence::High,
                            "Residual uninstall registry entry".to_string(),
                        ));
                    }
                }
                if let Some(steam_app_id) = app.steam_app_id {
                    let hklm_steam_key = format!(r"{UNINSTALL_SUBKEY}\Steam App {steam_app_id}");
                    if reg_key_exists(RegHive::Hklm, &hklm_steam_key) {
                        out.push(make_reg_item(
                            format!("steam-uninst-{steam_app_id}"),
                            LeftoverKind::RegistryKey,
                            RegHive::Hklm,
                            hklm_steam_key,
                            None,
                            Confidence::High,
                            format!("Steam uninstall registry key (AppID {steam_app_id})"),
                        ));
                    }
                    let hkcu_steam_app = format!(r"Software\Valve\Steam\Apps\{steam_app_id}");
                    if reg_key_exists(RegHive::Hkcu, &hkcu_steam_app) {
                        out.push(make_reg_item(
                            format!("steam-app-{steam_app_id}"),
                            LeftoverKind::RegistryKey,
                            RegHive::Hkcu,
                            hkcu_steam_app,
                            None,
                            Confidence::High,
                            format!("Steam user app registry key (AppID {steam_app_id})"),
                        ));
                    }
                }
                if let Some(ref code) = app.msi_product_code {
                    let (msi_items, msi_trunc) = scan_msi_exclusive_components(code);
                    if msi_trunc {
                        truncated = true;
                    }
                    out.extend(msi_items);
                }
                (out, truncated)
            });

            // Safe Worker B: AppData / LocalLow / ProgramData exact name (and <publisher>\<exact_name>)
            let h_b = s.spawn(|| {
                let mut out = Vec::new();
                let mut truncated = false;
                if fingerprints.exact_names.is_empty() {
                    return (out, truncated);
                }
                let mut roots: Vec<(&str, PathBuf)> = Vec::new();
                if let Some(p) = env_dir("LOCALAPPDATA") {
                    roots.push(("LocalAppData", p));
                }
                if let Some(p) = env_dir("APPDATA") {
                    roots.push(("AppData", p));
                }
                if let Some(u) = env_dir("USERPROFILE") {
                    roots.push(("LocalLow", u.join("AppData").join("LocalLow")));
                }
                if let Some(p) = env_dir("ProgramData") {
                    roots.push(("ProgramData", p));
                }
                for (label, root) in roots {
                    let Ok(rm) = fs::symlink_metadata(&root) else {
                        continue;
                    };
                    if is_reparse_point(&rm) || !rm.is_dir() {
                        continue;
                    }
                    let Ok(rd) = fs::read_dir(&root) else {
                        continue;
                    };
                    for (count, entry) in rd.enumerate() {
                        if count >= 2_000 {
                            truncated = true;
                            break;
                        }
                        let Ok(entry) = entry else {
                            continue;
                        };
                        let p = entry.path();
                        let Ok(meta) = fs::symlink_metadata(&p) else {
                            continue;
                        };
                        if is_reparse_point(&meta) || !meta.is_dir() {
                            continue;
                        }
                        let name = entry.file_name().to_string_lossy().to_string();
                        if fingerprints.matches_leaf_exact(&name) {
                            let (bytes, files, dtrunc) = measure_dir_timed(
                                &p,
                                20_000,
                                12,
                                Duration::from_millis(DIR_MEASURE_TIMEOUT_MS),
                            );
                            if dtrunc {
                                truncated = true;
                            }
                            out.push(make_fs_item(
                                format!("appdata-{}", out.len()),
                                LeftoverKind::Directory,
                                p.to_string_lossy().to_string(),
                                Some(bytes),
                                Some(files),
                                Confidence::Medium,
                                format!("Exact app folder match in {label}"),
                            ));
                            continue;
                        }
                        if let Some(ref pub_norm) = fingerprints.publisher_normalized {
                            if normalize_app_name(&name) == *pub_norm {
                                if let Ok(child_rd) = fs::read_dir(&p) {
                                    for (c_idx, child) in child_rd.enumerate() {
                                        if c_idx >= 500 {
                                            truncated = true;
                                            break;
                                        }
                                        let Ok(child) = child else {
                                            continue;
                                        };
                                        let cp = child.path();
                                        let Ok(cm) = fs::symlink_metadata(&cp) else {
                                            continue;
                                        };
                                        if is_reparse_point(&cm) || !cm.is_dir() {
                                            continue;
                                        }
                                        let cname = child.file_name().to_string_lossy().to_string();
                                        if fingerprints.matches_leaf_exact(&cname) {
                                            let (bytes, files, dtrunc) = measure_dir_timed(
                                                &cp,
                                                20_000,
                                                12,
                                                Duration::from_millis(DIR_MEASURE_TIMEOUT_MS),
                                            );
                                            if dtrunc {
                                                truncated = true;
                                            }
                                            out.push(make_fs_item(
                                                format!("appdata-pub-{}", out.len()),
                                                LeftoverKind::Directory,
                                                cp.to_string_lossy().to_string(),
                                                Some(bytes),
                                                Some(files),
                                                Confidence::Medium,
                                                format!(
                                                    "Exact app folder match under publisher in {label}"
                                                ),
                                            ));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                (out, truncated)
            });

            // Safe Worker C: Start Menu & Desktop .lnk shortcuts (target OR exact filename match)
            let h_c = s.spawn(|| {
                let mut out = Vec::new();
                let mut upgraded_locs: Vec<String> = Vec::new();
                let mut truncated = false;
                if candidate_loc_norms.is_empty()
                    && exe_stems.is_empty()
                    && fingerprints.exact_names.is_empty()
                {
                    return (out, upgraded_locs, truncated);
                }
                let mut roots = Vec::new();
                if let Some(p) = env_dir("APPDATA") {
                    roots.push(p.join(r"Microsoft\Windows\Start Menu\Programs"));
                }
                if let Some(p) = env_dir("ProgramData") {
                    roots.push(p.join(r"Microsoft\Windows\Start Menu\Programs"));
                }
                if let Some(p) = env_dir("USERPROFILE") {
                    roots.push(p.join("Desktop"));
                }
                if let Some(p) = env_dir("PUBLIC") {
                    roots.push(p.join("Desktop"));
                }
                let mut scanned_lnks = 0usize;
                for root in roots {
                    let Ok(rm) = fs::symlink_metadata(&root) else {
                        continue;
                    };
                    if is_reparse_point(&rm) || !rm.is_dir() {
                        continue;
                    }
                    let mut stack = vec![(root, 0usize)];
                    while let Some((dir, d)) = stack.pop() {
                        let Ok(rd) = fs::read_dir(&dir) else {
                            continue;
                        };
                        for entry in rd.flatten() {
                            if scanned_lnks >= 1_500 {
                                truncated = true;
                                return (out, upgraded_locs, truncated);
                            }
                            let p = entry.path();
                            let Ok(meta) = fs::symlink_metadata(&p) else {
                                continue;
                            };
                            if is_reparse_point(&meta) {
                                continue;
                            }
                            if meta.is_dir() {
                                if d < 4 {
                                    stack.push((p, d + 1));
                                }
                                continue;
                            }
                            if !meta.is_file() {
                                continue;
                            }
                            let is_lnk = p
                                .extension()
                                .and_then(|e| e.to_str())
                                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
                            if !is_lnk || meta.len() > MAX_TEXT_FILE_BYTES {
                                continue;
                            }
                            scanned_lnks += 1;
                            let target_opt = fs::read(&p)
                                .ok()
                                .and_then(|bytes| parse_lnk_target_path(&bytes));

                            if let Some(ref target) = target_opt {
                                let matched_loc = candidate_loc_norms
                                    .iter()
                                    .find(|loc| path_references_install_loc(target, loc));
                                if let Some(loc) = matched_loc {
                                    if !upgraded_locs.contains(loc) {
                                        upgraded_locs.push(loc.clone());
                                    }
                                    out.push(make_fs_item(
                                        format!("lnk-{}", out.len()),
                                        LeftoverKind::Shortcut,
                                        p.to_string_lossy().to_string(),
                                        Some(meta.len()),
                                        Some(1),
                                        Confidence::High,
                                        format!("Shortcut targets '{target}'"),
                                    ));
                                    continue;
                                }
                                if !Path::new(target).exists()
                                    && target_exe_stem(target)
                                        .is_some_and(|st| exe_stems.contains(&st))
                                {
                                    out.push(make_fs_item(
                                        format!("lnk-{}", out.len()),
                                        LeftoverKind::Shortcut,
                                        p.to_string_lossy().to_string(),
                                        Some(meta.len()),
                                        Some(1),
                                        Confidence::High,
                                        format!("Shortcut targets missing '{target}'"),
                                    ));
                                    continue;
                                }
                            }

                            if let Some(lnk_stem) = p.file_stem().and_then(|s| s.to_str()) {
                                if fingerprints.matches_leaf_exact(lnk_stem) {
                                    out.push(make_fs_item(
                                        format!("lnk-name-{}", out.len()),
                                        LeftoverKind::Shortcut,
                                        p.to_string_lossy().to_string(),
                                        Some(meta.len()),
                                        Some(1),
                                        Confidence::Medium,
                                        "Shortcut filename matches app".to_string(),
                                    ));
                                }
                            }
                        }
                    }
                }
                (out, upgraded_locs, truncated)
            });

            // Safe Worker D: Run / RunOnce startup entries
            let h_d = s.spawn(|| {
                let mut out = Vec::new();
                if candidate_loc_norms.is_empty() {
                    return out;
                }
                let keys: &[(RegHive, &str)] = &[
                    (RegHive::Hkcu, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run"),
                    (
                        RegHive::Hkcu,
                        r"SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce",
                    ),
                    (RegHive::Hklm, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run"),
                    (
                        RegHive::Hklm,
                        r"SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce",
                    ),
                    (
                        RegHive::Hklm,
                        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
                    ),
                    (
                        RegHive::Hklm,
                        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce",
                    ),
                ];
                for &(hive, path) in keys {
                    let Some(k) =
                        RegKeyGuard::open(hive_root(hive), path, hive_wow64_read_flag(hive))
                    else {
                        continue;
                    };
                    for (val_name, reg_type, data) in enum_reg_values(k.as_raw(), 1_000) {
                        if !matches!(reg_type, REG_SZ | REG_EXPAND_SZ) {
                            continue;
                        }
                        let cmd = decode_utf16_bytes(&data);
                        if text_references_any_loc(&cmd, &candidate_loc_norms) {
                            out.push(make_reg_item(
                                format!("run-{}", out.len()),
                                LeftoverKind::StartupEntry,
                                hive,
                                path.to_string(),
                                Some(val_name),
                                Confidence::High,
                                "Startup entry references InstallLocation".to_string(),
                            ));
                        }
                    }
                }
                out
            });

            // Moderate Worker E
            let h_m = s.spawn(|| {
                if !include_moderate {
                    return (Vec::new(), false);
                }
                let mut out = Vec::new();
                let mut truncated = false;

                // 1. Exact SOFTWARE leaf keys (and <publisher>\<exact_name>)
                if !fingerprints.exact_names.is_empty() {
                    let roots: &[(RegHive, &str)] = &[
                        (RegHive::Hkcu, "SOFTWARE"),
                        (RegHive::Hkcu, r"SOFTWARE\WOW6432Node"),
                        (RegHive::Hklm, "SOFTWARE"),
                        (RegHive::Hklm, r"SOFTWARE\WOW6432Node"),
                    ];
                    for &(hive, base) in roots {
                        let Some(k) =
                            RegKeyGuard::open(hive_root(hive), base, hive_wow64_read_flag(hive))
                        else {
                            continue;
                        };
                        let subkeys = enum_subkeys(k.as_raw(), 2_000);
                        if subkeys.len() >= 2_000 {
                            truncated = true;
                        }
                        for sub in subkeys {
                            if fingerprints.matches_leaf_exact(&sub) {
                                out.push(make_reg_item(
                                    format!("swkey-{}", out.len()),
                                    LeftoverKind::RegistryKey,
                                    hive,
                                    format!(r"{base}\{sub}"),
                                    None,
                                    Confidence::Medium,
                                    "Exact app registry key match".to_string(),
                                ));
                                continue;
                            }
                            if let Some(ref pub_norm) = fingerprints.publisher_normalized {
                                if normalize_app_name(&sub) == *pub_norm {
                                    let pub_path = format!(r"{base}\{sub}");
                                    if let Some(pk) = RegKeyGuard::open(
                                        hive_root(hive),
                                        &pub_path,
                                        hive_wow64_read_flag(hive),
                                    ) {
                                        for child in enum_subkeys(pk.as_raw(), 500) {
                                            if fingerprints.matches_leaf_exact(&child) {
                                                out.push(make_reg_item(
                                                    format!("swkey-pub-{}", out.len()),
                                                    LeftoverKind::RegistryKey,
                                                    hive,
                                                    format!(r"{pub_path}\{child}"),
                                                    None,
                                                    Confidence::Medium,
                                                    "Exact app registry key under publisher"
                                                        .to_string(),
                                                ));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // 1b. %USERPROFILE%\Documents\<exact_name> — ALWAYS Confidence::Low + default_selected: false
                    if let Some(user_profile) = env_dir("USERPROFILE") {
                        let docs_dir = user_profile.join("Documents");
                        if let Ok(dm) = fs::symlink_metadata(&docs_dir) {
                            if !is_reparse_point(&dm) && dm.is_dir() {
                                if let Ok(rd) = fs::read_dir(&docs_dir) {
                                    for entry in rd.take(1_000).flatten() {
                                        let p = entry.path();
                                        let Ok(meta) = fs::symlink_metadata(&p) else {
                                            continue;
                                        };
                                        if is_reparse_point(&meta) || !meta.is_dir() {
                                            continue;
                                        }
                                        let name = entry.file_name().to_string_lossy().to_string();
                                        if fingerprints.matches_leaf_exact(&name) {
                                            let (bytes, files, dtrunc) = measure_dir_timed(
                                                &p,
                                                20_000,
                                                12,
                                                Duration::from_millis(DIR_MEASURE_TIMEOUT_MS),
                                            );
                                            if dtrunc {
                                                truncated = true;
                                            }
                                            let mut item = make_fs_item(
                                                format!("docs-{}", out.len()),
                                                LeftoverKind::Directory,
                                                p.to_string_lossy().to_string(),
                                                Some(bytes),
                                                Some(files),
                                                Confidence::Low,
                                                "Exact app folder match in Documents".to_string(),
                                            );
                                            item.default_selected = false;
                                            item.risk_note = Some(
                                                "Inside Documents — may contain user saves, configs, or captures."
                                                    .to_string(),
                                            );
                                            out.push(item);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                if !candidate_loc_norms.is_empty() || !exe_stems.is_empty() {
                    // 2. Orphaned Windows Services
                    let svc_root = r"SYSTEM\CurrentControlSet\Services";
                    if let Some(sk) =
                        RegKeyGuard::open(HKEY_LOCAL_MACHINE, svc_root, KEY_READ | KEY_WOW64_64KEY)
                    {
                        let svcs = enum_subkeys(sk.as_raw(), 2_500);
                        if svcs.len() >= 2_500 {
                            truncated = true;
                        }
                        for svc_name in svcs {
                            if ensure_service_not_protected(&svc_name).is_err() {
                                continue;
                            }
                            let Some(svc_key) = RegKeyGuard::open(
                                sk.as_raw(),
                                &svc_name,
                                KEY_READ | KEY_WOW64_64KEY,
                            ) else {
                                continue;
                            };
                            if let Some(img) = reg_read_string(svc_key.as_raw(), "ImagePath", true)
                            {
                                let matched_loc =
                                    text_references_any_loc(&img, &candidate_loc_norms);
                                let matched_stem = text_references_exe_stem(&img, &exe_stems);
                                if matched_loc || matched_stem {
                                    out.push(make_fs_item(
                                        format!("svc-{}", out.len()),
                                        LeftoverKind::Service,
                                        svc_name,
                                        None,
                                        None,
                                        if matched_loc {
                                            Confidence::High
                                        } else {
                                            Confidence::Medium
                                        },
                                        if matched_loc {
                                            "Service ImagePath references InstallLocation"
                                                .to_string()
                                        } else {
                                            "Service ImagePath matches app executable stem"
                                                .to_string()
                                        },
                                    ));
                                }
                            }
                        }
                    }

                    // 3. Orphaned Scheduled Tasks (excluding Microsoft\)
                    let tasks_dir = crate::system32_exe("Tasks");
                    if let Ok(tm) = fs::symlink_metadata(&tasks_dir) {
                        if !is_reparse_point(&tm) && tm.is_dir() {
                            let mut stack = vec![(tasks_dir, 0usize)];
                            let mut scanned_tasks = 0usize;
                            while let Some((dir, d)) = stack.pop() {
                                let Ok(rd) = fs::read_dir(&dir) else {
                                    continue;
                                };
                                for entry in rd.flatten() {
                                    if scanned_tasks >= 1_500 {
                                        truncated = true;
                                        break;
                                    }
                                    let p = entry.path();
                                    let Ok(meta) = fs::symlink_metadata(&p) else {
                                        continue;
                                    };
                                    if is_reparse_point(&meta) {
                                        continue;
                                    }
                                    if meta.is_dir() {
                                        let name = entry.file_name().to_string_lossy().to_string();
                                        if d == 0 && name.eq_ignore_ascii_case("microsoft") {
                                            continue;
                                        }
                                        if d < 5 {
                                            stack.push((p, d + 1));
                                        }
                                        continue;
                                    }
                                    if !meta.is_file() || meta.len() > MAX_TEXT_FILE_BYTES {
                                        continue;
                                    }
                                    scanned_tasks += 1;
                                    let Ok(bytes) = fs::read(&p) else {
                                        continue;
                                    };
                                    let xml = decode_xml_text(&bytes);
                                    let cmds = extract_task_commands(&xml);
                                    let matched_loc = cmds
                                        .iter()
                                        .any(|c| text_references_any_loc(c, &candidate_loc_norms));
                                    let matched_stem = cmds
                                        .iter()
                                        .any(|c| text_references_exe_stem(c, &exe_stems));
                                    if matched_loc || matched_stem {
                                        out.push(make_fs_item(
                                            format!("task-{}", out.len()),
                                            LeftoverKind::ScheduledTask,
                                            p.to_string_lossy().to_string(),
                                            None,
                                            None,
                                            if matched_loc {
                                                Confidence::High
                                            } else {
                                                Confidence::Medium
                                            },
                                            if matched_loc {
                                                "Scheduled task <Command> references InstallLocation"
                                                    .to_string()
                                            } else {
                                                "Scheduled task <Command> matches app executable stem"
                                                    .to_string()
                                            },
                                        ));
                                    }
                                }
                            }
                        }
                    }

                    // 4. App Paths
                    for &(hive, ap_root) in &[
                        (
                            RegHive::Hklm,
                            r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths",
                        ),
                        (
                            RegHive::Hkcu,
                            r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths",
                        ),
                    ] {
                        let Some(ak) =
                            RegKeyGuard::open(hive_root(hive), ap_root, hive_wow64_read_flag(hive))
                        else {
                            continue;
                        };
                        for sub in enum_subkeys(ak.as_raw(), 1_000) {
                            let sub_path = format!(r"{ap_root}\{sub}");
                            let Some(sk) = RegKeyGuard::open(
                                hive_root(hive),
                                &sub_path,
                                hive_wow64_read_flag(hive),
                            ) else {
                                continue;
                            };
                            let def_val = reg_read_string(sk.as_raw(), "", true).unwrap_or_default();
                            let path_val =
                                reg_read_string(sk.as_raw(), "Path", true).unwrap_or_default();
                            let matched_loc =
                                text_references_any_loc(&def_val, &candidate_loc_norms)
                                    || text_references_any_loc(&path_val, &candidate_loc_norms);
                            let matched_stem = text_references_exe_stem(&sub, &exe_stems)
                                || text_references_exe_stem(&def_val, &exe_stems);
                            if matched_loc || matched_stem {
                                out.push(make_reg_item(
                                    format!("apppath-{}", out.len()),
                                    LeftoverKind::RegistryKey,
                                    hive,
                                    sub_path,
                                    None,
                                    Confidence::Medium,
                                    if matched_loc {
                                        "App Paths entry references InstallLocation".to_string()
                                    } else {
                                        "App Paths entry matches app executable stem".to_string()
                                    },
                                ));
                            }
                        }
                    }

                    // 5. FirewallRules
                    let fw_path = r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules";
                    if let Some(fk) =
                        RegKeyGuard::open(HKEY_LOCAL_MACHINE, fw_path, KEY_READ | KEY_WOW64_64KEY)
                    {
                        let vals = enum_reg_values(fk.as_raw(), 4_000);
                        if vals.len() >= 4_000 {
                            truncated = true;
                        }
                        for (val_name, reg_type, data) in vals {
                            if !matches!(reg_type, REG_SZ | REG_EXPAND_SZ) {
                                continue;
                            }
                            let rule = decode_utf16_bytes(&data);
                            if rule.to_ascii_lowercase().contains("|app=")
                                && (text_references_any_loc(&rule, &candidate_loc_norms)
                                    || text_references_exe_stem(&rule, &exe_stems))
                            {
                                out.push(make_reg_item(
                                    format!("fwrule-{}", out.len()),
                                    LeftoverKind::RegistryValue,
                                    RegHive::Hklm,
                                    fw_path.to_string(),
                                    Some(val_name),
                                    Confidence::Low,
                                    "Firewall rule references app location or executable"
                                        .to_string(),
                                ));
                            }
                        }
                    }
                }

                (out, truncated)
            });

            // Advanced Worker F: fast flat trace checks FIRST (never starved), then Classes with independent 450 ms cap
            let h_adv = s.spawn(|| {
                if !include_advanced {
                    return (Vec::new(), false);
                }
                let mut out = Vec::new();
                let mut truncated = false;

                // 1. AppCompatFlags Store & MuiCache (fast flat checks)
                if !candidate_loc_norms.is_empty() || !exe_stems.is_empty() {
                    for trace_path in [
                        r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store",
                        r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache",
                    ] {
                        if let Some(tk) = RegKeyGuard::open(HKEY_CURRENT_USER, trace_path, KEY_READ)
                        {
                            let vals = enum_reg_values(tk.as_raw(), 3_000);
                            if vals.len() >= 3_000 {
                                truncated = true;
                            }
                            for (val_name, _, _) in vals {
                                if text_references_any_loc(&val_name, &candidate_loc_norms)
                                    || text_references_exe_stem(&val_name, &exe_stems)
                                {
                                    out.push(make_reg_item(
                                        format!("trace-{}", out.len()),
                                        LeftoverKind::RegistryValue,
                                        RegHive::Hkcu,
                                        trace_path.to_string(),
                                        Some(val_name),
                                        Confidence::Low,
                                        "Windows compatibility/UI cache entry matches app"
                                            .to_string(),
                                    ));
                                }
                            }
                        }
                    }
                }

                // 2. Explorer FeatureUsage\AppSwitched (fast flat check)
                if !candidate_loc_norms.is_empty()
                    || !exe_stems.is_empty()
                    || !fingerprints.exact_names.is_empty()
                {
                    let fu_path = r"Software\Microsoft\Windows\CurrentVersion\Explorer\FeatureUsage\AppSwitched";
                    if let Some(fk) = RegKeyGuard::open(HKEY_CURRENT_USER, fu_path, KEY_READ) {
                        let vals = enum_reg_values(fk.as_raw(), 3_000);
                        if vals.len() >= 3_000 {
                            truncated = true;
                        }
                        for (val_name, _, _) in vals {
                            if feature_usage_matches(
                                &val_name,
                                &candidate_loc_norms,
                                &exe_stems,
                                &fingerprints.exact_names,
                            ) {
                                out.push(make_reg_item(
                                    format!("featureusage-{}", out.len()),
                                    LeftoverKind::RegistryValue,
                                    RegHive::Hkcu,
                                    fu_path.to_string(),
                                    Some(val_name),
                                    Confidence::Low,
                                    "Windows Explorer AppSwitched trace matches app".to_string(),
                                ));
                            }
                        }
                    }
                }

                // 3. C:\Windows\Prefetch\<EXE_STEM>-*.pf (fast flat check)
                if !exe_stems.is_empty() {
                    let sysroot =
                        env_dir("SystemRoot").unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
                    let prefetch = sysroot.join("Prefetch");
                    if let Ok(rd) = fs::read_dir(&prefetch) {
                        let upper_stems: Vec<String> =
                            exe_stems.iter().map(|s| s.to_ascii_uppercase()).collect();
                        for entry in rd.take(2_000).flatten() {
                            let fname = entry.file_name().to_string_lossy().to_string();
                            let upper = fname.to_ascii_uppercase();
                            if !upper.ends_with(".PF") {
                                continue;
                            }
                            let matches = upper_stems.iter().any(|stem| {
                                stem.len() >= 4
                                    && (upper.starts_with(&format!("{stem}.EXE-"))
                                        || upper.starts_with(&format!("{stem}-")))
                            });
                            if !matches {
                                continue;
                            }
                            let p = entry.path();
                            let Ok(meta) = fs::symlink_metadata(&p) else {
                                continue;
                            };
                            if is_reparse_point(&meta) || !meta.is_file() {
                                continue;
                            }
                            out.push(make_fs_item(
                                format!("prefetch-{}", out.len()),
                                LeftoverKind::File,
                                p.to_string_lossy().to_string(),
                                Some(meta.len()),
                                Some(1),
                                Confidence::Low,
                                "Prefetch trace matches app executable stem".to_string(),
                            ));
                        }
                    }
                }

                // 4. Classes shell\open\command and DefaultIcon (independent 450 ms budget)
                if !candidate_loc_norms.is_empty() || !exe_stems.is_empty() {
                    let classes_start = Instant::now();
                    let classes_budget = Duration::from_millis(CLASSES_SCAN_TIMEOUT_MS);
                    'classes_loop: for &(hive, classes_root) in &[
                        (RegHive::Hkcu, r"Software\Classes"),
                        (RegHive::Hklm, r"SOFTWARE\Classes"),
                    ] {
                        if classes_start.elapsed() >= classes_budget {
                            truncated = true;
                            break;
                        }
                        let Some(ck) = RegKeyGuard::open(
                            hive_root(hive),
                            classes_root,
                            hive_wow64_read_flag(hive),
                        ) else {
                            continue;
                        };
                        let keys = enum_subkeys(ck.as_raw(), 3_500);
                        if keys.len() >= 3_500 {
                            truncated = true;
                        }
                        for sub in keys {
                            if classes_start.elapsed() >= classes_budget {
                                truncated = true;
                                break 'classes_loop;
                            }
                            let lower = sub.to_ascii_lowercase();
                            if matches!(
                                lower.as_str(),
                                "clsid" | "interface" | "typelib" | "appid" | "wow6432node"
                            ) {
                                continue;
                            }
                            for rel in [r"shell\open\command", "DefaultIcon"] {
                                let full_rel = format!(r"{classes_root}\{sub}\{rel}");
                                if let Some(tk) = RegKeyGuard::open(
                                    hive_root(hive),
                                    &full_rel,
                                    hive_wow64_read_flag(hive),
                                ) {
                                    if let Some(def) = reg_read_string(tk.as_raw(), "", true) {
                                        if text_references_any_loc(&def, &candidate_loc_norms)
                                            || text_references_exe_stem(&def, &exe_stems)
                                        {
                                            out.push(make_reg_item(
                                                format!("class-{}", out.len()),
                                                LeftoverKind::RegistryKey,
                                                hive,
                                                full_rel,
                                                None,
                                                Confidence::Low,
                                                format!(
                                                    "File/protocol class {rel} references app"
                                                ),
                                            ));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                (out, truncated)
            });

            (
                h_a.join().unwrap_or_default(),
                h_b.join().unwrap_or_default(),
                h_c.join().unwrap_or_default(),
                h_d.join().unwrap_or_default(),
                h_m.join().unwrap_or_default(),
                h_adv.join().unwrap_or_default(),
            )
        });

        // Promote discovered Program Files / Programs directories to High confidence when a shortcut targets them (preserving measured size).
        if !upgraded_locs.is_empty() {
            for item in &mut safe_a {
                if item.kind == LeftoverKind::Directory && item.confidence == Confidence::Medium {
                    if let Some(n) = norm_path_cmp(&item.path) {
                        if upgraded_locs.contains(&n) {
                            item.confidence = Confidence::High;
                            item.reason = format!("{} (targeted by shortcut)", item.reason);
                        }
                    }
                }
            }
        }

        let truncated = trunc_a || trunc_b || trunc_c || trunc_m || trunc_adv;
        let mut raw = Vec::with_capacity(
            safe_a.len() + safe_b.len() + safe_c.len() + safe_d.len() + mod_items.len() + adv_items.len(),
        );
        raw.append(&mut safe_a);
        raw.extend(safe_b);
        raw.extend(safe_c);
        raw.extend(safe_d);
        raw.extend(mod_items);
        raw.extend(adv_items);

        // Read-only Restart Manager lock probe before finalizing.
        populate_restart_manager_locks(&mut raw);

        let elapsed_ms = start.elapsed().as_millis() as u64;
        Ok(finalize_leftover_scan(
            &app,
            &all_apps,
            raw,
            depth,
            elapsed_ms,
            truncated,
        ))
    }

    // -----------------------------------------------------------------------
    // 5. Transactional Safe Cleanup, Registry Backup & Restore
    // -----------------------------------------------------------------------

    fn backups_base_dir() -> Result<PathBuf, String> {
        let appdata = env_dir("APPDATA")
            .ok_or_else(|| "%APPDATA% could not be resolved for uninstaller backups.".to_string())?;
        Ok(appdata.join(BACKUPS_REL_DIR))
    }

    fn sanitize_backup_slug(name: &str) -> String {
        let mut slug = String::new();
        for ch in name.chars() {
            if ch.is_ascii_alphanumeric() {
                slug.push(ch.to_ascii_lowercase());
            } else if matches!(ch, ' ' | '-' | '_' | '.') && !slug.ends_with('-') && !slug.is_empty() {
                slug.push('-');
            }
            if slug.len() >= 40 {
                break;
            }
        }
        let trimmed = slug.trim_matches('-');
        if trimmed.is_empty() {
            "app".to_string()
        } else {
            trimmed.to_string()
        }
    }

    fn export_reg_key_recursive(
        hive: RegHive,
        rel_path: &str,
        depth: usize,
        out: &mut Vec<RegBackupKey>,
    ) {
        if depth > MAX_BACKUP_DEPTH || out.len() >= MAX_BACKUP_KEYS {
            return;
        }
        let clean = normalize_reg_rel_path(rel_path);
        let Some(k) = RegKeyGuard::open(hive_root(hive), &clean, hive_wow64_read_flag(hive)) else {
            return;
        };
        let mut values = Vec::new();
        for (name, reg_type, data) in enum_reg_values(k.as_raw(), 2_000) {
            if let Some(val) = raw_to_backup_value(reg_type, &data) {
                let name_opt = (!name.is_empty()).then_some(name);
                values.push((name_opt, val));
            }
        }
        out.push(RegBackupKey {
            hive,
            path: clean.clone(),
            values,
        });
        for sub in enum_subkeys(k.as_raw(), 1_000) {
            if out.len() >= MAX_BACKUP_KEYS {
                break;
            }
            let child_path = format!(r"{clean}\{sub}");
            export_reg_key_recursive(hive, &child_path, depth + 1, out);
        }
    }

    fn export_registry_backup(
        app_name: &str,
        reg_items: &[&LeftoverItem],
    ) -> Result<Option<(PathBuf, PathBuf, usize)>, String> {
        if reg_items.is_empty() {
            return Ok(None);
        }
        let mut keys: Vec<RegBackupKey> = Vec::new();
        let mut entry_count = 0usize;
        for item in reg_items {
            let Some(hive) = item.hive else {
                continue;
            };
            match item.kind {
                LeftoverKind::RegistryKey => {
                    let before = keys.len();
                    export_reg_key_recursive(hive, &item.path, 0, &mut keys);
                    entry_count += keys.len().saturating_sub(before);
                }
                LeftoverKind::RegistryValue | LeftoverKind::StartupEntry => {
                    let Some(ref val_name) = item.value_name else {
                        continue;
                    };
                    let clean = normalize_reg_rel_path(&item.path);
                    let Some(k) =
                        RegKeyGuard::open(hive_root(hive), &clean, hive_wow64_read_flag(hive))
                    else {
                        continue;
                    };
                    if let Some((reg_type, data)) = reg_query_raw(k.as_raw(), val_name) {
                        if let Some(val) = raw_to_backup_value(reg_type, &data) {
                            keys.push(RegBackupKey {
                                hive,
                                path: clean,
                                values: vec![(Some(val_name.clone()), val)],
                            });
                            entry_count += 1;
                        }
                    }
                }
                _ => {}
            }
        }
        if keys.is_empty() {
            return Ok(None);
        }

        let base = backups_base_dir()?;
        fs::create_dir_all(&base)
            .map_err(|e| format!("Failed to create uninstaller backup directory: {e}"))?;
        let now = Utc::now();
        let stamp = now.format("%Y%m%d-%H%M%S").to_string();
        let slug = sanitize_backup_slug(app_name);
        let mut backup_id = format!("{stamp}-{slug}");
        let mut backup_dir = base.join(&backup_id);
        let mut suffix = 2u32;
        while backup_dir.exists() && suffix < 100 {
            backup_id = format!("{stamp}-{slug}-{suffix}");
            backup_dir = base.join(&backup_id);
            suffix += 1;
        }
        fs::create_dir_all(&backup_dir)
            .map_err(|e| format!("Failed to create backup folder '{}': {e}", backup_dir.display()))?;

        let reg_text = render_windows_reg_backup(&keys);
        let reg_bytes = encode_utf16le_with_bom(&reg_text);
        let reg_path = backup_dir.join("registry-backup.reg");
        fs::write(&reg_path, reg_bytes)
            .map_err(|e| format!("Failed to write registry backup file: {e}"))?;

        let summary = UninstallerBackupSummary {
            id: backup_id,
            app_name: app_name.to_string(),
            timestamp_utc: now.to_rfc3339(),
            backup_dir: backup_dir.to_string_lossy().to_string(),
            reg_file_path: Some(reg_path.to_string_lossy().to_string()),
            registry_entry_count: entry_count,
        };
        let manifest_json = serde_json::to_string_pretty(&summary)
            .map_err(|e| format!("Failed to serialize backup manifest: {e}"))?;
        fs::write(backup_dir.join("manifest.json"), manifest_json.as_bytes())
            .map_err(|e| format!("Failed to write backup manifest: {e}"))?;

        Ok(Some((backup_dir, reg_path, entry_count)))
    }

    fn delete_reg_key_native(hive: RegHive, path: &str) -> Result<bool, String> {
        let clean = normalize_reg_rel_path(path);
        let Some((parent, leaf)) = clean.rsplit_once('\\') else {
            return Err("Refusing to delete top-level registry key.".to_string());
        };
        let wow_flag = match hive {
            RegHive::Hklm => KEY_WOW64_64KEY,
            _ => 0,
        };
        let parent_w = wide_null(parent);
        let mut hparent: HKEY = null_mut();
        let rc = unsafe {
            RegOpenKeyExW(
                hive_root(hive),
                parent_w.as_ptr(),
                0,
                DELETE_ACCESS | KEY_ENUMERATE_SUB_KEYS | KEY_QUERY_VALUE | wow_flag,
                &mut hparent,
            )
        };
        if rc == ERROR_FILE_NOT_FOUND {
            return Ok(false);
        }
        if rc != ERROR_SUCCESS || hparent.is_null() {
            return Err(format!("RegOpenKeyExW failed with code {rc}."));
        }
        let _guard = RegKeyGuard(hparent);
        let leaf_w = wide_null(leaf);
        let del_rc = unsafe { RegDeleteTreeW(_guard.as_raw(), leaf_w.as_ptr()) };
        if del_rc == ERROR_SUCCESS {
            Ok(true)
        } else if del_rc == ERROR_FILE_NOT_FOUND {
            Ok(false)
        } else {
            Err(format!("RegDeleteTreeW failed with code {del_rc}."))
        }
    }

    fn delete_reg_value_native(hive: RegHive, path: &str, value_name: &str) -> Result<bool, String> {
        let clean = normalize_reg_rel_path(path);
        let wow_flag = match hive {
            RegHive::Hklm => KEY_WOW64_64KEY,
            _ => 0,
        };
        let path_w = wide_null(&clean);
        let mut hkey: HKEY = null_mut();
        let rc = unsafe {
            RegOpenKeyExW(
                hive_root(hive),
                path_w.as_ptr(),
                0,
                KEY_SET_VALUE | wow_flag,
                &mut hkey,
            )
        };
        if rc == ERROR_FILE_NOT_FOUND {
            return Ok(false);
        }
        if rc != ERROR_SUCCESS || hkey.is_null() {
            return Err(format!("RegOpenKeyExW failed with code {rc}."));
        }
        let _guard = RegKeyGuard(hkey);
        let name_w = wide_null(value_name);
        let del_rc = unsafe { RegDeleteValueW(_guard.as_raw(), name_w.as_ptr()) };
        if del_rc == ERROR_SUCCESS {
            Ok(true)
        } else if del_rc == ERROR_FILE_NOT_FOUND {
            Ok(false)
        } else {
            Err(format!("RegDeleteValueW failed with code {del_rc}."))
        }
    }

    fn delete_service_native(service_name: &str) -> Result<(), String> {
        if !crate::scanner::is_process_elevated() {
            return Err("Administrator elevation is required to stop and delete Windows services.".to_string());
        }
        ensure_service_not_protected(service_name)?;
        let scm_raw = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) };
        if scm_raw.is_null() {
            return Err("OpenSCManagerW failed (SC_MANAGER_CONNECT).".to_string());
        }
        let scm = ScHandleGuard(scm_raw);
        let name_w = wide_null(service_name);
        let svc_raw = unsafe {
            OpenServiceW(
                scm.0,
                name_w.as_ptr(),
                SERVICE_STOP | SERVICE_QUERY_STATUS | DELETE_ACCESS,
            )
        };
        if svc_raw.is_null() {
            return Err(format!("OpenServiceW failed for '{service_name}'."));
        }
        let svc = ScHandleGuard(svc_raw);
        let mut status: SERVICE_STATUS = unsafe { zeroed() };
        if unsafe { QueryServiceStatus(svc.0, &mut status) } != 0
            && status.dwCurrentState != SERVICE_STOPPED
        {
            let _ = unsafe { ControlService(svc.0, SERVICE_CONTROL_STOP, &mut status) };
            for _ in 0..50 {
                std::thread::sleep(Duration::from_millis(100));
                if unsafe { QueryServiceStatus(svc.0, &mut status) } != 0
                    && status.dwCurrentState == SERVICE_STOPPED
                {
                    break;
                }
            }
        }
        if unsafe { DeleteService(svc.0) } == 0 {
            let err = std::io::Error::last_os_error();
            return Err(format!("DeleteService failed for '{service_name}': {err}"));
        }
        Ok(())
    }

    fn to_logical_task_name(raw_path: &str) -> String {
        let trimmed = raw_path.trim().replace('/', "\\");
        let lower = trimmed.to_ascii_lowercase();
        let marker = r"\system32\tasks\";
        if let Some(pos) = lower.find(marker) {
            if let Some(rel) = trimmed.get(pos + marker.len()..) {
                return format!(r"\{}", rel.trim_start_matches('\\'));
            }
        }
        if trimmed.starts_with('\\') {
            trimmed
        } else {
            format!(r"\{trimmed}")
        }
    }

    fn delete_scheduled_task_native(raw_path: &str) -> Result<(), String> {
        if !crate::scanner::is_process_elevated() {
            return Err("Administrator elevation is required to delete scheduled tasks.".to_string());
        }
        let logical = to_logical_task_name(raw_path);
        let schtasks = crate::system32_exe("schtasks.exe");
        let output = Command::new(schtasks)
            .args(["/Delete", "/TN", &logical, "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to invoke schtasks.exe: {e}"))?;
        if output.status.success() {
            Ok(())
        } else {
            let stderr = crate::decode_oem_output(&output.stderr);
            let stdout = crate::decode_oem_output(&output.stdout);
            let detail = if !stderr.trim().is_empty() {
                stderr.trim()
            } else {
                stdout.trim()
            };
            Err(format!("schtasks.exe /Delete failed for '{logical}': {detail}"))
        }
    }

    fn is_lock_like_os_error(code: Option<i32>) -> bool {
        matches!(
            code,
            Some(c)
                if c == ERROR_ACCESS_DENIED as i32
                    || c == ERROR_SHARING_VIOLATION as i32
                    || c == ERROR_LOCK_VIOLATION as i32
        )
    }

    fn is_lock_like_shfileop_code(code: i32) -> bool {
        matches!(code, 0x05 | 0x20 | 0x21 | 0x71 | 0x78)
    }

    fn schedule_reboot_delete(path: &Path) -> Result<(), String> {
        if !crate::scanner::is_process_elevated() {
            return Err("Administrator elevation is required to schedule deletion on reboot.".to_string());
        }
        let path_w = wide_null(&path.to_string_lossy());
        let ok = unsafe { MoveFileExW(path_w.as_ptr(), null(), MOVEFILE_DELAY_UNTIL_REBOOT) };
        if ok != 0 {
            Ok(())
        } else {
            Err(format!(
                "MoveFileExW failed for '{}': {}",
                path.display(),
                std::io::Error::last_os_error()
            ))
        }
    }

    fn delete_file_clear_readonly(path: &Path) -> std::io::Result<u64> {
        let meta = fs::symlink_metadata(path)?;
        if is_reparse_point(&meta) || !meta.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Refusing to delete reparse point or non-file.",
            ));
        }
        let size = meta.len();
        match fs::remove_file(path) {
            Ok(()) => Ok(size),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                let mut perms = meta.permissions();
                if perms.readonly() {
                    #[allow(clippy::permissions_set_readonly_false)]
                    perms.set_readonly(false);
                    if fs::set_permissions(path, perms).is_ok() {
                        if let Ok(recheck) = fs::symlink_metadata(path) {
                            if !is_reparse_point(&recheck) && recheck.is_file() {
                                fs::remove_file(path)?;
                                return Ok(size);
                            }
                        }
                    }
                }
                Err(e)
            }
            Err(e) => Err(e),
        }
    }

    fn delete_dir_safe_recursive(path: &Path) -> (u64, Vec<PathBuf>, Option<std::io::Error>) {
        let mut reclaimed = 0u64;
        let mut locked_files = Vec::new();
        let mut last_err: Option<std::io::Error> = None;

        let Ok(root_meta) = fs::symlink_metadata(path) else {
            return (0, locked_files, None);
        };
        if is_reparse_point(&root_meta) || !root_meta.is_dir() {
            return (0, locked_files, None);
        }

        let mut dirs_post_order = Vec::new();
        let mut stack = vec![path.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = fs::read_dir(&dir) else {
                continue;
            };
            dirs_post_order.push(dir.clone());
            for entry in rd.flatten() {
                let p = entry.path();
                let Ok(m) = fs::symlink_metadata(&p) else {
                    continue;
                };
                if is_reparse_point(&m) {
                    continue;
                }
                if m.is_dir() {
                    stack.push(p);
                } else if m.is_file() {
                    match delete_file_clear_readonly(&p) {
                        Ok(sz) => reclaimed = reclaimed.saturating_add(sz),
                        Err(e) => {
                            if is_lock_like_os_error(e.raw_os_error()) {
                                locked_files.push(p);
                            }
                            last_err = Some(e);
                        }
                    }
                }
            }
        }
        for dir in dirs_post_order.into_iter().rev() {
            let Ok(dm) = fs::symlink_metadata(&dir) else {
                continue;
            };
            if is_reparse_point(&dm) {
                continue;
            }
            if let Err(e) = fs::remove_dir(&dir) {
                last_err = Some(e);
            }
        }
        (reclaimed, locked_files, last_err)
    }

    fn delete_fs_item(
        path: &Path,
        options: &CleanupOptions,
        report: &mut CleanupReport,
    ) {
        let meta = match fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                report.failed.push(CleanupFailure {
                    path: path.to_string_lossy().to_string(),
                    error: e.to_string(),
                });
                return;
            }
        };
        if is_reparse_point(&meta) {
            report.blocked_paths.push(path.to_string_lossy().to_string());
            return;
        }
        let est_bytes = if meta.is_dir() {
            measure_dir_bounded(path, 50_000, 16).0
        } else {
            meta.len()
        };

        if options.move_to_recycle_bin {
            let clean_str = path.to_string_lossy().replace('/', "\\");
            let clean_str = clean_str.strip_prefix(r"\\?\").unwrap_or(&clean_str);
            let from = wide_double_null(clean_str);
            let mut op: SHFILEOPSTRUCTW = unsafe { zeroed() };
            op.wFunc = FO_DELETE;
            op.pFrom = from.as_ptr();
            op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI) as u16;
            let rc = unsafe { SHFileOperationW(&mut op) };
            if rc == 0 && op.fAnyOperationsAborted == 0 {
                report.recycled_count += 1;
                report.reclaimed_bytes = report.reclaimed_bytes.saturating_add(est_bytes);
                return;
            }
            if options.schedule_reboot_for_locked
                && is_lock_like_shfileop_code(rc)
                && crate::scanner::is_process_elevated()
                && schedule_reboot_delete(path).is_ok()
            {
                report
                    .scheduled_on_reboot
                    .push(path.to_string_lossy().to_string());
                return;
            }
            report.failed.push(CleanupFailure {
                path: path.to_string_lossy().to_string(),
                error: format!("SHFileOperationW failed with code 0x{rc:x}."),
            });
            return;
        }

        if meta.is_dir() {
            let (freed, locked_files, err_opt) = delete_dir_safe_recursive(path);
            report.reclaimed_bytes = report.reclaimed_bytes.saturating_add(freed);
            if let Some(err) = err_opt {
                if options.schedule_reboot_for_locked
                    && crate::scanner::is_process_elevated()
                    && !locked_files.is_empty()
                {
                    let mut scheduled_any = false;
                    for lf in locked_files {
                        if schedule_reboot_delete(&lf).is_ok() {
                            report
                                .scheduled_on_reboot
                                .push(lf.to_string_lossy().to_string());
                            scheduled_any = true;
                        }
                    }
                    if scheduled_any {
                        return;
                    }
                }
                report.failed.push(CleanupFailure {
                    path: path.to_string_lossy().to_string(),
                    error: err.to_string(),
                });
            } else {
                report.deleted_count += 1;
            }
        } else {
            match delete_file_clear_readonly(path) {
                Ok(sz) => {
                    report.deleted_count += 1;
                    report.reclaimed_bytes = report.reclaimed_bytes.saturating_add(sz);
                }
                Err(e) => {
                    if options.schedule_reboot_for_locked
                        && is_lock_like_os_error(e.raw_os_error())
                        && crate::scanner::is_process_elevated()
                        && schedule_reboot_delete(path).is_ok()
                    {
                        report
                            .scheduled_on_reboot
                            .push(path.to_string_lossy().to_string());
                        return;
                    }
                    report.failed.push(CleanupFailure {
                        path: path.to_string_lossy().to_string(),
                        error: e.to_string(),
                    });
                }
            }
        }
    }

    pub(super) fn clean_app_leftovers(
        app: InstalledApp,
        selected_items: Vec<LeftoverItem>,
        all_apps: Vec<InstalledApp>,
        options: CleanupOptions,
    ) -> Result<CleanupReport, String> {
        let mut report = CleanupReport {
            backup_dir: None,
            deleted_count: 0,
            recycled_count: 0,
            scheduled_on_reboot: Vec::new(),
            failed: Vec::new(),
            reclaimed_bytes: 0,
            blocked_paths: Vec::new(),
        };

        // Double-enforced safety gate: re-validate EVERY item before touching disk/registry/SCM/tasks.
        let mut approved = Vec::with_capacity(selected_items.len());
        for item in selected_items {
            if validate_leftover_safe_to_delete(&item, &app, &all_apps).is_err() {
                report.blocked_paths.push(item.path);
            } else {
                approved.push(item);
            }
        }

        // Export native UTF-16LE `.reg` backup BEFORE any registry deletion.
        let reg_targets: Vec<&LeftoverItem> = approved
            .iter()
            .filter(|i| {
                matches!(
                    i.kind,
                    LeftoverKind::RegistryKey | LeftoverKind::RegistryValue
                ) || (i.kind == LeftoverKind::StartupEntry && i.hive.is_some())
            })
            .collect();
        if options.create_registry_backup && !reg_targets.is_empty() {
            if let Some((backup_dir, _, _)) = export_registry_backup(&app.display_name, &reg_targets)? {
                report.backup_dir = Some(backup_dir.to_string_lossy().to_string());
            }
        }

        for item in &approved {
            match item.kind {
                LeftoverKind::RegistryKey => {
                    let Some(hive) = item.hive else {
                        report.blocked_paths.push(item.path.clone());
                        continue;
                    };
                    match delete_reg_key_native(hive, &item.path) {
                        Ok(true) => report.deleted_count += 1,
                        Ok(false) => {}
                        Err(err) => report.failed.push(CleanupFailure {
                            path: item.path.clone(),
                            error: err,
                        }),
                    }
                }
                LeftoverKind::RegistryValue => {
                    let Some(hive) = item.hive else {
                        report.blocked_paths.push(item.path.clone());
                        continue;
                    };
                    let Some(ref val_name) = item.value_name else {
                        report.blocked_paths.push(item.path.clone());
                        continue;
                    };
                    match delete_reg_value_native(hive, &item.path, val_name) {
                        Ok(true) => report.deleted_count += 1,
                        Ok(false) => {}
                        Err(err) => report.failed.push(CleanupFailure {
                            path: format!(r"{}\{val_name}", item.path),
                            error: err,
                        }),
                    }
                }
                LeftoverKind::StartupEntry => {
                    if let Some(hive) = item.hive {
                        let Some(ref val_name) = item.value_name else {
                            report.blocked_paths.push(item.path.clone());
                            continue;
                        };
                        match delete_reg_value_native(hive, &item.path, val_name) {
                            Ok(true) => report.deleted_count += 1,
                            Ok(false) => {}
                            Err(err) => report.failed.push(CleanupFailure {
                                path: format!(r"{}\{val_name}", item.path),
                                error: err,
                            }),
                        }
                    } else {
                        delete_fs_item(Path::new(&item.path), &options, &mut report);
                    }
                }
                LeftoverKind::Service => match delete_service_native(&item.path) {
                    Ok(()) => report.deleted_count += 1,
                    Err(err) => report.failed.push(CleanupFailure {
                        path: item.path.clone(),
                        error: err,
                    }),
                },
                LeftoverKind::ScheduledTask => match delete_scheduled_task_native(&item.path) {
                    Ok(()) => report.deleted_count += 1,
                    Err(err) => report.failed.push(CleanupFailure {
                        path: item.path.clone(),
                        error: err,
                    }),
                },
                LeftoverKind::Directory | LeftoverKind::File | LeftoverKind::Shortcut => {
                    delete_fs_item(Path::new(&item.path), &options, &mut report);
                }
            }
        }

        Ok(report)
    }

    pub(super) fn list_uninstaller_backups() -> Result<Vec<UninstallerBackupSummary>, String> {
        let base = backups_base_dir()?;
        if !base.exists() {
            return Ok(Vec::new());
        }
        let Ok(bm) = fs::symlink_metadata(&base) else {
            return Ok(Vec::new());
        };
        if is_reparse_point(&bm) || !bm.is_dir() {
            return Ok(Vec::new());
        }
        let rd = fs::read_dir(&base)
            .map_err(|e| format!("Failed to read uninstaller backup folder: {e}"))?;
        let mut summaries = Vec::new();
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if is_reparse_point(&meta) || !meta.is_dir() {
                continue;
            }
            let manifest = p.join("manifest.json");
            let Ok(mm) = fs::symlink_metadata(&manifest) else {
                continue;
            };
            if is_reparse_point(&mm) || !mm.is_file() || mm.len() > MAX_TEXT_FILE_BYTES {
                continue;
            }
            let Ok(text) = fs::read_to_string(&manifest) else {
                continue;
            };
            let Ok(summary) = serde_json::from_str::<UninstallerBackupSummary>(&text) else {
                continue;
            };
            summaries.push(summary);
        }
        summaries.sort_by(|a, b| {
            b.timestamp_utc
                .cmp(&a.timestamp_utc)
                .then_with(|| b.id.cmp(&a.id))
        });
        Ok(summaries)
    }

    fn is_valid_backup_id(id: &str) -> bool {
        !id.is_empty()
            && id.len() <= 128
            && !id.starts_with('.')
            && !id.contains('/')
            && !id.contains('\\')
            && !id.contains("..")
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    }

    pub(super) fn restore_uninstaller_registry_backup(backup_id: String) -> Result<String, String> {
        if !crate::scanner::is_process_elevated() {
            return Err(
                "Administrator elevation is required to restore registry backups. Relaunch Mafius Tweaking Util as Administrator."
                    .to_string(),
            );
        }
        if !is_valid_backup_id(&backup_id) {
            return Err(format!("Invalid uninstaller backup ID: '{backup_id}'."));
        }
        let base = backups_base_dir()?;
        let base_canon = fs::canonicalize(&base)
            .map_err(|_| "No uninstaller backup directory found.".to_string())?;
        let target_dir = base.join(&backup_id);
        let dir_meta = fs::symlink_metadata(&target_dir)
            .map_err(|_| format!("Backup '{backup_id}' does not exist."))?;
        if is_reparse_point(&dir_meta) || !dir_meta.is_dir() {
            return Err(format!("Backup '{backup_id}' is not a valid directory."));
        }
        let reg_path = target_dir.join("registry-backup.reg");
        let reg_meta = fs::symlink_metadata(&reg_path)
            .map_err(|_| format!("Backup '{backup_id}' does not contain registry-backup.reg."))?;
        if is_reparse_point(&reg_meta) || !reg_meta.is_file() {
            return Err("Backup registry file is invalid or a reparse point.".to_string());
        }
        let reg_canon = fs::canonicalize(&reg_path)
            .map_err(|e| format!("Failed to resolve backup path: {e}"))?;
        if !reg_canon.starts_with(&base_canon) {
            return Err("Blocked: backup path escapes the uninstaller backup directory.".to_string());
        }

        let reg_exe = crate::system32_exe("reg.exe");
        let output = Command::new(reg_exe)
            .arg("import")
            .arg(&reg_path)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to invoke reg.exe import: {e}"))?;
        if output.status.success() {
            Ok(format!("Restored registry backup '{backup_id}'."))
        } else {
            let stderr = crate::decode_oem_output(&output.stderr);
            Err(format!(
                "reg.exe import failed for '{backup_id}': {}",
                stderr.trim()
            ))
        }
    }
}
