use mafius_core::tweaks::gpu_security::{NvDrsBatchRead, NvDrsControl};

/// Native Windows `nvapi64.dll` Driver Settings (DRS) bridge using raw Win32
/// `LoadLibraryExW` (`LOAD_LIBRARY_SEARCH_SYSTEM32`) + `GetProcAddress("nvapi_QueryInterface")`.
/// Gracefully reports `is_available() == false` on AMD/Intel systems without crashing.
#[derive(Default)]
pub struct WindowsNvDrsControl;

impl WindowsNvDrsControl {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(windows)]
mod win_impl {
    use std::ffi::{c_char, c_void, OsStr};
    use std::mem::{size_of, transmute, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};

    // Kernel32 FFI directly — zero Cargo.toml feature changes required.
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(
            lp_lib_file_name: *const u16,
            h_file: *mut c_void,
            dw_flags: u32,
        ) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const c_char) -> *mut c_void;
        fn FreeLibrary(h_lib_module: *mut c_void) -> i32;
    }

    // Verified NVAPI interface IDs (nvapi_QueryInterface).
    const ID_NVAPI_INITIALIZE: u32 = 0x0150_E828;
    const ID_NVAPI_UNLOAD: u32 = 0xD22B_DD7E;
    const ID_NVAPI_DRS_CREATE_SESSION: u32 = 0x0694_D52E;
    const ID_NVAPI_DRS_DESTROY_SESSION: u32 = 0xDAD9_CFF8;
    const ID_NVAPI_DRS_LOAD_SETTINGS: u32 = 0x375D_BD6B;
    const ID_NVAPI_DRS_SAVE_SETTINGS: u32 = 0xFCBC_7E14;
    const ID_NVAPI_DRS_GET_BASE_PROFILE: u32 = 0xDA84_66A0;
    const ID_NVAPI_DRS_FIND_PROFILE_BY_NAME: u32 = 0x7E4A_9A0B;
    const ID_NVAPI_DRS_FIND_APPLICATION_BY_NAME: u32 = 0xEEE5_66B2;
    const ID_NVAPI_DRS_CREATE_PROFILE: u32 = 0xCC17_6068;
    const ID_NVAPI_DRS_CREATE_APPLICATION: u32 = 0x4347_A9DE;
    const ID_NVAPI_DRS_GET_SETTING: u32 = 0x73BF_8338;
    const ID_NVAPI_DRS_SET_SETTING: u32 = 0x577D_D202;
    const ID_NVAPI_DRS_DELETE_PROFILE_SETTING: u32 = 0xE4A2_6362;

    // Verified NVAPI status codes.
    const NVAPI_OK: i32 = 0;
    const NVAPI_SETTING_NOT_FOUND: i32 = -160;
    const NVAPI_PROFILE_NOT_FOUND: i32 = -163;
    const NVAPI_EXECUTABLE_NOT_FOUND: i32 = -167;

    // NVDRS enums.
    const NVDRS_DWORD_TYPE: u32 = 0;
    const NVDRS_CURRENT_PROFILE_LOCATION: u32 = 0;
    const NVDRS_BASE_PROFILE_LOCATION: u32 = 2;

    const NVAPI_UNICODE_STRING_MAX: usize = 2048;
    type NvApiUnicodeString = [u16; NVAPI_UNICODE_STRING_MAX];
    type NvDrsSessionHandle = *mut c_void;
    type NvDrsProfileHandle = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NvDrsBinarySetting {
        value_length: u32,
        value_data: [u8; 4096],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    union NvDrsSettingUnion {
        dword_value: u32,
        binary_value: NvDrsBinarySetting,
        wsz_value: NvApiUnicodeString,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct NvDrsSettingV1 {
        version: u32,
        setting_name: NvApiUnicodeString,
        setting_id: u32,
        setting_type: u32,
        setting_location: u32,
        is_current_predefined: u32,
        is_predefined_valid: u32,
        predefined_value: NvDrsSettingUnion,
        current_value: NvDrsSettingUnion,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct NvDrsProfileV1 {
        version: u32,
        profile_name: NvApiUnicodeString,
        gpu_support: u32,
        is_predefined: u32,
        num_of_apps: u32,
        num_of_settings: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct NvDrsApplicationV1 {
        version: u32,
        is_predefined: u32,
        app_name: NvApiUnicodeString,
        user_friendly_name: NvApiUnicodeString,
        launcher: NvApiUnicodeString,
    }

    fn make_nvapi_version<T>(ver: u32) -> u32 {
        (size_of::<T>() as u32) | (ver << 16)
    }

    fn encode_nvapi_unicode(s: &str) -> NvApiUnicodeString {
        let mut buf: NvApiUnicodeString = [0u16; NVAPI_UNICODE_STRING_MAX];
        for (i, ch) in s.encode_utf16().take(NVAPI_UNICODE_STRING_MAX - 1).enumerate() {
            buf[i] = ch;
        }
        buf
    }

    type FnQueryInterface = unsafe extern "C" fn(u32) -> *mut c_void;
    type FnInitialize = unsafe extern "C" fn() -> i32;
    type FnUnload = unsafe extern "C" fn() -> i32;
    type FnCreateSession = unsafe extern "C" fn(*mut NvDrsSessionHandle) -> i32;
    type FnDestroySession = unsafe extern "C" fn(NvDrsSessionHandle) -> i32;
    type FnLoadSettings = unsafe extern "C" fn(NvDrsSessionHandle) -> i32;
    type FnSaveSettings = unsafe extern "C" fn(NvDrsSessionHandle) -> i32;
    type FnGetBaseProfile =
        unsafe extern "C" fn(NvDrsSessionHandle, *mut NvDrsProfileHandle) -> i32;
    type FnFindProfileByName =
        unsafe extern "C" fn(NvDrsSessionHandle, *const u16, *mut NvDrsProfileHandle) -> i32;
    type FnFindApplicationByName = unsafe extern "C" fn(
        NvDrsSessionHandle,
        *const u16,
        *mut NvDrsProfileHandle,
        *mut NvDrsApplicationV1,
    ) -> i32;
    type FnCreateProfile = unsafe extern "C" fn(
        NvDrsSessionHandle,
        *mut NvDrsProfileV1,
        *mut NvDrsProfileHandle,
    ) -> i32;
    type FnCreateApplication = unsafe extern "C" fn(
        NvDrsSessionHandle,
        NvDrsProfileHandle,
        *mut NvDrsApplicationV1,
    ) -> i32;
    type FnGetSetting = unsafe extern "C" fn(
        NvDrsSessionHandle,
        NvDrsProfileHandle,
        u32,
        *mut NvDrsSettingV1,
    ) -> i32;
    type FnSetSetting = unsafe extern "C" fn(
        NvDrsSessionHandle,
        NvDrsProfileHandle,
        *mut NvDrsSettingV1,
    ) -> i32;
    type FnDeleteProfileSetting =
        unsafe extern "C" fn(NvDrsSessionHandle, NvDrsProfileHandle, u32) -> i32;

    pub(super) struct NvApiSession {
        module: *mut c_void,
        initialized: bool,
        session: NvDrsSessionHandle,
        fn_unload: FnUnload,
        fn_destroy_session: FnDestroySession,
        fn_save_settings: FnSaveSettings,
        fn_get_base_profile: FnGetBaseProfile,
        fn_find_profile_by_name: FnFindProfileByName,
        fn_find_app_by_name: FnFindApplicationByName,
        fn_create_profile: FnCreateProfile,
        fn_create_app: FnCreateApplication,
        fn_get_setting: FnGetSetting,
        fn_set_setting: FnSetSetting,
        fn_delete_setting: FnDeleteProfileSetting,
    }

    impl Drop for NvApiSession {
        fn drop(&mut self) {
            unsafe {
                if !self.session.is_null() {
                    (self.fn_destroy_session)(self.session);
                    self.session = null_mut();
                }
                if self.initialized {
                    (self.fn_unload)();
                    self.initialized = false;
                }
                if !self.module.is_null() {
                    FreeLibrary(self.module);
                    self.module = null_mut();
                }
            }
        }
    }

    unsafe fn resolve_fn<T: Copy>(query: FnQueryInterface, id: u32, name: &str) -> Result<T, String> {
        let ptr = query(id);
        if ptr.is_null() {
            return Err(format!("nvapi64.dll missing interface {name} (0x{id:08X})"));
        }
        Ok(transmute_copy_fn(ptr))
    }

    unsafe fn transmute_copy_fn<T: Copy>(ptr: *mut c_void) -> T {
        std::mem::transmute_copy(&ptr)
    }

    impl NvApiSession {
        pub fn open() -> Result<Self, String> {
            let wide_dll: Vec<u16> = OsStr::new("nvapi64.dll")
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();

            unsafe {
                let module = LoadLibraryExW(
                    wide_dll.as_ptr(),
                    null_mut(),
                    LOAD_LIBRARY_SEARCH_SYSTEM32,
                );
                if module.is_null() {
                    return Err("nvapi64.dll not available (non-NVIDIA GPU or driver missing).".to_string());
                }

                let qi_ptr = GetProcAddress(module, c"nvapi_QueryInterface".as_ptr() as *const c_char);
                if qi_ptr.is_null() {
                    FreeLibrary(module);
                    return Err("nvapi_QueryInterface export not found in nvapi64.dll.".to_string());
                }
                let query: FnQueryInterface = transmute(qi_ptr);

                let init_ptr = query(ID_NVAPI_INITIALIZE);
                let unload_ptr = query(ID_NVAPI_UNLOAD);
                let create_sess_ptr = query(ID_NVAPI_DRS_CREATE_SESSION);
                let destroy_sess_ptr = query(ID_NVAPI_DRS_DESTROY_SESSION);
                let load_settings_ptr = query(ID_NVAPI_DRS_LOAD_SETTINGS);
                let save_settings_ptr = query(ID_NVAPI_DRS_SAVE_SETTINGS);
                if init_ptr.is_null()
                    || unload_ptr.is_null()
                    || create_sess_ptr.is_null()
                    || destroy_sess_ptr.is_null()
                    || load_settings_ptr.is_null()
                    || save_settings_ptr.is_null()
                {
                    FreeLibrary(module);
                    return Err("Required NVAPI DRS core entrypoints missing.".to_string());
                }

                let fn_init: FnInitialize = transmute_copy_fn(init_ptr);
                let fn_unload: FnUnload = transmute_copy_fn(unload_ptr);
                let fn_create_session: FnCreateSession = transmute_copy_fn(create_sess_ptr);
                let fn_destroy_session: FnDestroySession = transmute_copy_fn(destroy_sess_ptr);
                let fn_load_settings: FnLoadSettings = transmute_copy_fn(load_settings_ptr);
                let fn_save_settings: FnSaveSettings = transmute_copy_fn(save_settings_ptr);

                let init_status = fn_init();
                if init_status != NVAPI_OK {
                    FreeLibrary(module);
                    return Err(format!("NvAPI_Initialize failed with status {init_status}."));
                }

                let fn_get_base_profile = match resolve_fn::<FnGetBaseProfile>(
                    query,
                    ID_NVAPI_DRS_GET_BASE_PROFILE,
                    "NvAPI_DRS_GetBaseProfile",
                ) {
                    Ok(f) => f,
                    Err(e) => {
                        fn_unload();
                        FreeLibrary(module);
                        return Err(e);
                    }
                };
                let fn_find_profile_by_name = match resolve_fn::<FnFindProfileByName>(
                    query,
                    ID_NVAPI_DRS_FIND_PROFILE_BY_NAME,
                    "NvAPI_DRS_FindProfileByName",
                ) {
                    Ok(f) => f,
                    Err(e) => {
                        fn_unload();
                        FreeLibrary(module);
                        return Err(e);
                    }
                };
                let fn_find_app_by_name = match resolve_fn::<FnFindApplicationByName>(
                    query,
                    ID_NVAPI_DRS_FIND_APPLICATION_BY_NAME,
                    "NvAPI_DRS_FindApplicationByName",
                ) {
                    Ok(f) => f,
                    Err(e) => {
                        fn_unload();
                        FreeLibrary(module);
                        return Err(e);
                    }
                };
                let fn_create_profile = match resolve_fn::<FnCreateProfile>(
                    query,
                    ID_NVAPI_DRS_CREATE_PROFILE,
                    "NvAPI_DRS_CreateProfile",
                ) {
                    Ok(f) => f,
                    Err(e) => {
                        fn_unload();
                        FreeLibrary(module);
                        return Err(e);
                    }
                };
                let fn_create_app = match resolve_fn::<FnCreateApplication>(
                    query,
                    ID_NVAPI_DRS_CREATE_APPLICATION,
                    "NvAPI_DRS_CreateApplication",
                ) {
                    Ok(f) => f,
                    Err(e) => {
                        fn_unload();
                        FreeLibrary(module);
                        return Err(e);
                    }
                };
                let fn_get_setting = match resolve_fn::<FnGetSetting>(
                    query,
                    ID_NVAPI_DRS_GET_SETTING,
                    "NvAPI_DRS_GetSetting",
                ) {
                    Ok(f) => f,
                    Err(e) => {
                        fn_unload();
                        FreeLibrary(module);
                        return Err(e);
                    }
                };
                let fn_set_setting = match resolve_fn::<FnSetSetting>(
                    query,
                    ID_NVAPI_DRS_SET_SETTING,
                    "NvAPI_DRS_SetSetting",
                ) {
                    Ok(f) => f,
                    Err(e) => {
                        fn_unload();
                        FreeLibrary(module);
                        return Err(e);
                    }
                };
                let fn_delete_setting = match resolve_fn::<FnDeleteProfileSetting>(
                    query,
                    ID_NVAPI_DRS_DELETE_PROFILE_SETTING,
                    "NvAPI_DRS_DeleteProfileSetting",
                ) {
                    Ok(f) => f,
                    Err(e) => {
                        fn_unload();
                        FreeLibrary(module);
                        return Err(e);
                    }
                };

                let mut session: NvDrsSessionHandle = null_mut();
                let cs = fn_create_session(&mut session);
                if cs != NVAPI_OK || session.is_null() {
                    if !session.is_null() {
                        fn_destroy_session(session);
                    }
                    fn_unload();
                    FreeLibrary(module);
                    return Err(format!("NvAPI_DRS_CreateSession failed with status {cs}."));
                }

                let guard = Self {
                    module,
                    initialized: true,
                    session,
                    fn_unload,
                    fn_destroy_session,
                    fn_save_settings,
                    fn_get_base_profile,
                    fn_find_profile_by_name,
                    fn_find_app_by_name,
                    fn_create_profile,
                    fn_create_app,
                    fn_get_setting,
                    fn_set_setting,
                    fn_delete_setting,
                };

                let ls = fn_load_settings(guard.session);
                if ls != NVAPI_OK {
                    return Err(format!("NvAPI_DRS_LoadSettings failed with status {ls}."));
                }
                Ok(guard)
            }
        }

        fn base_profile(&self) -> Result<NvDrsProfileHandle, String> {
            unsafe {
                let mut profile: NvDrsProfileHandle = null_mut();
                let st = (self.fn_get_base_profile)(self.session, &mut profile);
                if st != NVAPI_OK || profile.is_null() {
                    return Err(format!("NvAPI_DRS_GetBaseProfile failed with status {st}."));
                }
                Ok(profile)
            }
        }

        fn find_app_profile(&self, exe_name: &str) -> Result<Option<NvDrsProfileHandle>, String> {
            let exe_w = encode_nvapi_unicode(exe_name);
            unsafe {
                let mut profile: NvDrsProfileHandle = null_mut();
                let mut app: NvDrsApplicationV1 = zeroed();
                app.version = make_nvapi_version::<NvDrsApplicationV1>(1);
                let st = (self.fn_find_app_by_name)(
                    self.session,
                    exe_w.as_ptr(),
                    &mut profile,
                    &mut app,
                );
                if st == NVAPI_EXECUTABLE_NOT_FOUND || st == NVAPI_PROFILE_NOT_FOUND {
                    return Ok(None);
                }
                if st != NVAPI_OK || profile.is_null() {
                    return Err(format!(
                        "NvAPI_DRS_FindApplicationByName('{exe_name}') failed with status {st}."
                    ));
                }
                Ok(Some(profile))
            }
        }

        fn ensure_app_profile(
            &self,
            exe_name: &str,
            profile_name: &str,
        ) -> Result<NvDrsProfileHandle, String> {
            if let Some(existing) = self.find_app_profile(exe_name)? {
                return Ok(existing);
            }

            let prof_w = encode_nvapi_unicode(profile_name);
            let mut profile: NvDrsProfileHandle = null_mut();
            unsafe {
                let st_find =
                    (self.fn_find_profile_by_name)(self.session, prof_w.as_ptr(), &mut profile);
                if st_find != NVAPI_OK || profile.is_null() {
                    let mut prof_info: NvDrsProfileV1 = zeroed();
                    prof_info.version = make_nvapi_version::<NvDrsProfileV1>(1);
                    prof_info.profile_name = prof_w;
                    let st_create =
                        (self.fn_create_profile)(self.session, &mut prof_info, &mut profile);
                    if st_create != NVAPI_OK || profile.is_null() {
                        return Err(format!(
                            "NvAPI_DRS_CreateProfile('{profile_name}') failed with status {st_create}."
                        ));
                    }
                }

                let mut app: NvDrsApplicationV1 = zeroed();
                app.version = make_nvapi_version::<NvDrsApplicationV1>(1);
                app.app_name = encode_nvapi_unicode(exe_name);
                app.user_friendly_name = prof_w;
                let st_app = (self.fn_create_app)(self.session, profile, &mut app);
                if st_app != NVAPI_OK {
                    return Err(format!(
                        "NvAPI_DRS_CreateApplication('{exe_name}') failed with status {st_app}."
                    ));
                }
            }
            let _ = null::<u8>();
            Ok(profile)
        }

        fn get_dword(
            &self,
            profile: NvDrsProfileHandle,
            setting_id: u32,
            current_profile_only: bool,
        ) -> Result<Option<u32>, String> {
            unsafe {
                let mut setting: NvDrsSettingV1 = zeroed();
                setting.version = make_nvapi_version::<NvDrsSettingV1>(1);
                let st = (self.fn_get_setting)(self.session, profile, setting_id, &mut setting);
                if st == NVAPI_SETTING_NOT_FOUND {
                    return Ok(None);
                }
                if st != NVAPI_OK {
                    return Err(format!(
                        "NvAPI_DRS_GetSetting(0x{setting_id:08X}) failed with status {st}."
                    ));
                }
                if current_profile_only {
                    if setting.setting_location != NVDRS_CURRENT_PROFILE_LOCATION {
                        return Ok(None);
                    }
                } else if setting.setting_location != NVDRS_CURRENT_PROFILE_LOCATION
                    && setting.setting_location != NVDRS_BASE_PROFILE_LOCATION
                {
                    return Ok(None);
                }
                if setting.setting_type != NVDRS_DWORD_TYPE {
                    return Err(format!(
                        "NvAPI_DRS_GetSetting(0x{setting_id:08X}) returned unexpected type {} (expected DWORD).",
                        setting.setting_type
                    ));
                }
                Ok(Some(setting.current_value.dword_value))
            }
        }

        fn set_dword(
            &self,
            profile: NvDrsProfileHandle,
            setting_id: u32,
            value: u32,
        ) -> Result<(), String> {
            unsafe {
                let mut setting: NvDrsSettingV1 = zeroed();
                setting.version = make_nvapi_version::<NvDrsSettingV1>(1);
                setting.setting_id = setting_id;
                setting.setting_type = NVDRS_DWORD_TYPE;
                setting.setting_location = NVDRS_CURRENT_PROFILE_LOCATION;
                setting.current_value = NvDrsSettingUnion { dword_value: value };
                let st = (self.fn_set_setting)(self.session, profile, &mut setting);
                if st != NVAPI_OK {
                    return Err(format!(
                        "NvAPI_DRS_SetSetting(0x{setting_id:08X}, {value}) failed with status {st}."
                    ));
                }
                let sv = (self.fn_save_settings)(self.session);
                if sv != NVAPI_OK {
                    return Err(format!("NvAPI_DRS_SaveSettings failed with status {sv}."));
                }
                Ok(())
            }
        }

        fn delete_setting(
            &self,
            profile: NvDrsProfileHandle,
            setting_id: u32,
        ) -> Result<(), String> {
            unsafe {
                let st = (self.fn_delete_setting)(self.session, profile, setting_id);
                if st == NVAPI_SETTING_NOT_FOUND {
                    return Ok(());
                }
                if st != NVAPI_OK {
                    return Err(format!(
                        "NvAPI_DRS_DeleteProfileSetting(0x{setting_id:08X}) failed with status {st}."
                    ));
                }
                let sv = (self.fn_save_settings)(self.session);
                if sv != NVAPI_OK {
                    return Err(format!("NvAPI_DRS_SaveSettings failed with status {sv}."));
                }
                Ok(())
            }
        }

        pub fn read_base_dword(&self, setting_id: u32) -> Result<Option<u32>, String> {
            let base = self.base_profile()?;
            self.get_dword(base, setting_id, false)
        }

        pub fn set_base_dword(&self, setting_id: u32, value: u32) -> Result<(), String> {
            let base = self.base_profile()?;
            self.set_dword(base, setting_id, value)
        }

        pub fn delete_base_setting(&self, setting_id: u32) -> Result<(), String> {
            let base = self.base_profile()?;
            self.delete_setting(base, setting_id)
        }

        pub fn read_app_dword(&self, exe_name: &str, setting_id: u32) -> Result<Option<u32>, String> {
            let Some(profile) = self.find_app_profile(exe_name)? else {
                return Ok(None);
            };
            self.get_dword(profile, setting_id, true)
        }

        pub fn set_app_dword(
            &self,
            exe_name: &str,
            profile_name: &str,
            setting_id: u32,
            value: u32,
        ) -> Result<(), String> {
            let profile = self.ensure_app_profile(exe_name, profile_name)?;
            self.set_dword(profile, setting_id, value)
        }

        pub fn delete_app_setting(&self, exe_name: &str, setting_id: u32) -> Result<(), String> {
            let Some(profile) = self.find_app_profile(exe_name)? else {
                return Ok(());
            };
            self.delete_setting(profile, setting_id)
        }
    }

    #[cfg(test)]
    mod abi_tests {
        use super::*;

        #[test]
        fn nvapi_struct_sizes_match_x64_abi() {
            assert_eq!(size_of::<NvDrsBinarySetting>(), 4100);
            assert_eq!(size_of::<NvDrsSettingV1>(), 12320);
            assert_eq!(size_of::<NvDrsProfileV1>(), 4116);
            assert_eq!(size_of::<NvDrsApplicationV1>(), 12296);
        }
    }
}

impl NvDrsControl for WindowsNvDrsControl {
    #[cfg(windows)]
    fn is_available(&self) -> bool {
        win_impl::NvApiSession::open().is_ok()
    }

    #[cfg(not(windows))]
    fn is_available(&self) -> bool {
        false
    }

    #[cfg(windows)]
    fn read_base_dword(&self, setting_id: u32) -> Result<Option<u32>, String> {
        win_impl::NvApiSession::open()?.read_base_dword(setting_id)
    }

    #[cfg(not(windows))]
    fn read_base_dword(&self, _setting_id: u32) -> Result<Option<u32>, String> {
        Err("NVAPI DRS is only supported on Windows.".to_string())
    }

    #[cfg(windows)]
    fn set_base_dword(&self, setting_id: u32, value: u32) -> Result<(), String> {
        win_impl::NvApiSession::open()?.set_base_dword(setting_id, value)
    }

    #[cfg(not(windows))]
    fn set_base_dword(&self, _setting_id: u32, _value: u32) -> Result<(), String> {
        Err("NVAPI DRS is only supported on Windows.".to_string())
    }

    #[cfg(windows)]
    fn delete_base_setting(&self, setting_id: u32) -> Result<(), String> {
        win_impl::NvApiSession::open()?.delete_base_setting(setting_id)
    }

    #[cfg(not(windows))]
    fn delete_base_setting(&self, _setting_id: u32) -> Result<(), String> {
        Err("NVAPI DRS is only supported on Windows.".to_string())
    }

    #[cfg(windows)]
    fn read_app_dword(&self, exe_name: &str, setting_id: u32) -> Result<Option<u32>, String> {
        win_impl::NvApiSession::open()?.read_app_dword(exe_name, setting_id)
    }

    #[cfg(not(windows))]
    fn read_app_dword(&self, _exe_name: &str, _setting_id: u32) -> Result<Option<u32>, String> {
        Err("NVAPI DRS is only supported on Windows.".to_string())
    }

    #[cfg(windows)]
    fn set_app_dword(
        &self,
        exe_name: &str,
        profile_name: &str,
        setting_id: u32,
        value: u32,
    ) -> Result<(), String> {
        win_impl::NvApiSession::open()?.set_app_dword(exe_name, profile_name, setting_id, value)
    }

    #[cfg(not(windows))]
    fn set_app_dword(
        &self,
        _exe_name: &str,
        _profile_name: &str,
        _setting_id: u32,
        _value: u32,
    ) -> Result<(), String> {
        Err("NVAPI DRS is only supported on Windows.".to_string())
    }

    #[cfg(windows)]
    fn read_batch_state(&self, base_ids: &[u32], app_exes: &[(&str, u32)]) -> NvDrsBatchRead {
        let Ok(session) = win_impl::NvApiSession::open() else {
            return NvDrsBatchRead::default();
        };
        let mut base_dwords = std::collections::HashMap::with_capacity(base_ids.len());
        for &id in base_ids {
            base_dwords.insert(id, session.read_base_dword(id).ok().flatten());
        }
        let mut app_dwords = std::collections::HashMap::with_capacity(app_exes.len());
        for &(exe, id) in app_exes {
            app_dwords.insert(
                (exe.to_ascii_lowercase(), id),
                session.read_app_dword(exe, id).ok().flatten(),
            );
        }
        NvDrsBatchRead {
            available: true,
            base_dwords,
            app_dwords,
        }
    }

    #[cfg(not(windows))]
    fn read_batch_state(&self, _base_ids: &[u32], _app_exes: &[(&str, u32)]) -> NvDrsBatchRead {
        NvDrsBatchRead::default()
    }

    #[cfg(windows)]
    fn delete_app_setting(&self, exe_name: &str, setting_id: u32) -> Result<(), String> {
        win_impl::NvApiSession::open()?.delete_app_setting(exe_name, setting_id)
    }

    #[cfg(not(windows))]
    fn delete_app_setting(&self, _exe_name: &str, _setting_id: u32) -> Result<(), String> {
        Err("NVAPI DRS is only supported on Windows.".to_string())
    }
}
