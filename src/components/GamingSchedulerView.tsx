import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  AppWindow,
  CheckCircle2,
  Cpu,
  Gamepad2,
  Gauge,
  Info,
  Layers,
  Loader2,
  MonitorCog,
  MousePointer2,
  Network,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Sparkles,
  X,
  XCircle,
} from "lucide-react";
import type {
  ApplyGamingTweaksResult,
  GamingTweaksDesired,
  GamingTweaksState,
  PrioritySeparationDecoded,
  TweakDiffItem,
} from "../types";
import {
  applyGamingTweaks,
  getCachedGamingTweaksState,
  getGamingTweaksState,
  previewGamingTweaks,
} from "../lib/api";
import { Tooltip } from "./Tooltip";
import { RecSegmentedControl, OptimalBadge, StatusRecBadge } from "./TweakControls";

interface GamingSchedulerViewProps {
  isAdmin: boolean;
  isNative: boolean;
  onApplied: (result: ApplyGamingTweaksResult) => void;
  onNotify: (tone: "success" | "warning" | "error", message: string) => void;
}

interface GamingStagedState {
  game_mode_enabled: boolean;
  windowed_opt_enabled: boolean;
  game_dvr_off: boolean;
  network_throttling_disabled: boolean;
  system_responsiveness: number;
  win32_priority_separation: number;
  hags_enabled: boolean;
  mouse_accel_off: boolean;
  dwm_overlay_fix_enabled: boolean;
}

const RECOMMENDED_CORE: Omit<GamingStagedState, "dwm_overlay_fix_enabled"> = {
  game_mode_enabled: true,
  windowed_opt_enabled: true,
  game_dvr_off: true,
  network_throttling_disabled: true,
  system_responsiveness: 10,
  win32_priority_separation: 0x26,
  hags_enabled: true,
  mouse_accel_off: true,
};

const ALLOWED_PRIORITY_PRESETS = new Set([0x02, 0x26, 0x28, 0x2a]);

function stateToDesired(s: GamingTweaksState): GamingStagedState {
  return {
    game_mode_enabled: s.game_mode_enabled,
    windowed_opt_enabled: s.windowed_opt_enabled,
    game_dvr_off: s.game_dvr_off,
    network_throttling_disabled: s.network_throttling_disabled,
    system_responsiveness: s.system_responsiveness,
    win32_priority_separation: s.win32_priority_separation & 0x3f,
    hags_enabled: s.hags_enabled,
    mouse_accel_off: s.mouse_accel_off,
    dwm_overlay_fix_enabled: s.dwm_overlay_fix_enabled,
  };
}

function buildGamingPayload(
  live: GamingTweaksState,
  staged: GamingStagedState
): GamingTweaksDesired {
  return {
    game_mode_enabled: staged.game_mode_enabled,
    windowed_opt_enabled: staged.windowed_opt_enabled,
    game_dvr_off: staged.game_dvr_off,
    network_throttling_disabled: staged.network_throttling_disabled,
    system_responsiveness: staged.system_responsiveness,
    win32_priority_separation: staged.win32_priority_separation & 0x3f,
    hags_enabled: staged.hags_enabled,
    mouse_accel_off:
      staged.mouse_accel_off !== live.mouse_accel_off
        ? staged.mouse_accel_off
        : null,
    // Strictly Optional / Troubleshooting: only sent when explicitly toggled.
    dwm_overlay_fix_enabled:
      staged.dwm_overlay_fix_enabled !== live.dwm_overlay_fix_enabled
        ? staged.dwm_overlay_fix_enabled
        : null,
  };
}

function decodePriorityClient(raw: number): PrioritySeparationDecoded {
  const masked = raw & 0x3f;
  const interval_bits = (masked >> 4) & 0b11;
  const quantum_bits = (masked >> 2) & 0b11;
  const fg_separation_bits = masked & 0b11;

  const interval_label =
    interval_bits === 0b01
      ? "Long"
      : interval_bits === 0b10
      ? "Short"
      : "SKU Default";
  const quantum_label =
    quantum_bits === 0b01
      ? "Variable"
      : quantum_bits === 0b10
      ? "Fixed"
      : "SKU Default";
  const fg_separation_label =
    fg_separation_bits === 0
      ? "No Boost (1:1)"
      : fg_separation_bits === 1
      ? "Moderate (2:1)"
      : "Max FG Sep (3:1)";

  const labels: Record<number, string> = {
    0x02: "Windows Default",
    0x26: "Programs",
    0x28: "Low-Variance",
    0x2a: "X3D Competitive",
    0x16: "Long Variable",
    0x18: "Background Services",
  };

  return {
    raw,
    masked_6bit: masked,
    hex: `0x${raw.toString(16).toUpperCase().padStart(2, "0")}`,
    binary_6bit: masked.toString(2).padStart(6, "0"),
    interval_bits,
    interval_label,
    quantum_bits,
    quantum_label,
    fg_separation_bits,
    fg_separation_label,
    preset_label: labels[masked] ?? "Custom Bitmask",
  };
}

interface SegmentedToggleProps {
  isOn: boolean;
  onChange: (nextIsOn: boolean) => void;
  ariaLabel: string;
  recommended?: "on" | "off";
  onLabel?: string;
  offLabel?: string;
}

function SegmentedToggle({
  isOn,
  onChange,
  ariaLabel,
  recommended,
  onLabel = "ON",
  offLabel = "OFF",
}: SegmentedToggleProps) {
  return (
    <RecSegmentedControl
      value={isOn}
      ariaLabel={ariaLabel}
      onChange={onChange}
      options={[
        { value: false, label: offLabel, recommended: recommended === "off" },
        { value: true, label: onLabel, recommended: recommended === "on" },
      ]}
    />
  );
}

export function GamingSchedulerView({
  isAdmin,
  isNative,
  onApplied,
  onNotify,
}: GamingSchedulerViewProps) {
  const initialCached = useMemo(() => getCachedGamingTweaksState(), []);
  const [liveState, setLiveState] = useState<GamingTweaksState | null>(
    () => initialCached
  );
  const [staged, setStaged] = useState<GamingStagedState | null>(() =>
    initialCached ? stateToDesired(initialCached) : null
  );
  const [loading, setLoading] = useState(() => !initialCached);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [applying, setApplying] = useState(false);

  const [modalOpen, setModalOpen] = useState(false);
  const [diffs, setDiffs] = useState<TweakDiffItem[]>([]);
  const [applyResult, setApplyResult] =
    useState<ApplyGamingTweaksResult | null>(null);
  const [lastSnapshotBanner, setLastSnapshotBanner] = useState<{
    id: string;
    reboot: boolean;
    verified: boolean;
  } | null>(null);

  const loadState = useCallback(async (forceRefresh = false) => {
    setLoading(true);
    try {
      const s = await getGamingTweaksState(forceRefresh);
      setLiveState(s);
      setStaged(stateToDesired(s));
    } catch (err) {
      onNotify(
        "error",
        err instanceof Error ? err.message : "Failed to read gaming tweaks state"
      );
    } finally {
      setLoading(false);
    }
  }, [onNotify]);

  useEffect(() => {
    if (!initialCached) {
      void loadState(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const stagedDiffCount = useMemo(() => {
    if (!liveState || !staged) return 0;
    let count = 0;
    if (staged.game_mode_enabled !== liveState.game_mode_enabled) count++;
    if (staged.windowed_opt_enabled !== liveState.windowed_opt_enabled) count++;
    if (staged.game_dvr_off !== liveState.game_dvr_off) count++;
    if (
      staged.network_throttling_disabled !==
      liveState.network_throttling_disabled
    )
      count++;
    if (staged.system_responsiveness !== liveState.system_responsiveness)
      count++;
    if (
      (staged.win32_priority_separation & 0x3f) !==
      (liveState.win32_priority_separation & 0x3f)
    )
      count++;
    if (staged.hags_enabled !== liveState.hags_enabled) count++;
    if (staged.mouse_accel_off !== liveState.mouse_accel_off) count++;
    if (staged.dwm_overlay_fix_enabled !== liveState.dwm_overlay_fix_enabled)
      count++;
    return count;
  }, [liveState, staged]);

  const isDirty = (key: keyof GamingStagedState): boolean => {
    if (!liveState || !staged) return false;
    if (key === "win32_priority_separation") {
      return (
        (staged.win32_priority_separation & 0x3f) !==
        (liveState.win32_priority_separation & 0x3f)
      );
    }
    return staged[key] !== liveState[key];
  };

  const activeDecoded = useMemo(() => {
    if (!staged) return liveState?.win32_priority_decoded ?? null;
    return decodePriorityClient(staged.win32_priority_separation);
  }, [staged, liveState]);

  const visiblePresets = useMemo(() => {
    if (!liveState) return [];
    return liveState.presets.filter((p) =>
      ALLOWED_PRIORITY_PRESETS.has(p.value & 0x3f)
    );
  }, [liveState]);

  const handleOpenPreview = useCallback(async () => {
    if (!liveState || !staged) return;
    setPreviewLoading(true);
    setApplyResult(null);
    try {
      const items = await previewGamingTweaks(
        buildGamingPayload(liveState, staged)
      );
      setDiffs(items);
      setModalOpen(true);
    } catch (err) {
      onNotify(
        "error",
        err instanceof Error ? err.message : "Failed to compute dry-run diff"
      );
    } finally {
      setPreviewLoading(false);
    }
  }, [liveState, staged, onNotify]);

  const handleConfirmApply = useCallback(async () => {
    if (!liveState || !staged) return;
    setApplying(true);
    try {
      const stamp = new Date().toISOString().slice(11, 19);
      const result = await applyGamingTweaks(
        buildGamingPayload(liveState, staged),
        `Gaming & Scheduler (${stamp} UTC)`
      );
      setApplyResult(result);
      setLiveState(result.updated_state);
      setStaged(stateToDesired(result.updated_state));
      if (result.snapshot_id) {
        setLastSnapshotBanner({
          id: result.snapshot_id,
          reboot: result.reboot_required,
          verified: result.all_verified,
        });
      }
      onApplied(result);
      if (result.all_verified) {
        onNotify(
          result.reboot_required ? "warning" : "success",
          result.reboot_required
            ? `Applied & verified (${result.results.length} keys). Sign-out/reboot required for pending display or HAGS changes.`
            : `Applied & verified ${result.results.length} registry value(s).`
        );
      } else {
        onNotify(
          "error",
          "One or more registry writes failed read-after-write verification."
        );
      }
    } catch (err) {
      onNotify(
        "error",
        err instanceof Error ? err.message : "Failed to apply gaming tweaks"
      );
    } finally {
      setApplying(false);
    }
  }, [liveState, staged, onApplied, onNotify]);

  const hklmWillWrite = useMemo(
    () => diffs.some((d) => d.hive === "HKLM"),
    [diffs]
  );

  const statusBadge = (
    raw: number | string | null | undefined,
    isOptimal: boolean,
    liveLabel: string,
    recLabel: string,
    warnWhenSuboptimal = false
  ) =>
    isOptimal ? (
      <OptimalBadge />
    ) : (
      <StatusRecBadge
        isOptimal={false}
        notSet={raw === null || raw === undefined}
        liveLabel={liveLabel}
        recLabel={recLabel}
        warnWhenSuboptimal={warnWhenSuboptimal}
      />
    );

  if (loading && !liveState) {
    return (
      <div className="flex h-full min-h-0 min-w-0 w-full items-center justify-center gap-2 text-[12px] text-zinc-400">
        <Loader2 className="h-4 w-4 animate-spin text-purple-400" />
        Reading live gaming, MMCSS, scheduler, and HAGS registry keys...
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col gap-3 overflow-hidden">
      {/* Header strip */}
      <div className="mafius-header flex shrink-0 min-w-0 items-center justify-between gap-3 pb-2.5">
        <div className="min-w-0">
          <h1 className="truncate text-[15px] font-semibold tracking-[-0.011em] text-zinc-100">
            Gaming Stack, MMCSS &amp; Scheduler
          </h1>
          <p className="mafius-desc mt-0.5 truncate">
            Transactional registry engine with dry-run diff preview, automatic JSON snapshots, and read-after-write verification.
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          {lastSnapshotBanner && (
            <Tooltip
              side="bottom"
              content={`Latest verified snapshot: ${lastSnapshotBanner.id}`}
            >
              <span
                className={`inline-flex items-center gap-1.5 rounded-lg border px-2 py-1 font-mono-tech text-[10px] font-semibold ${
                  lastSnapshotBanner.verified
                    ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                    : "border-rose-500/35 bg-rose-500/10 text-rose-300"
                }`}
              >
                <CheckCircle2 className="h-3 w-3 shrink-0" />
                <span className="max-w-[140px] truncate">
                  {lastSnapshotBanner.id}
                </span>
              </span>
            </Tooltip>
          )}
          <Tooltip
            side="bottom"
            content="Re-read live HKCU and HKLM registry values from the OS"
          >
            <button
              type="button"
              onClick={() => void loadState(true)}
              disabled={loading}
              className="mafius-btn shrink-0"
            >
              <RefreshCw
                className={`h-3 w-3 ${loading ? "animate-spin" : ""}`}
              />
              Read live
            </button>
          </Tooltip>
        </div>
      </div>

      {/* Main 2-column zero-scroll workspace */}
      {liveState && staged && (
        <div className="grid min-h-0 min-w-0 flex-1 grid-cols-2 gap-3 overflow-hidden">
          {/* LEFT COLUMN: OS Gaming Stack, GPU Scheduling & Mouse Input */}
          <div className="flex min-h-0 min-w-0 flex-col gap-2 overflow-hidden">
            <div className="flex shrink-0 items-center justify-between px-0.5">
              <div className="flex items-center gap-1.5">
                <span className="mafius-icon-well"><Gamepad2 className="h-3.5 w-3.5 text-purple-300" /></span>
                <span className="text-[12px] font-semibold text-zinc-300">
                  OS Gaming Stack, GPU &amp; Input
                </span>
              </div>
            </div>

            {/* Card 1: Windows Game Mode */}
            <div
              className={`flex min-h-0 min-w-0 flex-1 flex-col justify-between mafius-card px-3 py-1.5 ${
                isDirty("game_mode_enabled")
                  ? "border-purple-500/60"
                  : ""
              }`}
            >
              <div className="mafius-tweak-row">
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="mafius-title">
                      Windows Game Mode
                    </span>
                    {statusBadge(
                      liveState.game_mode_raw,
                      liveState.game_mode_enabled,
                      liveState.game_mode_enabled ? "ON" : "OFF",
                      "ON"
                    )}
                    {isDirty("game_mode_enabled") && (
                      <span className="text-[10px] font-semibold text-purple-300">
                        STAGED
                      </span>
                    )}
                  </div>
                  <p className="mafius-desc mt-0.5">
                    Prioritizes game processes and blocks background Windows Update driver installs during play.
                  </p>
                </div>
                <SegmentedToggle
                  isOn={staged.game_mode_enabled}
                  onChange={(nextOn) =>
                    setStaged((prev) =>
                      prev ? { ...prev, game_mode_enabled: nextOn } : prev
                    )
                  }
                  recommended="on"
                  ariaLabel="Windows Game Mode"
                />
              </div>
              <div className="mt-1 flex items-center gap-2 text-[10.5px] text-zinc-500">
                <Tooltip
                  side="top"
                  content={
                    <span className="font-mono-tech text-[10px]">
                      HKCU\Software\Microsoft\GameBar::AutoGameModeEnabled
                    </span>
                  }
                  className="min-w-0"
                >
                  <span className="inline-flex items-center gap-1 truncate font-medium text-zinc-400 hover:text-zinc-200">
                    Settings → Gaming → Game Mode
                    <Info className="h-3 w-3 shrink-0 text-purple-400/70" />
                  </span>
                </Tooltip>
              </div>
            </div>

            {/* Card 2: Optimizations for Windowed Games */}
            <div
              className={`flex min-h-0 min-w-0 flex-1 flex-col justify-between mafius-card px-3 py-1.5 ${
                isDirty("windowed_opt_enabled")
                  ? "border-purple-500/60"
                  : ""
              }`}
            >
              <div className="mafius-tweak-row">
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="mafius-title">
                      Optimizations for Windowed Games
                    </span>
                    {statusBadge(
                      liveState.windowed_opt_raw_flag,
                      liveState.windowed_opt_enabled,
                      liveState.windowed_opt_enabled ? "ON" : "OFF",
                      "ON"
                    )}
                    {isDirty("windowed_opt_enabled") && (
                      <span className="text-[10px] font-semibold text-purple-300">
                        STAGED
                      </span>
                    )}
                  </div>
                  <p className="mafius-desc mt-0.5">
                    Lowers input/display lag for DX10/11 games in Borderless Windowed mode while keeping fast Alt+Tab. DX12 uses this natively.
                  </p>
                </div>
                <SegmentedToggle
                  isOn={staged.windowed_opt_enabled}
                  onChange={(nextOn) =>
                    setStaged((prev) =>
                      prev ? { ...prev, windowed_opt_enabled: nextOn } : prev
                    )
                  }
                  recommended="on"
                  ariaLabel="Optimizations for Windowed Games"
                />
              </div>
              <div className="mt-1 flex items-center gap-2 text-[10.5px] text-zinc-500">
                <Tooltip
                  side="top"
                  content={
                    <span className="font-mono-tech text-[10px]">
                      DirectXUserGlobalSettings::SwapEffectUpgradeEnable=
                      {staged.windowed_opt_enabled ? "1" : "0"}
                      {liveState.dx_global_settings_raw
                        ? ` (live: ${liveState.dx_global_settings_raw})`
                        : " (currently not present)"}
                    </span>
                  }
                  className="min-w-0"
                >
                  <span className="inline-flex items-center gap-1 truncate font-medium text-zinc-400 hover:text-zinc-200">
                    Display → Graphics → Windowed games
                    <Info className="h-3 w-3 shrink-0 text-purple-400/70" />
                  </span>
                </Tooltip>
              </div>
            </div>

            {/* Card 3: Game Bar DVR & Background Capture */}
            <div
              className={`flex min-h-0 min-w-0 flex-1 flex-col justify-between mafius-card px-3 py-1.5 ${
                isDirty("game_dvr_off")
                  ? "border-purple-500/60"
                  : ""
              }`}
            >
              <div className="mafius-tweak-row">
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="mafius-title">
                      Game Bar DVR &amp; Background Capture
                    </span>
                    {statusBadge(
                      0,
                      liveState.game_dvr_off,
                      liveState.game_dvr_off ? "OFF" : "ON",
                      "OFF",
                      !liveState.game_dvr_off
                    )}
                    {isDirty("game_dvr_off") && (
                      <span className="text-[10px] font-semibold text-purple-300">
                        STAGED
                      </span>
                    )}
                  </div>
                  <p className="mafius-desc mt-0.5">
                    Controls Windows Game Bar recording and background capture across GameDVR_Enabled, AppCaptureEnabled, and AllowGameDVR.
                  </p>
                </div>
                <SegmentedToggle
                  isOn={!staged.game_dvr_off}
                  onChange={(nextOn) =>
                    setStaged((prev) =>
                      prev ? { ...prev, game_dvr_off: !nextOn } : prev
                    )
                  }
                  recommended="off"
                  ariaLabel="Game Bar DVR and Background Capture"
                />
              </div>
              <div className="mt-1 flex items-center gap-2 text-[10.5px] text-zinc-500">
                <Tooltip
                  side="top"
                  content={
                    <span className="font-mono-tech text-[10px]">
                      GameDVR_Enabled:{liveState.game_dvr_enabled_raw ?? "—"} · AppCaptureEnabled:{liveState.app_capture_enabled_raw ?? "—"} · AllowGameDVR:{liveState.allow_game_dvr_raw ?? "—"}
                    </span>
                  }
                  className="min-w-0"
                >
                  <span className="inline-flex items-center gap-1 truncate font-medium text-zinc-400 hover:text-zinc-200">
                    Settings → Gaming → Captures &amp; Policy
                    <Info className="h-3 w-3 shrink-0 text-purple-400/70" />
                  </span>
                </Tooltip>
              </div>
            </div>

            {/* Card 4: HAGS (Hardware GPU Scheduling) */}
            <div
              className={`flex min-h-0 min-w-0 flex-1 flex-col justify-between mafius-card px-3 py-1.5 ${
                isDirty("hags_enabled")
                  ? "border-purple-500/60"
                  : ""
              }`}
            >
              <div className="mafius-tweak-row">
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="mafius-title">
                      HAGS (Hardware GPU Scheduling)
                    </span>
                    {statusBadge(
                      liveState.hags_raw,
                      liveState.hags_enabled,
                      liveState.hags_enabled ? "ON" : "OFF",
                      "ON"
                    )}
                    <Tooltip
                      side="top"
                      content="Hardware-Accelerated GPU Scheduling (HwSchMode=2). Recommended ON for modern NVIDIA GPUs and required for DLSS Frame Gen on RTX 40/50. Changes take effect after reboot."
                    >
                      <span className="inline-flex items-center gap-1 text-[10.5px] font-medium text-amber-300/90">
                        <AlertTriangle className="h-2.5 w-2.5" />
                        REBOOT
                      </span>
                    </Tooltip>
                    {isDirty("hags_enabled") && (
                      <span className="text-[10px] font-semibold text-purple-300">
                        STAGED
                      </span>
                    )}
                  </div>
                  <p className="mafius-desc mt-0.5">
                    Offloads GPU scheduling to the dedicated processor. Required for DLSS Frame Gen on RTX 40/50.
                  </p>
                </div>
                <SegmentedToggle
                  isOn={staged.hags_enabled}
                  onChange={(nextOn) =>
                    setStaged((prev) =>
                      prev ? { ...prev, hags_enabled: nextOn } : prev
                    )
                  }
                  recommended="on"
                  ariaLabel="HAGS (Hardware GPU Scheduling)"
                />
              </div>
              <div className="mt-1 flex items-center gap-2 text-[10.5px] text-zinc-500">
                <Tooltip
                  side="top"
                  content={
                    <span className="font-mono-tech text-[10px]">
                      HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers::HwSchMode
                    </span>
                  }
                  className="min-w-0"
                >
                  <span className="inline-flex items-center gap-1 truncate font-medium text-zinc-400 hover:text-zinc-200">
                    <MonitorCog className="h-3 w-3 shrink-0 text-purple-400/70" />
                    Display → Graphics → GPU scheduling
                    <Info className="h-3 w-3 shrink-0 text-purple-400/70" />
                  </span>
                </Tooltip>
              </div>
            </div>

            {/* Card 5: Enhance Pointer Precision (Mouse Acceleration) */}
            <div
              className={`flex min-h-0 min-w-0 flex-1 flex-col justify-between mafius-card px-3 py-1.5 ${
                isDirty("mouse_accel_off") ? "border-purple-500/60" : ""
              }`}
            >
              <div className="mafius-tweak-row">
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <MousePointer2 className="h-3.5 w-3.5 shrink-0 text-purple-400" />
                    <span className="mafius-title">
                      Enhance Pointer Precision
                    </span>
                    {statusBadge(
                      liveState.mouse_speed_raw,
                      liveState.mouse_accel_off,
                      liveState.mouse_accel_off ? "OFF" : "ON",
                      "OFF",
                      !liveState.mouse_accel_off
                    )}
                    {isDirty("mouse_accel_off") && (
                      <span className="text-[10px] font-semibold text-purple-300">
                        STAGED
                      </span>
                    )}
                  </div>
                  <p className="mafius-desc mt-0.5">
                    Disables Windows mouse acceleration for 1:1 raw cursor scaling. Takes effect immediately via SPI_SETMOUSE.
                  </p>
                </div>
                <SegmentedToggle
                  isOn={!staged.mouse_accel_off}
                  onChange={(nextOn) =>
                    setStaged((prev) =>
                      prev ? { ...prev, mouse_accel_off: !nextOn } : prev
                    )
                  }
                  recommended="off"
                  ariaLabel="Enhance Pointer Precision (Mouse Acceleration)"
                />
              </div>
              <div className="mt-1 flex items-center gap-2 text-[10.5px] text-zinc-500">
                <Tooltip
                  side="top"
                  content={
                    <span className="font-mono-tech text-[10px]">
                      HKCU\Control Panel\Mouse (REG_SZ): Speed=
                      {liveState.mouse_speed_raw ?? "—"} · T1=
                      {liveState.mouse_threshold1_raw ?? "—"} · T2=
                      {liveState.mouse_threshold2_raw ?? "—"} (OFF = &quot;0&quot;,&quot;0&quot;,&quot;0&quot;)
                    </span>
                  }
                  className="min-w-0"
                >
                  <span className="inline-flex items-center gap-1 truncate font-medium text-zinc-400 hover:text-zinc-200">
                    Mouse → Pointer options · Instant apply
                    <Info className="h-3 w-3 shrink-0 text-purple-400/70" />
                  </span>
                </Tooltip>
              </div>
            </div>
          </div>

          {/* RIGHT COLUMN: MMCSS, Scheduler & DWM */}
          <div className="flex min-h-0 min-w-0 flex-col gap-2 overflow-hidden">
            <div className="flex shrink-0 items-center justify-between px-0.5">
              <div className="flex items-center gap-1.5">
                <span className="mafius-icon-well"><Cpu className="h-3.5 w-3.5 text-purple-300" /></span>
                <span className="text-[12px] font-semibold text-zinc-300">
                  MMCSS &amp; Windows Scheduler
                </span>
              </div>
              <span className="font-mono-tech text-[10px] text-zinc-500">
                HKLM
              </span>
            </div>

            {/* Card 5: MMCSS Network Throttling */}
            <div
              className={`shrink-0 mafius-card px-3 py-2 ${
                isDirty("network_throttling_disabled")
                  ? "border-purple-500/60"
                  : ""
              }`}
            >
              <div className="flex items-start justify-between gap-3">
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <Network className="h-3.5 w-3.5 shrink-0 text-purple-400" />
                    <span className="mafius-title">
                      MMCSS Network Throttling
                    </span>
                    <Tooltip
                      side="top"
                      content={
                        <span className="font-mono-tech text-[10px]">
                          NetworkThrottlingIndex:{" "}
                          {liveState.network_throttling_disabled
                            ? "0xFFFFFFFF (throttling off)"
                            : `${liveState.network_throttling_raw ?? 10} packets/ms`}
                        </span>
                      }
                    >
                      <span>
                        {statusBadge(
                          liveState.network_throttling_raw,
                          liveState.network_throttling_disabled,
                          liveState.network_throttling_disabled
                            ? "OFF"
                            : `ON (${liveState.network_throttling_raw ?? 10})`,
                          "OFF",
                          !liveState.network_throttling_disabled
                        )}
                      </span>
                    </Tooltip>
                    {isDirty("network_throttling_disabled") && (
                      <span className="text-[10px] font-semibold text-purple-300">
                        STAGED
                      </span>
                    )}
                  </div>
                  <p className="mafius-desc mt-0.5">
                    Removes Windows&apos; default 10-packet/ms cap on background network traffic during audio/multimedia playback.
                  </p>
                </div>
                <SegmentedToggle
                  isOn={!staged.network_throttling_disabled}
                  onChange={(nextOn) =>
                    setStaged((prev) =>
                      prev
                        ? { ...prev, network_throttling_disabled: !nextOn }
                        : prev
                    )
                  }
                  recommended="off"
                  ariaLabel="MMCSS Network Throttling"
                />
              </div>
            </div>

            {/* Card 6: SystemResponsiveness */}
            <div
              className={`shrink-0 mafius-card px-3 py-2 ${
                isDirty("system_responsiveness")
                  ? "border-purple-500/60"
                  : ""
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <div className="flex min-w-0 items-center gap-1.5">
                  <Gauge className="h-3.5 w-3.5 shrink-0 text-purple-400" />
                  <span className="truncate mafius-title">
                    SystemResponsiveness
                  </span>
                  <Tooltip
                    side="top"
                    content="Windows MMCSS enforces a hard minimum of 10%. Setting 0% is placebo and gets silently clamped back to 20% by the kernel scheduler. Recommended: 10%."
                  >
                    <Info className="h-3.5 w-3.5 shrink-0 text-purple-400/80 hover:text-purple-300" />
                  </Tooltip>
                </div>
                <div className="flex shrink-0 items-center gap-1.5">
                  {statusBadge(
                    liveState.system_responsiveness_raw,
                    liveState.system_responsiveness === 10,
                    `${liveState.system_responsiveness}%`,
                    "10%"
                  )}
                  {isDirty("system_responsiveness") && (
                    <span className="text-[10px] font-semibold text-purple-300">
                      STAGED
                    </span>
                  )}
                </div>
              </div>

              <div className="mt-2">
                <RecSegmentedControl
                  value={staged.system_responsiveness === 10 ? 10 : 20}
                  ariaLabel="SystemResponsiveness"
                  fullWidth
                  onChange={(next) =>
                    setStaged((prev) =>
                      prev ? { ...prev, system_responsiveness: next } : prev
                    )
                  }
                  options={[
                    {
                      value: 10,
                      label: "10%",
                      recommended: true,
                      tooltip: "10% — Recommended minimum valid MMCSS reservation",
                    },
                    {
                      value: 20,
                      label: "20%",
                      tooltip: "20% — Windows 11 Default",
                    },
                  ]}
                />
              </div>
              <div className="mt-1.5 flex items-center justify-between text-[10px] text-zinc-500">
                <span>
                  CPU reserved for background tasks
                </span>
                <span className="font-mono-tech">
                  0% silently resets to 20%
                </span>
              </div>
            </div>

            {/* Card 7: Win32PrioritySeparation */}
            <div
              className={`flex min-h-0 min-w-0 flex-1 flex-col justify-between overflow-hidden mafius-card px-3 py-2 ${
                isDirty("win32_priority_separation")
                  ? "border-purple-500/60"
                  : ""
              }`}
            >
              <div className="flex shrink-0 items-center justify-between gap-2">
                <div className="flex min-w-0 items-center gap-1.5">
                  <Layers className="h-3.5 w-3.5 shrink-0 text-purple-400" />
                  <span className="truncate mafius-title">
                    Win32PrioritySeparation
                  </span>
                </div>
                <div className="flex shrink-0 items-center gap-1.5">
                  {statusBadge(
                    liveState.win32_priority_separation_raw,
                    liveState.win32_priority_separation === 0x26 ||
                      liveState.win32_priority_separation === 0x2a,
                    liveState.win32_priority_decoded.hex,
                    "0x26"
                  )}
                </div>
              </div>

              {/* 4-preset 2x2 grid */}
              <div className="mt-1.5 grid min-h-0 flex-1 grid-cols-2 grid-rows-2 gap-1.5">
                {visiblePresets.map((p) => {
                  const selected =
                    (staged.win32_priority_separation & 0x3f) === p.value;
                  const isLive =
                    (liveState.win32_priority_separation & 0x3f) === p.value;
                  return (
                    <Tooltip
                      key={p.value}
                      side="top"
                      content={p.summary}
                      className="flex h-full w-full"
                    >
                      <button
                        type="button"
                        onClick={() =>
                          setStaged((prev) =>
                            prev
                              ? { ...prev, win32_priority_separation: p.value }
                              : prev
                          )
                        }
                        className={`flex h-full w-full flex-col justify-between rounded-lg border px-2.5 py-1.5 text-left transition ${
                          selected
                            ? "border-purple-400/75 bg-purple-600/20 shadow-[0_0_14px_rgba(147,51,234,0.22)]"
                            : "border-white/[0.07] bg-white/[0.02] hover:border-purple-500/40 hover:bg-purple-500/[0.06]"
                        }`}
                      >
                        <div className="flex w-full items-center justify-between gap-1">
                          <span
                            className={`font-mono-tech text-[12px] font-bold ${
                              selected ? "text-purple-200" : "text-zinc-200"
                            }`}
                          >
                            {p.hex}
                          </span>
                          <span className="flex items-center gap-1 font-mono-tech text-[9px] text-zinc-500 tabular-nums">
                            {isLive && (
                              <span className="h-1.5 w-1.5 rounded-full bg-emerald-400" />
                            )}
                            dec {p.value}
                          </span>
                        </div>
                        <div className="truncate text-[11px] font-medium text-zinc-300">
                          {p.title}
                        </div>
                      </button>
                    </Tooltip>
                  );
                })}
              </div>

              {/* Decoded bitmask chips */}
              {activeDecoded && (
                <div className="mt-1.5 grid shrink-0 grid-cols-6 gap-1 border-t border-white/[0.06] pt-1.5 font-mono-tech text-[10px]">
                  <div className="px-1 text-center">
                    <div className="text-[8px] uppercase text-zinc-500">Hex</div>
                    <div className="font-semibold text-purple-300">
                      {activeDecoded.hex}
                    </div>
                  </div>
                  <div className="px-1 text-center">
                    <div className="text-[8px] uppercase text-zinc-500">Dec</div>
                    <div className="font-semibold text-zinc-200 tabular-nums">
                      {activeDecoded.raw}
                    </div>
                  </div>
                  <div className="px-1 text-center">
                    <div className="text-[8px] uppercase text-zinc-500">Bin</div>
                    <div className="font-semibold text-violet-300 tabular-nums">
                      {activeDecoded.binary_6bit}
                    </div>
                  </div>
                  <div className="px-1 text-center">
                    <div className="text-[8px] uppercase text-zinc-500">Intv</div>
                    <div className="truncate font-semibold text-zinc-200">
                      {activeDecoded.interval_label === "SKU Default"
                        ? "SKU"
                        : activeDecoded.interval_label}
                    </div>
                  </div>
                  <div className="px-1 text-center">
                    <div className="text-[8px] uppercase text-zinc-500">Qntm</div>
                    <div className="truncate font-semibold text-zinc-200">
                      {activeDecoded.quantum_label === "SKU Default"
                        ? "SKU"
                        : activeDecoded.quantum_label}
                    </div>
                  </div>
                  <div className="px-1 text-center">
                    <div className="text-[8px] uppercase text-zinc-500">FG</div>
                    <div className="font-semibold text-zinc-200">
                      {activeDecoded.fg_separation_bits === 0
                        ? "1:1"
                        : activeDecoded.fg_separation_bits === 1
                        ? "2:1"
                        : "3:1"}
                    </div>
                  </div>
                </div>
              )}
            </div>

            {/* Card 8: Win11 24H2/25H2 DWM Alt-Tab Hitching Fix (Optional / Troubleshooting) */}
            <div
              className={`shrink-0 mafius-card px-3 py-2 ${
                isDirty("dwm_overlay_fix_enabled")
                  ? "border-purple-500/60"
                  : ""
              }`}
            >
              <div className="flex items-start justify-between gap-3">
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <AppWindow className="h-3.5 w-3.5 shrink-0 text-amber-400" />
                    <span className="mafius-title">
                      Win11 DWM Alt-Tab Fix
                    </span>
                    <Tooltip
                      side="top"
                      content="Does NOT disable MPO — keeps MPO / Independent Flip ON. Setting OverlayMinFPS = 0 stops Windows 11 24H2/25H2 from demoting low-FPS apps (Discord, Chrome, VS Code) out of overlay mode on Alt-Tab, with zero in-game FPS/latency impact. Absent = Windows default. Requires sign-out or reboot; dwm.exe is never restarted automatically."
                    >
                      <span className="inline-flex shrink-0 items-center rounded-[5px] bg-amber-400/10 px-1.5 py-0.5 text-[10px] font-medium text-amber-300">
                        Optional · Troubleshooting
                      </span>
                    </Tooltip>
                    {isDirty("dwm_overlay_fix_enabled") && (
                      <span className="text-[10px] font-semibold text-purple-300">
                        STAGED
                      </span>
                    )}
                  </div>
                  <p className="mafius-desc mt-0.5">
                    Keeps MPO ON. Stops Windows from demoting low-FPS apps (Discord, Chrome, VS Code) out of overlay mode on Alt-Tab — zero in-game FPS/latency impact.
                  </p>
                </div>
                <RecSegmentedControl
                  value={staged.dwm_overlay_fix_enabled}
                  ariaLabel="Win11 DWM Alt-Tab Fix (OverlayMinFPS)"
                  onChange={(nextOn) =>
                    setStaged((prev) =>
                      prev ? { ...prev, dwm_overlay_fix_enabled: nextOn } : prev
                    )
                  }
                  options={[
                    {
                      value: false,
                      label: "OFF",
                      tooltip: "Windows default (deletes OverlayMinFPS)",
                    },
                    {
                      value: true,
                      label: "ON",
                      warning: true,
                      tooltip: "Keeps MPO ON; sets OverlayMinFPS = 0 (sign-out/reboot required)",
                    },
                  ]}
                />
              </div>
              <div className="mt-1 flex items-center justify-between gap-2 text-[10px] text-zinc-500">
                <Tooltip
                  side="top"
                  content={
                    <span className="font-mono-tech text-[10px]">
                      HKLM\SOFTWARE\Microsoft\Windows\Dwm::OverlayMinFPS (live:{" "}
                      {liveState.overlay_min_fps_raw ?? "absent"})
                    </span>
                  }
                >
                  <span className="inline-flex items-center gap-1 text-zinc-400 hover:text-zinc-200">
                    Never staged by Load recommended
                    <Info className="h-3 w-3 shrink-0 text-amber-400/75" />
                  </span>
                </Tooltip>
                <span className="inline-flex shrink-0 items-center gap-1 font-medium text-amber-300/90">
                  <AlertTriangle className="h-2.5 w-2.5" />
                  SIGN-OUT / REBOOT
                </span>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Bottom Action & Dry-Run Diff Bar */}
      <footer className="mafius-dock min-w-0">
        <div className="flex min-w-0 items-center gap-2">
          <Tooltip
            side="top"
            content="Stages Game Mode, Windowed Opts, DVR Off, MMCSS, 0x26, HAGS, and Mouse Accel OFF. Leaves Optional DWM OverlayMinFPS untouched."
          >
            <button
              type="button"
              onClick={() =>
                setStaged((prev) => ({
                  ...RECOMMENDED_CORE,
                  dwm_overlay_fix_enabled:
                    prev?.dwm_overlay_fix_enabled ??
                    liveState?.dwm_overlay_fix_enabled ??
                    false,
                }))
              }
              className="mafius-btn shrink-0"
            >
              <Sparkles className="h-3.5 w-3.5 text-purple-300" />
              Load recommended
            </button>
          </Tooltip>
          <button
            type="button"
            onClick={() => liveState && setStaged(stateToDesired(liveState))}
            disabled={stagedDiffCount === 0}
            className="mafius-btn mafius-btn-ghost shrink-0"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            Reset staged
          </button>
          <span className="hidden truncate pl-1 text-[11px] text-zinc-400 xl:inline">
            {stagedDiffCount === 0
              ? "All staged values match live registry state."
              : `${stagedDiffCount} setting${stagedDiffCount === 1 ? "" : "s"} staged — zero writes until confirmed.`}
          </span>
        </div>

        <button
          type="button"
          onClick={handleOpenPreview}
          disabled={previewLoading || stagedDiffCount === 0}
          className="mafius-btn mafius-btn-primary shrink-0"
        >
          {previewLoading ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          ) : (
            <ShieldCheck className="h-3.5 w-3.5" />
          )}
          Preview &amp; apply ({stagedDiffCount}{" "}
          {stagedDiffCount === 1 ? "change" : "changes"})
        </button>
      </footer>

      {/* Dry-Run Diff Modal */}
      {modalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-label="Dry-Run Registry Diff Preview"
        >
          <div className="flex max-h-[82vh] w-full max-w-3xl flex-col overflow-hidden rounded-2xl border border-purple-500/35 bg-[#0c0b14] shadow-[0_0_60px_rgba(147,51,234,0.2)]">
            <div className="flex shrink-0 items-center justify-between border-b border-white/[0.08] bg-[#08080e] px-5 py-3.5">
              <div>
                <h2 className="text-[14px] font-semibold text-zinc-100">
                  {applyResult
                    ? "Verification Report"
                    : "Dry-Run Registry Diff Preview"}
                </h2>
                <p className="mt-0.5 text-[11px] text-zinc-400">
                  {applyResult
                    ? applyResult.snapshot_id
                      ? `Snapshot saved: ${applyResult.snapshot_id}`
                      : "No registry modifications were required."
                    : `Review exact hive, path, and value transitions before snapshot capture (${diffs.length} key${diffs.length === 1 ? "" : "s"}).`}
                </p>
              </div>
              <button
                type="button"
                onClick={() => setModalOpen(false)}
                aria-label="Close diff modal"
                className="rounded-lg p-1.5 text-zinc-400 transition hover:bg-white/10 hover:text-zinc-100"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="mafius-inner-scroll flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-4">
              {!applyResult ? (
                <>
                  {isNative && hklmWillWrite && !isAdmin && (
                    <div className="flex items-center gap-2 rounded-xl border border-amber-500/40 bg-amber-500/10 px-3.5 py-2.5 text-[11px] text-amber-200">
                      <AlertTriangle className="h-4 w-4 shrink-0 text-amber-400" />
                      <span>
                        One or more proposed changes modify <span className="font-mono-tech font-semibold">HKLM</span>. Administrator elevation is required to apply them.
                      </span>
                    </div>
                  )}

                  {diffs.length === 0 ? (
                    <div className="flex items-center justify-center rounded-xl border border-dashed border-white/[0.1] py-10 text-[12px] text-zinc-400">
                      No registry differences detected — system already matches staged values.
                    </div>
                  ) : (
                    diffs.map((d, idx) => (
                      <div
                        key={idx}
                        className="flex flex-col gap-1.5 rounded-xl border border-white/[0.08] bg-[#08080e] px-3.5 py-2.5"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <div className="flex min-w-0 items-center gap-2">
                            <span
                              className={`shrink-0 rounded border px-1.5 py-0.5 font-mono-tech text-[9px] font-bold ${
                                d.hive === "HKLM"
                                  ? "border-purple-500/40 bg-purple-500/15 text-purple-300"
                                  : "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                              }`}
                            >
                              {d.hive}
                            </span>
                            <span className="truncate text-[12px] font-semibold text-zinc-100">
                              {d.tweak_label}
                            </span>
                            <span className="truncate font-mono-tech text-[10px] text-zinc-400">
                              {d.value_name}
                            </span>
                          </div>
                          {d.requires_reboot && (
                            <span className="inline-flex shrink-0 items-center gap-1 rounded-md border border-amber-500/40 bg-amber-500/12 px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold uppercase text-amber-300">
                              <AlertTriangle className="h-2.5 w-2.5" />
                              Reboot Required
                            </span>
                          )}
                        </div>
                        <div className="truncate font-mono-tech text-[10px] text-zinc-500">
                          {d.hive}\{d.path}
                        </div>
                        <div className="flex flex-wrap items-center gap-2 font-mono-tech text-[10px]">
                          <span className="rounded bg-white/[0.04] px-2 py-0.5 text-zinc-400">
                            {d.current_display}
                          </span>
                          <span className="text-purple-400">→</span>
                          <span className="rounded border border-purple-500/30 bg-purple-500/10 px-2 py-0.5 text-purple-200">
                            {d.proposed_display}
                          </span>
                        </div>
                      </div>
                    ))
                  )}
                </>
              ) : (
                <>
                  {applyResult.reboot_required && (
                    <div className="flex items-center gap-2 rounded-xl border border-amber-500/40 bg-amber-500/10 px-3.5 py-2.5 text-[11px] text-amber-200">
                      <AlertTriangle className="h-4 w-4 shrink-0 text-amber-400" />
                      <span>
                        HAGS (<span className="font-mono-tech">HwSchMode</span>) or DWM (<span className="font-mono-tech">OverlayMinFPS</span>) was modified. Sign out or restart Windows for the change to take effect.
                      </span>
                    </div>
                  )}
                  {applyResult.results.map((r, idx) => (
                    <div
                      key={idx}
                      className="flex items-center justify-between gap-2 rounded-xl border border-white/[0.08] bg-[#08080e] px-3.5 py-2"
                    >
                      <div className="flex min-w-0 items-center gap-2">
                        {r.ok ? (
                          <CheckCircle2 className="h-4 w-4 shrink-0 text-emerald-400" />
                        ) : (
                          <XCircle className="h-4 w-4 shrink-0 text-rose-400" />
                        )}
                        <div className="min-w-0">
                          <div className="truncate text-[12px] font-medium text-zinc-100">
                            {r.tweak_label}
                          </div>
                          <div className="truncate font-mono-tech text-[10px] text-zinc-500">
                            {r.target}
                          </div>
                        </div>
                      </div>
                      <div className="flex shrink-0 items-center gap-2">
                        {r.requires_reboot && (
                          <span className="rounded border border-amber-500/35 bg-amber-500/10 px-1.5 py-0.5 font-mono-tech text-[9px] text-amber-300">
                            REBOOT
                          </span>
                        )}
                        <span
                          className={`rounded-md border px-2 py-0.5 font-mono-tech text-[9px] font-semibold uppercase ${
                            r.ok
                              ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                              : "border-rose-500/35 bg-rose-500/10 text-rose-300"
                          }`}
                        >
                          {r.status}
                        </span>
                      </div>
                    </div>
                  ))}
                </>
              )}
            </div>

            <div className="flex shrink-0 items-center justify-between border-t border-white/[0.08] bg-[#08080e] px-5 py-3">
              <span className="text-[11px] text-zinc-400">
                {applyResult
                  ? `${applyResult.results.filter((r) => r.ok).length}/${applyResult.results.length} verified read-after-write`
                  : "An immutable rollback snapshot is written before any key changes."}
              </span>
              <div className="flex items-center gap-2">
                {!applyResult ? (
                  <>
                    <button
                      type="button"
                      onClick={() => setModalOpen(false)}
                      className="mafius-btn mafius-btn-ghost"
                    >
                      Cancel
                    </button>
                    <button
                      type="button"
                      onClick={handleConfirmApply}
                      disabled={applying || diffs.length === 0}
                      className="mafius-btn mafius-btn-primary"
                    >
                      {applying ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <ShieldCheck className="h-3.5 w-3.5" />
                      )}
                      {applying ? "Applying..." : "Confirm & snapshot apply"}
                    </button>
                  </>
                ) : (
                  <button
                    type="button"
                    onClick={() => setModalOpen(false)}
                    className="mafius-btn mafius-btn-primary"
                  >
                    Done
                  </button>
                )}
              </div>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
