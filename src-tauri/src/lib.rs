#[cfg(windows)]
pub mod bios_win;
pub mod drivers_win;
pub mod irq_win;
pub mod net_win;
pub mod nvapi_win;
pub mod power_win;
pub mod repair_win;
pub mod scanner;
pub mod telemetry_win;
pub mod uninstaller_win;

use std::sync::{Arc, Mutex};
use mafius_core::audits::evaluate_bottleneck_audits;
use mafius_core::repair::{evaluate_pending_reboot, evaluate_system_protection};
use mafius_core::diagnostic::{
    serialize_sanitized_bundle, DiagnosticBundle, DiagnosticExportResult,
    InputGuardrailsDiagnostic, IrqDiagnosticItem, NicNdiDiagnosticItem, NicNdiParamDiagnostic,
    NvidiaComponentDiagnostic,
};
use mafius_core::drivers::DriversFirmwareState;
use mafius_core::shader_cache::{self, ShaderCacheCleanResult, ShaderCacheScan};
use mafius_core::snapshot::{create_restore_point as run_restore_point, SnapshotManager};
use mafius_core::store::WindowsSystemStore;
use mafius_core::telemetry::LiveTelemetrySample;
use mafius_core::tweaks::dns::{
    self, ApplyDnsResult, DnsBenchmarkResult, DnsControl, DnsState, FlushDnsResult,
};
use mafius_core::tweaks::gaming::{
    self, ApplyGamingTweaksResult, GamingTweaksDesired, GamingTweaksState,
};
use mafius_core::tweaks::gpu_security::{
    self, ApplyGpuSecurityResult, GpuSecurityDesired, GpuSecurityState,
};
use mafius_core::tweaks::irq::{self, ApplyIrqTweaksResult, IrqDeviceEdit, IrqState};
use mafius_core::tweaks::network;
use mafius_core::tweaks::power::{
    self, ApplyPowerTweaksResult, PowerTweaksDesired, PowerTweaksState,
};
use mafius_core::tweaks::services::{
    self, ApplyNetworkServicesResult, NetworkServicesDesired, NetworkServicesPreview,
    NetworkServicesState,
};
use mafius_core::tweaks::startup::StartupScope;
use mafius_core::types::{
    RestorePointResult, RevertReport, SnapshotEntry, SystemProfile, TweakDiffItem,
};
use net_win::{WindowsDnsControl, WindowsTaskControl};
use nvapi_win::WindowsNvDrsControl;
use power_win::WindowsPowerControl;
use telemetry_win::TelemetrySampler;

#[cfg(windows)]
pub(crate) fn system32_exe(exe: &str) -> std::path::PathBuf {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemDirectoryW(lp_buffer: *mut u16, u_size: u32) -> u32;
    }
    let mut buf = [0u16; 512];
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len > 0 && len < buf.len() {
        if let Ok(dir) = String::from_utf16(&buf[..len]) {
            return std::path::PathBuf::from(dir).join(exe);
        }
    }
    let sys_root = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
    sys_root.join("System32").join(exe)
}

#[cfg(windows)]
pub(crate) fn decode_oem_output(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    // Check UTF-16LE / UTF-8 BOM first via core helper.
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return mafius_core::repair::decode_windows_cli_output(bytes);
    }
    if std::str::from_utf8(bytes).is_ok() {
        return String::from_utf8_lossy(bytes).replace('\0', "");
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetOEMCP() -> u32;
        fn MultiByteToWideChar(
            code_page: u32,
            dw_flags: u32,
            lp_multi_byte_str: *const u8,
            cb_multi_byte: i32,
            lp_wide_char_str: *mut u16,
            cch_wide_char: i32,
        ) -> i32;
    }
    let Ok(in_len) = i32::try_from(bytes.len()) else {
        return String::from_utf8_lossy(bytes).replace('\0', "");
    };
    unsafe {
        let cp = GetOEMCP();
        let needed = MultiByteToWideChar(cp, 0, bytes.as_ptr(), in_len, std::ptr::null_mut(), 0);
        if needed > 0 {
            let mut wide = vec![0u16; needed as usize];
            let written = MultiByteToWideChar(
                cp,
                0,
                bytes.as_ptr(),
                in_len,
                wide.as_mut_ptr(),
                needed,
            );
            if written > 0 {
                return String::from_utf16_lossy(&wide[..written as usize]).replace('\0', "");
            }
        }
    }
    String::from_utf8_lossy(bytes).replace('\0', "")
}

#[derive(Default)]
struct CachedSystemProfile(Arc<Mutex<Option<SystemProfile>>>);

struct TelemetryState(Arc<Mutex<TelemetrySampler>>);

impl Default for TelemetryState {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(TelemetrySampler::new())))
    }
}

#[tauri::command]
async fn get_bios_audit(
    force_rescan: Option<bool>,
    cached_profile: tauri::State<'_, CachedSystemProfile>,
) -> Result<mafius_core::BiosAuditReport, String> {
    #[cfg(windows)]
    {
        let cached = if force_rescan.unwrap_or(false) {
            None
        } else {
            cached_profile.0.lock().ok().and_then(|g| g.clone())
        };
        tauri::async_runtime::spawn_blocking(move || bios_win::collect_with_profile(cached))
            .await
            .map_err(|e| format!("BIOS scan failed: {e}"))?
    }
    #[cfg(not(windows))]
    {
        let _ = (force_rescan, cached_profile);
        Err("BIOS audit requires Windows.".into())
    }
}

#[tauri::command]
async fn get_bitlocker_status() -> Result<Option<bool>, String> {
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(bios_win::query_bitlocker_status)
            .await
            .map_err(|e| format!("BitLocker status probe failed: {e}"))
    }
    #[cfg(not(windows))]
    Ok(None)
}

#[tauri::command]
async fn get_live_telemetry(
    telemetry: tauri::State<'_, TelemetryState>,
) -> Result<LiveTelemetrySample, String> {
    let sampler = Arc::clone(&telemetry.0);
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = sampler
            .lock()
            .map_err(|_| "Telemetry sampler lock poisoned".to_string())?;
        Ok(guard.sample())
    })
    .await
    .map_err(|e| format!("Telemetry sample task failed: {e}"))?
}

#[tauri::command]
async fn reboot_to_uefi() -> Result<(), String> {
    #[cfg(windows)]
    return tauri::async_runtime::spawn_blocking(bios_win::reboot)
        .await
        .map_err(|e| format!("Firmware restart failed: {e}"))?;
    #[cfg(not(windows))]
    Err("Firmware restart requires Windows.".into())
}

#[tauri::command]
async fn scan_system_profile(
    cached_profile: tauri::State<'_, CachedSystemProfile>,
) -> Result<SystemProfile, String> {
    let cache = Arc::clone(&cached_profile.0);
    tauri::async_runtime::spawn_blocking(move || {
        let profile = scanner::scan_system_profile();
        if let Ok(mut guard) = cache.lock() {
            *guard = Some(profile.clone());
        }
        profile
    })
    .await
    .map_err(|e| format!("System scan task failed: {e}"))
}

#[tauri::command]
async fn list_snapshots() -> Result<Vec<SnapshotEntry>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        SnapshotManager::from_default_dir()
            .list_snapshots()
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("List snapshots task failed: {e}"))?
}

#[cfg(windows)]
fn apply_live_mouse_params(store: &dyn mafius_core::store::SystemStore) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_SETMOUSE,
    };
    let (mut params, all_present) = gaming::read_mouse_spi_params_with_presence(store);
    // When all 3 registry values exist (every apply and any revert restoring prior values),
    // persist & broadcast with SPIF_UPDATEINIFILE | SPIF_SENDCHANGE.
    // When reverting back to absent (NotPresent) registry values, pass SPIF_SENDCHANGE only so
    // live Win32 cursor parameters return to [6, 10, 1] without recreating deleted registry values.
    let flags = if all_present {
        SPIF_UPDATEINIFILE | SPIF_SENDCHANGE
    } else {
        SPIF_SENDCHANGE
    };
    unsafe {
        SystemParametersInfoW(
            SPI_SETMOUSE,
            0,
            params.as_mut_ptr() as *mut core::ffi::c_void,
            flags,
        );
    }
}

#[cfg(not(windows))]
fn apply_live_mouse_params(_store: &dyn mafius_core::store::SystemStore) {}

#[cfg(windows)]
fn apply_live_sticky_keys_params(store: &dyn mafius_core::store::SystemStore) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE,
    };

    #[repr(C)]
    struct StickyKeysSpi {
        cb_size: u32,
        dw_flags: u32,
    }
    const _: () = assert!(core::mem::size_of::<StickyKeysSpi>() == 8);

    const SPI_GETSTICKYKEYS: u32 = 0x003A;
    const SPI_SETSTICKYKEYS: u32 = 0x003B;

    let mut sk = StickyKeysSpi {
        cb_size: core::mem::size_of::<StickyKeysSpi>() as u32,
        dw_flags: 0,
    };
    unsafe {
        let got = SystemParametersInfoW(
            SPI_GETSTICKYKEYS,
            sk.cb_size,
            &mut sk as *mut _ as *mut core::ffi::c_void,
            0,
        );
        if got != 0 {
            let (target_flags, is_present) = gaming::read_sticky_keys_spi_flags_with_presence(store);
            sk.dw_flags = target_flags;
            let flags = if is_present {
                SPIF_UPDATEINIFILE | SPIF_SENDCHANGE
            } else {
                SPIF_SENDCHANGE
            };
            SystemParametersInfoW(
                SPI_SETSTICKYKEYS,
                sk.cb_size,
                &mut sk as *mut _ as *mut core::ffi::c_void,
                flags,
            );
        }
    }
}

#[cfg(not(windows))]
fn apply_live_sticky_keys_params(_store: &dyn mafius_core::store::SystemStore) {}

#[tauri::command]
async fn revert_snapshot(snapshot_id: String) -> Result<RevertReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = WindowsSystemStore::new();
        let power = WindowsPowerControl::new();
        let tasks = WindowsTaskControl::new();
        let nv_drs = WindowsNvDrsControl::new();
        let dns = WindowsDnsControl::new();
        let report = SnapshotManager::from_default_dir()
            .revert_snapshot_all(
                &store,
                Some(&power),
                Some(&tasks),
                Some(&nv_drs),
                Some(&dns),
                &snapshot_id,
            )
            .map_err(|e| e.to_string())?;
        if report
            .results
            .iter()
            .any(|r| r.ok && gaming::is_mouse_control_panel_target(&r.target))
        {
            apply_live_mouse_params(&store);
        }
        if report
            .results
            .iter()
            .any(|r| r.ok && gaming::is_sticky_keys_target(&r.target))
        {
            apply_live_sticky_keys_params(&store);
        }
        Ok(report)
    })
    .await
    .map_err(|e| format!("Revert snapshot task failed: {e}"))?
}

#[tauri::command]
async fn create_restore_point(description: String) -> Result<RestorePointResult, String> {
    tauri::async_runtime::spawn_blocking(move || run_restore_point(&description))
        .await
        .map_err(|e| format!("Restore point task failed: {e}"))
}

#[tauri::command]
async fn get_snapshot_dir() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| {
        SnapshotManager::default_dir().to_string_lossy().to_string()
    })
    .await
    .map_err(|e| format!("Snapshot dir task failed: {e}"))
}

#[tauri::command]
async fn get_gaming_tweaks_state() -> Result<GamingTweaksState, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let store = WindowsSystemStore::new();
        gaming::read_state(&store).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Gaming state task failed: {e}"))?
}

#[tauri::command]
async fn preview_gaming_tweaks(desired: GamingTweaksDesired) -> Result<Vec<TweakDiffItem>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = WindowsSystemStore::new();
        gaming::preview_diff(&store, &desired).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Gaming preview task failed: {e}"))?
}

#[tauri::command]
async fn apply_gaming_tweaks(
    desired: GamingTweaksDesired,
    label: String,
) -> Result<ApplyGamingTweaksResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = WindowsSystemStore::new();
        let needs_hklm =
            gaming::requires_hklm_elevation(&store, &desired).map_err(|e| e.to_string())?;
        if needs_hklm && !scanner::is_process_elevated() {
            return Err(
                "Administrator elevation is required to apply HKLM tweaks. Relaunch Mafius Tweaking Util as Administrator."
                    .to_string(),
            );
        }
        let mgr = SnapshotManager::from_default_dir();
        let res = gaming::apply_gaming_tweaks(&store, &mgr, &label, &desired)
            .map_err(|e| e.to_string())?;
        if res
            .results
            .iter()
            .any(|r| r.ok && gaming::is_mouse_control_panel_target(&r.target))
        {
            apply_live_mouse_params(&store);
        }
        if res
            .results
            .iter()
            .any(|r| r.ok && gaming::is_sticky_keys_target(&r.target))
        {
            apply_live_sticky_keys_params(&store);
        }
        Ok(res)
    })
    .await
    .map_err(|e| format!("Gaming apply task failed: {e}"))?
}

#[tauri::command]
async fn get_power_tweaks_state() -> Result<PowerTweaksState, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let store = WindowsSystemStore::new();
        let power = WindowsPowerControl::new();
        let topo = scanner::current_topology_hint();
        power::read_state(&store, &power, &topo).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Power state task failed: {e}"))?
}

#[tauri::command]
async fn preview_power_tweaks(desired: PowerTweaksDesired) -> Result<Vec<TweakDiffItem>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = WindowsSystemStore::new();
        let power = WindowsPowerControl::new();
        let topo = scanner::current_topology_hint();
        power::preview_diff(&store, &power, &topo, &desired).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Power preview task failed: {e}"))?
}

#[tauri::command]
async fn apply_power_tweaks(
    desired: PowerTweaksDesired,
    label: String,
) -> Result<ApplyPowerTweaksResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if !scanner::is_process_elevated() {
            return Err(
                "Administrator elevation is required to apply power plan, PCIe, and USB power tweaks. Relaunch Mafius Tweaking Util as Administrator."
                    .to_string(),
            );
        }
        let store = WindowsSystemStore::new();
        let power = WindowsPowerControl::new();
        let mgr = SnapshotManager::from_default_dir();
        let topo = scanner::current_topology_hint();
        power::apply_power_tweaks(&store, &power, &mgr, &label, &topo, &desired)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Power apply task failed: {e}"))?
}

#[tauri::command]
async fn get_irq_state() -> Result<IrqState, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let store = WindowsSystemStore::new();
        let (cpu, usb_map) = std::thread::scope(|s| {
            let h_cpu = s.spawn(scanner::current_cpu_info);
            let h_usb = s.spawn(irq_win::detect_attached_usb_peripherals);
            (
                h_cpu.join().unwrap_or_else(|_| scanner::current_cpu_info()),
                h_usb.join().unwrap_or_default(),
            )
        });
        let logical = cpu.logical_threads.max(1);
        let physical = cpu.physical_cores.max(1);
        let mut devices =
            irq::read_irq_devices(&store, logical, &usb_map).map_err(|e| e.to_string())?;
        irq_win::enrich_irq_devices(&mut devices);
        Ok(IrqState {
            logical_threads: logical,
            physical_cores: physical,
            smt_enabled: logical > physical,
            primary_gaming_cores: cpu.primary_gaming_cores,
            devices,
        })
    })
    .await
    .map_err(|e| format!("IRQ state task failed: {e}"))?
}

#[tauri::command]
async fn preview_irq_tweaks(edits: Vec<IrqDeviceEdit>) -> Result<Vec<TweakDiffItem>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = WindowsSystemStore::new();
        let cpu = scanner::current_cpu_info();
        let logical = cpu.logical_threads.max(1);
        irq::preview_irq_diff(&store, logical, &edits).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("IRQ preview task failed: {e}"))?
}

#[tauri::command]
async fn apply_irq_tweaks(
    edits: Vec<IrqDeviceEdit>,
    label: String,
) -> Result<ApplyIrqTweaksResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if !scanner::is_process_elevated() {
            return Err(
                "Administrator elevation is required to modify PCI MSI mode and interrupt affinity policies. Relaunch Mafius Tweaking Util as Administrator."
                    .to_string(),
            );
        }
        let store = WindowsSystemStore::new();
        let mgr = SnapshotManager::from_default_dir();
        let cpu = scanner::current_cpu_info();
        let logical = cpu.logical_threads.max(1);
        let physical = cpu.physical_cores.max(1);
        let mut res = irq::apply_irq_tweaks(&store, &mgr, logical, &label, &edits)
            .map_err(|e| e.to_string())?;
        let usb_map = irq_win::detect_attached_usb_peripherals();
        if let Ok(mut devices) = irq::read_irq_devices(&store, logical, &usb_map) {
            irq_win::enrich_irq_devices(&mut devices);
            res.updated_state = IrqState {
                logical_threads: logical,
                physical_cores: physical,
                smt_enabled: logical > physical,
                primary_gaming_cores: cpu.primary_gaming_cores,
                devices,
            };
        } else {
            res.updated_state.physical_cores = physical;
            res.updated_state.smt_enabled = logical > physical;
            res.updated_state.primary_gaming_cores = cpu.primary_gaming_cores;
        }
        Ok(res)
    })
    .await
    .map_err(|e| format!("IRQ apply task failed: {e}"))?
}

#[tauri::command]
async fn get_network_services_state() -> Result<NetworkServicesState, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let store = WindowsSystemStore::new();
        let tasks = WindowsTaskControl::new();
        let mut state = services::read_network_services_state(&store, &tasks)?;
        net_win::enrich_nic_link_status(&mut state.nics);
        Ok(state)
    })
    .await
    .map_err(|e| format!("Network/Services scan task failed: {e}"))?
}

#[tauri::command]
async fn preview_network_services(
    desired: NetworkServicesDesired,
) -> Result<NetworkServicesPreview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = WindowsSystemStore::new();
        let tasks = WindowsTaskControl::new();
        services::preview_network_services(&store, &tasks, &desired)
    })
    .await
    .map_err(|e| format!("Network/Services preview task failed: {e}"))?
}

#[tauri::command]
async fn apply_network_services(
    desired: NetworkServicesDesired,
    restart_nic: bool,
    label: String,
) -> Result<ApplyNetworkServicesResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let needs_admin = !desired.nic_edits.is_empty()
            || !desired.service_edits.is_empty()
            || !desired.task_edits.is_empty()
            || desired
                .startup_edits
                .iter()
                .any(|e| e.scope != StartupScope::HkcuRun);
        if needs_admin && !scanner::is_process_elevated() {
            return Err(
                "Administrator elevation is required to modify NIC parameters, Windows services, scheduled tasks, or HKLM startup approvals. Relaunch Mafius Tweaking Util as Administrator."
                    .to_string(),
            );
        }
        let store = WindowsSystemStore::new();
        let tasks = WindowsTaskControl::new();
        let mgr = SnapshotManager::from_default_dir();
        let mut res = services::apply_network_services(&store, &tasks, &mgr, &label, &desired)?;

        if restart_nic && !res.modified_nic_guids.is_empty() {
            let mut restarted_any = false;
            let mut restart_errors = Vec::new();
            for guid in &res.modified_nic_guids {
                match net_win::restart_net_adapter(guid) {
                    Ok(true) => restarted_any = true,
                    Ok(false) => {
                        restart_errors.push(format!("Adapter {guid} was not found for restart."));
                    }
                    Err(e) => restart_errors.push(e),
                }
            }
            res.nic_restarted = restarted_any;
            if !restart_errors.is_empty() {
                res.nic_restart_message = Some(restart_errors.join(" | "));
            } else if restarted_any {
                res.nic_restart_message = Some(format!(
                    "Restarted {} modified physical network adapter(s).",
                    res.modified_nic_guids.len()
                ));
            }
        }

        net_win::enrich_nic_link_status(&mut res.updated_state.nics);
        Ok(res)
    })
    .await
    .map_err(|e| format!("Network/Services apply task failed: {e}"))?
}

#[tauri::command]
async fn get_gpu_security_state(
    extra_exes: Option<Vec<(String, String)>>,
) -> Result<GpuSecurityState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = WindowsSystemStore::new();
        let nv_drs = WindowsNvDrsControl::new();
        let tasks = WindowsTaskControl::new();
        let (nv_tasks, hint) = std::thread::scope(|s| {
            let h_tasks = s.spawn(net_win::discover_nvidia_telemetry_tasks);
            let h_hint = s.spawn(scanner::current_gpu_security_hint);
            (
                h_tasks.join().unwrap_or_default(),
                h_hint.join().unwrap_or_default(),
            )
        });
        let extras = extra_exes.unwrap_or_default();
        gpu_security::read_gpu_security_state(&store, &nv_drs, &tasks, &nv_tasks, &extras, &hint)
    })
    .await
    .map_err(|e| format!("GPU/Security scan task failed: {e}"))?
}

#[tauri::command]
async fn preview_gpu_security(
    desired: GpuSecurityDesired,
) -> Result<Vec<TweakDiffItem>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = WindowsSystemStore::new();
        let nv_drs = WindowsNvDrsControl::new();
        let tasks = WindowsTaskControl::new();
        let nv_tasks = net_win::discover_nvidia_telemetry_tasks();
        gpu_security::preview_gpu_security(&store, &nv_drs, &tasks, &nv_tasks, &desired)
    })
    .await
    .map_err(|e| format!("GPU/Security preview task failed: {e}"))?
}

#[tauri::command]
async fn apply_gpu_security(
    desired: GpuSecurityDesired,
    acknowledge_vanguard_hvci_risk: Option<bool>,
    label: String,
    extra_exes: Option<Vec<(String, String)>>,
) -> Result<ApplyGpuSecurityResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if !scanner::is_process_elevated() {
            return Err(
                "Administrator elevation is required to modify NVIDIA telemetry services, scheduled tasks, AMD Radeon driver registry values, or VBS/HVCI security settings. Relaunch Mafius Tweaking Util as Administrator."
                    .to_string(),
            );
        }
        let store = WindowsSystemStore::new();
        let nv_drs = WindowsNvDrsControl::new();
        let tasks = WindowsTaskControl::new();
        let mgr = SnapshotManager::from_default_dir();
        let nv_tasks = net_win::discover_nvidia_telemetry_tasks();
        let hint = scanner::current_gpu_security_hint();
        let extras = extra_exes.unwrap_or_default();
        gpu_security::apply_gpu_security_tweaks(
            &store,
            &nv_drs,
            &tasks,
            &mgr,
            &nv_tasks,
            &extras,
            &hint,
            hint.vanguard_detected,
            acknowledge_vanguard_hvci_risk.unwrap_or(false),
            &label,
            &desired,
        )
    })
    .await
    .map_err(|e| format!("GPU/Security apply task failed: {e}"))?
}

#[tauri::command]
async fn get_drivers_firmware_state() -> Result<DriversFirmwareState, String> {
    tauri::async_runtime::spawn_blocking(drivers_win::collect_drivers_firmware_state)
        .await
        .map_err(|e| format!("Drivers & Firmware scan task failed: {e}"))
}

/// Opens an allowlisted official vendor URL (https only) through Win32 `ShellExecuteW`.
#[tauri::command]
async fn open_external_url(url: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || drivers_win::open_external_url(&url))
        .await
        .map_err(|e| format!("Open link task failed: {e}"))?
}

fn local_app_data_dir() -> Result<std::path::PathBuf, String> {
    std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_dir())
        .ok_or_else(|| "%LOCALAPPDATA% could not be resolved.".to_string())
}

#[tauri::command]
async fn scan_shader_caches() -> Result<ShaderCacheScan, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let dir = local_app_data_dir()?;
        Ok(shader_cache::scan_shader_caches(&dir))
    })
    .await
    .map_err(|e| format!("Shader cache scan task failed: {e}"))?
}

#[tauri::command]
async fn clean_shader_caches() -> Result<ShaderCacheCleanResult, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let dir = local_app_data_dir()?;
        shader_cache::clean_shader_caches(&dir)
    })
    .await
    .map_err(|e| format!("Shader cache clean task failed: {e}"))?
}

#[tauri::command]
async fn get_dns_state() -> Result<DnsState, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let dns_ctl = WindowsDnsControl::new();
        dns::read_dns_state(&dns_ctl)
    })
    .await
    .map_err(|e| format!("DNS state task failed: {e}"))?
}

#[tauri::command]
async fn benchmark_dns_resolvers(
    current_ipv4_dns: Option<String>,
) -> Result<DnsBenchmarkResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        dns::benchmark_dns_resolvers(current_ipv4_dns.as_deref())
    })
    .await
    .map_err(|e| format!("DNS benchmark task failed: {e}"))
}

#[tauri::command]
async fn apply_dns_preset(
    interface_index: u32,
    preset_id: String,
    enable_doh: bool,
    label: String,
) -> Result<ApplyDnsResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if !scanner::is_process_elevated() {
            return Err(
                "Administrator elevation is required to modify network adapter DNS servers and Win11 DoH templates. Relaunch Mafius Tweaking Util as Administrator."
                    .to_string(),
            );
        }
        let dns_ctl = WindowsDnsControl::new();
        let mgr = SnapshotManager::from_default_dir();
        dns::apply_dns_preset(&dns_ctl, &mgr, interface_index, &preset_id, enable_doh, &label)
    })
    .await
    .map_err(|e| format!("DNS apply task failed: {e}"))?
}

#[tauri::command]
async fn flush_dns_cache() -> Result<FlushDnsResult, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let dns_ctl = WindowsDnsControl::new();
        dns_ctl.flush_dns_cache()
    })
    .await
    .map_err(|e| format!("Flush DNS task failed: {e}"))?
}

#[tauri::command]
async fn export_diagnostic_report() -> Result<DiagnosticExportResult, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let store = WindowsSystemStore::new();
        let profile = scanner::scan_system_profile();
        let bottleneck_audits = evaluate_bottleneck_audits(&profile);

        let logical = profile.cpu.logical_threads.max(1);
        let usb_map = irq_win::detect_attached_usb_peripherals();
        let irq_summary = match irq::read_irq_devices(&store, logical, &usb_map) {
            Ok(mut devs) => {
                irq_win::enrich_irq_devices(&mut devs);
                devs.into_iter()
                    .map(|d| IrqDiagnosticItem {
                        display_name: d.display_name,
                        category: format!("{:?}", d.category),
                        service: d.service,
                        msi_enabled: d.msi_enabled,
                        msi_supported: d.msi_supported,
                        affinity_mode: format!("{:?}", d.affinity_mode),
                        affinity_cpus: d.affinity_cpus,
                        pci_location: d.pci_location,
                        controller_bus_type: d.controller_bus_type,
                        vid_pid: d.vid_pid,
                        attached_peripherals: d
                            .attached_peripherals
                            .into_iter()
                            .map(|p| format!("{:?}: {}", p.kind, p.name))
                            .collect(),
                    })
                    .collect()
            }
            Err(_) => Vec::new(),
        };

        let nic_ndi_summary = match network::read_nic_state(&store) {
            Ok(mut nics) => {
                net_win::enrich_nic_link_status(&mut nics);
                nics.into_iter()
                    .map(|n| NicNdiDiagnosticItem {
                        name: n.name,
                        driver_version: n.driver_version,
                        component_id: n.component_id,
                        link_up: n.link_up,
                        params: n
                            .params
                            .into_iter()
                            .map(|p| NicNdiParamDiagnostic {
                                key: p.key,
                                display_name: p.display_name,
                                current_value: p.current_value,
                                default_value: p.default_value,
                                from_default: p.from_default,
                            })
                            .collect(),
                    })
                    .collect()
            }
            Err(_) => Vec::new(),
        };

        let dns_ctl = WindowsDnsControl::new();
        let dns_state = dns::read_dns_state(&dns_ctl).ok();
        let anti_cheats = profile.anti_cheats.clone();

        // Fast read-only repair audit (NO slow Temp/WU directory walks).
        let pending_reboot = Some(evaluate_pending_reboot(&store));
        let system_protection = Some(evaluate_system_protection(&store));
        let bcd_timers = Some(repair_win::audit_bcd_timers());

        // Input guardrails snapshot.
        let input_guardrails = gaming::read_state(&store).ok().map(|gs| InputGuardrailsDiagnostic {
            mouse_accel_off: gs.mouse_accel_off,
            sticky_keys_hotkey_off: gs.sticky_keys_hotkey_off,
            sticky_keys_flags_raw: gs.sticky_keys_flags_raw,
        });

        // NVIDIA component summary (sanitized via serialize_sanitized_bundle below).
        let nvidia_components = {
            let nv_drs = WindowsNvDrsControl::new();
            let tasks = WindowsTaskControl::new();
            let nv_tasks = net_win::discover_nvidia_telemetry_tasks();
            let hint = scanner::current_gpu_security_hint();
            gpu_security::read_gpu_security_state(&store, &nv_drs, &tasks, &nv_tasks, &[], &hint)
                .ok()
                .map(|gs| {
                    let essential_locked_count = gs
                        .nv_components
                        .iter()
                        .filter(|c| c.essential && c.locked)
                        .count();
                    let optional_component_names = gs
                        .nv_components
                        .iter()
                        .filter(|c| !c.essential)
                        .map(|c| c.name.clone())
                        .collect();
                    NvidiaComponentDiagnostic {
                        essential_locked_count,
                        optional_component_names,
                    }
                })
        };

        let now = chrono::Utc::now();

        let gpu_label = profile
            .gpus
            .first()
            .map(|g| {
                let pcie = match (g.pcie_current_width, g.pcie_max_width) {
                    (Some(c), Some(m)) => format!(" [PCIe x{c}/x{m}]"),
                    (Some(c), None) => format!(" [PCIe x{c}]"),
                    _ => String::new(),
                };
                format!("{}{}", g.name, pcie)
            })
            .unwrap_or_else(|| "Unknown GPU".to_string());
        let summary = format!(
            "Mafius Diag | {} | {} | {} | {} {} ({}) | {} bottleneck warning(s)",
            profile.cpu.name,
            gpu_label,
            bottleneck_audits.ram_summary,
            profile.windows.product_name,
            profile.windows.display_version,
            profile.windows.build_number,
            bottleneck_audits.warning_count,
        );

        let bundle = DiagnosticBundle {
            schema_version: "1.3".to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            exported_at_utc: now.to_rfc3339(),
            sanitized: true,
            system_profile: profile,
            bottleneck_audits,
            irq_summary,
            nic_ndi_summary,
            dns_state,
            anti_cheats,
            pending_reboot,
            system_protection,
            bcd_timers,
            input_guardrails,
            nvidia_components,
        };

        let user_profile = std::env::var("USERPROFILE").ok();
        let username = std::env::var("USERNAME").ok();
        let json = serialize_sanitized_bundle(
            &bundle,
            user_profile.as_deref(),
            username.as_deref(),
        )?;

        let file_name = format!("mafius-diag-{}.json", now.format("%Y%m%d-%H%M%S"));
        let target_dir = user_profile
            .as_deref()
            .map(|p| std::path::PathBuf::from(p).join("Desktop"))
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| {
                let base = std::env::var_os("APPDATA")
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(std::env::temp_dir);
                base.join("MafiusTweakingUtil").join("diagnostics")
            });
        std::fs::create_dir_all(&target_dir)
            .map_err(|e| format!("Failed to create diagnostic export folder: {e}"))?;
        let full_path = target_dir.join(&file_name);
        std::fs::write(&full_path, json.as_bytes())
            .map_err(|e| format!("Failed to write diagnostic bundle: {e}"))?;

        Ok(DiagnosticExportResult {
            file_path: full_path.to_string_lossy().to_string(),
            file_name,
            byte_len: json.len(),
            summary,
        })
    })
    .await
    .map_err(|e| format!("Diagnostic export task failed: {e}"))?
}

#[tauri::command]
async fn get_repair_cleanup_state() -> Result<mafius_core::repair::RepairCleanupState, String> {
    tauri::async_runtime::spawn_blocking(repair_win::get_repair_cleanup_state)
        .await
        .map_err(|e| format!("Repair state task failed: {e}"))?
}

#[tauri::command]
async fn reset_bcd_timers(
    app: tauri::AppHandle,
    flags: Vec<String>,
) -> Result<mafius_core::repair::RepairActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || repair_win::reset_bcd_timers(&app, flags))
        .await
        .map_err(|e| format!("BCD reset task failed: {e}"))?
}

#[tauri::command]
async fn run_system_integrity_repair(
    app: tauri::AppHandle,
    mode: String,
) -> Result<mafius_core::repair::RepairActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        repair_win::run_system_integrity_repair(&app, mode)
    })
    .await
    .map_err(|e| format!("Integrity repair task failed: {e}"))?
}

#[tauri::command]
async fn run_network_stack_reset(
    app: tauri::AppHandle,
) -> Result<mafius_core::repair::RepairActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || repair_win::run_network_stack_reset(&app))
        .await
        .map_err(|e| format!("Network stack reset task failed: {e}"))?
}

#[tauri::command]
async fn clean_repair_target(
    app: tauri::AppHandle,
    target_id: String,
) -> Result<mafius_core::repair::RepairActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || repair_win::clean_repair_target(&app, target_id))
        .await
        .map_err(|e| format!("Repair cleanup task failed: {e}"))?
}

#[tauri::command]
async fn list_installed_apps() -> Result<Vec<mafius_core::uninstaller::InstalledApp>, String> {
    tauri::async_runtime::spawn_blocking(uninstaller_win::list_installed_apps)
        .await
        .map_err(|e| format!("List installed apps task failed: {e}"))?
}

#[tauri::command]
async fn get_app_icons(
    requests: Vec<(String, Option<String>, Option<String>)>,
) -> Result<std::collections::HashMap<String, String>, String> {
    tauri::async_runtime::spawn_blocking(move || uninstaller_win::get_app_icons(requests))
        .await
        .map_err(|e| format!("App icons task failed: {e}"))
}

#[tauri::command]
async fn run_native_uninstaller(
    app: mafius_core::uninstaller::InstalledApp,
    create_restore_point_first: bool,
    use_quiet: bool,
) -> Result<uninstaller_win::UninstallLaunchResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        uninstaller_win::run_native_uninstaller(app, create_restore_point_first, use_quiet)
    })
    .await
    .map_err(|e| format!("Native uninstaller task failed: {e}"))?
}

#[tauri::command]
async fn scan_app_leftovers(
    app: mafius_core::uninstaller::InstalledApp,
    depth: mafius_core::uninstaller::ScanDepth,
    all_apps: Vec<mafius_core::uninstaller::InstalledApp>,
) -> Result<mafius_core::uninstaller::LeftoverScanResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        uninstaller_win::scan_app_leftovers(app, depth, all_apps)
    })
    .await
    .map_err(|e| format!("Leftover scan task failed: {e}"))?
}

#[tauri::command]
async fn clean_app_leftovers(
    app: mafius_core::uninstaller::InstalledApp,
    selected_items: Vec<mafius_core::uninstaller::LeftoverItem>,
    all_apps: Vec<mafius_core::uninstaller::InstalledApp>,
    options: mafius_core::uninstaller::CleanupOptions,
) -> Result<mafius_core::uninstaller::CleanupReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        uninstaller_win::clean_app_leftovers(app, selected_items, all_apps, options)
    })
    .await
    .map_err(|e| format!("Leftover cleanup task failed: {e}"))?
}

#[tauri::command]
async fn list_uninstaller_backups(
) -> Result<Vec<mafius_core::uninstaller::UninstallerBackupSummary>, String> {
    tauri::async_runtime::spawn_blocking(uninstaller_win::list_uninstaller_backups)
        .await
        .map_err(|e| format!("List uninstaller backups task failed: {e}"))?
}

#[tauri::command]
async fn restore_uninstaller_registry_backup(backup_id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        uninstaller_win::restore_uninstaller_registry_backup(backup_id)
    })
    .await
    .map_err(|e| format!("Restore registry backup task failed: {e}"))?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(CachedSystemProfile::default())
        .manage(TelemetryState::default())
        .invoke_handler(tauri::generate_handler![
            scan_system_profile,
            get_live_telemetry,
            list_snapshots,
            revert_snapshot,
            create_restore_point,
            get_snapshot_dir,
            get_gaming_tweaks_state,
            preview_gaming_tweaks,
            apply_gaming_tweaks,
            get_power_tweaks_state,
            preview_power_tweaks,
            apply_power_tweaks,
            get_irq_state,
            preview_irq_tweaks,
            apply_irq_tweaks,
            get_network_services_state,
            preview_network_services,
            apply_network_services,
            get_dns_state,
            benchmark_dns_resolvers,
            apply_dns_preset,
            flush_dns_cache,
            export_diagnostic_report,
            get_gpu_security_state,
            preview_gpu_security,
            apply_gpu_security,
            get_drivers_firmware_state,
            get_bios_audit,
            get_bitlocker_status,
            reboot_to_uefi,
            open_external_url,
            scan_shader_caches,
            clean_shader_caches,
            get_repair_cleanup_state,
            reset_bcd_timers,
            run_system_integrity_repair,
            run_network_stack_reset,
            clean_repair_target,
            list_installed_apps,
            get_app_icons,
            run_native_uninstaller,
            scan_app_leftovers,
            clean_app_leftovers,
            list_uninstaller_backups,
            restore_uninstaller_registry_backup,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Mafius Tweaking Util");
}
