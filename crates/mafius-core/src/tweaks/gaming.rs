use crate::snapshot::{SnapshotError, SnapshotManager};
use crate::store::{StoreError, SystemStore};
use crate::types::{ApplyItemResult, RegHive, RegValue, TweakAction, TweakDiffItem};
use serde::{Deserialize, Serialize};
use std::fmt;

// --- Registry Constants ---
pub const GAME_BAR_PATH: &str = r"Software\Microsoft\GameBar";
pub const AUTO_GAME_MODE_NAME: &str = "AutoGameModeEnabled";

pub const DX_PREFS_PATH: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
pub const DX_GLOBAL_SETTINGS_NAME: &str = "DirectXUserGlobalSettings";
pub const DX_SWAP_EFFECT_KEY: &str = "SwapEffectUpgradeEnable";

pub const GAME_CONFIG_STORE_PATH: &str = r"System\GameConfigStore";
pub const GAME_DVR_ENABLED_NAME: &str = "GameDVR_Enabled";

pub const GAME_DVR_USER_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\GameDVR";
pub const APP_CAPTURE_ENABLED_NAME: &str = "AppCaptureEnabled";

pub const GAME_DVR_POLICY_PATH: &str = r"SOFTWARE\Policies\Microsoft\Windows\GameDVR";
pub const ALLOW_GAME_DVR_NAME: &str = "AllowGameDVR";

pub const MMCSS_PROFILE_PATH: &str =
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
pub const NETWORK_THROTTLING_INDEX_NAME: &str = "NetworkThrottlingIndex";
pub const SYSTEM_RESPONSIVENESS_NAME: &str = "SystemResponsiveness";

pub const PRIORITY_CONTROL_PATH: &str = r"SYSTEM\CurrentControlSet\Control\PriorityControl";
pub const WIN32_PRIORITY_SEPARATION_NAME: &str = "Win32PrioritySeparation";

pub const GRAPHICS_DRIVERS_PATH: &str = r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
pub const HW_SCH_MODE_NAME: &str = "HwSchMode";

pub const MOUSE_CONTROL_PANEL_PATH: &str = r"Control Panel\Mouse";
pub const MOUSE_SPEED_NAME: &str = "MouseSpeed";
pub const MOUSE_THRESHOLD1_NAME: &str = "MouseThreshold1";
pub const MOUSE_THRESHOLD2_NAME: &str = "MouseThreshold2";
pub const MOUSE_SPEED_OFF: &str = "0";
pub const MOUSE_THRESHOLD1_OFF: &str = "0";
pub const MOUSE_THRESHOLD2_OFF: &str = "0";
pub const MOUSE_SPEED_DEFAULT: &str = "1";
pub const MOUSE_THRESHOLD1_DEFAULT: &str = "6";
pub const MOUSE_THRESHOLD2_DEFAULT: &str = "10";

pub const DWM_PATH: &str = r"SOFTWARE\Microsoft\Windows\Dwm";
pub const OVERLAY_MIN_FPS_NAME: &str = "OverlayMinFPS";
pub const OVERLAY_MIN_FPS_FIX_VALUE: u32 = 0;

pub const STICKY_KEYS_PATH: &str = r"Control Panel\Accessibility\StickyKeys";
pub const STICKY_KEYS_FLAGS_NAME: &str = "Flags";
pub const SKF_STICKYKEYSON: u32 = 0x0000_0001;
pub const SKF_HOTKEYACTIVE: u32 = 0x0000_0004;
pub const STICKY_KEYS_DEFAULT_FLAGS: u32 = 510;

pub const NETWORK_THROTTLING_DISABLED: u32 = 0xFFFF_FFFF;
pub const NETWORK_THROTTLING_DEFAULT: u32 = 10;

pub const SYSTEM_RESPONSIVENESS_MIN: u32 = 10;
pub const SYSTEM_RESPONSIVENESS_MAX: u32 = 90;
pub const SYSTEM_RESPONSIVENESS_DEFAULT: u32 = 20;
pub const SYSTEM_RESPONSIVENESS_RECOMMENDED: u32 = 10;

pub const HAGS_ON: u32 = 2;
pub const HAGS_OFF: u32 = 1;

#[derive(Debug)]
pub enum GamingTweakError {
    Store(StoreError),
    Snapshot(SnapshotError),
}

impl fmt::Display for GamingTweakError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GamingTweakError::Store(e) => write!(f, "{e}"),
            GamingTweakError::Snapshot(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for GamingTweakError {}

impl From<StoreError> for GamingTweakError {
    fn from(v: StoreError) -> Self {
        GamingTweakError::Store(v)
    }
}

impl From<SnapshotError> for GamingTweakError {
    fn from(v: SnapshotError) -> Self {
        GamingTweakError::Snapshot(v)
    }
}

/// Decoded 6-bit breakdown of `Win32PrioritySeparation`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrioritySeparationDecoded {
    pub raw: u32,
    pub masked_6bit: u32,
    pub hex: String,
    pub binary_6bit: String,
    pub interval_bits: u32,
    pub interval_label: String,
    pub quantum_bits: u32,
    pub quantum_label: String,
    pub fg_separation_bits: u32,
    pub fg_separation_label: String,
    pub preset_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrioritySeparationPreset {
    pub value: u32,
    pub hex: String,
    pub title: String,
    pub summary: String,
    pub decoded: PrioritySeparationDecoded,
}

/// Exact live readback of all 7 gaming/MMCSS/scheduler/HAGS tweaks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GamingTweaksState {
    pub game_mode_raw: Option<u32>,
    pub game_mode_enabled: bool,

    pub dx_global_settings_raw: Option<String>,
    pub windowed_opt_raw_flag: Option<String>,
    pub windowed_opt_enabled: bool,

    pub game_dvr_enabled_raw: Option<u32>,
    pub app_capture_enabled_raw: Option<u32>,
    pub allow_game_dvr_raw: Option<u32>,
    pub game_dvr_off: bool,

    pub network_throttling_raw: Option<u32>,
    pub network_throttling_disabled: bool,

    pub system_responsiveness_raw: Option<u32>,
    pub system_responsiveness: u32,

    pub win32_priority_separation_raw: Option<u32>,
    pub win32_priority_separation: u32,
    pub win32_priority_decoded: PrioritySeparationDecoded,

    pub hags_raw: Option<u32>,
    pub hags_enabled: bool,

    pub mouse_speed_raw: Option<String>,
    pub mouse_threshold1_raw: Option<String>,
    pub mouse_threshold2_raw: Option<String>,
    pub mouse_accel_off: bool,

    pub sticky_keys_flags_raw: Option<String>,
    pub sticky_keys_hotkey_off: bool,

    pub overlay_min_fps_raw: Option<u32>,
    pub dwm_overlay_fix_enabled: bool,

    pub presets: Vec<PrioritySeparationPreset>,
}

/// Desired tweak settings staged by the user or preset loader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GamingTweaksDesired {
    pub game_mode_enabled: bool,
    pub windowed_opt_enabled: bool,
    pub game_dvr_off: bool,
    pub network_throttling_disabled: bool,
    pub system_responsiveness: u32,
    pub win32_priority_separation: u32,
    pub hags_enabled: bool,
    #[serde(default)]
    pub mouse_accel_off: Option<bool>,
    #[serde(default)]
    pub sticky_keys_hotkey_off: Option<bool>,
    /// Strictly optional troubleshooting fix (`OverlayMinFPS = 0`). `None` leaves untouched.
    #[serde(default)]
    pub dwm_overlay_fix_enabled: Option<bool>,
}

impl GamingTweaksDesired {
    pub fn recommended() -> Self {
        Self {
            game_mode_enabled: true,
            windowed_opt_enabled: true,
            game_dvr_off: true,
            network_throttling_disabled: true,
            system_responsiveness: SYSTEM_RESPONSIVENESS_RECOMMENDED,
            win32_priority_separation: 0x26,
            hags_enabled: true,
            mouse_accel_off: Some(true),
            sticky_keys_hotkey_off: Some(true),
            // Strictly Optional / Troubleshooting — NEVER staged by "Load recommended".
            dwm_overlay_fix_enabled: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyGamingTweaksResult {
    pub snapshot_id: Option<String>,
    pub snapshot_label: String,
    pub results: Vec<ApplyItemResult>,
    pub all_verified: bool,
    pub updated_state: GamingTweaksState,
    pub reboot_required: bool,
}

#[derive(Debug, Clone)]
struct PlannedChange {
    tweak_label: String,
    hive: RegHive,
    path: String,
    value_name: String,
    current: RegValue,
    proposed: RegValue,
    requires_reboot: bool,
    action: TweakAction,
}

/// Clamps and rounds `SystemResponsiveness` into the valid MMCSS range `10..=90` in steps of `10`.
/// Windows silently clamps `0` back to `20`, so values `< 10` are forced to `10`.
pub fn normalize_system_responsiveness(raw: u32) -> u32 {
    if raw <= SYSTEM_RESPONSIVENESS_MIN {
        return SYSTEM_RESPONSIVENESS_MIN;
    }
    if raw >= SYSTEM_RESPONSIVENESS_MAX {
        return SYSTEM_RESPONSIVENESS_MAX;
    }
    let rounded = ((raw + 5) / 10) * 10;
    rounded.clamp(SYSTEM_RESPONSIVENESS_MIN, SYSTEM_RESPONSIVENESS_MAX)
}

/// Reads a single key from a semicolon-delimited DirectXUserGlobalSettings string.
pub fn parse_dx_global_flag(existing: &str, key: &str) -> Option<String> {
    let target = key.trim().to_ascii_lowercase();
    for segment in existing.split(';') {
        let trimmed = segment.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim().to_ascii_lowercase() == target {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

/// Updates or appends `key=value;` inside `DirectXUserGlobalSettings` while preserving
/// every other existing semicolon-delimited flag in its exact original order.
pub fn set_dx_global_flag(existing: &str, key: &str, value: &str) -> String {
    let target = key.trim().to_ascii_lowercase();
    let mut parts: Vec<String> = Vec::new();
    let mut replaced = false;

    for segment in existing.split(';') {
        let trimmed = segment.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((k, _v)) = trimmed.split_once('=') {
            if k.trim().to_ascii_lowercase() == target {
                if !replaced {
                    parts.push(format!("{}={}", k.trim(), value.trim()));
                    replaced = true;
                }
                continue;
            }
        }
        parts.push(trimmed.to_string());
    }

    if !replaced {
        parts.push(format!("{}={}", key.trim(), value.trim()));
    }

    let mut out = parts.join(";");
    out.push(';');
    out
}

/// Decodes the 6-bit `Win32PrioritySeparation` scheduler bitmask.
pub fn decode_priority_separation(raw: u32) -> PrioritySeparationDecoded {
    let masked = raw & 0x3F;
    let interval_bits = (masked >> 4) & 0b11;
    let quantum_bits = (masked >> 2) & 0b11;
    let fg_separation_bits = masked & 0b11;

    let interval_label = match interval_bits {
        0b01 => "Long",
        0b10 => "Short",
        _ => "SKU Default",
    }
    .to_string();

    let quantum_label = match quantum_bits {
        0b01 => "Variable",
        0b10 => "Fixed",
        _ => "SKU Default",
    }
    .to_string();

    let fg_separation_label = match fg_separation_bits {
        0 => "No Boost (1:1)",
        1 => "Moderate (2:1)",
        2 => "Max FG Sep (3:1)",
        _ => "Max FG Sep (3:1)",
    }
    .to_string();

    let preset_label = match masked {
        0x02 => "Windows Default".to_string(),
        0x26 => "Programs (Short/Var/Max)".to_string(),
        0x28 => "Low-Variance (Short/Fixed/None)".to_string(),
        0x2A => "X3D Competitive (Short/Fixed/Max)".to_string(),
        0x16 => "Long/Variable/Max".to_string(),
        0x18 => "Background Services (Long/Fixed/None)".to_string(),
        _ => "Custom Bitmask".to_string(),
    };

    PrioritySeparationDecoded {
        raw,
        masked_6bit: masked,
        hex: format!("0x{raw:02X}"),
        binary_6bit: format!("{masked:06b}"),
        interval_bits,
        interval_label,
        quantum_bits,
        quantum_label,
        fg_separation_bits,
        fg_separation_label,
        preset_label,
    }
}

pub fn priority_separation_presets() -> Vec<PrioritySeparationPreset> {
    let defs: &[(u32, &str, &str)] = &[
        (
            0x02,
            "Windows Default",
            "SKU Short/Variable, Max FG Separation",
        ),
        (
            0x26,
            "Programs",
            "Explicit Short / Variable / Max FG Sep",
        ),
        (
            0x28,
            "Low-Variance",
            "Short / Fixed / No FG Sep (competitive)",
        ),
        (
            0x2A,
            "X3D Competitive",
            "Short / Fixed / Max FG Sep (popular X3D)",
        ),
        (
            0x16,
            "Long Variable",
            "Long / Variable / Max FG Sep",
        ),
        (
            0x18,
            "Background Services",
            "Long / Fixed / No FG Sep",
        ),
    ];

    defs.iter()
        .map(|(val, title, summary)| PrioritySeparationPreset {
            value: *val,
            hex: format!("0x{val:02X}"),
            title: (*title).to_string(),
            summary: (*summary).to_string(),
            decoded: decode_priority_separation(*val),
        })
        .collect()
}

fn read_dword_opt(
    store: &dyn SystemStore,
    hive: RegHive,
    path: &str,
    name: &str,
) -> Result<Option<u32>, StoreError> {
    match store.read_reg(hive, path, name)? {
        RegValue::Dword(v) => Ok(Some(v)),
        RegValue::NotPresent => Ok(None),
        _other => Ok(None),
    }
}

fn read_string_opt(
    store: &dyn SystemStore,
    hive: RegHive,
    path: &str,
    name: &str,
) -> Result<Option<String>, StoreError> {
    match store.read_reg(hive, path, name)? {
        RegValue::String(s) => Ok(Some(s)),
        RegValue::NotPresent => Ok(None),
        _other => Ok(None),
    }
}

/// Reads live state of all 7 gaming/MMCSS/scheduler/HAGS tweaks from `store`.
pub fn read_state(store: &dyn SystemStore) -> Result<GamingTweaksState, GamingTweakError> {
    let game_mode_raw = read_dword_opt(store, RegHive::Hkcu, GAME_BAR_PATH, AUTO_GAME_MODE_NAME)?;
    let game_mode_enabled = game_mode_raw.unwrap_or(1) != 0;

    let dx_global_settings_raw =
        read_string_opt(store, RegHive::Hkcu, DX_PREFS_PATH, DX_GLOBAL_SETTINGS_NAME)?;
    let windowed_opt_raw_flag = dx_global_settings_raw
        .as_deref()
        .and_then(|s| parse_dx_global_flag(s, DX_SWAP_EFFECT_KEY));
    let windowed_opt_enabled = windowed_opt_raw_flag.as_deref() == Some("1");

    let game_dvr_enabled_raw =
        read_dword_opt(store, RegHive::Hkcu, GAME_CONFIG_STORE_PATH, GAME_DVR_ENABLED_NAME)?;
    let app_capture_enabled_raw =
        read_dword_opt(store, RegHive::Hkcu, GAME_DVR_USER_PATH, APP_CAPTURE_ENABLED_NAME)?;
    let allow_game_dvr_raw =
        read_dword_opt(store, RegHive::Hklm, GAME_DVR_POLICY_PATH, ALLOW_GAME_DVR_NAME)?;
    let game_dvr_off = game_dvr_enabled_raw == Some(0)
        && app_capture_enabled_raw == Some(0)
        && allow_game_dvr_raw == Some(0);

    let network_throttling_raw = read_dword_opt(
        store,
        RegHive::Hklm,
        MMCSS_PROFILE_PATH,
        NETWORK_THROTTLING_INDEX_NAME,
    )?;
    let network_throttling_disabled = network_throttling_raw == Some(NETWORK_THROTTLING_DISABLED);

    let system_responsiveness_raw = read_dword_opt(
        store,
        RegHive::Hklm,
        MMCSS_PROFILE_PATH,
        SYSTEM_RESPONSIVENESS_NAME,
    )?;
    let system_responsiveness = normalize_system_responsiveness(
        system_responsiveness_raw.unwrap_or(SYSTEM_RESPONSIVENESS_DEFAULT),
    );

    let win32_priority_separation_raw = read_dword_opt(
        store,
        RegHive::Hklm,
        PRIORITY_CONTROL_PATH,
        WIN32_PRIORITY_SEPARATION_NAME,
    )?;
    let win32_priority_separation = win32_priority_separation_raw.unwrap_or(0x02);
    let win32_priority_decoded = decode_priority_separation(win32_priority_separation);

    let hags_raw =
        read_dword_opt(store, RegHive::Hklm, GRAPHICS_DRIVERS_PATH, HW_SCH_MODE_NAME)?;
    let hags_enabled = hags_raw.unwrap_or(HAGS_ON) == HAGS_ON;

    let mouse_speed_raw =
        read_string_opt(store, RegHive::Hkcu, MOUSE_CONTROL_PANEL_PATH, MOUSE_SPEED_NAME)?;
    let mouse_threshold1_raw = read_string_opt(
        store,
        RegHive::Hkcu,
        MOUSE_CONTROL_PANEL_PATH,
        MOUSE_THRESHOLD1_NAME,
    )?;
    let mouse_threshold2_raw = read_string_opt(
        store,
        RegHive::Hkcu,
        MOUSE_CONTROL_PANEL_PATH,
        MOUSE_THRESHOLD2_NAME,
    )?;
    let mouse_accel_off = mouse_speed_raw.as_deref().map(str::trim) == Some(MOUSE_SPEED_OFF)
        && mouse_threshold1_raw.as_deref().map(str::trim) == Some(MOUSE_THRESHOLD1_OFF)
        && mouse_threshold2_raw.as_deref().map(str::trim) == Some(MOUSE_THRESHOLD2_OFF);

    let sticky_keys_read = read_sticky_keys_raw(store);
    let sticky_keys_flags_raw = sticky_keys_read.0;
    let sticky_keys_hotkey_off = (sticky_keys_read.1 & SKF_HOTKEYACTIVE) == 0;

    let overlay_min_fps_raw =
        read_dword_opt(store, RegHive::Hklm, DWM_PATH, OVERLAY_MIN_FPS_NAME)?;
    let dwm_overlay_fix_enabled = overlay_min_fps_raw == Some(OVERLAY_MIN_FPS_FIX_VALUE);

    Ok(GamingTweaksState {
        game_mode_raw,
        game_mode_enabled,
        dx_global_settings_raw,
        windowed_opt_raw_flag,
        windowed_opt_enabled,
        game_dvr_enabled_raw,
        app_capture_enabled_raw,
        allow_game_dvr_raw,
        game_dvr_off,
        network_throttling_raw,
        network_throttling_disabled,
        system_responsiveness_raw,
        system_responsiveness,
        win32_priority_separation_raw,
        win32_priority_separation,
        win32_priority_decoded,
        hags_raw,
        hags_enabled,
        mouse_speed_raw,
        mouse_threshold1_raw,
        mouse_threshold2_raw,
        mouse_accel_off,
        sticky_keys_flags_raw,
        sticky_keys_hotkey_off,
        overlay_min_fps_raw,
        dwm_overlay_fix_enabled,
        presets: priority_separation_presets(),
    })
}

/// Strictly parses `HKCU\Control Panel\Accessibility\StickyKeys::Flags` as an ASCII `u32`,
/// falling back to the Windows default `510` (`0x1FE`) when absent or malformed.
pub fn parse_sticky_keys_flags(raw: Option<&str>) -> u32 {
    raw.and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(STICKY_KEYS_DEFAULT_FLAGS)
}

/// Computes the next `StickyKeys::Flags` bitmask while preserving all unrelated accessibility bits.
///
/// - `hotkey_off == true`: clears `SKF_HOTKEYACTIVE | SKF_STICKYKEYSON` (stops 5x Shift activation and turns off active Sticky Keys).
/// - `hotkey_off == false`: sets `SKF_HOTKEYACTIVE` (re-enables the 5x Shift shortcut).
pub fn compute_sticky_keys_flags(existing: u32, hotkey_off: bool) -> u32 {
    if hotkey_off {
        existing & !(SKF_HOTKEYACTIVE | SKF_STICKYKEYSON)
    } else {
        existing | SKF_HOTKEYACTIVE
    }
}

/// Returns true when a registry target string identifies `Control Panel\Accessibility\StickyKeys::Flags`.
pub fn is_sticky_keys_target(target: &str) -> bool {
    let lower = target.trim().to_ascii_lowercase();
    lower == r"control panel\accessibility\stickykeys::flags"
        || lower.ends_with(r"\control panel\accessibility\stickykeys::flags")
}

/// Reads `HKCU\Control Panel\Accessibility\StickyKeys::Flags` supporting BOTH `REG_SZ` and
/// `REG_DWORD` (Windows 11 25H2 stores `Flags` as `REG_DWORD`, e.g. `0x3a` / `58`).
/// Returns `(display_raw, parsed_flags, is_present, is_dword)`.
pub fn read_sticky_keys_raw(store: &dyn SystemStore) -> (Option<String>, u32, bool, bool) {
    match store.read_reg(RegHive::Hkcu, STICKY_KEYS_PATH, STICKY_KEYS_FLAGS_NAME) {
        Ok(RegValue::String(s)) => (Some(s.clone()), parse_sticky_keys_flags(Some(&s)), true, false),
        Ok(RegValue::Dword(v)) => (Some(v.to_string()), v, true, true),
        _ => (None, STICKY_KEYS_DEFAULT_FLAGS, false, false),
    }
}

/// Reads the live `StickyKeys::Flags` bitmask and whether the value is currently present in HKCU.
pub fn read_sticky_keys_spi_flags_with_presence(store: &dyn SystemStore) -> (u32, bool) {
    let (_, flags, present, _) = read_sticky_keys_raw(store);
    (flags, present)
}

/// Returns true when a registry target string belongs to `HKCU\Control Panel\Mouse`.
pub fn is_mouse_control_panel_target(target: &str) -> bool {
    let lower = target.to_ascii_lowercase();
    lower.contains(r"control panel\mouse::")
        && (lower.ends_with("mousespeed")
            || lower.ends_with("mousethreshold1")
            || lower.ends_with("mousethreshold2"))
}

/// Reads `[threshold1, threshold2, speed]` for Win32 `SystemParametersInfoW(SPI_SETMOUSE, ...)`
/// along with whether all 3 registry values are currently present in `HKCU\Control Panel\Mouse`.
/// Uses strict ASCII integer parsing so behavior is 100% locale-independent (DE/TR/EN).
pub fn read_mouse_spi_params_with_presence(store: &dyn SystemStore) -> ([i32; 3], bool) {
    let read_one = |name: &str, fallback: i32| -> (i32, bool) {
        match store.read_reg(RegHive::Hkcu, MOUSE_CONTROL_PANEL_PATH, name) {
            Ok(RegValue::String(s)) => {
                let parsed = s
                    .trim()
                    .parse::<i32>()
                    .ok()
                    .filter(|&v| v >= 0)
                    .unwrap_or(fallback);
                (parsed, true)
            }
            _ => (fallback, false),
        }
    };
    let (threshold1, p1) = read_one(MOUSE_THRESHOLD1_NAME, 6);
    let (threshold2, p2) = read_one(MOUSE_THRESHOLD2_NAME, 10);
    let (speed, p3) = read_one(MOUSE_SPEED_NAME, 1);
    ([threshold1, threshold2, speed], p1 && p2 && p3)
}

/// Reads `[threshold1, threshold2, speed]` for Win32 `SystemParametersInfoW(SPI_SETMOUSE, ...)`.
/// Uses strict ASCII integer parsing so behavior is 100% locale-independent (DE/TR/EN).
pub fn read_mouse_spi_params(store: &dyn SystemStore) -> [i32; 3] {
    read_mouse_spi_params_with_presence(store).0
}

#[allow(clippy::too_many_arguments)]
fn push_set_if_diff(
    out: &mut Vec<PlannedChange>,
    store: &dyn SystemStore,
    tweak_label: &str,
    hive: RegHive,
    path: &str,
    name: &str,
    proposed: RegValue,
    requires_reboot: bool,
) -> Result<(), StoreError> {
    let current = store.read_reg(hive, path, name)?;
    if current != proposed {
        out.push(PlannedChange {
            tweak_label: tweak_label.to_string(),
            hive,
            path: path.to_string(),
            value_name: name.to_string(),
            current,
            proposed: proposed.clone(),
            requires_reboot,
            action: TweakAction::RegistrySet {
                hive,
                path: path.to_string(),
                name: name.to_string(),
                value: proposed,
            },
        });
    }
    Ok(())
}

fn push_delete_if_present(
    out: &mut Vec<PlannedChange>,
    store: &dyn SystemStore,
    tweak_label: &str,
    hive: RegHive,
    path: &str,
    name: &str,
    requires_reboot: bool,
) -> Result<(), StoreError> {
    let current = store.read_reg(hive, path, name)?;
    if current != RegValue::NotPresent {
        out.push(PlannedChange {
            tweak_label: tweak_label.to_string(),
            hive,
            path: path.to_string(),
            value_name: name.to_string(),
            current,
            proposed: RegValue::NotPresent,
            requires_reboot,
            action: TweakAction::RegistryDelete {
                hive,
                path: path.to_string(),
                name: name.to_string(),
            },
        });
    }
    Ok(())
}

fn compute_planned_changes(
    store: &dyn SystemStore,
    desired: &GamingTweaksDesired,
) -> Result<Vec<PlannedChange>, StoreError> {
    let mut changes = Vec::new();

    // 1. Windows Game Mode
    let game_mode_val = RegValue::Dword(if desired.game_mode_enabled { 1 } else { 0 });
    push_set_if_diff(
        &mut changes,
        store,
        "Windows Game Mode",
        RegHive::Hkcu,
        GAME_BAR_PATH,
        AUTO_GAME_MODE_NAME,
        game_mode_val,
        false,
    )?;

    // 2. Optimizations for Windowed Games (semicolon-preserving updater)
    let existing_dx = match store.read_reg(RegHive::Hkcu, DX_PREFS_PATH, DX_GLOBAL_SETTINGS_NAME)? {
        RegValue::String(s) => s,
        _ => String::new(),
    };
    let next_dx_flag = if desired.windowed_opt_enabled {
        "1"
    } else {
        "0"
    };
    let updated_dx = set_dx_global_flag(&existing_dx, DX_SWAP_EFFECT_KEY, next_dx_flag);
    push_set_if_diff(
        &mut changes,
        store,
        "Windowed Optimizations",
        RegHive::Hkcu,
        DX_PREFS_PATH,
        DX_GLOBAL_SETTINGS_NAME,
        RegValue::String(updated_dx),
        false,
    )?;

    // 3. Xbox Game Bar DVR / Background Capture (atomic 3-key set)
    if desired.game_dvr_off {
        push_set_if_diff(
            &mut changes,
            store,
            "Game DVR (ConfigStore)",
            RegHive::Hkcu,
            GAME_CONFIG_STORE_PATH,
            GAME_DVR_ENABLED_NAME,
            RegValue::Dword(0),
            false,
        )?;
        push_set_if_diff(
            &mut changes,
            store,
            "Game DVR (AppCapture)",
            RegHive::Hkcu,
            GAME_DVR_USER_PATH,
            APP_CAPTURE_ENABLED_NAME,
            RegValue::Dword(0),
            false,
        )?;
        push_set_if_diff(
            &mut changes,
            store,
            "Game DVR Policy Lock",
            RegHive::Hklm,
            GAME_DVR_POLICY_PATH,
            ALLOW_GAME_DVR_NAME,
            RegValue::Dword(0),
            false,
        )?;
    } else {
        push_set_if_diff(
            &mut changes,
            store,
            "Game DVR (ConfigStore)",
            RegHive::Hkcu,
            GAME_CONFIG_STORE_PATH,
            GAME_DVR_ENABLED_NAME,
            RegValue::Dword(1),
            false,
        )?;
        push_set_if_diff(
            &mut changes,
            store,
            "Game DVR (AppCapture)",
            RegHive::Hkcu,
            GAME_DVR_USER_PATH,
            APP_CAPTURE_ENABLED_NAME,
            RegValue::Dword(1),
            false,
        )?;
        push_delete_if_present(
            &mut changes,
            store,
            "Game DVR Policy Lock",
            RegHive::Hklm,
            GAME_DVR_POLICY_PATH,
            ALLOW_GAME_DVR_NAME,
            false,
        )?;
    }

    // 4. MMCSS NetworkThrottlingIndex
    let net_throttle = if desired.network_throttling_disabled {
        NETWORK_THROTTLING_DISABLED
    } else {
        NETWORK_THROTTLING_DEFAULT
    };
    push_set_if_diff(
        &mut changes,
        store,
        "MMCSS Network Throttling",
        RegHive::Hklm,
        MMCSS_PROFILE_PATH,
        NETWORK_THROTTLING_INDEX_NAME,
        RegValue::Dword(net_throttle),
        false,
    )?;

    // 5. MMCSS SystemResponsiveness (clamped/rounded to valid 10..=90 step 10)
    let clamped_resp = normalize_system_responsiveness(desired.system_responsiveness);
    push_set_if_diff(
        &mut changes,
        store,
        "MMCSS SystemResponsiveness",
        RegHive::Hklm,
        MMCSS_PROFILE_PATH,
        SYSTEM_RESPONSIVENESS_NAME,
        RegValue::Dword(clamped_resp),
        false,
    )?;

    // 6. CPU Scheduler (Win32PrioritySeparation)
    let prio_val = desired.win32_priority_separation & 0x3F;
    push_set_if_diff(
        &mut changes,
        store,
        "Win32PrioritySeparation",
        RegHive::Hklm,
        PRIORITY_CONTROL_PATH,
        WIN32_PRIORITY_SEPARATION_NAME,
        RegValue::Dword(prio_val),
        false,
    )?;

    // 7. HAGS (HwSchMode) — requires reboot
    let hags_val = if desired.hags_enabled {
        HAGS_ON
    } else {
        HAGS_OFF
    };
    push_set_if_diff(
        &mut changes,
        store,
        "HAGS (GPU Scheduling)",
        RegHive::Hklm,
        GRAPHICS_DRIVERS_PATH,
        HW_SCH_MODE_NAME,
        RegValue::Dword(hags_val),
        true,
    )?;

    // 8. Enhance Pointer Precision (Mouse Acceleration) — REG_SZ strings in HKCU
    if let Some(accel_off) = desired.mouse_accel_off {
        let (speed, t1, t2) = if accel_off {
            (MOUSE_SPEED_OFF, MOUSE_THRESHOLD1_OFF, MOUSE_THRESHOLD2_OFF)
        } else {
            (
                MOUSE_SPEED_DEFAULT,
                MOUSE_THRESHOLD1_DEFAULT,
                MOUSE_THRESHOLD2_DEFAULT,
            )
        };
        push_set_if_diff(
            &mut changes,
            store,
            "Mouse Acceleration (Speed)",
            RegHive::Hkcu,
            MOUSE_CONTROL_PANEL_PATH,
            MOUSE_SPEED_NAME,
            RegValue::String(speed.to_string()),
            false,
        )?;
        push_set_if_diff(
            &mut changes,
            store,
            "Mouse Acceleration (Threshold1)",
            RegHive::Hkcu,
            MOUSE_CONTROL_PANEL_PATH,
            MOUSE_THRESHOLD1_NAME,
            RegValue::String(t1.to_string()),
            false,
        )?;
        push_set_if_diff(
            &mut changes,
            store,
            "Mouse Acceleration (Threshold2)",
            RegHive::Hkcu,
            MOUSE_CONTROL_PANEL_PATH,
            MOUSE_THRESHOLD2_NAME,
            RegValue::String(t2.to_string()),
            false,
        )?;
    }

    // 8b. Sticky Keys 5x Shift shortcut protection — preserves live value type (REG_DWORD or REG_SZ)
    if let Some(hotkey_off) = desired.sticky_keys_hotkey_off {
        let (_, existing_flags, is_present, is_dword) = read_sticky_keys_raw(store);
        // Absent Flags already means hotkey active (default 510); don't materialize a new key unnecessarily.
        if is_present || hotkey_off {
            let next_flags = compute_sticky_keys_flags(existing_flags, hotkey_off);
            let proposed = if is_dword {
                RegValue::Dword(next_flags)
            } else {
                RegValue::String(next_flags.to_string())
            };
            push_set_if_diff(
                &mut changes,
                store,
                "Sticky Keys 5x Shift Hotkey",
                RegHive::Hkcu,
                STICKY_KEYS_PATH,
                STICKY_KEYS_FLAGS_NAME,
                proposed,
                false,
            )?;
        }
    }

    // 9. Win11 24H2/25H2 DWM Alt-Tab Hitching Fix (Optional / Troubleshooting; sign-out/reboot)
    if let Some(fix_enabled) = desired.dwm_overlay_fix_enabled {
        if fix_enabled {
            push_set_if_diff(
                &mut changes,
                store,
                "DWM OverlayMinFPS Fix",
                RegHive::Hklm,
                DWM_PATH,
                OVERLAY_MIN_FPS_NAME,
                RegValue::Dword(OVERLAY_MIN_FPS_FIX_VALUE),
                true,
            )?;
        } else {
            push_delete_if_present(
                &mut changes,
                store,
                "DWM OverlayMinFPS Fix",
                RegHive::Hklm,
                DWM_PATH,
                OVERLAY_MIN_FPS_NAME,
                true,
            )?;
        }
    }

    Ok(changes)
}

/// Returns true if applying `desired` requires writing to HKLM.
pub fn requires_hklm_elevation(
    store: &dyn SystemStore,
    desired: &GamingTweaksDesired,
) -> Result<bool, GamingTweakError> {
    let planned = compute_planned_changes(store, desired)?;
    Ok(planned.iter().any(|c| c.hive == RegHive::Hklm))
}

/// Computes exact dry-run diff items without mutating the registry.
pub fn preview_diff(
    store: &dyn SystemStore,
    desired: &GamingTweaksDesired,
) -> Result<Vec<TweakDiffItem>, GamingTweakError> {
    let planned = compute_planned_changes(store, desired)?;
    Ok(planned
        .into_iter()
        .map(|c| TweakDiffItem {
            tweak_label: c.tweak_label,
            hive: c.hive,
            path: c.path.clone(),
            value_name: c.value_name.clone(),
            target: format!("{}\\{}::{}", c.hive, c.path, c.value_name),
            current_display: c.current.display_value(),
            proposed_display: c.proposed.display_value(),
            requires_reboot: c.requires_reboot,
        })
        .collect())
}

/// Snapshots prior values before writing, applies only changed keys, and runs
/// strict read-after-write verification on every modified target.
pub fn apply_gaming_tweaks(
    store: &dyn SystemStore,
    snapshot_mgr: &SnapshotManager,
    label: &str,
    desired: &GamingTweaksDesired,
) -> Result<ApplyGamingTweaksResult, GamingTweakError> {
    let planned = compute_planned_changes(store, desired)?;
    let clean_label = if label.trim().is_empty() {
        "Gaming & Scheduler Tweaks".to_string()
    } else {
        label.trim().to_string()
    };

    if planned.is_empty() {
        let updated_state = read_state(store)?;
        return Ok(ApplyGamingTweaksResult {
            snapshot_id: None,
            snapshot_label: clean_label,
            results: Vec::new(),
            all_verified: true,
            updated_state,
            reboot_required: false,
        });
    }

    let actions: Vec<TweakAction> = planned.iter().map(|c| c.action.clone()).collect();
    let snapshot = snapshot_mgr.capture_before_apply(store, &clean_label, &actions)?;

    let mut results = Vec::with_capacity(planned.len());
    let mut reboot_required = false;
    let mut all_verified = true;

    for change in &planned {
        let target = format!("{}\\{}::{}", change.hive, change.path, change.value_name);
        if change.requires_reboot {
            reboot_required = true;
        }

        let write_res = match &change.action {
            TweakAction::RegistrySet {
                hive,
                path,
                name,
                value,
            } => store.write_reg(*hive, path, name, value),
            TweakAction::RegistryDelete { hive, path, name } => store.delete_reg(*hive, path, name),
            _ => unreachable!("gaming tweaks only emit registry actions"),
        };

        if let Err(err) = write_res {
            all_verified = false;
            results.push(ApplyItemResult {
                tweak_label: change.tweak_label.clone(),
                target,
                status: "write_failed".to_string(),
                expected: change.proposed.display_value(),
                verified: "<UNVERIFIED>".to_string(),
                ok: false,
                requires_reboot: change.requires_reboot,
                message: Some(err.to_string()),
            });
            continue;
        }

        match store.read_reg(change.hive, &change.path, &change.value_name) {
            Ok(actual) if actual == change.proposed => {
                results.push(ApplyItemResult {
                    tweak_label: change.tweak_label.clone(),
                    target,
                    status: if change.proposed == RegValue::NotPresent {
                        "deleted_verified".to_string()
                    } else {
                        "applied_verified".to_string()
                    },
                    expected: change.proposed.display_value(),
                    verified: actual.display_value(),
                    ok: true,
                    requires_reboot: change.requires_reboot,
                    message: None,
                });
            }
            Ok(actual) => {
                all_verified = false;
                results.push(ApplyItemResult {
                    tweak_label: change.tweak_label.clone(),
                    target,
                    status: "verify_mismatch".to_string(),
                    expected: change.proposed.display_value(),
                    verified: actual.display_value(),
                    ok: false,
                    requires_reboot: change.requires_reboot,
                    message: Some(
                        "Read-after-write verification did not match proposed value.".to_string(),
                    ),
                });
            }
            Err(err) => {
                all_verified = false;
                results.push(ApplyItemResult {
                    tweak_label: change.tweak_label.clone(),
                    target,
                    status: "verify_failed".to_string(),
                    expected: change.proposed.display_value(),
                    verified: "<READ_ERROR>".to_string(),
                    ok: false,
                    requires_reboot: change.requires_reboot,
                    message: Some(err.to_string()),
                });
            }
        }
    }

    let updated_state = read_state(store)?;

    Ok(ApplyGamingTweaksResult {
        snapshot_id: Some(snapshot.id),
        snapshot_label: snapshot.label,
        results,
        all_verified,
        updated_state,
        reboot_required,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MockSystemStore;

    #[test]
    fn dx_global_settings_parser_preserves_existing_flags() {
        assert_eq!(
            set_dx_global_flag("", "SwapEffectUpgradeEnable", "1"),
            "SwapEffectUpgradeEnable=1;"
        );
        assert_eq!(
            set_dx_global_flag("AutoHDREnable=1;", "SwapEffectUpgradeEnable", "1"),
            "AutoHDREnable=1;SwapEffectUpgradeEnable=1;"
        );
        assert_eq!(
            set_dx_global_flag(
                "AutoHDREnable=1;SwapEffectUpgradeEnable=0;VRROptimizeEnable=1;",
                "SwapEffectUpgradeEnable",
                "1"
            ),
            "AutoHDREnable=1;SwapEffectUpgradeEnable=1;VRROptimizeEnable=1;"
        );
        assert_eq!(
            set_dx_global_flag(
                "HighPerfAdapter=1;AutoHDREnable=0",
                "SwapEffectUpgradeEnable",
                "1"
            ),
            "HighPerfAdapter=1;AutoHDREnable=0;SwapEffectUpgradeEnable=1;"
        );
        assert_eq!(
            parse_dx_global_flag(
                "AutoHDREnable=1;SwapEffectUpgradeEnable=1;VRROptimizeEnable=0;",
                "SwapEffectUpgradeEnable"
            ),
            Some("1".to_string())
        );
        assert_eq!(parse_dx_global_flag("AutoHDREnable=1;", "SwapEffectUpgradeEnable"), None);
    }

    #[test]
    fn system_responsiveness_clamps_and_rounds_to_valid_tens() {
        assert_eq!(normalize_system_responsiveness(0), 10);
        assert_eq!(normalize_system_responsiveness(5), 10);
        assert_eq!(normalize_system_responsiveness(10), 10);
        assert_eq!(normalize_system_responsiveness(14), 10);
        assert_eq!(normalize_system_responsiveness(15), 20);
        assert_eq!(normalize_system_responsiveness(20), 20);
        assert_eq!(normalize_system_responsiveness(55), 60);
        assert_eq!(normalize_system_responsiveness(90), 90);
        assert_eq!(normalize_system_responsiveness(100), 90);
    }

    #[test]
    fn win32_priority_separation_bitmask_decoder_matches_specs() {
        let d02 = decode_priority_separation(0x02);
        assert_eq!(d02.hex, "0x02");
        assert_eq!(d02.binary_6bit, "000010");
        assert_eq!(d02.interval_label, "SKU Default");
        assert_eq!(d02.quantum_label, "SKU Default");
        assert_eq!(d02.fg_separation_bits, 2);

        let d26 = decode_priority_separation(0x26);
        assert_eq!(d26.hex, "0x26");
        assert_eq!(d26.binary_6bit, "100110");
        assert_eq!(d26.interval_label, "Short");
        assert_eq!(d26.quantum_label, "Variable");
        assert_eq!(d26.fg_separation_bits, 2);

        let d28 = decode_priority_separation(0x28);
        assert_eq!(d28.hex, "0x28");
        assert_eq!(d28.binary_6bit, "101000");
        assert_eq!(d28.interval_label, "Short");
        assert_eq!(d28.quantum_label, "Fixed");
        assert_eq!(d28.fg_separation_bits, 0);

        let d2a = decode_priority_separation(0x2A);
        assert_eq!(d2a.hex, "0x2A");
        assert_eq!(d2a.binary_6bit, "101010");
        assert_eq!(d2a.interval_label, "Short");
        assert_eq!(d2a.quantum_label, "Fixed");
        assert_eq!(d2a.fg_separation_bits, 2);

        let d16 = decode_priority_separation(0x16);
        assert_eq!(d16.hex, "0x16");
        assert_eq!(d16.binary_6bit, "010110");
        assert_eq!(d16.interval_label, "Long");
        assert_eq!(d16.quantum_label, "Variable");
        assert_eq!(d16.fg_separation_bits, 2);

        let d18 = decode_priority_separation(0x18);
        assert_eq!(d18.hex, "0x18");
        assert_eq!(d18.binary_6bit, "011000");
        assert_eq!(d18.interval_label, "Long");
        assert_eq!(d18.quantum_label, "Fixed");
        assert_eq!(d18.fg_separation_bits, 0);
    }

    #[test]
    fn full_preview_apply_verify_and_revert_roundtrip_on_mock_store() {
        let tmp = tempfile::tempdir().expect("create temp dir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();

        // Seed realistic stock Windows 11 values (AllowGameDVR intentionally NotPresent).
        store.seed(RegHive::Hkcu, GAME_BAR_PATH, AUTO_GAME_MODE_NAME, RegValue::Dword(0));
        store.seed(
            RegHive::Hkcu,
            DX_PREFS_PATH,
            DX_GLOBAL_SETTINGS_NAME,
            RegValue::String("AutoHDREnable=1;SwapEffectUpgradeEnable=0;".to_string()),
        );
        store.seed(RegHive::Hkcu, GAME_CONFIG_STORE_PATH, GAME_DVR_ENABLED_NAME, RegValue::Dword(1));
        store.seed(RegHive::Hkcu, GAME_DVR_USER_PATH, APP_CAPTURE_ENABLED_NAME, RegValue::Dword(1));
        store.seed(
            RegHive::Hklm,
            MMCSS_PROFILE_PATH,
            NETWORK_THROTTLING_INDEX_NAME,
            RegValue::Dword(10),
        );
        store.seed(
            RegHive::Hklm,
            MMCSS_PROFILE_PATH,
            SYSTEM_RESPONSIVENESS_NAME,
            RegValue::Dword(20),
        );
        store.seed(
            RegHive::Hklm,
            PRIORITY_CONTROL_PATH,
            WIN32_PRIORITY_SEPARATION_NAME,
            RegValue::Dword(0x02),
        );
        store.seed(RegHive::Hklm, GRAPHICS_DRIVERS_PATH, HW_SCH_MODE_NAME, RegValue::Dword(1));

        let desired = GamingTweaksDesired {
            game_mode_enabled: true,
            windowed_opt_enabled: true,
            game_dvr_off: true,
            network_throttling_disabled: true,
            system_responsiveness: 0, // Must clamp to 10!
            win32_priority_separation: 0x2A,
            hags_enabled: true,
            mouse_accel_off: None,
            sticky_keys_hotkey_off: None,
            dwm_overlay_fix_enabled: None,
        };

        // 1. Dry-run preview must not mutate store.
        let diffs = preview_diff(&store, &desired).expect("preview diff");
        assert_eq!(diffs.len(), 9);
        assert!(diffs.iter().any(|d| d.value_name == HW_SCH_MODE_NAME && d.requires_reboot));
        assert!(diffs
            .iter()
            .any(|d| d.value_name == ALLOW_GAME_DVR_NAME && d.current_display == "<NOT_PRESENT>"));
        assert_eq!(
            store.read_reg(RegHive::Hkcu, GAME_BAR_PATH, AUTO_GAME_MODE_NAME).unwrap(),
            RegValue::Dword(0)
        );

        // 2. Apply with automatic snapshot & read-after-write verification.
        let applied = apply_gaming_tweaks(&store, &mgr, "Slice2 Roundtrip", &desired)
            .expect("apply gaming tweaks");
        let snap_id = applied.snapshot_id.expect("snapshot id created");
        assert!(applied.all_verified);
        assert!(applied.reboot_required);
        assert_eq!(applied.results.len(), 9);
        assert_eq!(applied.updated_state.system_responsiveness, 10);
        assert_eq!(applied.updated_state.win32_priority_separation, 0x2A);
        assert!(applied.updated_state.game_dvr_off);
        assert!(applied.updated_state.windowed_opt_enabled);
        assert_eq!(
            applied.updated_state.dx_global_settings_raw.as_deref(),
            Some("AutoHDREnable=1;SwapEffectUpgradeEnable=1;")
        );

        // 3. Re-previewing same desired state yields zero diffs.
        let empty_diffs = preview_diff(&store, &desired).expect("empty preview");
        assert!(empty_diffs.is_empty());

        // 4. Revert snapshot and verify 100% restoration including deleting AllowGameDVR.
        let report = mgr.revert_snapshot(&store, &snap_id).expect("revert snapshot");
        assert!(report.all_verified);
        assert_eq!(report.succeeded, 9);
        assert_eq!(
            store.read_reg(RegHive::Hklm, GAME_DVR_POLICY_PATH, ALLOW_GAME_DVR_NAME).unwrap(),
            RegValue::NotPresent
        );
        assert_eq!(
            store.read_reg(RegHive::Hkcu, DX_PREFS_PATH, DX_GLOBAL_SETTINGS_NAME).unwrap(),
            RegValue::String("AutoHDREnable=1;SwapEffectUpgradeEnable=0;".to_string())
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, MMCSS_PROFILE_PATH, SYSTEM_RESPONSIVENESS_NAME).unwrap(),
            RegValue::Dword(20)
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, PRIORITY_CONTROL_PATH, WIN32_PRIORITY_SEPARATION_NAME).unwrap(),
            RegValue::Dword(0x02)
        );
        assert_eq!(
            store.read_reg(RegHive::Hklm, GRAPHICS_DRIVERS_PATH, HW_SCH_MODE_NAME).unwrap(),
            RegValue::Dword(1)
        );
        assert_eq!(store.len(), 8);
    }

    fn seed_baseline_gaming_values(store: &MockSystemStore) {
        store.seed(RegHive::Hkcu, GAME_BAR_PATH, AUTO_GAME_MODE_NAME, RegValue::Dword(1));
        store.seed(
            RegHive::Hkcu,
            DX_PREFS_PATH,
            DX_GLOBAL_SETTINGS_NAME,
            RegValue::String("SwapEffectUpgradeEnable=0;".to_string()),
        );
        store.seed(RegHive::Hkcu, GAME_CONFIG_STORE_PATH, GAME_DVR_ENABLED_NAME, RegValue::Dword(1));
        store.seed(RegHive::Hkcu, GAME_DVR_USER_PATH, APP_CAPTURE_ENABLED_NAME, RegValue::Dword(1));
        store.seed(
            RegHive::Hklm,
            MMCSS_PROFILE_PATH,
            NETWORK_THROTTLING_INDEX_NAME,
            RegValue::Dword(NETWORK_THROTTLING_DEFAULT),
        );
        store.seed(
            RegHive::Hklm,
            MMCSS_PROFILE_PATH,
            SYSTEM_RESPONSIVENESS_NAME,
            RegValue::Dword(SYSTEM_RESPONSIVENESS_DEFAULT),
        );
        store.seed(
            RegHive::Hklm,
            PRIORITY_CONTROL_PATH,
            WIN32_PRIORITY_SEPARATION_NAME,
            RegValue::Dword(0x02),
        );
        store.seed(RegHive::Hklm, GRAPHICS_DRIVERS_PATH, HW_SCH_MODE_NAME, RegValue::Dword(HAGS_ON));
    }

    #[test]
    fn mouse_accel_reg_sz_diff_apply_verify_and_revert_roundtrip() {
        let tmp = tempfile::tempdir().expect("create temp dir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        seed_baseline_gaming_values(&store);

        store.seed(
            RegHive::Hkcu,
            MOUSE_CONTROL_PANEL_PATH,
            MOUSE_SPEED_NAME,
            RegValue::String("1".to_string()),
        );
        store.seed(
            RegHive::Hkcu,
            MOUSE_CONTROL_PANEL_PATH,
            MOUSE_THRESHOLD1_NAME,
            RegValue::String("6".to_string()),
        );
        store.seed(
            RegHive::Hkcu,
            MOUSE_CONTROL_PANEL_PATH,
            MOUSE_THRESHOLD2_NAME,
            RegValue::String("10".to_string()),
        );

        let before = read_state(&store).expect("read state");
        assert!(!before.mouse_accel_off);
        assert_eq!(read_mouse_spi_params(&store), [6, 10, 1]);

        let desired = GamingTweaksDesired {
            game_mode_enabled: before.game_mode_enabled,
            windowed_opt_enabled: before.windowed_opt_enabled,
            game_dvr_off: before.game_dvr_off,
            network_throttling_disabled: before.network_throttling_disabled,
            system_responsiveness: before.system_responsiveness,
            win32_priority_separation: before.win32_priority_separation,
            hags_enabled: before.hags_enabled,
            mouse_accel_off: Some(true),
            sticky_keys_hotkey_off: None,
            dwm_overlay_fix_enabled: None,
        };

        assert!(!requires_hklm_elevation(&store, &desired).expect("hkcu only"));
        let diffs = preview_diff(&store, &desired).expect("preview");
        assert_eq!(diffs.len(), 3);
        assert!(diffs.iter().all(|d| d.hive == RegHive::Hkcu));
        assert!(diffs.iter().all(|d| d.proposed_display == r#"REG_SZ("0")"#));
        assert!(diffs.iter().all(|d| is_mouse_control_panel_target(&d.target)));

        let applied = apply_gaming_tweaks(&store, &mgr, "Mouse Accel OFF", &desired).expect("apply");
        assert!(applied.all_verified);
        assert!(!applied.reboot_required);
        assert!(applied.updated_state.mouse_accel_off);
        assert_eq!(read_mouse_spi_params(&store), [0, 0, 0]);
        assert_eq!(
            store.read_reg(RegHive::Hkcu, MOUSE_CONTROL_PANEL_PATH, MOUSE_SPEED_NAME).unwrap(),
            RegValue::String("0".to_string())
        );

        // Idempotent re-preview
        assert!(preview_diff(&store, &desired).expect("empty preview").is_empty());

        let snap_id = applied.snapshot_id.expect("snapshot id");
        let report = mgr.revert_snapshot(&store, &snap_id).expect("revert");
        assert!(report.all_verified);
        assert_eq!(report.succeeded, 3);
        assert_eq!(
            store.read_reg(RegHive::Hkcu, MOUSE_CONTROL_PANEL_PATH, MOUSE_SPEED_NAME).unwrap(),
            RegValue::String("1".to_string())
        );
        assert_eq!(
            store.read_reg(RegHive::Hkcu, MOUSE_CONTROL_PANEL_PATH, MOUSE_THRESHOLD1_NAME).unwrap(),
            RegValue::String("6".to_string())
        );
        assert_eq!(
            store.read_reg(RegHive::Hkcu, MOUSE_CONTROL_PANEL_PATH, MOUSE_THRESHOLD2_NAME).unwrap(),
            RegValue::String("10".to_string())
        );
        assert_eq!(read_mouse_spi_params(&store), [6, 10, 1]);
    }

    #[test]
    fn mouse_accel_not_present_reverts_to_absent_with_windows_default_spi_params() {
        let tmp = tempfile::tempdir().expect("create temp dir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        seed_baseline_gaming_values(&store);
        // Pre-existing HKCU\Control Panel\Mouse key with NO mouse accel values present.
        store.seed_key(RegHive::Hkcu, MOUSE_CONTROL_PANEL_PATH);

        let (params_before, all_present_before) = read_mouse_spi_params_with_presence(&store);
        assert_eq!(params_before, [6, 10, 1]);
        assert!(!all_present_before);

        let before = read_state(&store).expect("read state");
        let desired = GamingTweaksDesired {
            game_mode_enabled: before.game_mode_enabled,
            windowed_opt_enabled: before.windowed_opt_enabled,
            game_dvr_off: before.game_dvr_off,
            network_throttling_disabled: before.network_throttling_disabled,
            system_responsiveness: before.system_responsiveness,
            win32_priority_separation: before.win32_priority_separation,
            hags_enabled: before.hags_enabled,
            mouse_accel_off: Some(true),
            sticky_keys_hotkey_off: None,
            dwm_overlay_fix_enabled: None,
        };

        let applied = apply_gaming_tweaks(&store, &mgr, "Mouse Absent Apply", &desired).expect("apply");
        assert!(applied.all_verified);
        let (params_applied, all_present_applied) = read_mouse_spi_params_with_presence(&store);
        assert_eq!(params_applied, [0, 0, 0]);
        assert!(all_present_applied);

        let snap_id = applied.snapshot_id.expect("snapshot id");
        let report = mgr.revert_snapshot(&store, &snap_id).expect("revert");
        assert!(report.all_verified);
        assert_eq!(
            store.read_reg(RegHive::Hkcu, MOUSE_CONTROL_PANEL_PATH, MOUSE_SPEED_NAME).unwrap(),
            RegValue::NotPresent
        );
        assert!(store.key_exists(RegHive::Hkcu, MOUSE_CONTROL_PANEL_PATH).unwrap());
        let (params_after, all_present_after) = read_mouse_spi_params_with_presence(&store);
        assert_eq!(params_after, [6, 10, 1]);
        assert!(!all_present_after, "caller must use SPIF_SENDCHANGE only so absent keys are not recreated");
    }

    #[test]
    fn dwm_overlay_min_fps_is_excluded_from_recommended_and_roundtrips() {
        let tmp = tempfile::tempdir().expect("create temp dir");
        let mgr = SnapshotManager::new(tmp.path());
        let store = MockSystemStore::new();
        seed_baseline_gaming_values(&store);

        // Recommended must NEVER stage OverlayMinFPS while enabling mouse accel OFF
        let rec = GamingTweaksDesired::recommended();
        assert_eq!(rec.mouse_accel_off, Some(true));
        assert_eq!(rec.dwm_overlay_fix_enabled, None);
        let rec_diffs = preview_diff(&store, &rec).expect("rec preview");
        assert!(
            !rec_diffs.iter().any(|d| d.value_name == OVERLAY_MIN_FPS_NAME),
            "Load recommended must never touch OverlayMinFPS"
        );

        let before = read_state(&store).expect("read state");
        assert!(!before.dwm_overlay_fix_enabled);
        assert_eq!(before.overlay_min_fps_raw, None);

        let desired_on = GamingTweaksDesired {
            game_mode_enabled: before.game_mode_enabled,
            windowed_opt_enabled: before.windowed_opt_enabled,
            game_dvr_off: before.game_dvr_off,
            network_throttling_disabled: before.network_throttling_disabled,
            system_responsiveness: before.system_responsiveness,
            win32_priority_separation: before.win32_priority_separation,
            hags_enabled: before.hags_enabled,
            mouse_accel_off: None,
            sticky_keys_hotkey_off: None,
            dwm_overlay_fix_enabled: Some(true),
        };
        assert!(requires_hklm_elevation(&store, &desired_on).expect("hklm check"));
        let diffs = preview_diff(&store, &desired_on).expect("preview");
        assert_eq!(diffs.len(), 1);
        assert_eq!(diffs[0].value_name, OVERLAY_MIN_FPS_NAME);
        assert!(diffs[0].requires_reboot);

        let applied = apply_gaming_tweaks(&store, &mgr, "DWM Fix ON", &desired_on).expect("apply");
        assert!(applied.all_verified);
        assert!(applied.reboot_required);
        assert!(applied.updated_state.dwm_overlay_fix_enabled);
        assert_eq!(applied.updated_state.overlay_min_fps_raw, Some(0));
        assert_eq!(
            store.read_reg(RegHive::Hklm, DWM_PATH, OVERLAY_MIN_FPS_NAME).unwrap(),
            RegValue::Dword(0)
        );

        let snap_id = applied.snapshot_id.expect("snapshot id");
        let report = mgr.revert_snapshot(&store, &snap_id).expect("revert");
        assert!(report.all_verified);
        assert_eq!(
            store.read_reg(RegHive::Hklm, DWM_PATH, OVERLAY_MIN_FPS_NAME).unwrap(),
            RegValue::NotPresent
        );

        // Re-apply then disable via explicit desired_off (deletes value cleanly)
        let _ = apply_gaming_tweaks(&store, &mgr, "DWM Fix ON again", &desired_on).expect("apply");
        let desired_off = GamingTweaksDesired {
            dwm_overlay_fix_enabled: Some(false),
            ..desired_on
        };
        let off_res = apply_gaming_tweaks(&store, &mgr, "DWM Fix OFF", &desired_off).expect("apply off");
        assert!(off_res.all_verified);
        assert!(!off_res.updated_state.dwm_overlay_fix_enabled);
        assert_eq!(
            store.read_reg(RegHive::Hklm, DWM_PATH, OVERLAY_MIN_FPS_NAME).unwrap(),
            RegValue::NotPresent
        );
    }

    #[test]
    fn sticky_keys_bitmask_math_preserves_unrelated_bits() {
        assert_eq!(parse_sticky_keys_flags(None), 510);
        assert_eq!(parse_sticky_keys_flags(Some("invalid")), 510);
        assert_eq!(parse_sticky_keys_flags(Some(" 510 ")), 510);
        assert_eq!(parse_sticky_keys_flags(Some("511")), 511);
        assert_eq!(parse_sticky_keys_flags(Some("506")), 506);
        assert_eq!(parse_sticky_keys_flags(Some("58")), 58);

        // Disable hotkey (and StickyKeys ON bit) while preserving all other bits
        assert_eq!(compute_sticky_keys_flags(510, true), 506);
        assert_eq!(compute_sticky_keys_flags(511, true), 506);
        assert_eq!(compute_sticky_keys_flags(506, true), 506);
        assert_eq!(compute_sticky_keys_flags(58, true), 58);

        // Re-enable hotkey while preserving all other bits (never hardcodes 510)
        assert_eq!(compute_sticky_keys_flags(506, false), 510);
        assert_eq!(compute_sticky_keys_flags(58, false), 62);
        assert_eq!(compute_sticky_keys_flags(511, false), 511);

        assert!(is_sticky_keys_target(r"HKCU\Control Panel\Accessibility\StickyKeys::Flags"));
        assert!(is_sticky_keys_target(r"control panel\accessibility\stickykeys::flags"));
        assert!(!is_sticky_keys_target(r"HKCU\Control Panel\Mouse::MouseSpeed"));
    }

    #[test]
    fn sticky_keys_apply_and_revert_roundtrip_existing_and_absent() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let mgr = SnapshotManager::new(tmp.path());

        // Case 1: Pre-existing "510"
        let store = MockSystemStore::new();
        seed_baseline_gaming_values(&store);
        store.seed(
            RegHive::Hkcu,
            STICKY_KEYS_PATH,
            STICKY_KEYS_FLAGS_NAME,
            RegValue::String("510".to_string()),
        );

        let before = read_state(&store).expect("read state");
        assert!(!before.sticky_keys_hotkey_off);
        assert_eq!(before.sticky_keys_flags_raw.as_deref(), Some("510"));

        let desired = GamingTweaksDesired {
            game_mode_enabled: before.game_mode_enabled,
            windowed_opt_enabled: before.windowed_opt_enabled,
            game_dvr_off: before.game_dvr_off,
            network_throttling_disabled: before.network_throttling_disabled,
            system_responsiveness: before.system_responsiveness,
            win32_priority_separation: before.win32_priority_separation,
            hags_enabled: before.hags_enabled,
            mouse_accel_off: None,
            sticky_keys_hotkey_off: Some(true),
            dwm_overlay_fix_enabled: None,
        };
        assert!(!requires_hklm_elevation(&store, &desired).expect("hkcu only"));
        let diffs = preview_diff(&store, &desired).expect("preview");
        assert_eq!(diffs.len(), 1);
        assert_eq!(diffs[0].hive, RegHive::Hkcu);
        assert_eq!(diffs[0].proposed_display, r#"REG_SZ("506")"#);
        assert!(is_sticky_keys_target(&diffs[0].target));

        let applied = apply_gaming_tweaks(&store, &mgr, "StickyKeys OFF", &desired).expect("apply");
        assert!(applied.all_verified);
        assert!(!applied.reboot_required);
        assert!(applied.updated_state.sticky_keys_hotkey_off);
        assert_eq!(read_sticky_keys_spi_flags_with_presence(&store), (506, true));
        assert!(preview_diff(&store, &desired).expect("idempotent").is_empty());

        let snap_id = applied.snapshot_id.expect("snap id");
        let report = mgr.revert_snapshot(&store, &snap_id).expect("revert");
        assert!(report.all_verified);
        assert_eq!(report.succeeded, 1);
        assert_eq!(
            store.read_reg(RegHive::Hkcu, STICKY_KEYS_PATH, STICKY_KEYS_FLAGS_NAME).unwrap(),
            RegValue::String("510".to_string())
        );
        assert_eq!(read_sticky_keys_spi_flags_with_presence(&store), (510, true));

        // Case 2: Initially NotPresent
        let store2 = MockSystemStore::new();
        seed_baseline_gaming_values(&store2);
        store2.seed_key(RegHive::Hkcu, STICKY_KEYS_PATH);
        assert_eq!(read_sticky_keys_spi_flags_with_presence(&store2), (510, false));
        let before2 = read_state(&store2).expect("read state 2");
        assert!(!before2.sticky_keys_hotkey_off);

        let applied2 = apply_gaming_tweaks(&store2, &mgr, "StickyKeys Absent", &desired).expect("apply2");
        assert!(applied2.all_verified);
        assert_eq!(read_sticky_keys_spi_flags_with_presence(&store2), (506, true));

        let snap_id2 = applied2.snapshot_id.expect("snap id 2");
        let report2 = mgr.revert_snapshot(&store2, &snap_id2).expect("revert2");
        assert!(report2.all_verified);
        assert_eq!(
            store2.read_reg(RegHive::Hkcu, STICKY_KEYS_PATH, STICKY_KEYS_FLAGS_NAME).unwrap(),
            RegValue::NotPresent
        );
        assert_eq!(read_sticky_keys_spi_flags_with_presence(&store2), (510, false));
        assert_eq!(GamingTweaksDesired::recommended().sticky_keys_hotkey_off, Some(true));
    }

    #[test]
    fn sticky_keys_dword_type_is_read_accurately_and_preserved_across_apply_revert() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let mgr = SnapshotManager::new(tmp.path());

        // Case 1: Live Win11 25H2 style REG_DWORD 0x3a (58) — hotkey bit (0x04) is already OFF!
        let store = MockSystemStore::new();
        seed_baseline_gaming_values(&store);
        store.seed(
            RegHive::Hkcu,
            STICKY_KEYS_PATH,
            STICKY_KEYS_FLAGS_NAME,
            RegValue::Dword(0x3a),
        );
        let st = read_state(&store).expect("read state");
        assert!(st.sticky_keys_hotkey_off, "0x3a has SKF_HOTKEYACTIVE cleared");
        assert_eq!(st.sticky_keys_flags_raw.as_deref(), Some("58"));
        assert_eq!(read_sticky_keys_spi_flags_with_presence(&store), (58, true));

        // Re-enabling hotkey on REG_DWORD 58 must write REG_DWORD 62 (preserving type and unrelated bits)
        let desired_on = GamingTweaksDesired {
            game_mode_enabled: st.game_mode_enabled,
            windowed_opt_enabled: st.windowed_opt_enabled,
            game_dvr_off: st.game_dvr_off,
            network_throttling_disabled: st.network_throttling_disabled,
            system_responsiveness: st.system_responsiveness,
            win32_priority_separation: st.win32_priority_separation,
            hags_enabled: st.hags_enabled,
            mouse_accel_off: None,
            sticky_keys_hotkey_off: Some(false),
            dwm_overlay_fix_enabled: None,
        };
        let diffs = preview_diff(&store, &desired_on).expect("preview");
        assert_eq!(diffs.len(), 1);
        assert_eq!(diffs[0].proposed_display, "DWORD(0x0000003e / 62)");

        let applied = apply_gaming_tweaks(&store, &mgr, "StickyKeys DWORD ON", &desired_on)
            .expect("apply");
        assert!(applied.all_verified);
        assert!(!applied.updated_state.sticky_keys_hotkey_off);
        assert_eq!(
            store
                .read_reg(RegHive::Hkcu, STICKY_KEYS_PATH, STICKY_KEYS_FLAGS_NAME)
                .unwrap(),
            RegValue::Dword(62)
        );

        let snap_id = applied.snapshot_id.expect("snap id");
        let report = mgr.revert_snapshot(&store, &snap_id).expect("revert");
        assert!(report.all_verified);
        assert_eq!(
            store
                .read_reg(RegHive::Hkcu, STICKY_KEYS_PATH, STICKY_KEYS_FLAGS_NAME)
                .unwrap(),
            RegValue::Dword(0x3a)
        );
    }

    #[test]
    fn absent_sticky_keys_with_hotkey_on_does_not_materialize_key_and_roundtrips_idempotently() {
        let store = MockSystemStore::new();
        let tmp = tempfile::tempdir().expect("temp dir");
        let mgr = SnapshotManager::new(tmp.path());

        let mut keep_on = GamingTweaksDesired::recommended();
        keep_on.mouse_accel_off = None;
        keep_on.sticky_keys_hotkey_off = Some(false);
        let diffs_absent = preview_diff(&store, &keep_on).expect("preview");
        assert!(
            !diffs_absent.iter().any(|d| d.path == STICKY_KEYS_PATH),
            "must not write StickyKeys\\Flags=510 when absent and hotkey stays enabled"
        );

        // Full idempotency matrix: apply -> second preview == 0 -> revert == exact empty store
        let rec = GamingTweaksDesired::recommended();
        let applied = apply_gaming_tweaks(&store, &mgr, "Idempotency", &rec).expect("apply");
        assert!(applied.all_verified);
        let second = preview_diff(&store, &rec).expect("second preview");
        assert!(second.is_empty(), "expected 0 diffs after apply, got: {second:?}");

        let report = mgr
            .revert_snapshot(&store, applied.snapshot_id.as_deref().unwrap())
            .expect("revert");
        assert!(report.all_verified);
        assert_eq!(store.len(), 0, "all newly created values must be removed on revert");
        assert!(!store.key_exists(RegHive::Hkcu, STICKY_KEYS_PATH).unwrap());
    }
}
