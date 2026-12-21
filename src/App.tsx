import { useCallback, useEffect, useMemo, useState } from "react";
import {
  Activity,
  Cpu,
  Gauge,
  History,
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
import { SnapshotsView } from "./components/SnapshotsView";

interface NavItem {
  id: NavTab;
  label: string;
  sliceTag?: string;
  icon: React.ComponentType<{ className?: string }>;
}

const NAV_ITEMS: NavItem[] = [
  { id: "overview", label: "OVERVIEW", icon: Activity },
  { id: "gaming", label: "GAMING & SCHEDULER", icon: Gauge },
  { id: "power", label: "POWER & USB/PCIE", icon: Zap },
  { id: "irq", label: "IRQ & AFFINITY", icon: Cpu },
  { id: "network", label: "NETWORK & SERVICES", icon: Network },
  { id: "gpu", label: "GPU & SECURITY", icon: Monitor },
  { id: "snapshots", label: "SNAPSHOTS & REVERT", icon: History },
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
        strokeOpacity="0.55"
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

  const handleScan = useCallback(async () => {
    setScanning(true);
    clearModuleStateCache();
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
    [showToast]
  );

  const handleGamingApplied = useCallback(
    (_result: ApplyGamingTweaksResult) => {
      void handleLoadSnapshots();
    },
    [handleLoadSnapshots]
  );

  const handlePowerApplied = useCallback(
    (_result: ApplyPowerTweaksResult) => {
      void handleLoadSnapshots();
    },
    [handleLoadSnapshots]
  );

  const handleIrqApplied = useCallback(
    (_result: ApplyIrqTweaksResult) => {
      void handleLoadSnapshots();
    },
    [handleLoadSnapshots]
  );

  const handleNetworkApplied = useCallback(
    (_result: ApplyNetworkServicesResult) => {
      void handleLoadSnapshots();
    },
    [handleLoadSnapshots]
  );

  const handleGpuSecurityApplied = useCallback(
    (_result: ApplyGpuSecurityResult) => {
      void handleLoadSnapshots();
    },
    [handleLoadSnapshots]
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
    <div className="mafius-canvas flex h-screen w-screen min-w-0 overflow-hidden border border-white/[0.08] text-zinc-100">
      {/* Left Sidebar (fixed 216px) — frameless brand header at top */}
      <aside className="flex w-[216px] shrink-0 flex-col justify-between overflow-hidden border-r border-white/[0.06] bg-[#08080e]/95 p-2.5">
        <div className="flex min-w-0 flex-col gap-2">
          {/* Draggable Brand Header */}
          <div
            data-tauri-drag-region
            className="flex shrink-0 select-none items-center gap-2.5 rounded-lg px-2 pb-2 pt-1.5"
          >
            <div
              data-tauri-drag-region
              className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg shadow-[0_0_16px_rgba(147,51,234,0.28)]"
            >
              <MafiusLogoMark />
            </div>
            <div
              data-tauri-drag-region
              className="flex min-w-0 items-baseline gap-1.5 whitespace-nowrap"
            >
              <span
                data-tauri-drag-region
                className="font-mono-tech text-[13px] font-bold tracking-[0.16em] text-white"
              >
                MAFIUS
              </span>
              <span
                data-tauri-drag-region
                className="rounded-md border border-purple-500/35 bg-purple-500/12 px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold text-purple-300 tabular-nums"
              >
                v1.0.1
              </span>
            </div>
          </div>

          <nav className="flex min-w-0 flex-col gap-1">
            <div className="px-2.5 pb-1 pt-0.5 text-[10px] font-semibold uppercase tracking-[0.14em] text-zinc-500">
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
                  className={`group flex min-w-0 cursor-pointer items-center justify-between rounded-lg border px-2.5 py-2 text-left text-[11px] font-semibold tracking-wider transition ${
                    isActive
                      ? "border-purple-500/45 bg-gradient-to-r from-purple-600/22 to-violet-600/10 text-white shadow-[0_0_18px_rgba(147,51,234,0.16)]"
                      : "border-transparent text-zinc-400 hover:border-white/[0.07] hover:bg-white/[0.03] hover:text-zinc-200"
                  }`}
                >
                  <span className="flex min-w-0 items-center gap-2.5">
                    <Icon
                      className={`h-3.5 w-3.5 shrink-0 ${
                        isActive
                          ? "text-purple-400"
                          : "text-zinc-500 group-hover:text-purple-300"
                      }`}
                    />
                    <span className="truncate">{item.label}</span>
                  </span>
                  {item.sliceTag ? (
                    <span className="shrink-0 rounded-md border border-white/[0.07] bg-[#050508] px-1 py-0.5 font-mono-tech text-[9px] text-zinc-500">
                      {item.sliceTag}
                    </span>
                  ) : item.id === "snapshots" ? (
                    <span className="shrink-0 rounded-md border border-purple-500/30 bg-purple-500/10 px-1.5 py-0.5 font-mono-tech text-[9px] text-purple-300 tabular-nums">
                      {snapshots.length}
                    </span>
                  ) : null}
                </button>
              );
            })}
          </nav>
        </div>

        {/* Sidebar footer: ultra-clean status row, utility buttons, minimal version line */}
        <div className="flex shrink-0 flex-col gap-2 border-t border-white/[0.06] pt-2.5">
          {/* Compact Admin + Anti-Cheat status row */}
          <div className="flex flex-wrap items-center gap-1 px-0.5">
            <Tooltip
              side="top"
              content={
                profile?.is_admin
                  ? "Running with elevated Windows Administrator token."
                  : "Running without Administrator elevation. Hardware scan is read-only; restore points and HKLM tweaks require elevation."
              }
            >
              <span
                className={`inline-flex shrink-0 items-center gap-1 rounded-md border px-1.5 py-0.5 font-mono-tech text-[9.5px] font-semibold uppercase tracking-wider whitespace-nowrap ${
                  profile?.is_admin
                    ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                    : "border-amber-500/35 bg-amber-500/10 text-amber-300"
                }`}
              >
                <span
                  className={`h-1.5 w-1.5 shrink-0 rounded-full ${
                    profile?.is_admin ? "bg-emerald-400" : "bg-amber-400"
                  }`}
                />
                {profile?.is_admin ? "ADMIN" : "USER"}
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
                <span className="inline-flex shrink-0 items-center rounded-md border border-white/[0.08] bg-white/[0.03] px-1.5 py-0.5 font-mono-tech text-[9.5px] font-semibold uppercase tracking-wider text-zinc-300 whitespace-nowrap transition hover:border-purple-500/40 hover:text-zinc-100">
                  {chipLabel(ac.id, ac.name)}
                </span>
              </Tooltip>
            ))}
          </div>

          {/* Sleek utility buttons: Restore Pt & Rescan */}
          <div className="grid grid-cols-2 gap-1.5">
            <Tooltip
              side="top"
              className="w-full"
              content="Invoke PowerShell Checkpoint-Computer to save a Windows System Restore Point"
            >
              <button
                type="button"
                onClick={handleCreateRestorePoint}
                disabled={creatingRestorePoint}
                className="inline-flex w-full cursor-pointer items-center justify-center gap-1 whitespace-nowrap rounded-lg border border-purple-500/35 bg-purple-600/18 px-2 py-1.5 text-[10px] font-semibold tracking-wide text-purple-100 transition hover:border-purple-400/55 hover:bg-purple-600/28 disabled:opacity-50"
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
                className="inline-flex w-full cursor-pointer items-center justify-center gap-1 whitespace-nowrap rounded-lg border border-white/[0.08] bg-[#0c0b14] px-2 py-1.5 text-[10px] font-semibold tracking-wide text-zinc-200 transition hover:border-purple-500/35 hover:bg-purple-500/10 disabled:opacity-50"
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

          {/* Minimal version footer */}
          <div className="flex items-center justify-between px-1 pt-0.5 font-mono-tech text-[10px] text-zinc-500 tabular-nums">
            <span>
              v1.0.1{profile ? ` · Win ${profile.windows.build_number}` : ""}
            </span>
            <span className="inline-flex items-center gap-1 text-emerald-400/90">
              <span className="h-1.5 w-1.5 rounded-full bg-emerald-400" />
              OK
            </span>
          </div>
        </div>
      </aside>

      {/* Right Column: Borderless drag strip + Main View Area */}
      <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden">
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
              className="flex h-7 w-8 cursor-pointer items-center justify-center rounded-md text-zinc-400 transition hover:bg-white/[0.07] hover:text-zinc-100"
            >
              <Minus className="h-3.5 w-3.5" />
            </button>
          </Tooltip>
          <Tooltip side="bottom" content={isMaximized ? "Restore" : "Maximize"}>
            <button
              type="button"
              onClick={() => void handleWindowToggleMaximize()}
              aria-label={isMaximized ? "Restore window" : "Maximize window"}
              className="flex h-7 w-8 cursor-pointer items-center justify-center rounded-md text-zinc-400 transition hover:bg-white/[0.07] hover:text-zinc-100"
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
              className="flex h-7 w-8 cursor-pointer items-center justify-center rounded-md text-zinc-400 transition hover:bg-rose-500/20 hover:text-rose-300"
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
              snapshotCount={snapshots.length}
              snapshotDir={snapshotDir}
              isNative={isNative}
              onNavigate={setActiveTab}
            />
          )}

          {activeTab === "gaming" && (
            <GamingSchedulerView
              isAdmin={profile?.is_admin ?? false}
              isNative={isNative}
              onApplied={handleGamingApplied}
              onNotify={showToast}
            />
          )}

          {activeTab === "power" && (
            <PowerUsbView
              isAdmin={profile?.is_admin ?? false}
              isNative={isNative}
              onApplied={handlePowerApplied}
              onNotify={showToast}
            />
          )}

          {activeTab === "irq" && (
            <IrqAffinityView
              isAdmin={profile?.is_admin ?? false}
              isNative={isNative}
              onApplied={handleIrqApplied}
              onNotify={showToast}
            />
          )}

          {activeTab === "network" && (
            <NetworkServicesView
              isAdmin={profile?.is_admin ?? false}
              isNative={isNative}
              onApplied={handleNetworkApplied}
              onNotify={showToast}
            />
          )}

          {activeTab === "gpu" && (
            <GpuSecurityView
              isAdmin={profile?.is_admin ?? false}
              isNative={isNative}
              onApplied={handleGpuSecurityApplied}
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
              className={`absolute bottom-4 right-4 z-40 flex max-w-md items-start gap-2.5 rounded-xl border px-3.5 py-2.5 text-[12px] shadow-2xl shadow-black/80 backdrop-blur-md ${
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
