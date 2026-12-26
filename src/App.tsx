import { Button } from "./components/ui";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Activity,
  Cpu,
  Gauge,
  History,
  Layers,
  CircuitBoard,
  Monitor,
  Network,
  RefreshCw,
  ShieldPlus,
  Trash2,
  Wrench,
  Zap,
  CheckCircle2,
  AlertTriangle,
  Copy,
  Minus,
  Square,
  X,
} from "lucide-react";
import type {
  ApplyGamingTweaksResult,
  ApplyGpuSecurityResult,
  ApplyIrqTweaksResult,
  ApplyNetworkServicesResult,
  ApplyPowerTweaksResult,
  BiosAuditReport,
  DnsState,
  DriversFirmwareState,
  GamingTweaksState,
  GpuSecurityState,
  InstalledApp,
  IrqState,
  NavTab,
  NetworkServicesState,
  PowerTweaksState,
  RepairCleanupState,
  RepairLogEvent,
  RevertReport,
  ShaderCacheScan,
  SnapshotEntry,
  SystemProfile,
  UninstallerBackupSummary,
} from "./types";
import {
  clearModuleStateCache,
  createRestorePoint,
  getSnapshotDir,
  isTauriRuntime,
  listSnapshots,
  revertSnapshot,
  scanSystemProfile,
} from "./lib/api";
import { attachSmoothScroll } from "./lib/smoothScroll";
import { Tooltip } from "./components/Tooltip";
import { OverviewView } from "./components/OverviewView";
import { GamingSchedulerView } from "./components/GamingSchedulerView";
import { PowerUsbView } from "./components/PowerUsbView";
import { IrqAffinityView } from "./components/IrqAffinityView";
import { NetworkServicesView } from "./components/NetworkServicesView";
import { GpuSecurityView } from "./components/GpuSecurityView";
import { DriversFirmwareView } from "./components/DriversFirmwareView";
import { BiosSettingsView } from "./components/BiosSettingsView";
import { RepairCleanupView } from "./components/RepairCleanupView";
import { AppUninstallerView } from "./components/AppUninstallerView";
import { SnapshotsView } from "./components/SnapshotsView";

interface NavItem {
  id: NavTab;
  label: string;
  icon: React.ComponentType<{ className?: string }>;
}

const NAV_ITEMS: NavItem[] = [
  { id: "overview", label: "Overview", icon: Activity },
  { id: "gaming", label: "Gaming & Scheduler", icon: Gauge },
  { id: "power", label: "Power & USB/PCIe", icon: Zap },
  { id: "irq", label: "IRQ & Affinity", icon: Cpu },
  { id: "network", label: "Network & Services", icon: Network },
  { id: "gpu", label: "GPU & Security", icon: Monitor },
  { id: "drivers", label: "Drivers & Firmware", icon: Layers },
  { id: "bios", label: "BIOS Settings", icon: CircuitBoard },
  { id: "repair", label: "Repair & Cleanup", icon: Wrench },
  { id: "uninstaller", label: "App Uninstaller", icon: Trash2 },
  { id: "snapshots", label: "Snapshots & Revert", icon: History },
];

interface ToastState {
  tone: "success" | "warning" | "error";
  message: string;
}

function MafiusLogoMark() {
  return (
    <svg
      viewBox="0 0 32 32"
      fill="none"
      className="h-5 w-5"
      aria-hidden="true"
    >
      <defs>
        <linearGradient id="mafiusBg" x1="0" y1="0" x2="32" y2="32" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#140c24" />
          <stop offset="100%" stopColor="#07060d" />
        </linearGradient>
        <radialGradient id="mafiusGlow" cx="50%" cy="38%" r="55%">
          <stop offset="0%" stopColor="#a855f7" stopOpacity="0.45" />
          <stop offset="100%" stopColor="#7e22ce" stopOpacity="0" />
        </radialGradient>
        <linearGradient id="mafiusM" x1="6" y1="7" x2="26" y2="25" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stopColor="#ffffff" />
          <stop offset="65%" stopColor="#f3e8ff" />
          <stop offset="100%" stopColor="#c084fc" />
        </linearGradient>
      </defs>
      <rect
        x="1"
        y="1"
        width="30"
        height="30"
        rx="8"
        fill="url(#mafiusBg)"
        stroke="#a855f7"
        strokeOpacity="0.3"
        strokeWidth="1.2"
      />
      <rect x="1.6" y="1.6" width="28.8" height="28.8" rx="7.4" fill="url(#mafiusGlow)" />
      <path
        d="M7.5 23V9.5L16 17.5L24.5 9.5V23"
        stroke="url(#mafiusM)"
        strokeWidth="3.2"
        strokeLinecap="square"
        strokeLinejoin="miter"
      />
    </svg>
  );
}

export function App() {
  const [activeTab, setActiveTab] = useState<NavTab>("overview");
  const [profile, setProfile] = useState<SystemProfile | null>(null);
  const [scanning, setScanning] = useState(false);
  const [snapshots, setSnapshots] = useState<SnapshotEntry[]>([]);
  const [snapshotsLoading, setSnapshotsLoading] = useState(false);
  const [snapshotDir, setSnapshotDir] = useState<string>(
    "%APPDATA%\\MafiusTweakingUtil\\snapshots\\"
  );
  const [revertingId, setRevertingId] = useState<string | null>(null);
  const [creatingRestorePoint, setCreatingRestorePoint] = useState(false);
  const [lastReport, setLastReport] = useState<RevertReport | null>(null);
  const [toast, setToast] = useState<ToastState | null>(null);
  const [isMaximized, setIsMaximized] = useState(false);
  const [cacheEpoch, setCacheEpoch] = useState(0);

  // App-level 11-tab cache so switching between any tabs renders on frame 0 (<16 ms).
  const [gamingState, setGamingState] = useState<GamingTweaksState | null>(null);
  const [powerState, setPowerState] = useState<PowerTweaksState | null>(null);
  const [irqState, setIrqState] = useState<IrqState | null>(null);
  const [networkState, setNetworkState] = useState<NetworkServicesState | null>(null);
  const [dnsState, setDnsState] = useState<DnsState | null>(null);
  const [gpuState, setGpuState] = useState<GpuSecurityState | null>(null);
  const [shaderCacheScan, setShaderCacheScan] = useState<ShaderCacheScan | null>(null);
  const [biosAudit, setBiosAudit] = useState<BiosAuditReport | null>(null);
  const [repairState, setRepairState] = useState<RepairCleanupState | null>(null);
  const [repairLogs, setRepairLogs] = useState<RepairLogEvent[]>([]);
  const [activeRepairAction, setActiveRepairAction] = useState<string | null>(null);
  const [driversAudit, setDriversAudit] = useState<DriversFirmwareState | null>(
    null
  );
  const [installedApps, setInstalledApps] = useState<InstalledApp[] | null>(null);
  const [uninstallerBackups, setUninstallerBackups] = useState<
    UninstallerBackupSummary[] | null
  >(null);
  const [uninstallerBusy, setUninstallerBusy] = useState(false);
  const uninstallerBusyRef = useRef(false);
  const handleUninstallerBusyChange = useCallback((busy: boolean) => {
    uninstallerBusyRef.current = busy;
    setUninstallerBusy(busy);
  }, []);

  const criticalOpRunning =
    uninstallerBusy || activeRepairAction !== null || revertingId !== null;
  const criticalOpRunningRef = useRef(false);
  criticalOpRunningRef.current = criticalOpRunning;

  const showToast = useCallback((tone: ToastState["tone"], message: string) => {
    setToast({ tone, message });
  }, []);

  const appendRepairLog = useCallback((ev: RepairLogEvent) => {
    setRepairLogs((prev) => {
      const next = [...prev, ev];
      return next.length > 300 ? next.slice(next.length - 300) : next;
    });
  }, []);

  const clearRepairLogs = useCallback(() => {
    setRepairLogs([]);
  }, []);

  const profileReqSeq = useRef(0);
  const snapshotsReqSeq = useRef(0);

  const clearAllTabCaches = useCallback(() => {
    clearModuleStateCache();
    setGamingState(null);
    setPowerState(null);
    setIrqState(null);
    setNetworkState(null);
    setDnsState(null);
    setGpuState(null);
    setShaderCacheScan(null);
    setBiosAudit(null);
    // Keep live repairLogs & activeRepairAction untouched across Rescan so
    // an executing DISM/SFC/netsh operation never loses output or lock state.
    setRepairState(null);
    setDriversAudit(null);
    setInstalledApps(null);
    setUninstallerBackups(null);
    setCacheEpoch((n) => n + 1);
  }, []);

  const isNative = useMemo(() => isTauriRuntime(), []);

  useEffect(() => attachSmoothScroll(), []);

  // Single app-lifetime subscription to "repair://output" so tab switches never
  // drop live DISM/SFC/netsh/BCD output or leak duplicate listeners.
  useEffect(() => {
    if (!isNative) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;

    void (async () => {
      try {
        const { listen } = await import("@tauri-apps/api/event");
        const fn = await listen<RepairLogEvent>("repair://output", (event) => {
          if (!disposed && event.payload) {
            appendRepairLog(event.payload);
          }
        });
        if (disposed) {
          fn();
        } else {
          unlisten = fn;
        }
      } catch {
        // safe no-op outside native event capability
      }
    })();

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [appendRepairLog, isNative]);

  useEffect(() => {
    if (!isNative) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;

    const bindWindowState = async () => {
      try {
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        const win = getCurrentWindow();
        const max = await win.isMaximized();
        if (!cancelled) setIsMaximized(max);
        unlisten = await win.onResized(async () => {
          try {
            const currentMax = await win.isMaximized();
            if (!cancelled) setIsMaximized(currentMax);
          } catch {
            // ignore transient window resize query error
          }
        });
      } catch {
        // safe no-op outside native window capabilities
      }
    };

    void bindWindowState();
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [isNative]);

  useEffect(() => {
    if (!isNative) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;

    const bindCloseGuard = async () => {
      try {
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        const win = getCurrentWindow();
        const fn = await win.onCloseRequested((e) => {
          if (criticalOpRunningRef.current) {
            e.preventDefault();
            showToast(
              "warning",
              "Wait for the active operation to finish before closing Mafius."
            );
          }
        });
        if (cancelled) {
          fn();
        } else {
          unlisten = fn;
        }
      } catch {
        // safe no-op outside native window capabilities
      }
    };

    void bindCloseGuard();
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [isNative, showToast]);

  const handleWindowMinimize = useCallback(async () => {
    if (!isNative) return;
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().minimize();
    } catch {
      // safe no-op in browser preview mode
    }
  }, [isNative]);

  const handleWindowToggleMaximize = useCallback(async () => {
    if (!isNative) return;
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      const win = getCurrentWindow();
      await win.toggleMaximize();
      setIsMaximized(await win.isMaximized());
    } catch {
      // safe no-op in browser preview mode
    }
  }, [isNative]);

  const handleWindowClose = useCallback(async () => {
    if (criticalOpRunningRef.current) {
      showToast(
        "warning",
        "Wait for the active operation to finish before closing Mafius."
      );
      return;
    }
    if (!isNative) return;
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().close();
    } catch {
      // safe no-op in browser preview mode
    }
  }, [isNative, showToast]);

  useEffect(() => {
    if (!toast) return;
    const id = window.setTimeout(() => setToast(null), 5000);
    return () => window.clearTimeout(id);
  }, [toast]);

  const refreshProfileSilently = useCallback(async () => {
    const seq = ++profileReqSeq.current;
    try {
      const result = await scanSystemProfile();
      if (seq === profileReqSeq.current) {
        setProfile(result);
      }
    } catch {
      // keep prior profile on transient background refresh error
    }
  }, []);

  const handleScan = useCallback(async () => {
    if (uninstallerBusyRef.current) return;
    const seq = ++profileReqSeq.current;
    setScanning(true);
    clearAllTabCaches();
    try {
      const result = await scanSystemProfile();
      if (seq === profileReqSeq.current) {
        setProfile(result);
      }
    } catch (err) {
      if (seq === profileReqSeq.current) {
        showToast(
          "error",
          err instanceof Error ? err.message : "System scan failed"
        );
      }
    } finally {
      if (seq === profileReqSeq.current) {
        setScanning(false);
      }
    }
  }, [clearAllTabCaches, showToast]);

  const handleLoadSnapshots = useCallback(async () => {
    const seq = ++snapshotsReqSeq.current;
    setSnapshotsLoading(true);
    try {
      const [list, dir] = await Promise.all([
        listSnapshots(),
        getSnapshotDir(),
      ]);
      if (seq === snapshotsReqSeq.current) {
        setSnapshots(list);
        setSnapshotDir(dir);
      }
    } catch (err) {
      if (seq === snapshotsReqSeq.current) {
        showToast(
          "error",
          err instanceof Error ? err.message : "Failed to load snapshots"
        );
      }
    } finally {
      if (seq === snapshotsReqSeq.current) {
        setSnapshotsLoading(false);
      }
    }
  }, [showToast]);

  useEffect(() => {
    void handleScan();
    void handleLoadSnapshots();
  }, [handleScan, handleLoadSnapshots]);

  const handleCreateRestorePoint = useCallback(async () => {
    setCreatingRestorePoint(true);
    try {
      const stamp = new Date().toISOString().slice(0, 16).replace("T", " ");
      const res = await createRestorePoint(`Mafius Tweaking Util ${stamp} UTC`);
      if (res.ok) {
        showToast("success", res.message);
      } else {
        showToast("warning", res.message);
      }
    } catch (err) {
      showToast(
        "error",
        err instanceof Error ? err.message : "Restore point command failed"
      );
    } finally {
      setCreatingRestorePoint(false);
    }
  }, [showToast]);

  const handleRevert = useCallback(
    async (snapshotId: string) => {
      setRevertingId(snapshotId);
      try {
        const report = await revertSnapshot(snapshotId);
        setLastReport(report);
        clearAllTabCaches();
        void refreshProfileSilently();
        if (report.all_verified) {
          showToast(
            "success",
            `Verified rollback: ${report.succeeded}/${report.total} operations restored.`
          );
        } else {
          showToast(
            "warning",
            `Rollback partial: ${report.succeeded}/${report.total} verified, ${report.failed} failed/deferred.`
          );
        }
      } catch (err) {
        showToast(
          "error",
          err instanceof Error ? err.message : "Snapshot revert failed"
        );
      } finally {
        setRevertingId(null);
      }
    },
    [clearAllTabCaches, refreshProfileSilently, showToast]
  );

  const handleGamingApplied = useCallback(
    (result: ApplyGamingTweaksResult) => {
      setGamingState(result.updated_state);
      void handleLoadSnapshots();
      void refreshProfileSilently();
    },
    [handleLoadSnapshots, refreshProfileSilently]
  );

  const handlePowerApplied = useCallback(
    (result: ApplyPowerTweaksResult) => {
      setPowerState(result.updated_state);
      void handleLoadSnapshots();
      void refreshProfileSilently();
    },
    [handleLoadSnapshots, refreshProfileSilently]
  );

  const handleIrqApplied = useCallback(
    (result: ApplyIrqTweaksResult) => {
      setIrqState(result.updated_state);
      void handleLoadSnapshots();
      void refreshProfileSilently();
    },
    [handleLoadSnapshots, refreshProfileSilently]
  );

  const handleNetworkApplied = useCallback(
    (result: ApplyNetworkServicesResult) => {
      setNetworkState(result.updated_state);
      if (result.nic_restarted) {
        setDnsState(null);
      }
      void handleLoadSnapshots();
      void refreshProfileSilently();
    },
    [handleLoadSnapshots, refreshProfileSilently]
  );

  const handleGpuSecurityApplied = useCallback(
    (result: ApplyGpuSecurityResult) => {
      setGpuState(result.updated_state);
      void handleLoadSnapshots();
      void refreshProfileSilently();
    },
    [handleLoadSnapshots, refreshProfileSilently]
  );

  return (
    <div className="mafius-canvas flex h-screen w-screen min-w-0 overflow-hidden border border-line text-zinc-100">
      {/* Left Sidebar (fixed 216px) — frameless brand header at top */}
      <aside className="flex w-[216px] shrink-0 flex-col justify-between gap-2 overflow-hidden border-r border-white/[0.06] bg-[#09090d] px-2.5 pb-3 pt-2.5">
        <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-2 overflow-hidden">
          {/* Draggable Brand Header */}
          <div
            data-tauri-drag-region
            className="flex shrink-0 select-none items-center gap-2.5 rounded-lg px-2 pb-1.5 pt-1"
          >
            <div
              data-tauri-drag-region
              className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg"
            >
              <MafiusLogoMark />
            </div>
            <div
              data-tauri-drag-region
              className="flex min-w-0 items-baseline gap-1.5 whitespace-nowrap"
            >
              <span
                data-tauri-drag-region
                className="text-[13px] font-semibold tracking-[-0.01em] text-white"
              >
                Mafius
              </span>
            </div>
          </div>

          <nav className="mafius-inner-scroll flex min-h-0 min-w-0 flex-1 flex-col gap-0.5 overflow-y-auto">
            <div className="px-2.5 pb-1 pt-0.5 text-[11px] font-medium text-zinc-500">
              Modules
            </div>
            {NAV_ITEMS.map((item) => {
              const Icon = item.icon;
              const isActive = activeTab === item.id;
              return (
                <button
                  key={item.id} aria-current={isActive ? "page" : undefined}
                  type="button"
                  disabled={uninstallerBusy && !isActive}
                  onClick={() => {
                    if (!uninstallerBusy) setActiveTab(item.id);
                  }}
                  className={`group relative flex h-[34px] min-w-0 cursor-pointer items-center justify-between rounded-[7px] px-2.5 text-left text-[12px] font-medium transition-colors duration-150 border-0 border-transparent outline-none focus:outline-none focus:ring-0 focus-visible:bg-white/[0.09] disabled:cursor-not-allowed disabled:opacity-45 ${
                    isActive
                      ? "bg-white/[0.06] text-white before:absolute before:inset-y-1.5 before:left-0 before:w-0.5 before:rounded-full before:bg-violet-400 before:shadow-[0_0_8px_rgba(167,139,250,0.7)]"
                      : "text-zinc-400 hover:bg-white/[0.03] hover:text-zinc-200"
                  }`}
                >
                  <span className="flex min-w-0 items-center gap-2.5">
                    <Icon
                      className={`h-3.5 w-3.5 shrink-0 ${
                        isActive
                          ? "text-violet-400"
                          : "text-zinc-500 group-hover:text-zinc-300"
                      }`}
                    />
                    <span className="truncate">{item.label}</span>
                  </span>
                  {item.id === "snapshots" ? (
                    <span className="shrink-0 font-sans text-[10px] text-zinc-500 tabular-nums">
                      {snapshots.length}
                    </span>
                  ) : null}
                </button>
              );
            })}
          </nav>
        </div>

        {/* Minimalist sidebar footer: status/version row + stacked full-width utility buttons */}
        <div className="flex shrink-0 flex-col gap-2 border-t border-line pt-2.5">
          {/* Top status row: Admin/Standard left, version/build right */}
          <div className="flex shrink-0 items-center justify-between gap-2 px-1">
            <Tooltip
              side="top"
              content={
                profile?.is_admin
                  ? "Running with elevated Windows Administrator token."
                  : "Running without Administrator elevation. Hardware scan is read-only; restore points and HKLM tweaks require elevation."
              }
            >
              <span className="inline-flex items-center gap-1.5 text-[11px] font-medium text-zinc-300">
                <span
                  className={`h-1.5 w-1.5 shrink-0 rounded-full ${
                    profile?.is_admin ? "bg-emerald-400" : "bg-amber-400"
                  }`}
                />
                {profile?.is_admin ? "Admin" : "Standard"}
              </span>
            </Tooltip>

            <span className="truncate font-sans text-[10.5px] leading-tight text-zinc-500 tabular-nums whitespace-nowrap">
              v2.0.0{profile ? ` · Win ${profile.windows.build_number}` : ""}
            </span>
          </div>

          {/* Stacked full-width secondary utility buttons with unabbreviated labels */}
          <div className="flex shrink-0 flex-col gap-1.5">
            <Tooltip
              side="top"
              className="w-full"
              content="Save a Windows System Restore Point before applying system changes"
            >
              <Button
                type="button"
                onClick={handleCreateRestorePoint}
                disabled={creatingRestorePoint || uninstallerBusy}
                className="w-full justify-center"
              >
                <ShieldPlus
                  className={`h-3.5 w-3.5 shrink-0 ${
                    creatingRestorePoint ? "animate-pulse" : ""
                  }`}
                />
                <span>{creatingRestorePoint ? "Saving Restore Point..." : "Restore Point"}</span>
              </Button>
            </Tooltip>
            <Tooltip
              side="top"
              className="w-full"
              content="Re-run hardware, NIC, anti-cheat, and VBS/HVCI scan and refresh module caches"
            >
              <Button
                type="button"
                onClick={handleScan}
                disabled={scanning || uninstallerBusy}
                className="w-full justify-center"
              >
                <RefreshCw
                  className={`h-3.5 w-3.5 shrink-0 ${
                    scanning ? "animate-spin" : ""
                  }`}
                />
                <span>Rescan</span>
              </Button>
            </Tooltip>
          </div>
        </div>
      </aside>

      {/* Right Column: Borderless drag strip + Main View Area */}
      <div className="mafius-stage flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden">
        {/* Slim transparent drag strip (h-9, zero divider line, zero box background) */}
        <div
          data-tauri-drag-region
          className="flex h-9 w-full shrink-0 select-none items-center justify-end gap-0.5 px-2"
        >
          <Tooltip side="bottom" content="Minimize">
            <button
              type="button"
              onClick={() => void handleWindowMinimize()}
              aria-label="Minimize window"
              className="flex h-7 w-9 cursor-pointer items-center justify-center rounded-md text-zinc-400 transition hover:bg-white/[0.07] hover:text-zinc-100"
            >
              <Minus className="h-3.5 w-3.5" />
            </button>
          </Tooltip>
          <Tooltip side="bottom" content={isMaximized ? "Restore" : "Maximize"}>
            <button
              type="button"
              onClick={() => void handleWindowToggleMaximize()}
              aria-label={isMaximized ? "Restore window" : "Maximize window"}
              className="flex h-7 w-9 cursor-pointer items-center justify-center rounded-md text-zinc-400 transition hover:bg-white/[0.07] hover:text-zinc-100"
            >
              {isMaximized ? (
                <Copy className="h-3 w-3" />
              ) : (
                <Square className="h-3 w-3" />
              )}
            </button>
          </Tooltip>
          <Tooltip
            side="bottom"
            content={
              criticalOpRunning
                ? "Wait for the active uninstall, repair/cleanup, or snapshot revert operation to finish before closing."
                : "Close"
            }
          >
            <button
              type="button"
              disabled={criticalOpRunning}
              onClick={() => void handleWindowClose()}
              aria-label="Close window"
              className="flex h-7 w-9 items-center justify-center rounded-md text-zinc-400 transition enabled:cursor-pointer enabled:hover:bg-rose-500/20 enabled:hover:text-rose-300 disabled:cursor-not-allowed disabled:opacity-40"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </Tooltip>
        </div>

        {/* Main View Area (strictly zero-scroll at 1280x760) */}
        <main key={activeTab} className="mafius-view relative flex min-h-0 min-w-0 w-full flex-1 flex-col overflow-hidden px-3.5 pb-3.5 pt-0.5">
          {activeTab === "overview" && (
            <OverviewView
              profile={profile}
              loading={scanning}
              onNavigate={setActiveTab}
              onNotify={showToast}
            />
          )}

          {activeTab === "gaming" && (
            <GamingSchedulerView
              key={`gaming-${cacheEpoch}`}
              isAdmin={profile?.is_admin ?? false}
              isNative={isNative}
              cachedState={gamingState}
              onStateChange={setGamingState}
              onApplied={handleGamingApplied}
              onNotify={showToast}
            />
          )}

          {activeTab === "power" && (
            <PowerUsbView
              key={`power-${cacheEpoch}`}
              isAdmin={profile?.is_admin ?? false}
              isNative={isNative}
              cachedState={powerState}
              onStateChange={setPowerState}
              onApplied={handlePowerApplied}
              onNotify={showToast}
            />
          )}

          {activeTab === "irq" && (
            <IrqAffinityView
              key={`irq-${cacheEpoch}`}
              topologyHint={profile?.cpu.topology_hint}
              primaryGamingCores={profile?.cpu.primary_gaming_cores}
              activeNics={profile?.active_nics}
              isAdmin={profile?.is_admin ?? false}
              isNative={isNative}
              cachedState={irqState}
              onStateChange={setIrqState}
              onApplied={handleIrqApplied}
              onNotify={showToast}
            />
          )}

          {activeTab === "network" && (
            <NetworkServicesView
              key={`network-${cacheEpoch}`}
              isAdmin={profile?.is_admin ?? false}
              isNative={isNative}
              activeNics={profile?.active_nics}
              cachedState={networkState}
              cachedDnsState={dnsState}
              onStateChange={setNetworkState}
              onDnsStateChange={setDnsState}
              onApplied={handleNetworkApplied}
              onSnapshotCreated={handleLoadSnapshots}
              onProfileDirty={refreshProfileSilently}
              onNotify={showToast}
            />
          )}

          {activeTab === "gpu" && (
            <GpuSecurityView
              key={`gpu-${cacheEpoch}`}
              isAdmin={profile?.is_admin ?? false}
              isNative={isNative}
              cachedState={gpuState}
              cachedShaderScan={shaderCacheScan}
              onStateChange={setGpuState}
              onShaderScanChange={setShaderCacheScan}
              onApplied={handleGpuSecurityApplied}
              onNotify={showToast}
            />
          )}

          {activeTab === "drivers" && (
            <DriversFirmwareView
              key={`drivers-${cacheEpoch}`}
              isNative={isNative}
              cachedState={driversAudit}
              onStateChange={setDriversAudit}
              onNotify={showToast}
            />
          )}

          {activeTab === "bios" && (
            <BiosSettingsView
              key={`bios-${cacheEpoch}`}
              cachedReport={biosAudit}
              onReportChange={setBiosAudit}
            />
          )}

          {activeTab === "repair" && (
            <RepairCleanupView
              key={`repair-${cacheEpoch}`}
              isAdmin={profile?.is_admin ?? false}
              isNative={isNative}
              cachedState={repairState}
              logs={repairLogs}
              busyAction={activeRepairAction}
              onBusyActionChange={setActiveRepairAction}
              onAppendLog={appendRepairLog}
              onClearLogs={clearRepairLogs}
              onStateChange={setRepairState}
              onNotify={showToast}
            />
          )}

          {activeTab === "uninstaller" && (
            <AppUninstallerView
              key={`uninstaller-${cacheEpoch}`}
              isAdmin={profile?.is_admin ?? false}
              isNative={isNative}
              cachedApps={installedApps}
              cachedBackups={uninstallerBackups}
              onAppsChange={setInstalledApps}
              onBackupsChange={setUninstallerBackups}
              onBusyChange={handleUninstallerBusyChange}
              onNotify={showToast}
            />
          )}

          {activeTab === "snapshots" && (
            <SnapshotsView
              snapshots={snapshots}
              snapshotDir={snapshotDir}
              loading={snapshotsLoading}
              revertingId={revertingId}
              lastReport={lastReport}
              onRefresh={handleLoadSnapshots}
              onRevert={handleRevert}
            />
          )}

          {/* Non-blocking floating toast */}
          {toast && (
            <div
              role="status"
              className={`absolute bottom-4 right-4 z-40 flex max-w-md items-start gap-2.5 rounded-[10px] border px-3.5 py-2.5 text-[12px] shadow-2xl shadow-black/80 backdrop-blur-md ${
                toast.tone === "success"
                  ? "border-emerald-500/40 bg-[#0b1815]/95 text-emerald-200"
                  : toast.tone === "warning"
                  ? "border-amber-500/40 bg-[#1c1509]/95 text-amber-200"
                  : "border-rose-500/40 bg-[#1d0d13]/95 text-rose-200"
              }`}
            >
              {toast.tone === "success" ? (
                <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0 text-emerald-400" />
              ) : (
                <AlertTriangle
                  className={`mt-0.5 h-4 w-4 shrink-0 ${
                    toast.tone === "warning" ? "text-amber-400" : "text-rose-400"
                  }`}
                />
              )}
              <span className="leading-snug">{toast.message}</span>
              <button
                type="button"
                onClick={() => setToast(null)}
                aria-label="Dismiss notification"
                className="ml-1 shrink-0 cursor-pointer rounded-md p-0.5 text-zinc-400 hover:bg-white/10 hover:text-zinc-100"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </div>
          )}
        </main>
      </div>
    </div>
  );
}

export default App;
