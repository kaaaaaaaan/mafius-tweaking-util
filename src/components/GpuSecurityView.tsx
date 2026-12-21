import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Gamepad2,
  Info,
  Loader2,
  Lock,
  Monitor,
  Plus,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Sparkles,
  X,
  XCircle,
} from "lucide-react";
import type {
  ApplyGpuSecurityResult,
  GpuSecurityDesired,
  GpuSecurityState,
  TweakDiffItem,
} from "../types";
import {
  applyGpuSecurity,
  getCachedGpuSecurityExtras,
  getCachedGpuSecurityState,
  getGpuSecurityState,
  previewGpuSecurity,
} from "../lib/api";
import { Tooltip } from "./Tooltip";
import { RecSegmentedControl, StatusRecBadge } from "./TweakControls";

interface GpuSecurityViewProps {
  isAdmin: boolean;
  isNative: boolean;
  onApplied: (result: ApplyGpuSecurityResult) => void;
  onNotify: (tone: "success" | "warning" | "error", message: string) => void;
}

const NV_POWER_NORMAL = 5;
const NV_POWER_ADAPTIVE = 0;
const NV_POWER_MAX_PERF = 1;

const SHADER_DEFAULT = 0;
const SHADER_10GB = 10240;
const SHADER_UNLIMITED = 0xffffffff;

function validateExeNameLocal(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return "Enter a game executable filename (e.g. apex.exe).";
  if (trimmed.length > 128) return "Filename is too long.";
  if (
    trimmed.includes("/") ||
    trimmed.includes("\\") ||
    trimmed.includes(":") ||
    trimmed.includes("..")
  ) {
    return "Enter only the .exe filename with no path separators.";
  }
  if (!trimmed.toLowerCase().endsWith(".exe")) {
    return "Executable name must end with .exe.";
  }
  return null;
}

export function GpuSecurityView({
  isAdmin,
  isNative,
  onApplied,
  onNotify,
}: GpuSecurityViewProps) {
  const initialCached = useMemo(() => getCachedGpuSecurityState(), []);
  const initialExtras = useMemo(() => getCachedGpuSecurityExtras(), []);

  const [liveState, setLiveState] = useState<GpuSecurityState | null>(
    () => initialCached
  );
  const [customExes, setCustomExes] = useState<Array<[string, string]>>(
    () => initialExtras
  );
  const [customInput, setCustomInput] = useState("");
  const [customError, setCustomError] = useState<string | null>(null);

  const [stagedPower, setStagedPower] = useState<number>(
    () => initialCached?.global_power_mode ?? NV_POWER_NORMAL
  );
  const [stagedShader, setStagedShader] = useState<number>(
    () => initialCached?.shader_cache_size ?? SHADER_DEFAULT
  );
  const [stagedGames, setStagedGames] = useState<Record<string, boolean>>(() => {
    const gm: Record<string, boolean> = {};
    if (initialCached) {
      for (const g of initialCached.game_overrides) {
        gm[g.exe_name] = g.current_max_perf;
      }
    }
    return gm;
  });
  const [stagedTelDisabled, setStagedTelDisabled] = useState<boolean>(
    () => initialCached?.nv_telemetry_all_disabled ?? false
  );
  const [stagedVbsOn, setStagedVbsOn] = useState<boolean>(
    () => initialCached?.vbs_hvci_enabled ?? false
  );

  const [loading, setLoading] = useState(() => !initialCached);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [applying, setApplying] = useState(false);

  const [modalOpen, setModalOpen] = useState(false);
  const [diffs, setDiffs] = useState<TweakDiffItem[]>([]);
  const [applyResult, setApplyResult] = useState<ApplyGpuSecurityResult | null>(null);
  const [lastSnapshotBanner, setLastSnapshotBanner] = useState<{
    id: string;
    verified: boolean;
  } | null>(null);

  const hydrate = useCallback((state: GpuSecurityState) => {
    setLiveState(state);
    setStagedPower(state.global_power_mode);
    setStagedShader(state.shader_cache_size);
    const gm: Record<string, boolean> = {};
    for (const g of state.game_overrides) {
      gm[g.exe_name] = g.current_max_perf;
    }
    setStagedGames(gm);
    setStagedTelDisabled(state.nv_telemetry_all_disabled);
    setStagedVbsOn(state.vbs_hvci_enabled);
  }, []);

  const loadState = useCallback(
    async (extras?: Array<[string, string]>, forceRefresh = false) => {
      setLoading(true);
      try {
        const s = await getGpuSecurityState(extras ?? customExes, forceRefresh);
        hydrate(s);
      } catch (err) {
        onNotify(
          "error",
          err instanceof Error
            ? err.message
            : "Failed to scan NVIDIA DRS profiles and VBS/HVCI security state."
        );
      } finally {
        setLoading(false);
      }
    },
    [customExes, hydrate, onNotify]
  );

  useEffect(() => {
    if (!initialCached) {
      void loadState(initialExtras, false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const handleAddCustomExe = useCallback(() => {
    const err = validateExeNameLocal(customInput);
    if (err) {
      setCustomError(err);
      return;
    }
    const exe = customInput.trim();
    if (
      liveState?.game_overrides.some(
        (g) => g.exe_name.toLowerCase() === exe.toLowerCase()
      )
    ) {
      setCustomError("Executable is already in the list.");
      return;
    }
    setCustomError(null);
    const profName = exe.replace(/\.exe$/i, "");
    const nextExtras: Array<[string, string]> = [...customExes, [exe, profName]];
    setCustomExes(nextExtras);
    setCustomInput("");
    // Stage it ON immediately so the user sees it ready to apply
    setLiveState((prev) =>
      prev
        ? {
            ...prev,
            game_overrides: [
              ...prev.game_overrides,
              {
                exe_name: exe,
                profile_name: profName,
                is_preset: false,
                current_max_perf: false,
                raw_value: null,
              },
            ],
          }
        : prev
    );
    setStagedGames((prev) => ({ ...prev, [exe]: true }));
  }, [customExes, customInput, liveState]);

  const desiredPayload = useMemo<GpuSecurityDesired>(() => {
    if (!liveState) {
      return {
        global_power_mode: null,
        shader_cache_size: null,
        game_overrides: [],
        nv_telemetry_disabled: null,
        vbs_hvci_enabled: null,
      };
    }

    const powerChanged =
      liveState.nvapi_available &&
      (liveState.global_power_mode_raw !== stagedPower ||
        stagedPower !== liveState.global_power_mode);

    const shaderChanged =
      liveState.nvapi_available &&
      (liveState.shader_cache_size_raw !== stagedShader ||
        stagedShader !== liveState.shader_cache_size);

    const gameOverrides = liveState.nvapi_available
      ? liveState.game_overrides
          .filter((g) => (stagedGames[g.exe_name] ?? g.current_max_perf) !== g.current_max_perf)
          .map((g) => ({
            exe_name: g.exe_name,
            profile_name: g.profile_name,
            enabled: stagedGames[g.exe_name] ?? g.current_max_perf,
          }))
      : [];

    const telChanged =
      liveState.nv_telemetry_any_installed &&
      stagedTelDisabled !== liveState.nv_telemetry_all_disabled;

    const vbsChanged = stagedVbsOn !== liveState.vbs_hvci_enabled;

    return {
      global_power_mode: powerChanged ? stagedPower : null,
      shader_cache_size: shaderChanged ? stagedShader : null,
      game_overrides: gameOverrides,
      nv_telemetry_disabled: telChanged ? stagedTelDisabled : null,
      vbs_hvci_enabled: vbsChanged ? stagedVbsOn : null,
    };
  }, [liveState, stagedGames, stagedPower, stagedShader, stagedTelDisabled, stagedVbsOn]);

  const stagedChangeCount = useMemo(() => {
    if (!liveState) return 0;
    let count = 0;
    if (desiredPayload.global_power_mode !== null && liveState.global_power_mode !== stagedPower) {
      count++;
    }
    if (desiredPayload.shader_cache_size !== null && liveState.shader_cache_size !== stagedShader) {
      count++;
      if (stagedShader !== SHADER_DEFAULT && liveState.shader_cache_enabled_raw !== 1) {
        count++;
      }
    }
    count += desiredPayload.game_overrides.length;
    if (desiredPayload.nv_telemetry_disabled !== null) {
      if (liveState.nv_telemetry_service_installed) {
        const svcDisabled = !liveState.nv_telemetry_service_enabled;
        if (svcDisabled !== stagedTelDisabled) count++;
      }
      for (const t of liveState.nv_telemetry_tasks) {
        if (t.enabled === stagedTelDisabled) count++;
      }
    }
    if (desiredPayload.vbs_hvci_enabled !== null) {
      const targetDw = stagedVbsOn ? 1 : 0;
      const curVbs = liveState.vbs_enabled_reg ? 1 : 0;
      const curHvci = liveState.hvci_enabled_reg ? 1 : 0;
      if (curVbs !== targetDw || liveState.vbs_enabled_reg === null) count++;
      if (curHvci !== targetDw || liveState.hvci_enabled_reg === null) count++;
    }
    return count;
  }, [desiredPayload, liveState, stagedPower, stagedShader, stagedTelDisabled, stagedVbsOn]);

  const handleLoadRecommended = useCallback(() => {
    if (!liveState) return;
    let adjustments = 0;
    if (liveState.nvapi_available) {
      if (stagedPower !== NV_POWER_NORMAL) {
        setStagedPower(NV_POWER_NORMAL);
        adjustments++;
      }
      if (stagedShader !== SHADER_10GB) {
        setStagedShader(SHADER_10GB);
        adjustments++;
      }
    }
    if (liveState.nv_telemetry_any_installed && !stagedTelDisabled) {
      setStagedTelDisabled(true);
      adjustments++;
    }
    if (stagedVbsOn) {
      setStagedVbsOn(false);
      adjustments++;
    }
    if (adjustments === 0) {
      onNotify(
        "success",
        "Recommended low-latency GPU, telemetry & VBS/HVCI settings are already staged or live."
      );
    } else {
      onNotify(
        "success",
        `Staged ${adjustments} recommended adjustment(s) for optimal gaming latency.`
      );
    }
  }, [liveState, onNotify, stagedPower, stagedShader, stagedTelDisabled, stagedVbsOn]);

  const handleResetStaged = useCallback(() => {
    if (!liveState) return;
    hydrate(liveState);
  }, [hydrate, liveState]);

  const handleOpenPreview = useCallback(async () => {
    if (stagedChangeCount === 0) return;
    setPreviewLoading(true);
    setApplyResult(null);
    try {
      const items = await previewGpuSecurity(desiredPayload);
      setDiffs(items);
      setModalOpen(true);
    } catch (err) {
      onNotify(
        "error",
        err instanceof Error ? err.message : "Failed to compute GPU & Security preview diff."
      );
    } finally {
      setPreviewLoading(false);
    }
  }, [desiredPayload, onNotify, stagedChangeCount]);

  const handleConfirmApply = useCallback(async () => {
    setApplying(true);
    try {
      const stamp = new Date().toISOString().slice(11, 19);
      const res = await applyGpuSecurity(
        desiredPayload,
        false,
        `GPU & Security (${stamp} UTC)`,
        customExes
      );
      setApplyResult(res);
      hydrate(res.updated_state);
      if (res.snapshot_id) {
        setLastSnapshotBanner({
          id: res.snapshot_id,
          verified: res.all_verified,
        });
      }
      onApplied(res);
      if (res.all_verified) {
        onNotify(
          res.reboot_required ? "warning" : "success",
          `Applied & verified ${res.results.length} change(s)${
            res.reboot_required ? " · Reboot required for VBS/HVCI." : "."
          }`
        );
      } else {
        onNotify("error", "One or more changes failed readback verification.");
      }
    } catch (err) {
      onNotify(
        "error",
        err instanceof Error ? err.message : "Failed to apply GPU & Security settings."
      );
    } finally {
      setApplying(false);
    }
  }, [customExes, desiredPayload, hydrate, onApplied, onNotify]);

  if (loading && !liveState) {
    return (
      <div className="flex h-full min-h-0 min-w-0 w-full items-center justify-center gap-2 text-[12px] text-zinc-400">
        <Loader2 className="h-4 w-4 animate-spin text-purple-400" />
        Reading NVIDIA DRS profiles, telemetry state, and VBS/HVCI security flags...
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col gap-2.5 overflow-hidden">
      {/* Header strip */}
      <div className="flex shrink-0 min-w-0 items-center justify-between gap-3 border-b border-white/[0.06] pb-2">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <h1 className="truncate text-[15px] font-semibold tracking-wide text-zinc-100">
              GPU Driver Profiles &amp; Core Isolation Security
            </h1>
            {liveState?.gpu_name && (
              <Tooltip side="bottom" content={liveState.gpu_name}>
                <span className="max-w-[200px] shrink-0 truncate rounded-md border border-white/[0.08] bg-[#0c0b14] px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold text-zinc-300">
                  {liveState.gpu_name}
                </span>
              </Tooltip>
            )}
          </div>
          <p className="mt-0.5 truncate text-[11px] text-zinc-400">
            Tune native NVIDIA DRS power/cache profiles, prune optional telemetry, and configure VBS/HVCI Memory Integrity.
          </p>
        </div>

        <div className="flex shrink-0 items-center gap-2">
          {lastSnapshotBanner && (
            <Tooltip side="bottom" content={`Latest verified snapshot: ${lastSnapshotBanner.id}`}>
              <span
                className={`inline-flex items-center gap-1.5 rounded-lg border px-2 py-1 font-mono-tech text-[10px] font-semibold ${
                  lastSnapshotBanner.verified
                    ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                    : "border-rose-500/35 bg-rose-500/10 text-rose-300"
                }`}
              >
                <CheckCircle2 className="h-3 w-3 shrink-0" />
                <span className="max-w-[130px] truncate">{lastSnapshotBanner.id}</span>
              </span>
            </Tooltip>
          )}
          <Tooltip
            side="bottom"
            content="Re-query nvapi64.dll DRS profiles, NVIDIA telemetry status, and live VBS/HVCI state"
          >
            <button
              type="button"
              onClick={() => void loadState(customExes, true)}
              disabled={loading}
              className="inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-white/[0.09] bg-[#0c0b14] px-2.5 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-zinc-200 transition hover:border-purple-500/40 hover:bg-purple-500/10 disabled:opacity-50"
            >
              <RefreshCw className={`h-3 w-3 ${loading ? "animate-spin" : ""}`} />
              READ LIVE
            </button>
          </Tooltip>
        </div>
      </div>

      {/* Main 2-column zero-scroll console */}
      {liveState && (
        <div className="grid min-h-0 min-w-0 flex-1 grid-cols-12 gap-3 overflow-hidden">
          {/* LEFT COLUMN: NVIDIA DRS Profiles & Telemetry */}
          <section className="col-span-7 flex min-h-0 min-w-0 flex-col gap-2.5 overflow-hidden rounded-xl border border-white/[0.08] bg-[#0c0b14]/90 p-3">
            <div className="flex shrink-0 items-center justify-between gap-2 border-b border-white/[0.06] pb-2">
              <div className="flex items-center gap-2">
                <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border border-purple-500/40 bg-purple-500/12 text-purple-300">
                  <Monitor className="h-3.5 w-3.5" />
                </span>
                <div>
                  <div className="text-[12px] font-semibold text-zinc-100">
                    NVIDIA Driver Profiles (NVAPI DRS)
                  </div>
                  <div className="font-mono-tech text-[9.5px] text-zinc-400">
                    Direct nvapi64.dll profile database · full snapshot revert
                  </div>
                </div>
              </div>
              <span
                className={`rounded-md border px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold uppercase ${
                  liveState.nvapi_available
                    ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                    : "border-amber-500/40 bg-amber-500/12 text-amber-300"
                }`}
              >
                {liveState.nvapi_available ? "NVAPI READY" : "UNAVAILABLE"}
              </span>
            </div>

            {!liveState.nvapi_available ? (
              <div className="flex shrink-0 items-center gap-2.5 rounded-xl border border-amber-500/35 bg-amber-500/10 px-3 py-2.5 text-[11px] text-amber-200">
                <AlertTriangle className="h-4 w-4 shrink-0 text-amber-400" />
                <span>
                  <span className="font-semibold">nvapi64.dll not detected.</span> Driver
                  profile controls are disabled on non-NVIDIA GPUs or systems without the
                  NVIDIA driver installed. Core Isolation controls remain active.
                </span>
              </div>
            ) : (
              <>
                {/* Global Power Management */}
                <div
                  className={`flex shrink-0 items-center justify-between gap-2.5 rounded-xl border bg-[#08080e] px-3 py-2.5 transition ${
                    stagedPower !== liveState.global_power_mode
                      ? "border-purple-500/65 shadow-[0_0_14px_rgba(147,51,234,0.16)]"
                      : "border-white/[0.07]"
                  }`}
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <span className="text-[11.5px] font-semibold text-zinc-100">
                        Global Power Management
                      </span>
                      <StatusRecBadge
                        isOptimal={liveState.global_power_mode === NV_POWER_NORMAL}
                        liveLabel={
                          liveState.global_power_mode === NV_POWER_MAX_PERF
                            ? "MAX PERF"
                            : liveState.global_power_mode === NV_POWER_ADAPTIVE
                            ? "ADAPTIVE"
                            : "NORMAL"
                        }
                        recLabel="NORMAL"
                      />
                      <Tooltip
                        side="top"
                        content="NVDRS Base Profile setting 0x1057EB71 (5 = Normal, 0 = Adaptive, 1 = Prefer Max Performance). Keeping Global on Normal preserves low idle wattage and temps while per-game overrides boost targeted games."
                      >
                        <Info className="h-3 w-3 shrink-0 text-purple-400/75" />
                      </Tooltip>
                    </div>
                    <p className="mt-0.5 truncate text-[10px] text-zinc-400">
                      Normal keeps desktop idle clocks sane; use per-game overrides below for max boost.
                    </p>
                  </div>
                  <RecSegmentedControl
                    value={stagedPower}
                    ariaLabel="Global Power Management"
                    onChange={setStagedPower}
                    options={[
                      { value: NV_POWER_NORMAL, label: "NORMAL", recommended: true },
                      { value: NV_POWER_ADAPTIVE, label: "ADAPTIVE" },
                      { value: NV_POWER_MAX_PERF, label: "MAX PERF" },
                    ]}
                  />
                </div>

                {/* Global Shader Disk Cache Size */}
                <div
                  className={`flex shrink-0 items-center justify-between gap-2.5 rounded-xl border bg-[#08080e] px-3 py-2.5 transition ${
                    stagedShader !== liveState.shader_cache_size
                      ? "border-purple-500/65 shadow-[0_0_14px_rgba(147,51,234,0.16)]"
                      : "border-white/[0.07]"
                  }`}
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <span className="text-[11.5px] font-semibold text-zinc-100">
                        Global Shader Cache Size
                      </span>
                      <StatusRecBadge
                        isOptimal={liveState.shader_cache_size === SHADER_10GB}
                        liveLabel={
                          liveState.shader_cache_size === SHADER_UNLIMITED
                            ? "UNLIMITED"
                            : liveState.shader_cache_size === SHADER_10GB
                            ? "10 GB"
                            : "DEFAULT"
                        }
                        recLabel="10 GB"
                      />
                      <Tooltip
                        side="top"
                        content="NVDRS Base Profile setting 0x00AC8497 (plus ensures 0x00198FFF = 1 enabled). 10 GB prevents repeated shader recompilation stutter without unbounded disk usage."
                      >
                        <Info className="h-3 w-3 shrink-0 text-purple-400/75" />
                      </Tooltip>
                    </div>
                    <p className="mt-0.5 truncate text-[10px] text-zinc-400">
                      Larger disk cache cuts mid-game shader compilation hitching on DX12/Vulkan titles.
                    </p>
                  </div>
                  <RecSegmentedControl
                    value={stagedShader}
                    ariaLabel="Global Shader Cache Size"
                    onChange={setStagedShader}
                    options={[
                      { value: SHADER_DEFAULT, label: "DEFAULT" },
                      { value: SHADER_10GB, label: "10 GB", recommended: true },
                      { value: SHADER_UNLIMITED, label: "UNLIMITED" },
                    ]}
                  />
                </div>

                {/* Per-Game Max Perf Overrides */}
                <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-hidden rounded-xl border border-white/[0.07] bg-[#08080e] p-3">
                  <div className="flex shrink-0 items-center justify-between gap-2">
                    <div className="flex items-center gap-1.5">
                      <Gamepad2 className="h-3.5 w-3.5 text-purple-400" />
                      <span className="text-[11px] font-semibold uppercase tracking-[0.08em] text-zinc-200">
                        Per-Game Max Perf Overrides
                      </span>
                      <Tooltip
                        side="top"
                        content="Sets 0x1057EB71 = 1 (Prefer Max Performance) ONLY on the selected game's DRS app profile. Toggling OFF deletes the override so it inherits Global."
                      >
                        <Info className="h-3 w-3 shrink-0 text-purple-400/75" />
                      </Tooltip>
                    </div>
                    <span className="font-mono-tech text-[9.5px] text-zinc-500">
                      Only enabled games written
                    </span>
                  </div>

                  {/* Preset + custom chips */}
                  <div className="lf-inner-scroll flex min-h-0 flex-1 flex-wrap content-start gap-1.5 overflow-y-auto pr-0.5">
                    {liveState.game_overrides.map((game) => {
                      const active = stagedGames[game.exe_name] ?? game.current_max_perf;
                      const dirty = active !== game.current_max_perf;
                      return (
                        <Tooltip
                          key={game.exe_name}
                          side="top"
                          content={`${game.profile_name} (${game.exe_name}) — Live: ${
                            game.current_max_perf ? "MAX PERF" : "INHERIT GLOBAL"
                          }`}
                        >
                          <button
                            type="button"
                            aria-pressed={active}
                            onClick={() =>
                              setStagedGames((prev) => ({
                                ...prev,
                                [game.exe_name]: !active,
                              }))
                            }
                            className={`inline-flex cursor-pointer items-center gap-2 rounded-lg border px-2.5 py-1.5 text-left transition ${
                              active
                                ? "border-purple-400/65 bg-purple-600/22 text-white shadow-[0_0_12px_rgba(147,51,234,0.24)]"
                                : "border-white/[0.08] bg-[#0c0b14] text-zinc-300 hover:border-purple-500/35"
                            } ${dirty ? "ring-1 ring-purple-400/50" : ""}`}
                          >
                            <span className="font-mono-tech text-[10px] font-semibold">
                              {game.exe_name}
                            </span>
                            <span
                              className={`rounded px-1 py-0.5 font-mono-tech text-[8.5px] font-bold uppercase ${
                                active
                                  ? "bg-purple-500/35 text-purple-100"
                                  : "bg-white/[0.05] text-zinc-400"
                              }`}
                            >
                              {active ? "MAX PERF" : "INHERIT"}
                            </span>
                          </button>
                        </Tooltip>
                      );
                    })}
                  </div>

                  {/* Inline custom .exe input */}
                  <div className="flex shrink-0 flex-col gap-1 border-t border-white/[0.06] pt-2">
                    <div className="flex items-center gap-1.5">
                      <input
                        type="text"
                        value={customInput}
                        onChange={(e) => {
                          setCustomInput(e.target.value);
                          if (customError) setCustomError(null);
                        }}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") handleAddCustomExe();
                        }}
                        placeholder="Add custom game (e.g. r5apex.exe)"
                        className="min-w-0 flex-1 rounded-lg border border-white/[0.09] bg-[#0c0b14] px-2.5 py-1.5 font-mono-tech text-[10.5px] text-zinc-100 placeholder:text-zinc-500 focus:border-purple-500/60 focus:outline-none"
                      />
                      <button
                        type="button"
                        onClick={handleAddCustomExe}
                        className="inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-lg border border-purple-500/40 bg-purple-500/15 px-2.5 py-1.5 text-[10px] font-semibold uppercase tracking-wider text-purple-200 transition hover:bg-purple-500/25"
                      >
                        <Plus className="h-3 w-3" />
                        ADD EXE
                      </button>
                    </div>
                    {customError && (
                      <span className="text-[10px] text-rose-300">{customError}</span>
                    )}
                  </div>
                </div>
              </>
            )}

            {/* Compact NVIDIA Telemetry row */}
            <div
              className={`flex shrink-0 items-center justify-between gap-2.5 rounded-xl border bg-[#08080e] px-3 py-2 transition ${
                liveState.nv_telemetry_any_installed &&
                stagedTelDisabled !== liveState.nv_telemetry_all_disabled
                  ? "border-purple-500/65 shadow-[0_0_14px_rgba(147,51,234,0.16)]"
                  : liveState.nv_telemetry_any_installed
                  ? "border-white/[0.07]"
                  : "border-emerald-500/30 bg-emerald-500/5"
              }`}
            >
              <div className="min-w-0">
                <div className="flex items-center gap-1.5">
                  <span className="text-[11.5px] font-semibold text-zinc-100">
                    NVIDIA Telemetry Cleanup
                  </span>
                  {liveState.nv_telemetry_any_installed && (
                    <StatusRecBadge
                      isOptimal={liveState.nv_telemetry_all_disabled}
                      liveLabel={liveState.nv_telemetry_all_disabled ? "OFF" : "ON"}
                      recLabel="DISABLED"
                      warnWhenSuboptimal={!liveState.nv_telemetry_all_disabled}
                    />
                  )}
                  <Tooltip
                    side="top"
                    content="Checks NvTelemetryContainer service and \NvTmRep_* / \NvTmMon_* / \NvProfileUpdater* tasks. NvDisplay.ContainerLocalSystem is ALWAYS protected."
                  >
                    <Info className="h-3 w-3 shrink-0 text-purple-400/75" />
                  </Tooltip>
                </div>
                <p className="mt-0.5 truncate text-[10px] text-zinc-400">
                  {liveState.nv_telemetry_any_installed
                    ? `${liveState.nv_telemetry_service_installed ? "Service detected" : "No service"} · ${liveState.nv_telemetry_tasks.length} task(s) discovered · Display container protected.`
                    : "No NVIDIA telemetry service or updater tasks found on this system."}
                </p>
              </div>
              {liveState.nv_telemetry_any_installed ? (
                <RecSegmentedControl
                  value={stagedTelDisabled}
                  ariaLabel="NVIDIA Telemetry"
                  onChange={setStagedTelDisabled}
                  options={[
                    { value: true, label: "DISABLED", recommended: true },
                    { value: false, label: "ENABLED" },
                  ]}
                />
              ) : (
                <span className="inline-flex shrink-0 items-center gap-1 rounded-md border border-emerald-500/40 bg-emerald-500/12 px-2 py-1 font-mono-tech text-[9px] font-semibold uppercase text-emerald-300">
                  <CheckCircle2 className="h-3 w-3" />
                  CLEAN / NOT INSTALLED
                </span>
              )}
            </div>
          </section>

          {/* RIGHT COLUMN: Core Isolation (VBS / HVCI) */}
          <section className="col-span-5 flex min-h-0 min-w-0 flex-col gap-2.5 overflow-hidden rounded-xl border border-white/[0.08] bg-[#0c0b14]/90 p-3">
            <div className="flex shrink-0 items-center justify-between gap-2 border-b border-white/[0.06] pb-2">
              <div className="flex items-center gap-2">
                <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border border-purple-500/40 bg-purple-500/12 text-purple-300">
                  <ShieldCheck className="h-3.5 w-3.5" />
                </span>
                <div>
                  <div className="text-[12px] font-semibold text-zinc-100">
                    Core Isolation (VBS / HVCI)
                  </div>
                  <div className="font-mono-tech text-[9.5px] text-zinc-400">
                    Memory Integrity · atomic DeviceGuard pair
                  </div>
                </div>
              </div>
              <Tooltip
                side="bottom"
                content="Toggling EnableVirtualizationBasedSecurity and HypervisorEnforcedCodeIntegrity\Enabled always requires a full Windows reboot."
              >
                <span className="inline-flex shrink-0 items-center gap-1 rounded-md border border-amber-500/45 bg-amber-500/12 px-2 py-0.5 font-mono-tech text-[9px] font-semibold uppercase text-amber-300">
                  <AlertTriangle className="h-2.5 w-2.5" />
                  REBOOT REQUIRED
                </span>
              </Tooltip>
            </div>

            {/* Live Hardware/OS status pills */}
            <div className="grid shrink-0 grid-cols-2 gap-2">
              <div className="flex flex-col gap-1 rounded-xl border border-white/[0.07] bg-[#08080e] px-3 py-2">
                <span className="font-mono-tech text-[9px] uppercase tracking-wider text-zinc-500">
                  VBS Live State
                </span>
                <span
                  className={`font-mono-tech text-[11px] font-semibold ${
                    (liveState.vbs_running_cim ?? liveState.vbs_enabled_reg)
                      ? "text-emerald-300"
                      : "text-zinc-400"
                  }`}
                >
                  {(liveState.vbs_running_cim ?? liveState.vbs_enabled_reg)
                    ? "VBS RUNNING"
                    : "VBS OFF"}
                </span>
              </div>
              <div className="flex flex-col gap-1 rounded-xl border border-white/[0.07] bg-[#08080e] px-3 py-2">
                <span className="font-mono-tech text-[9px] uppercase tracking-wider text-zinc-500">
                  HVCI Live State
                </span>
                <span
                  className={`font-mono-tech text-[11px] font-semibold ${
                    (liveState.hvci_running_cim ?? liveState.hvci_enabled_reg)
                      ? "text-emerald-300"
                      : "text-zinc-400"
                  }`}
                >
                  {(liveState.hvci_running_cim ?? liveState.hvci_enabled_reg)
                    ? "HVCI RUNNING"
                    : "HVCI OFF"}
                </span>
              </div>
            </div>

            {/* Clean Memory Integrity segmented toggle */}
            <div
              className={`flex shrink-0 flex-col gap-2 rounded-xl border bg-[#08080e] px-3 py-3 transition ${
                stagedVbsOn !== liveState.vbs_hvci_enabled
                  ? "border-purple-500/65 shadow-[0_0_14px_rgba(147,51,234,0.16)]"
                  : "border-white/[0.07]"
              }`}
            >
              <div className="flex items-center justify-between gap-2.5">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="text-[12px] font-semibold text-zinc-100">
                      Memory Integrity
                    </span>
                    <StatusRecBadge
                      isOptimal={!liveState.vbs_hvci_enabled}
                      liveLabel={liveState.vbs_hvci_enabled ? "ON" : "OFF"}
                      recLabel="OFF"
                      warnWhenSuboptimal={liveState.vbs_hvci_enabled}
                    />
                    <Tooltip
                      side="top"
                      content="Atomically toggles EnableVirtualizationBasedSecurity & HypervisorEnforcedCodeIntegrity\Enabled. Disabling removes hypervisor overhead for lower latency. Note: some enforced Vanguard accounts may require HVCI ON."
                    >
                      <Info className="h-3 w-3 shrink-0 text-purple-400/75" />
                    </Tooltip>
                  </div>
                  <p className="mt-0.5 text-[10px] leading-snug text-zinc-400">
                    {stagedVbsOn
                      ? "ON: Kernel isolation enabled via Windows hypervisor."
                      : "OFF: Removes hypervisor overhead for lower gaming latency."}
                  </p>
                </div>
                <RecSegmentedControl
                  value={stagedVbsOn}
                  ariaLabel="VBS / HVCI Memory Integrity"
                  onChange={setStagedVbsOn}
                  options={[
                    { value: false, label: "OFF", recommended: true },
                    { value: true, label: "ON" },
                  ]}
                />
              </div>
              <p className="border-t border-white/[0.05] pt-2 text-[10px] leading-snug text-zinc-400">
                Disabling removes hypervisor overhead for lower latency. Note: some enforced Vanguard accounts may require HVCI ON.
              </p>
            </div>

            {/* Clean balanced System Security Notes card */}
            <div className="flex min-h-0 flex-1 flex-col justify-between gap-2.5 rounded-xl border border-white/[0.07] bg-[#08080e] p-3">
              <div className="flex flex-col gap-2">
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-1.5 text-[11.5px] font-semibold text-zinc-100">
                    <ShieldCheck className="h-3.5 w-3.5 text-purple-400" />
                    <span>System Security Notes</span>
                  </div>
                  <span className="rounded-md border border-white/[0.08] bg-white/[0.03] px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold uppercase text-zinc-400">
                    READ-ONLY
                  </span>
                </div>
                <p className="text-[10.5px] leading-relaxed text-zinc-400">
                  Core display container services and installed kernel anti-cheat drivers remain permanently protected and are never stopped or disabled.
                </p>

                <div className="flex flex-col gap-1.5 pt-0.5">
                  <div className="flex items-center justify-between gap-2 rounded-lg border border-white/[0.06] bg-[#0c0b14] px-2.5 py-1.5">
                    <span className="truncate font-mono-tech text-[10px] text-zinc-300">
                      NvDisplay.ContainerLocalSystem
                    </span>
                    <span className="inline-flex shrink-0 items-center gap-1 rounded border border-emerald-500/35 bg-emerald-500/10 px-1.5 py-0.5 font-mono-tech text-[8.5px] font-semibold uppercase text-emerald-300">
                      <Lock className="h-2.5 w-2.5" />
                      PROTECTED
                    </span>
                  </div>

                  <div className="flex items-center justify-between gap-2 rounded-lg border border-white/[0.06] bg-[#0c0b14] px-2.5 py-1.5">
                    <span className="truncate font-mono-tech text-[10px] text-zinc-300">
                      {liveState.anti_cheat_names.length > 0
                        ? liveState.anti_cheat_names.join(" · ")
                        : "vgk / vgc / EAC / BattlEye"}
                    </span>
                    <span className="inline-flex shrink-0 items-center gap-1 rounded border border-white/[0.1] bg-white/[0.04] px-1.5 py-0.5 font-mono-tech text-[8.5px] font-semibold uppercase text-zinc-300">
                      <Lock className="h-2.5 w-2.5 text-purple-300" />
                      {liveState.anti_cheat_names.length > 0 ? "DETECTED" : "NONE"}
                    </span>
                  </div>
                </div>
              </div>

              <div className="flex items-center justify-between gap-2 rounded-lg border border-white/[0.06] bg-[#0c0b14]/70 px-2.5 py-1.5 text-[10px] text-zinc-400">
                <span>Rollback safety</span>
                <span className="font-mono-tech text-[9.5px] text-purple-300">
                  Snapshot restores VBS/HVCI
                </span>
              </div>
            </div>
          </section>
        </div>
      )}

      {/* Bottom Action Bar */}
      <footer className="flex shrink-0 min-w-0 items-center justify-between gap-3 rounded-xl border border-white/[0.08] bg-[#0c0b14]/90 px-3.5 py-2">
        <div className="flex min-w-0 items-center gap-2">
          <Tooltip
            side="top"
            content="Stages Normal Global Power, 10 GB Shader Cache, NVIDIA telemetry cleanup, and Memory Integrity (VBS/HVCI) OFF for optimal gaming latency."
          >
            <button
              type="button"
              onClick={handleLoadRecommended}
              className="inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-purple-500/35 bg-purple-500/10 px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-purple-200 transition hover:border-purple-400/55 hover:bg-purple-500/20"
            >
              <Sparkles className="h-3.5 w-3.5 text-purple-300" />
              LOAD RECOMMENDED
            </button>
          </Tooltip>
          <button
            type="button"
            onClick={handleResetStaged}
            disabled={stagedChangeCount === 0}
            className="inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-white/[0.09] bg-white/[0.03] px-2.5 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-zinc-300 transition hover:border-white/20 hover:bg-white/[0.06] disabled:cursor-not-allowed disabled:opacity-40"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            RESET STAGED
          </button>
          <span className="hidden truncate pl-1 text-[11px] text-zinc-400 xl:inline">
            {stagedChangeCount === 0
              ? "All staged GPU & security settings match live state."
              : `${stagedChangeCount} change${stagedChangeCount === 1 ? "" : "s"} staged${
                  desiredPayload.vbs_hvci_enabled !== null ? " · reboot required for VBS/HVCI." : " · snapshot protected."
                }`}
          </span>
        </div>

        <button
          type="button"
          onClick={handleOpenPreview}
          disabled={previewLoading || stagedChangeCount === 0}
          className="inline-flex shrink-0 cursor-pointer items-center gap-2 rounded-lg bg-gradient-to-r from-purple-600 to-violet-600 px-4 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-white shadow-[0_0_20px_rgba(147,51,234,0.28)] transition hover:from-purple-500 hover:to-violet-500 disabled:cursor-not-allowed disabled:opacity-40 disabled:shadow-none"
        >
          {previewLoading ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          ) : (
            <ShieldCheck className="h-3.5 w-3.5" />
          )}
          PREVIEW &amp; APPLY ({stagedChangeCount}{" "}
          {stagedChangeCount === 1 ? "CHANGE" : "CHANGES"})
        </button>
      </footer>

      {/* Dry-Run Diff Modal */}
      {modalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-label="Dry-Run GPU and Security Diff Preview"
        >
          <div className="flex max-h-[82vh] w-full max-w-3xl flex-col overflow-hidden rounded-2xl border border-purple-500/35 bg-[#0c0b14] shadow-[0_0_60px_rgba(147,51,234,0.2)]">
            <div className="flex shrink-0 items-center justify-between border-b border-white/[0.08] bg-[#08080e] px-5 py-3.5">
              <div>
                <h2 className="text-[14px] font-semibold text-zinc-100">
                  {applyResult
                    ? "Verification Report"
                    : "Dry-Run GPU & Security Diff"}
                </h2>
                <p className="mt-0.5 text-[11px] text-zinc-400">
                  {applyResult
                    ? applyResult.snapshot_id
                      ? `Snapshot saved: ${applyResult.snapshot_id}${
                          applyResult.reboot_required ? " · Reboot required for VBS/HVCI." : ""
                        }`
                      : "No modifications were required."
                    : `Review exact NVAPI DRS IDs, registry paths, and reboot flags (${diffs.length} item${
                        diffs.length === 1 ? "" : "s"
                      }).`}
                </p>
              </div>
              <button
                type="button"
                onClick={() => setModalOpen(false)}
                aria-label="Close diff modal"
                className="cursor-pointer rounded-lg p-1.5 text-zinc-400 transition hover:bg-white/10 hover:text-zinc-100"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="lf-inner-scroll flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-4">
              {!applyResult ? (
                <>
                  {isNative && !isAdmin && diffs.length > 0 && (
                    <div className="flex items-center gap-2 rounded-xl border border-amber-500/40 bg-amber-500/10 px-3.5 py-2.5 text-[11px] text-amber-200">
                      <AlertTriangle className="h-4 w-4 shrink-0 text-amber-400" />
                      <span>
                        Administrator elevation is required to modify NVIDIA telemetry services,
                        scheduled tasks, and VBS/HVCI registry keys.
                      </span>
                    </div>
                  )}

                  {diffs.length === 0 ? (
                    <div className="flex items-center justify-center rounded-xl border border-dashed border-white/[0.1] py-10 text-[12px] text-zinc-400">
                      No differences detected — live settings match staged configuration.
                    </div>
                  ) : (
                    diffs.map((d, idx) => (
                      <div
                        key={idx}
                        className="flex flex-col gap-1.5 rounded-xl border border-white/[0.08] bg-[#08080e] px-3.5 py-2.5"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <div className="flex min-w-0 items-center gap-2">
                            <span className="shrink-0 rounded border border-purple-500/40 bg-purple-500/15 px-1.5 py-0.5 font-mono-tech text-[9px] font-bold text-purple-300">
                              {d.target.startsWith("NVDRS_")
                                ? "NVDRS"
                                : d.target.startsWith("TASK::")
                                ? "TASK"
                                : d.hive}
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
                              REBOOT
                            </span>
                          )}
                        </div>
                        <div className="truncate font-mono-tech text-[10px] text-zinc-500">
                          {d.path}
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
                        VBS/HVCI changes take effect after a full Windows reboot.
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
                      <span
                        className={`shrink-0 rounded-md border px-2 py-0.5 font-mono-tech text-[9px] font-semibold uppercase ${
                          r.ok
                            ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                            : "border-rose-500/35 bg-rose-500/10 text-rose-300"
                        }`}
                      >
                        {r.status}
                      </span>
                    </div>
                  ))}
                </>
              )}
            </div>

            <div className="flex shrink-0 items-center justify-between border-t border-white/[0.08] bg-[#08080e] px-5 py-3">
              <span className="text-[11px] text-zinc-400">
                {applyResult
                  ? `${applyResult.results.filter((r) => r.ok).length}/${applyResult.results.length} verified read-after-write`
                  : "Atomic snapshot captures NVDRS settings, registry DWORDs, and task states."}
              </span>
              <div className="flex items-center gap-2">
                {!applyResult ? (
                  <>
                    <button
                      type="button"
                      onClick={() => setModalOpen(false)}
                      className="cursor-pointer rounded-lg border border-white/[0.1] px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-zinc-300 hover:bg-white/[0.06]"
                    >
                      CANCEL
                    </button>
                    <button
                      type="button"
                      onClick={handleConfirmApply}
                      disabled={applying || diffs.length === 0}
                      className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-gradient-to-r from-purple-600 to-violet-600 px-4 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-white shadow-[0_0_20px_rgba(147,51,234,0.3)] transition hover:from-purple-500 hover:to-violet-500 disabled:cursor-not-allowed disabled:opacity-45"
                    >
                      {applying ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <ShieldCheck className="h-3.5 w-3.5" />
                      )}
                      {applying ? "APPLYING..." : "CONFIRM & SNAPSHOT APPLY"}
                    </button>
                  </>
                ) : (
                  <button
                    type="button"
                    onClick={() => setModalOpen(false)}
                    className="cursor-pointer rounded-lg bg-gradient-to-r from-purple-600 to-violet-600 px-4 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-white shadow-[0_0_16px_rgba(147,51,234,0.28)] hover:from-purple-500 hover:to-violet-500"
                  >
                    DONE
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
