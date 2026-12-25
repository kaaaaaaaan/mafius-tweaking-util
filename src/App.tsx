import { useCallback, useEffect, useMemo, useState } from "react";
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
  DriversFirmwareState,
  NavTab,
  RevertReport,
  SnapshotEntry,
  SystemProfile,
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
import { Tooltip } from "./components/Tooltip";
import { OverviewView } from "./components/OverviewView";
import { GamingSchedulerView } from "./components/GamingSchedulerView";
import { PowerUsbView } from "./components/PowerUsbView";
import { IrqAffinityView } from "./components/IrqAffinityView";
import { NetworkServicesView } from "./components/NetworkServicesView";
import { GpuSecurityView } from "./components/GpuSecurityView";
import { DriversFirmwareView } from "./components/DriversFirmwareView";
import { BiosSettingsView } from "./components/BiosSettingsView";
import { SnapshotsView } from "./components/SnapshotsView";

interface NavItem {
  id: NavTab;
  label: string;
  sliceTag?: string;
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
  const [biosAudit, setBiosAudit] = useState<BiosAuditReport | null>(null);
  const [driversAudit, setDriversAudit] = useState<DriversFirmwareState | null>(
    null
  );

  const isNative = useMemo(() => isTauriRuntime(), []);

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
    if (!isNative) return;
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().close();
    } catch {
      // safe no-op in browser preview mode
    }
  }, [isNative]);

  const showToast = useCallback((tone: ToastState["tone"], message: string) => {
    setToast({ tone, message });
  }, []);

  useEffect(() => {
    if (!toast) return;
    const id = window.setTimeout(() => setToast(null), 5000);
    return () => window.clearTimeout(id);
  }, [toast]);

  const refreshProfileSilently = useCallback(async () => {
    try {
      const result = await scanSystemProfile();
      setProfile(result);
    } catch {
      // keep prior profile on transient background refresh error
    }
  }, []);

  const handleScan = useCallback(async () => {
    setScanning(true);
    clearModuleStateCache();
    setBiosAudit(null);
    setDriversAudit(null);
    setCacheEpoch((n) => n + 1);
    try {
      const result = await scanSystemProfile();
      setProfile(result);
    } catch (err) {
      showToast(
        "error",
        err instanceof Error ? err.message : "System scan failed"
      );
    } finally {
      setScanning(false);
    }
  }, [showToast]);

  const handleLoadSnapshots = useCallback(async () => {
    setSnapshotsLoading(true);
    try {
      const [list, dir] = await Promise.all([
        listSnapshots(),
        getSnapshotDir(),
      ]);
      setSnapshots(list);
      setSnapshotDir(dir);
    } catch (err) {
      showToast(
        "error",
        err instanceof Error ? err.message : "Failed to load snapshots"
      );
    } finally {
      setSnapshotsLoading(false);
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
        clearModuleStateCache();
        setBiosAudit(null);
        setDriversAudit(null);
        setCacheEpoch((n) => n + 1);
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
    [refreshProfileSilently, showToast]
  );

  const handleGamingApplied = useCallback(
    (_result: ApplyGamingTweaksResult) => {
      void handleLoadSnapshots();
      void refreshProfileSilently();
    },
    [handleLoadSnapshots, refreshProfileSilently]
  );

  const handlePowerApplied = useCallback(
    (_result: ApplyPowerTweaksResult) => {
      void handleLoadSnapshots();
      void refreshProfileSilently();
    },
    [handleLoadSnapshots, refreshProfileSilently]
  );

  const handleIrqApplied = useCallback(
    (_result: ApplyIrqTweaksResult) => {
      void handleLoadSnapshots();
      void refreshProfileSilently();
    },
    [handleLoadSnapshots, refreshProfileSilently]
  );

  const handleNetworkApplied = useCallback(
    (_result: ApplyNetworkServicesResult) => {
      void handleLoadSnapshots();
      void refreshProfileSilently();
    },
    [handleLoadSnapshots, refreshProfileSilently]
  );

  const handleGpuSecurityApplied = useCallback(
    (_result: ApplyGpuSecurityResult) => {
      void handleLoadSnapshots();
      void refreshProfileSilently();
    },
    [handleLoadSnapshots, refreshProfileSilently]
  );

  const antiCheatChips = useMemo(() => {
    if (!profile) return [];
    const seen = new Set<string>();
    return profile.anti_cheats.filter((ac) => {
      if (seen.has(ac.id)) return false;
      seen.add(ac.id);
      return true;
    });
  }, [profile]);

  const chipLabel = (id: string, fallback: string) => {
    switch (id) {
      case "vanguard":
        return "VANGUARD";
      case "faceit":
        return "FACEIT";
      case "eac":
        return "EAC";
      case "battleye":
        return "BATTLEYE";
      default:
        return fallback.toUpperCase();
    }
  };

  return (
    <div className="mafius-canvas flex h-screen w-screen min-w-0 overflow-hidden border border-line text-zinc-100">
      {/* Left Sidebar (fixed 216px) — frameless brand header at top */}
      <aside className="flex w-[216px] shrink-0 flex-col justify-between gap-2 overflow-hidden border-r border-line bg-[#0b0b10] px-2.5 pb-3 pt-2.5">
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
                  key={item.id}
                  type="button"
                  onClick={() => setActiveTab(item.id)}
                  className={`group relative flex h-[30px] min-w-0 cursor-pointer items-center justify-between rounded-[7px] px-2.5 text-left text-[12px] font-medium transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-purple-500 ${
                    isActive
                      ? "bg-gradient-to-b from-white/[0.09] to-white/[0.04] text-white shadow-[inset_0_1px_0_rgba(255,255,255,0.13),0_1px_2px_rgba(0,0,0,0.45)] before:absolute before:inset-y-1.5 before:left-0 before:w-0.5 before:rounded-full before:bg-purple-500"
                      : "text-zinc-400 hover:bg-white/[0.03] hover:text-zinc-200"
                  }`}
                >
                  <span className="flex min-w-0 items-center gap-2.5">
                    <Icon
                      className={`h-3.5 w-3.5 shrink-0 ${
                        isActive
                          ? "text-purple-400"
                          : "text-zinc-500 group-hover:text-zinc-300"
                      }`}
                    />
                    <span className="truncate">{item.label}</span>
                  </span>
                  {item.sliceTag ? (
                    <span className="shrink-0 rounded-md border border-white/[0.07] bg-[#050508] px-1 py-0.5 font-mono-tech text-[9px] text-zinc-500">
                      {item.sliceTag}
                    </span>
                  ) : item.id === "snapshots" ? (
                    <span className="shrink-0 font-mono-tech text-[10px] text-zinc-500 tabular-nums">
                      {snapshots.length}
                    </span>
                  ) : null}
                </button>
              );
            })}
          </nav>
        </div>

        {/* Sidebar footer: ultra-clean status row, utility buttons, minimal version line */}
        <div className="flex shrink-0 flex-col gap-1.5 border-t border-line pt-2">
          {/* Compact Admin + Anti-Cheat status row (handles 3+ badges wrapping to 2 rows cleanly) */}
          <div className="flex shrink-0 flex-wrap items-center gap-1 px-0.5">
            <Tooltip
              side="top"
              content={
                profile?.is_admin
                  ? "Running with elevated Windows Administrator token."
                  : "Running without Administrator elevation. Hardware scan is read-only; restore points and HKLM tweaks require elevation."
              }
            >
              <span
                className={`inline-flex h-[17px] shrink-0 items-center gap-1 rounded-[5px] px-1.5 text-[9.5px] font-medium leading-none whitespace-nowrap ${
                  profile?.is_admin
                    ? "bg-emerald-400/10 text-emerald-300"
                    : "bg-amber-400/10 text-amber-300"
                }`}
              >
                <span
                  className={`h-1.5 w-1.5 shrink-0 rounded-full ${
                    profile?.is_admin ? "bg-emerald-400" : "bg-amber-400"
                  }`}
                />
                {profile?.is_admin ? "Admin" : "User"}
              </span>
            </Tooltip>

            {antiCheatChips.map((ac) => (
              <Tooltip
                key={ac.id}
                side="top"
                content={
                  <div className="flex flex-col gap-1">
                    <span className="font-semibold text-amber-300">
                      {ac.name} ({ac.service_name})
                    </span>
                    <span>{ac.note}</span>
                  </div>
                }
              >
                <span className="inline-flex h-[17px] shrink-0 items-center rounded-[5px] bg-white/[0.04] px-1.5 text-[9.5px] font-medium leading-none text-zinc-400 whitespace-nowrap transition-colors hover:text-zinc-100">
                  {chipLabel(ac.id, ac.name)}
                </span>
              </Tooltip>
            ))}
          </div>

          {/* Sleek utility buttons: Restore Pt & Rescan */}
          <div className="grid shrink-0 grid-cols-2 gap-1.5">
            <Tooltip
              side="top"
              className="w-full"
              content="Invoke PowerShell Checkpoint-Computer to save a Windows System Restore Point"
            >
              <button
                type="button"
                onClick={handleCreateRestorePoint}
                disabled={creatingRestorePoint}
                className="mafius-btn w-full !gap-1 !px-1.5"
              >
                <ShieldPlus
                  className={`h-3 w-3 shrink-0 ${
                    creatingRestorePoint ? "animate-pulse" : ""
                  }`}
                />
                <span className="truncate">
                  {creatingRestorePoint ? "Saving..." : "Restore Pt"}
                </span>
              </button>
            </Tooltip>
            <Tooltip
              side="top"
              className="w-full"
              content="Re-run read-only hardware, NIC, anti-cheat, and VBS/HVCI boot scan and refresh module caches"
            >
              <button
                type="button"
                onClick={handleScan}
                disabled={scanning}
                className="mafius-btn w-full !gap-1 !px-1.5"
              >
                <RefreshCw
                  className={`h-3 w-3 shrink-0 ${
                    scanning ? "animate-spin" : ""
                  }`}
                />
                <span>Rescan</span>
              </button>
            </Tooltip>
          </div>

          {/* Minimal version footer (always visible, never clipped) */}
          <div className="flex shrink-0 items-center px-1 pt-0.5 font-mono-tech text-[10px] leading-tight text-zinc-500 tabular-nums whitespace-nowrap">
            <span className="truncate">
              v1.2.0{profile ? ` · Win ${profile.windows.build_number}` : ""}
            </span>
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
          <Tooltip side="bottom" content="Close">
            <button
              type="button"
              onClick={() => void handleWindowClose()}
              aria-label="Close window"
              className="flex h-7 w-9 cursor-pointer items-center justify-center rounded-md text-zinc-400 transition hover:bg-rose-500/20 hover:text-rose-300"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </Tooltip>
        </div>

        {/* Main View Area (strictly zero-scroll at 1280x760) */}
        <main className="relative flex min-h-0 min-w-0 w-full flex-1 flex-col overflow-hidden px-3.5 pb-3.5 pt-0.5">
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
              onApplied={handleGamingApplied}
              onNotify={showToast}
            />
          )}

          {activeTab === "power" && (
            <PowerUsbView
              key={`power-${cacheEpoch}`}
              isAdmin={profile?.is_admin ?? false}
              isNative={isNative}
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
              onApplied={handleNetworkApplied}
              onSnapshotCreated={handleLoadSnapshots}
              onNotify={showToast}
            />
          )}

          {activeTab === "gpu" && (
            <GpuSecurityView
              key={`gpu-${cacheEpoch}`}
              isAdmin={profile?.is_admin ?? false}
              isNative={isNative}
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
