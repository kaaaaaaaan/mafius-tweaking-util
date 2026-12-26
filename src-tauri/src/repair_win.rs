//! Native Windows backend for the **Repair & Cleanup** module.
//!
//! Guarantees:
//! - Zero PowerShell or WMI spawns.
//! - Zero visible console windows (`.creation_flags(0x0800_0000)` on every `Command`).
//! - Global `AtomicBool` concurrency guard with RAII `Drop` release.
//! - Native Win32 SCM pause/resume with RAII `Drop` guard around `wu_cache` cleanup.
//! - Live line-by-line streaming on Tauri event `"repair://output"` with UTF-16LE decoding.

use chrono::Utc;
use mafius_core::repair::{
    classify_bcd_timers, decode_utf16le_bytes, decode_windows_cli_output, evaluate_pending_reboot,
    evaluate_system_protection, is_safe_cleanup_child, is_safe_temp_root,
    parse_bcdedit_enum_output, validate_bcd_delete_flags, validate_cleanup_target,
    validate_integrity_mode, BcdTimerAudit, CleanupTargetId, CleanupTargetInfo, RepairActionResult,
    RepairCleanupState, RepairLogEvent,
};
use mafius_core::store::WindowsSystemStore;
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MAX_LOG_LINES: usize = 300;
const SCAN_ENTRY_CAP: usize = 120_000;
const SCAN_TIME_BUDGET_MS: u64 = 250;

static REPAIR_OP_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

struct OpFlightGuard;

impl OpFlightGuard {
    fn acquire() -> Result<Self, String> {
        if REPAIR_OP_IN_FLIGHT
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("Another repair or cleanup operation is already running.".to_string());
        }
        Ok(Self)
    }
}

impl Drop for OpFlightGuard {
    fn drop(&mut self) {
        REPAIR_OP_IN_FLIGHT.store(false, Ordering::SeqCst);
    }
}

pub fn is_operation_running() -> bool {
    REPAIR_OP_IN_FLIGHT.load(Ordering::SeqCst)
}

fn system_root_dir() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
}

fn system_exe_path(exe: &str) -> PathBuf {
    system_root_dir().join("System32").join(exe)
}

fn wu_cache_roots() -> Vec<PathBuf> {
    let sys = system_root_dir();
    vec![
        sys.join("SoftwareDistribution").join("Download"),
        sys.join("ServiceProfiles")
            .join("NetworkService")
            .join("AppData")
            .join("Local")
            .join("Microsoft")
            .join("Windows")
            .join("DeliveryOptimization")
            .join("Cache"),
    ]
}

fn temp_roots(include_windows_temp: bool) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    let user_temp = std::env::var_os("TEMP")
        .map(PathBuf::from)
        .filter(|p| is_safe_temp_root(p))
        .or_else(|| {
            let fallback = std::env::temp_dir();
            is_safe_temp_root(&fallback).then_some(fallback)
        });
    if let Some(p) = user_temp {
        let key = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
        if seen.insert(key) {
            roots.push(p);
        }
    }

    if include_windows_temp {
        let win_temp = system_root_dir().join("Temp");
        if is_safe_temp_root(&win_temp) {
            let key = fs::canonicalize(&win_temp).unwrap_or_else(|_| win_temp.clone());
            if seen.insert(key) {
                roots.push(win_temp);
            }
        }
    }

    roots
}

fn now_hms_utc() -> String {
    Utc::now().format("%H:%M:%S").to_string()
}

fn emit_log(
    app: Option<&AppHandle>,
    collected: &Mutex<Vec<String>>,
    source: &str,
    level: &str,
    line: &str,
) {
    let cleaned = line.trim();
    if cleaned.is_empty() {
        return;
    }
    if let Ok(mut buf) = collected.lock() {
        if buf.len() >= MAX_LOG_LINES {
            buf.remove(0);
        }
        buf.push(format!("[{source}] {cleaned}"));
    }
    if let Some(handle) = app {
        let _ = handle.emit(
            "repair://output",
            RepairLogEvent {
                timestamp_utc: now_hms_utc(),
                source: source.to_string(),
                level: level.to_string(),
                line: cleaned.to_string(),
            },
        );
    }
}

#[cfg(windows)]
fn is_reparse_point(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    meta.file_type().is_symlink() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

#[cfg(not(windows))]
fn is_reparse_point(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// Fast, independently bounded read-only directory walk for cleanup size reporting.
/// Returns `(total_bytes, file_count, truncated)`.
fn scan_dirs_usage(roots: &[PathBuf], budget_ms: u64) -> (u64, u64, bool) {
    let started = Instant::now();
    let deadline = Duration::from_millis(budget_ms);
    let mut total_bytes: u64 = 0;
    let mut file_count: u64 = 0;
    let mut seen_entries: usize = 0;

    for root in roots {
        let Ok(root_meta) = fs::symlink_metadata(root) else {
            continue;
        };
        if !root_meta.is_dir() || is_reparse_point(&root_meta) {
            continue;
        }
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            if seen_entries >= SCAN_ENTRY_CAP || started.elapsed() >= deadline {
                return (total_bytes, file_count, true);
            }
            let Ok(rd) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in rd.flatten() {
                seen_entries += 1;
                if seen_entries >= SCAN_ENTRY_CAP || started.elapsed() >= deadline {
                    return (total_bytes, file_count, true);
                }
                let path = entry.path();
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if is_reparse_point(&meta) {
                    continue;
                }
                if meta.is_dir() {
                    stack.push(path);
                } else if meta.is_file() {
                    file_count += 1;
                    total_bytes = total_bytes.saturating_add(meta.len());
                }
            }
        }
    }

    (total_bytes, file_count, false)
}

#[cfg(windows)]
pub fn audit_bcd_timers() -> BcdTimerAudit {
    use std::os::windows::process::CommandExt;

    // Authoritative query via `{current}` alias so multi-boot systems always audit the
    // actively booted OS entry rather than `{bootmgr}` DefaultObject.
    let bcdedit = system_exe_path("bcdedit.exe");
    let output = Command::new(&bcdedit)
        .args(["/enum", "{current}"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    match output {
        Ok(out) if out.status.success() => {
            let stdout = decode_windows_cli_output(&out.stdout);
            parse_bcdedit_enum_output(&stdout)
        }
        _ => {
            let source = if crate::scanner::is_process_elevated() {
                "bcdedit_failed"
            } else {
                "requires_admin"
            };
            classify_bcd_timers(None, None, None, None, source, false)
        }
    }
}

#[cfg(not(windows))]
pub fn audit_bcd_timers() -> BcdTimerAudit {
    classify_bcd_timers(None, None, None, None, "unsupported", false)
}

/// Fast read-only probe powering the **Repair & Cleanup** tab header cards and cleanup rows.
pub fn get_repair_cleanup_state() -> Result<RepairCleanupState, String> {
    let store = WindowsSystemStore::new();
    let is_admin = crate::scanner::is_process_elevated();

    let (pending_reboot, system_protection, bcd_timers, wu_usage, temp_usage) =
        std::thread::scope(|s| {
            let h_reboot = s.spawn(|| evaluate_pending_reboot(&store));
            let h_prot = s.spawn(|| evaluate_system_protection(&store));
            let h_bcd = s.spawn(audit_bcd_timers);
            let h_wu = s.spawn(|| {
                let roots = wu_cache_roots();
                scan_dirs_usage(&roots, SCAN_TIME_BUDGET_MS)
            });
            let h_temp = s.spawn(|| {
                let roots = temp_roots(is_admin);
                scan_dirs_usage(&roots, SCAN_TIME_BUDGET_MS)
            });
            (
                h_reboot
                    .join()
                    .unwrap_or_else(|_| evaluate_pending_reboot(&store)),
                h_prot
                    .join()
                    .unwrap_or_else(|_| evaluate_system_protection(&store)),
                h_bcd
                    .join()
                    .unwrap_or_else(|_| classify_bcd_timers(None, None, None, None, "probe_error", false)),
                h_wu.join().unwrap_or((0, 0, true)),
                h_temp.join().unwrap_or((0, 0, true)),
            )
        });

    let cleanup_targets = vec![
        CleanupTargetInfo {
            id: CleanupTargetId::WuCache.as_str().to_string(),
            label: "Windows Update Cache".to_string(),
            description: "SoftwareDistribution\\Download & Delivery Optimization cache."
                .to_string(),
            total_bytes: Some(wu_usage.0),
            file_count: Some(wu_usage.1),
            scan_truncated: wu_usage.2,
            can_clean: true,
            requires_confirm: false,
            confirm_note: None,
        },
        CleanupTargetInfo {
            id: CleanupTargetId::TempFiles.as_str().to_string(),
            label: "System & User Temp".to_string(),
            description: if is_admin {
                "%TEMP% and C:\\Windows\\Temp (locked files skipped)."
            } else {
                "%TEMP% (Admin needed for C:\\Windows\\Temp)."
            }
            .to_string(),
            total_bytes: Some(temp_usage.0),
            file_count: Some(temp_usage.1),
            scan_truncated: temp_usage.2,
            can_clean: true,
            requires_confirm: false,
            confirm_note: None,
        },
        CleanupTargetInfo {
            id: CleanupTargetId::Winsxs.as_str().to_string(),
            label: "WinSxS Component Store".to_string(),
            description: "Runs DISM /StartComponentCleanup to clear old update backups."
                .to_string(),
            total_bytes: None,
            file_count: None,
            scan_truncated: false,
            can_clean: true,
            requires_confirm: true,
            confirm_note: Some(
                "Installed Windows updates become permanent and can no longer be uninstalled."
                    .to_string(),
            ),
        },
    ];

    Ok(RepairCleanupState {
        pending_reboot,
        system_protection,
        bcd_timers,
        cleanup_targets,
        operation_running: is_operation_running(),
    })
}

/// Streams a pipe byte stream cleanly into line-based `"repair://output"` events,
/// handling both UTF-8/OEM and raw UTF-16LE (such as `sfc.exe /scannow`).
fn pump_pipe<R: Read>(
    mut reader: R,
    app: Option<&AppHandle>,
    collected: &Mutex<Vec<String>>,
    source: &str,
    default_level: &str,
) {
    let mut chunk = [0u8; 2048];
    let mut pending: Vec<u8> = Vec::with_capacity(4096);
    let mut utf16_mode: Option<bool> = None;
    let mut last_line = String::new();

    let mut flush_line = |raw: &[u8], force_utf16: bool| {
        if raw.is_empty() {
            return;
        }
        let decoded = if force_utf16 {
            decode_utf16le_bytes(raw)
        } else {
            decode_windows_cli_output(raw)
        };
        let clean = decoded.replace(['\0', '\r', '\n'], "").trim().to_string();
        if clean.is_empty() || clean == last_line {
            return;
        }
        let lower = clean.to_ascii_lowercase();
        let level = if lower.contains("error")
            || lower.contains("failed")
            || lower.contains("unable to")
            || lower.contains("could not")
        {
            "error"
        } else if lower.contains("warning") || lower.contains("corrupt") {
            "warn"
        } else if lower.contains("successfully")
            || lower.contains("no integrity violations")
            || lower.contains("100.0%")
            || lower.contains("100%")
        {
            "ok"
        } else {
            default_level
        };
        last_line = clean.clone();
        emit_log(app, collected, source, level, &clean);
    };

    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                pending.extend_from_slice(&chunk[..n]);
                if utf16_mode.is_none() && pending.len() >= 4 {
                    if pending.starts_with(&[0xFF, 0xFE]) {
                        pending.drain(..2);
                        utf16_mode = Some(true);
                    } else if pending.starts_with(&[0xEF, 0xBB, 0xBF]) {
                        pending.drain(..3);
                        utf16_mode = Some(false);
                    } else {
                        let pairs = pending.len() / 2;
                        let odd_zeros = pending
                            .iter()
                            .skip(1)
                            .step_by(2)
                            .filter(|&&b| b == 0)
                            .count();
                        utf16_mode = Some(odd_zeros.saturating_mul(5) >= pairs.saturating_mul(2));
                    }
                }

                if utf16_mode == Some(true) {
                    let mut i = 0usize;
                    let mut consumed = 0usize;
                    while i + 1 < pending.len() {
                        let unit = u16::from_le_bytes([pending[i], pending[i + 1]]);
                        if unit == 0x000A || unit == 0x000D {
                            flush_line(&pending[consumed..i], true);
                            consumed = i + 2;
                        }
                        i += 2;
                    }
                    if consumed > 0 {
                        pending.drain(..consumed);
                    }
                } else {
                    let mut consumed = 0usize;
                    for idx in 0..pending.len() {
                        if pending[idx] == b'\n' || pending[idx] == b'\r' {
                            flush_line(&pending[consumed..idx], false);
                            consumed = idx + 1;
                        }
                    }
                    if consumed > 0 {
                        pending.drain(..consumed);
                    }
                }
            }
            Err(_) => break,
        }
    }

    if !pending.is_empty() {
        flush_line(&pending, utf16_mode == Some(true));
    }
}

#[cfg(windows)]
fn run_streaming_command(
    app: Option<&AppHandle>,
    collected: &Arc<Mutex<Vec<String>>>,
    source: &str,
    exe: &Path,
    args: &[&str],
) -> Result<i32, String> {
    use std::os::windows::process::CommandExt;

    emit_log(
        app,
        collected,
        source,
        "info",
        &format!("> {} {}", exe.display(), args.join(" ")),
    );

    let mut child = Command::new(exe)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("Failed to start {}: {e}", exe.display()))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    std::thread::scope(|s| {
        let h_out = stdout.map(|out| {
            let log_ref = Arc::clone(collected);
            s.spawn(move || pump_pipe(out, app, &log_ref, source, "info"))
        });
        let h_err = stderr.map(|err| {
            let log_ref = Arc::clone(collected);
            s.spawn(move || pump_pipe(err, app, &log_ref, source, "warn"))
        });
        if let Some(h) = h_out {
            let _ = h.join();
        }
        if let Some(h) = h_err {
            let _ = h.join();
        }
    });

    let status = child
        .wait()
        .map_err(|e| format!("Failed waiting for {}: {e}", exe.display()))?;
    Ok(status.code().unwrap_or(-1))
}

#[cfg(windows)]
pub fn reset_bcd_timers(app: &AppHandle, flags: Vec<String>) -> Result<RepairActionResult, String> {
    if !crate::scanner::is_process_elevated() {
        return Err(
            "Administrator elevation is required to modify BCD boot timer entries.".to_string(),
        );
    }
    let clean_flags = validate_bcd_delete_flags(&flags)?;
    let _guard = OpFlightGuard::acquire()?;

    let collected = Arc::new(Mutex::new(Vec::new()));
    let bcdedit = system_exe_path("bcdedit.exe");
    let mut all_ok = true;
    let mut last_code = Some(0);

    for flag in &clean_flags {
        let args = ["/deletevalue", "{current}", flag.as_str()];
        let code = run_streaming_command(Some(app), &collected, "BCD", &bcdedit, &args)?;
        last_code = Some(code);
        if code == 0 {
            emit_log(
                Some(app),
                &collected,
                "BCD",
                "ok",
                &format!("Removed '{flag}' from {{current}} boot entry."),
            );
        } else {
            all_ok = false;
            emit_log(
                Some(app),
                &collected,
                "BCD",
                "error",
                &format!("bcdedit exited with code {code} while removing '{flag}'."),
            );
        }
    }

    let log_lines = collected.lock().map(|v| v.clone()).unwrap_or_default();
    Ok(RepairActionResult {
        action: "reset_bcd_timers".to_string(),
        ok: all_ok,
        exit_code: last_code,
        reboot_required: true,
        reclaimed_bytes: 0,
        deleted_files: 0,
        skipped_files: 0,
        summary: if all_ok {
            format!(
                "Removed {} BCD override(s). Reboot required to take effect.",
                clean_flags.len()
            )
        } else {
            "One or more BCD overrides could not be removed. Check Activity Log.".to_string()
        },
        log_lines,
    })
}

#[cfg(windows)]
pub fn run_system_integrity_repair(
    app: &AppHandle,
    mode: String,
) -> Result<RepairActionResult, String> {
    if !crate::scanner::is_process_elevated() {
        return Err(
            "Administrator elevation is required to run DISM /RestoreHealth and SFC /scannow."
                .to_string(),
        );
    }
    let clean_mode = validate_integrity_mode(&mode)?;
    let _guard = OpFlightGuard::acquire()?;

    let collected = Arc::new(Mutex::new(Vec::new()));
    let dism = system_exe_path("DISM.exe");
    let sfc = system_exe_path("sfc.exe");

    if clean_mode == "dism_sfc" {
        emit_log(
            Some(app),
            &collected,
            "DISM",
            "info",
            "Step 1/2: Repairing Windows component store (may take 5–15 min)...",
        );
        let dism_code = run_streaming_command(
            Some(app),
            &collected,
            "DISM",
            &dism,
            &["/Online", "/Cleanup-Image", "/RestoreHealth"],
        )?;
        if dism_code != 0 {
            emit_log(
                Some(app),
                &collected,
                "DISM",
                "error",
                &format!("DISM failed with exit code {dism_code}. Aborting SFC step."),
            );
            let log_lines = collected.lock().map(|v| v.clone()).unwrap_or_default();
            return Ok(RepairActionResult {
                action: "dism_sfc".to_string(),
                ok: false,
                exit_code: Some(dism_code),
                reboot_required: false,
                reclaimed_bytes: 0,
                deleted_files: 0,
                skipped_files: 0,
                summary: format!("DISM /RestoreHealth exited with code {dism_code}; SFC skipped."),
                log_lines,
            });
        }
        emit_log(
            Some(app),
            &collected,
            "DISM",
            "ok",
            "Step 1/2 complete. Proceeding to Step 2/2: SFC /scannow.",
        );
    }

    let sfc_code = run_streaming_command(Some(app), &collected, "SFC", &sfc, &["/scannow"])?;
    let ok = sfc_code == 0;
    emit_log(
        Some(app),
        &collected,
        "SFC",
        if ok { "ok" } else { "warn" },
        &format!("SFC finished with exit code {sfc_code}."),
    );

    let log_lines = collected.lock().map(|v| v.clone()).unwrap_or_default();
    Ok(RepairActionResult {
        action: clean_mode.to_string(),
        ok,
        exit_code: Some(sfc_code),
        reboot_required: false,
        reclaimed_bytes: 0,
        deleted_files: 0,
        skipped_files: 0,
        summary: if ok {
            if clean_mode == "dism_sfc" {
                "DISM /RestoreHealth and SFC /scannow completed cleanly.".to_string()
            } else {
                "SFC /scannow completed cleanly.".to_string()
            }
        } else {
            format!("SFC exited with code {sfc_code}. Review Activity Log for details.")
        },
        log_lines,
    })
}

#[cfg(windows)]
pub fn run_network_stack_reset(app: &AppHandle) -> Result<RepairActionResult, String> {
    if !crate::scanner::is_process_elevated() {
        return Err(
            "Administrator elevation is required to reset Winsock and TCP/IP.".to_string(),
        );
    }
    let _guard = OpFlightGuard::acquire()?;

    let collected = Arc::new(Mutex::new(Vec::new()));
    let netsh = system_exe_path("netsh.exe");

    let ws_code = run_streaming_command(
        Some(app),
        &collected,
        "NETSH",
        &netsh,
        &["winsock", "reset"],
    )?;
    let ip_code = run_streaming_command(
        Some(app),
        &collected,
        "NETSH",
        &netsh,
        &["int", "ip", "reset"],
    )?;

    let ok = ws_code == 0 && ip_code == 0;
    emit_log(
        Some(app),
        &collected,
        "NETSH",
        if ok { "ok" } else { "warn" },
        &format!("Winsock exit={ws_code}, TCP/IP exit={ip_code}. Full reboot required."),
    );

    let log_lines = collected.lock().map(|v| v.clone()).unwrap_or_default();
    Ok(RepairActionResult {
        action: "network_stack_reset".to_string(),
        ok,
        exit_code: Some(if ws_code != 0 { ws_code } else { ip_code }),
        reboot_required: true,
        reclaimed_bytes: 0,
        deleted_files: 0,
        skipped_files: 0,
        summary: if ok {
            "Winsock & TCP/IP reset complete. Restart Windows to finalize recovery.".to_string()
        } else {
            format!(
                "Network reset finished with warnings (winsock={ws_code}, ip={ip_code}). Reboot recommended."
            )
        },
        log_lines,
    })
}

#[cfg(windows)]
mod scm_guard {
    use std::ffi::OsStr;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use std::thread;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::System::Services::{
        CloseServiceHandle, ControlService, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx,
        StartServiceW, SC_HANDLE, SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO,
        SERVICE_CONTROL_STOP, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START,
        SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STATUS_PROCESS, SERVICE_STOP,
        SERVICE_STOPPED,
    };

    struct HandleGuard(SC_HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseServiceHandle(self.0);
                }
            }
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn query_state(svc: SC_HANDLE) -> Option<u32> {
        let mut ssp: SERVICE_STATUS_PROCESS = unsafe { std::mem::zeroed() };
        let mut bytes_needed: u32 = 0;
        let ok = unsafe {
            QueryServiceStatusEx(
                svc,
                SC_STATUS_PROCESS_INFO,
                &mut ssp as *mut _ as *mut u8,
                size_of::<SERVICE_STATUS_PROCESS>() as u32,
                &mut bytes_needed,
            )
        };
        if ok != 0 {
            Some(ssp.dwCurrentState)
        } else {
            None
        }
    }

    /// RAII guard that pauses currently running Windows Update services and
    /// **guarantees** restarting every one of them on `Drop` (or via explicit `resume()`).
    pub struct ServicePauseGuard {
        previously_running: Vec<String>,
    }

    impl ServicePauseGuard {
        pub fn pause_running(names: &[&str]) -> (Self, Vec<String>) {
            let mut paused = Vec::new();
            let mut notes = Vec::new();

            let scm_raw = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT) };
            if scm_raw.is_null() {
                notes.push("Could not open Service Control Manager; skipping service stop.".to_string());
                return (
                    Self {
                        previously_running: paused,
                    },
                    notes,
                );
            }
            let scm = HandleGuard(scm_raw);

            for &name in names {
                let wide = to_wide(name);
                let svc_raw = unsafe {
                    OpenServiceW(
                        scm.0,
                        wide.as_ptr(),
                        SERVICE_QUERY_STATUS | SERVICE_STOP | SERVICE_START,
                    )
                };
                if svc_raw.is_null() {
                    notes.push(format!("Service '{name}' not accessible or not installed."));
                    continue;
                }
                let svc = HandleGuard(svc_raw);
                let state = query_state(svc.0);
                if matches!(state, Some(SERVICE_RUNNING) | Some(SERVICE_START_PENDING)) {
                    let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
                    let stopped =
                        unsafe { ControlService(svc.0, SERVICE_CONTROL_STOP, &mut status) };
                    if stopped == 0 {
                        notes.push(format!("Stop request for '{name}' was declined (may be busy)."));
                        continue;
                    }
                    // Record immediately after stop request succeeds so Drop guarantees restart
                    // even if polling times out and the service finishes stopping shortly after.
                    paused.push(name.to_string());
                    let deadline = Instant::now() + Duration::from_secs(10);
                    while Instant::now() < deadline {
                        if query_state(svc.0) == Some(SERVICE_STOPPED) {
                            break;
                        }
                        thread::sleep(Duration::from_millis(200));
                    }
                    if query_state(svc.0) == Some(SERVICE_STOPPED) {
                        notes.push(format!("Stopped '{name}' cleanly."));
                    } else {
                        notes.push(format!("Timed out waiting for '{name}' to stop."));
                    }
                }
            }

            (
                Self {
                    previously_running: paused,
                },
                notes,
            )
        }

        pub fn resume(mut self) -> Vec<String> {
            let notes = self.restart_all();
            self.previously_running.clear();
            notes
        }

        fn restart_all(&self) -> Vec<String> {
            let mut notes = Vec::new();
            if self.previously_running.is_empty() {
                return notes;
            }
            let scm_raw = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT) };
            if scm_raw.is_null() {
                notes.push("Could not re-open SCM to restart paused services.".to_string());
                return notes;
            }
            let scm = HandleGuard(scm_raw);
            for name in &self.previously_running {
                let wide = to_wide(name);
                let svc_raw = unsafe {
                    OpenServiceW(scm.0, wide.as_ptr(), SERVICE_QUERY_STATUS | SERVICE_START)
                };
                if svc_raw.is_null() {
                    notes.push(format!("Could not re-open '{name}' for restart."));
                    continue;
                }
                let svc = HandleGuard(svc_raw);
                let mut state = query_state(svc.0);
                // If pause_running timed out while still stopping, wait briefly before skipping StartServiceW.
                if state == Some(windows_sys::Win32::System::Services::SERVICE_STOP_PENDING) {
                    let deadline = Instant::now() + Duration::from_secs(5);
                    while Instant::now() < deadline {
                        thread::sleep(Duration::from_millis(200));
                        state = query_state(svc.0);
                        if state != Some(windows_sys::Win32::System::Services::SERVICE_STOP_PENDING) {
                            break;
                        }
                    }
                }
                if state == Some(SERVICE_STOPPED) {
                    let ok = unsafe { StartServiceW(svc.0, 0, std::ptr::null()) };
                    if ok != 0 {
                        notes.push(format!("Restarted '{name}'."));
                    } else {
                        notes.push(format!("Failed to restart '{name}' (may auto-start on demand)."));
                    }
                }
            }
            notes
        }
    }

    impl Drop for ServicePauseGuard {
        fn drop(&mut self) {
            if !self.previously_running.is_empty() {
                let _ = self.restart_all();
                self.previously_running.clear();
            }
        }
    }
}

fn remove_file_safe(path: &Path) -> std::io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if is_reparse_point(&meta) || !meta.file_type().is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "Refusing to remove symlink, reparse point, or non-file",
        ));
    }
    match fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            let mut perms = meta.permissions();
            if perms.readonly() {
                #[allow(clippy::permissions_set_readonly_false)]
                perms.set_readonly(false);
                if fs::set_permissions(path, perms).is_ok() {
                    if let Ok(recheck) = fs::symlink_metadata(path) {
                        if !is_reparse_point(&recheck) && recheck.file_type().is_file() {
                            return fs::remove_file(path);
                        }
                    }
                }
            }
            Err(e)
        }
        other => other,
    }
}

fn clean_directory_contents(root: &Path) -> (u64, u64, u64) {
    let Ok(root_meta) = fs::symlink_metadata(root) else {
        return (0, 0, 0);
    };
    if !root_meta.is_dir() || is_reparse_point(&root_meta) {
        return (0, 0, 0);
    }

    let mut files: Vec<(PathBuf, u64)> = Vec::new();
    let mut subdirs: Vec<PathBuf> = Vec::new();
    let mut skipped: u64 = 0;

    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if !is_safe_cleanup_child(root, &path) {
                skipped += 1;
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                skipped += 1;
                continue;
            };
            if is_reparse_point(&meta) {
                skipped += 1;
            } else if meta.is_dir() {
                subdirs.push(path.clone());
                stack.push(path);
            } else if meta.is_file() {
                files.push((path, meta.len()));
            }
        }
    }

    let mut deleted: u64 = 0;
    let mut reclaimed: u64 = 0;
    for (path, size) in files {
        if !is_safe_cleanup_child(root, &path) {
            skipped += 1;
            continue;
        }
        match remove_file_safe(&path) {
            Ok(()) => {
                deleted += 1;
                reclaimed = reclaimed.saturating_add(size);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => skipped += 1,
        }
    }

    subdirs.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    for sub in subdirs {
        if sub != root && is_safe_cleanup_child(root, &sub) {
            let _ = fs::remove_dir(&sub);
        }
    }

    (reclaimed, deleted, skipped)
}

#[cfg(windows)]
pub fn clean_repair_target(
    app: &AppHandle,
    target_id: String,
) -> Result<RepairActionResult, String> {
    let target = validate_cleanup_target(&target_id)?;
    let is_admin = crate::scanner::is_process_elevated();
    if matches!(target, CleanupTargetId::WuCache | CleanupTargetId::Winsxs) && !is_admin {
        return Err(
            "Administrator elevation is required for Windows Update cache and WinSxS cleanup."
                .to_string(),
        );
    }

    let _guard = OpFlightGuard::acquire()?;
    let collected = Arc::new(Mutex::new(Vec::new()));

    match target {
        CleanupTargetId::WuCache => {
            emit_log(
                Some(app),
                &collected,
                "WU",
                "info",
                "Pausing wuauserv, bits, and cryptsvc via native Win32 SCM...",
            );
            let (pause_guard, pause_notes) =
                scm_guard::ServicePauseGuard::pause_running(&["wuauserv", "bits", "cryptsvc"]);
            for note in pause_notes {
                emit_log(Some(app), &collected, "SCM", "info", &note);
            }

            let mut reclaimed: u64 = 0;
            let mut deleted: u64 = 0;
            let mut skipped: u64 = 0;
            for root in wu_cache_roots() {
                if !root.exists() {
                    continue;
                }
                emit_log(
                    Some(app),
                    &collected,
                    "WU",
                    "info",
                    &format!("Cleaning {}...", root.display()),
                );
                let (b, d, s) = clean_directory_contents(&root);
                reclaimed = reclaimed.saturating_add(b);
                deleted += d;
                skipped += s;
            }

            let resume_notes = pause_guard.resume();
            for note in resume_notes {
                emit_log(Some(app), &collected, "SCM", "ok", &note);
            }

            let mb = reclaimed as f64 / 1_048_576.0;
            let summary = format!(
                "Reclaimed {mb:.1} MB ({deleted} file(s) deleted, {skipped} skipped)."
            );
            emit_log(Some(app), &collected, "WU", "ok", &summary);

            let log_lines = collected.lock().map(|v| v.clone()).unwrap_or_default();
            Ok(RepairActionResult {
                action: target.as_str().to_string(),
                ok: true,
                exit_code: Some(0),
                reboot_required: false,
                reclaimed_bytes: reclaimed,
                deleted_files: deleted,
                skipped_files: skipped,
                summary,
                log_lines,
            })
        }
        CleanupTargetId::TempFiles => {
            let roots = temp_roots(is_admin);
            let mut reclaimed: u64 = 0;
            let mut deleted: u64 = 0;
            let mut skipped: u64 = 0;
            if roots.is_empty() {
                emit_log(
                    Some(app),
                    &collected,
                    "TEMP",
                    "warn",
                    "No safe temp directory passed root-wipe safety validation; skipped cleanup.",
                );
            }
            for root in roots {
                emit_log(
                    Some(app),
                    &collected,
                    "TEMP",
                    "info",
                    &format!("Cleaning {}...", root.display()),
                );
                let (b, d, s) = clean_directory_contents(&root);
                reclaimed = reclaimed.saturating_add(b);
                deleted += d;
                skipped += s;
            }
            if !is_admin {
                emit_log(
                    Some(app),
                    &collected,
                    "TEMP",
                    "warn",
                    "Skipped C:\\Windows\\Temp (requires Administrator).",
                );
            }
            let mb = reclaimed as f64 / 1_048_576.0;
            let summary = format!(
                "Reclaimed {mb:.1} MB ({deleted} file(s) deleted, {skipped} locked/skipped)."
            );
            emit_log(Some(app), &collected, "TEMP", "ok", &summary);

            let log_lines = collected.lock().map(|v| v.clone()).unwrap_or_default();
            Ok(RepairActionResult {
                action: target.as_str().to_string(),
                ok: true,
                exit_code: Some(0),
                reboot_required: false,
                reclaimed_bytes: reclaimed,
                deleted_files: deleted,
                skipped_files: skipped,
                summary,
                log_lines,
            })
        }
        CleanupTargetId::Winsxs => {
            emit_log(
                Some(app),
                &collected,
                "DISM",
                "info",
                "Starting WinSxS component store cleanup (installed updates become permanent)...",
            );
            let dism = system_exe_path("DISM.exe");
            let code = run_streaming_command(
                Some(app),
                &collected,
                "DISM",
                &dism,
                &["/Online", "/Cleanup-Image", "/StartComponentCleanup"],
            )?;
            let ok = code == 0;
            let summary = if ok {
                "WinSxS component store cleanup completed cleanly.".to_string()
            } else {
                format!("DISM /StartComponentCleanup exited with code {code}.")
            };
            emit_log(
                Some(app),
                &collected,
                "DISM",
                if ok { "ok" } else { "error" },
                &summary,
            );
            let log_lines = collected.lock().map(|v| v.clone()).unwrap_or_default();
            Ok(RepairActionResult {
                action: target.as_str().to_string(),
                ok,
                exit_code: Some(code),
                reboot_required: false,
                reclaimed_bytes: 0,
                deleted_files: 0,
                skipped_files: 0,
                summary,
                log_lines,
            })
        }
    }
}

#[cfg(not(windows))]
pub fn reset_bcd_timers(
    _app: &AppHandle,
    _flags: Vec<String>,
) -> Result<RepairActionResult, String> {
    Err("BCD timer reset requires Windows.".to_string())
}

#[cfg(not(windows))]
pub fn run_system_integrity_repair(
    _app: &AppHandle,
    _mode: String,
) -> Result<RepairActionResult, String> {
    Err("DISM/SFC repair requires Windows.".to_string())
}

#[cfg(not(windows))]
pub fn run_network_stack_reset(_app: &AppHandle) -> Result<RepairActionResult, String> {
    Err("Network stack reset requires Windows.".to_string())
}

#[cfg(not(windows))]
pub fn clean_repair_target(
    _app: &AppHandle,
    _target_id: String,
) -> Result<RepairActionResult, String> {
    Err("Repair cleanup requires Windows.".to_string())
}
