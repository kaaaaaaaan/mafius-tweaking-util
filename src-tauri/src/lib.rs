pub mod irq_win;
pub mod net_win;
pub mod nvapi_win;
pub mod power_win;
pub mod scanner;

use mafius_core::snapshot::{create_restore_point as run_restore_point, SnapshotManager};
use mafius_core::store::WindowsSystemStore;
use mafius_core::tweaks::gaming::{
    self, ApplyGamingTweaksResult, GamingTweaksDesired, GamingTweaksState,
};
use mafius_core::tweaks::gpu_security::{
    self, ApplyGpuSecurityResult, GpuSecurityDesired, GpuSecurityState,
};
use mafius_core::tweaks::irq::{self, ApplyIrqTweaksResult, IrqDeviceEdit, IrqState};
use mafius_core::tweaks::power::{
    self, ApplyPowerTweaksResult, PowerTweaksDesired, PowerTweaksState,
};
use mafius_core::tweaks::services::{
    self, ApplyNetworkServicesResult, NetworkServicesDesired, NetworkServicesPreview,
    NetworkServicesState,
};
use mafius_core::types::{
    RestorePointResult, RevertReport, SnapshotEntry, SystemProfile, TweakDiffItem,
};
use net_win::WindowsTaskControl;
use nvapi_win::WindowsNvDrsControl;
use power_win::WindowsPowerControl;

#[tauri::command]
async fn scan_system_profile() -> Result<SystemProfile, String> {
    tauri::async_runtime::spawn_blocking(scanner::scan_system_profile)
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

#[tauri::command]
async fn revert_snapshot(snapshot_id: String) -> Result<RevertReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = WindowsSystemStore::new();
        let power = WindowsPowerControl::new();
        let tasks = WindowsTaskControl::new();
        let nv_drs = WindowsNvDrsControl::new();
        SnapshotManager::from_default_dir()
            .revert_snapshot_full(
                &store,
                Some(&power),
                Some(&tasks),
                Some(&nv_drs),
                &snapshot_id,
            )
            .map_err(|e| e.to_string())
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
fn get_snapshot_dir() -> String {
    SnapshotManager::default_dir().to_string_lossy().to_string()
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
        gaming::apply_gaming_tweaks(&store, &mgr, &label, &desired).map_err(|e| e.to_string())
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
        let cpu = scanner::current_cpu_info();
        let logical = cpu.logical_threads.max(1);
        let physical = cpu.physical_cores.max(1);
        let usb_map = irq_win::detect_attached_usb_peripherals();
        let mut devices =
            irq::read_irq_devices(&store, logical, &usb_map).map_err(|e| e.to_string())?;
        irq_win::enrich_irq_devices(&mut devices);
        Ok(IrqState {
            logical_threads: logical,
            physical_cores: physical,
            smt_enabled: logical > physical,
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
                devices,
            };
        } else {
            res.updated_state.physical_cores = physical;
            res.updated_state.smt_enabled = logical > physical;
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
        if !scanner::is_process_elevated() {
            return Err(
                "Administrator elevation is required to modify NIC parameters, Windows services, and scheduled tasks. Relaunch Mafius Tweaking Util as Administrator."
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
        let nv_tasks = net_win::discover_nvidia_telemetry_tasks();
        let hint = scanner::current_gpu_security_hint();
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
                "Administrator elevation is required to modify NVIDIA telemetry services, scheduled tasks, or VBS/HVCI security settings. Relaunch Mafius Tweaking Util as Administrator."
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            scan_system_profile,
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
            get_gpu_security_state,
            preview_gpu_security,
            apply_gpu_security,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Mafius Tweaking Util");
}
