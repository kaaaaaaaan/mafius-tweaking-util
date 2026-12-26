import { formatStatus, Badge, StatusCheck, Button, Card, SegmentedControl, ToggleSwitch, DiffValue, useModalDismiss } from "./ui";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Eraser,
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
  ShaderCacheCleanResult,
  ShaderCacheScan,
  TweakDiffItem,
} from "../types";
import {
  applyGpuSecurity,
  cleanShaderCaches,
  getCachedGpuSecurityExtras,
  getCachedGpuSecurityState,
  getCachedShaderCacheScan,
  getGpuSecurityState,
  previewGpuSecurity,
  scanShaderCaches,
} from "../lib/api";
import { Tooltip } from "./Tooltip";
import { StatusRecBadge } from "./TweakControls";

interface GpuSecurityViewProps {
  isAdmin: boolean;
  isNative: boolean;
  cachedState?: GpuSecurityState | null;
  cachedShaderScan?: ShaderCacheScan | null;
  onStateChange?: (state: GpuSecurityState) => void;
  onShaderScanChange?: (scan: ShaderCacheScan) => void;
  onApplied: (result: ApplyGpuSecurityResult) => void;
  onNotify: (tone: "success" | "warning" | "error", message: string) => void;
}

const NV_POWER_NORMAL = 5;
const NV_POWER_ADAPTIVE = 0;
const NV_POWER_MAX_PERF = 1;

const SHADER_DEFAULT = 0;
const SHADER_10GB = 10240;
const SHADER_UNLIMITED = 0xffffffff;

const AMD_CACHE_OFF = 0;
const AMD_CACHE_OPTIMIZED = 1;
const AMD_CACHE_ALWAYS_ON = 2;

function amdCacheLabel(mode: number | null): string {
  if (mode === AMD_CACHE_OFF) return "Off";
  if (mode === AMD_CACHE_OPTIMIZED) return "Optimized";
  if (mode === AMD_CACHE_ALWAYS_ON) return "Always On";
  return "Custom";
}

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
  cachedState = null,
  cachedShaderScan = null,
  onStateChange,
  onShaderScanChange,
  onApplied,
  onNotify,
}: GpuSecurityViewProps) {
  const initialCached = useMemo(
    () => cachedState ?? getCachedGpuSecurityState(),
    [cachedState]
  );
  const initialExtras = useMemo(() => getCachedGpuSecurityExtras(), []);
  const mountedRef = useRef(true);
  const reqSeqRef = useRef(0);
  const shaderReqSeqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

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
  const [stagedAmdUlps, setStagedAmdUlps] = useState<boolean | null>(
    () => initialCached?.amd?.ulps_enabled ?? null
  );
  const [stagedAmdShader, setStagedAmdShader] = useState<number | null>(
    () => initialCached?.amd?.shader_cache_mode ?? null
  );
  const [stagedWuExclude, setStagedWuExclude] = useState<boolean>(
    () => initialCached?.wu_exclude_drivers_enabled ?? false
  );

  const initialCacheScan = useMemo(
    () => cachedShaderScan ?? getCachedShaderCacheScan(),
    [cachedShaderScan]
  );
  const [shaderScan, setShaderScan] = useState<ShaderCacheScan | null>(
    () => initialCacheScan
  );
  const [shaderScanning, setShaderScanning] = useState(() => !initialCacheScan);
  const [shaderCleaning, setShaderCleaning] = useState(false);
  const [lastCleanResult, setLastCleanResult] =
    useState<ShaderCacheCleanResult | null>(null);

  const [loading, setLoading] = useState(() => !initialCached);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [applying, setApplying] = useState(false);

  const [modalOpen, setModalOpen] = useState(false);
  const [nvModalOpen, setNvModalOpen] = useState(false);
  const [vanguardAck, setVanguardAck] = useState(false);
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
    setStagedAmdUlps(state.amd?.ulps_enabled ?? null);
    setStagedAmdShader(state.amd?.shader_cache_mode ?? null);
    setStagedWuExclude(state.wu_exclude_drivers_enabled);
  }, []);

  const loadShaderScan = useCallback(
    async (forceRefresh = false) => {
      const seq = ++shaderReqSeqRef.current;
      setShaderScanning(true);
      try {
        const res = await scanShaderCaches(forceRefresh);
        if (!mountedRef.current || seq !== shaderReqSeqRef.current) return;
        onShaderScanChange?.(res);
        setShaderScan(res);
      } catch (err) {
        if (!mountedRef.current || seq !== shaderReqSeqRef.current) return;
        onNotify(
          "error",
          err instanceof Error
            ? err.message
            : "Failed to scan shader cache directories."
        );
      } finally {
        if (mountedRef.current && seq === shaderReqSeqRef.current) {
          setShaderScanning(false);
        }
      }
    },
    [onNotify, onShaderScanChange]
  );

  const handleCleanCaches = useCallback(async () => {
    setShaderCleaning(true);
    try {
      const res = await cleanShaderCaches();
      setLastCleanResult(res);
      onNotify(res.skipped_files > 0 ? "warning" : "success", res.message);
      await loadShaderScan(true);
    } catch (err) {
      onNotify(
        "error",
        err instanceof Error
          ? err.message
          : "Failed to clean shader cache files."
      );
    } finally {
      setShaderCleaning(false);
    }
  }, [loadShaderScan, onNotify]);

  const loadState = useCallback(
    async (extras?: Array<[string, string]>, forceRefresh = false) => {
      const seq = ++reqSeqRef.current;
      setLoading(true);
      try {
        const s = await getGpuSecurityState(extras ?? customExes, forceRefresh);
        if (!mountedRef.current || seq !== reqSeqRef.current) return;
        onStateChange?.(s);
        hydrate(s);
      } catch (err) {
        if (!mountedRef.current || seq !== reqSeqRef.current) return;
        onNotify(
          "error",
          err instanceof Error
            ? err.message
            : "Failed to scan NVIDIA DRS profiles and VBS/HVCI security state."
        );
      } finally {
        if (mountedRef.current && seq === reqSeqRef.current) {
          setLoading(false);
        }
      }
    },
    [customExes, hydrate, onNotify, onStateChange]
  );

  useEffect(() => {
    if (!initialCached) {
      void loadState(initialExtras, false);
    }
    if (!initialCacheScan) {
      void loadShaderScan(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const quickAdds = [
    ["Apex Legends", "r5apex.exe"],
    ["Overwatch", "Overwatch.exe"],
    ["Fortnite", "FortniteClient-Win64-Shipping.exe"],
    ["Rainbow Six", "RainbowSix.exe"],
  ].filter(([, exe]) => !liveState?.game_overrides.some(
    game => game.exe_name.toLowerCase() === exe.toLowerCase()
  ));

  const handleAddCustomExe = useCallback((preset?: string) => {
    const exe = preset ?? customInput.trim();
    const err = validateExeNameLocal(exe);
    if (err) {
      setCustomError(err);
      return;
    }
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
    if (!preset) setCustomInput("");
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
        amd_ulps_enabled: null,
        amd_shader_cache_mode: null,
        wu_exclude_drivers_enabled: null,
      };
    }

    const powerChanged =
      liveState.nvapi_available && stagedPower !== liveState.global_power_mode;

    const shaderChanged =
      liveState.nvapi_available && stagedShader !== liveState.shader_cache_size;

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

    const isAmdRig = liveState.gpu_vendor === "amd" && liveState.amd !== null;
    const amdUlpsChanged =
      isAmdRig &&
      Boolean(liveState.amd?.ulps_present) &&
      stagedAmdUlps !== null &&
      stagedAmdUlps !== liveState.amd?.ulps_enabled;
    const amdShaderChanged =
      isAmdRig &&
      Boolean(liveState.amd?.umd_present) &&
      stagedAmdShader !== null &&
      stagedAmdShader !== liveState.amd?.shader_cache_mode;

    return {
      global_power_mode: powerChanged ? stagedPower : null,
      shader_cache_size: shaderChanged ? stagedShader : null,
      game_overrides: gameOverrides,
      nv_telemetry_disabled: telChanged ? stagedTelDisabled : null,
      vbs_hvci_enabled: vbsChanged ? stagedVbsOn : null,
      amd_ulps_enabled: amdUlpsChanged ? stagedAmdUlps : null,
      amd_shader_cache_mode: amdShaderChanged ? stagedAmdShader : null,
      wu_exclude_drivers_enabled:
        stagedWuExclude !== liveState.wu_exclude_drivers_enabled
          ? stagedWuExclude
          : null,
    };
  }, [
    liveState,
    stagedAmdShader,
    stagedAmdUlps,
    stagedGames,
    stagedPower,
    stagedShader,
    stagedTelDisabled,
    stagedVbsOn,
    stagedWuExclude,
  ]);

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
      const nvSvcComps = (liveState.nv_components ?? []).filter(
        (c) => !c.essential && c.category === "Service"
      );
      if (nvSvcComps.length > 0) {
        for (const s of nvSvcComps) {
          const svcDisabled = s.enabled === false;
          if (svcDisabled !== stagedTelDisabled) count++;
        }
      } else if (liveState.nv_telemetry_service_installed) {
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
    if (desiredPayload.amd_ulps_enabled !== null) count++;
    if (desiredPayload.amd_shader_cache_mode !== null) count++;
    if (desiredPayload.wu_exclude_drivers_enabled !== null) count++;
    return count;
  }, [desiredPayload, liveState, stagedPower, stagedShader, stagedTelDisabled, stagedVbsOn]);

  const vanguardPresent = Boolean(
    liveState?.vanguard_detected ||
      liveState?.anti_cheat_names.some((n) =>
        n.toLowerCase().includes("vanguard")
      )
  );

  const handleLoadRecommended = useCallback(() => {
    if (!liveState) return;
    let adjustments = 0;
    let skippedVanguardHvci = false;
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
    if (
      liveState.gpu_vendor === "amd" &&
      liveState.amd?.ulps_present &&
      stagedAmdUlps === true
    ) {
      setStagedAmdUlps(false);
      adjustments++;
    }
    if (liveState.nv_telemetry_any_installed && !stagedTelDisabled) {
      setStagedTelDisabled(true);
      adjustments++;
    }
    if (stagedVbsOn) {
      if (vanguardPresent) {
        skippedVanguardHvci = true;
      } else {
        setStagedVbsOn(false);
        adjustments++;
      }
    }
    if (!liveState.windows_is_home && !stagedWuExclude) {
      setStagedWuExclude(true);
      adjustments++;
    }
    const vgSuffix = skippedVanguardHvci
      ? " Kept Memory Integrity ON because Riot Vanguard is detected (toggle manually if your account does not enforce HVCI)."
      : "";
    if (adjustments === 0) {
      onNotify(
        skippedVanguardHvci ? "warning" : "success",
        (liveState.nvapi_available
          ? "Recommended low-latency GPU & telemetry settings are already staged or live."
          : liveState.gpu_vendor === "amd"
          ? "Recommended AMD ULPS & security settings are already staged or live."
          : "Recommended security settings are already staged or live.") +
          vgSuffix
      );
    } else {
      onNotify(
        skippedVanguardHvci ? "warning" : "success",
        (liveState.nvapi_available
          ? `Staged ${adjustments} recommended adjustment(s) for optimal gaming latency.`
          : liveState.gpu_vendor === "amd"
          ? `Staged ${adjustments} recommended AMD & security adjustment(s) for optimal gaming latency.`
          : `Staged ${adjustments} recommended security adjustment(s) for optimal gaming latency.`) +
          vgSuffix
      );
    }
  }, [
    liveState,
    onNotify,
    stagedAmdUlps,
    stagedPower,
    stagedShader,
    stagedTelDisabled,
    stagedVbsOn,
    stagedWuExclude,
    vanguardPresent,
  ]);

  const handleResetStaged = useCallback(() => {
    if (!liveState) return;
    hydrate(liveState);
  }, [hydrate, liveState]);

  const needsVanguardAck =
    vanguardPresent && desiredPayload.vbs_hvci_enabled === false;

  const handleOpenPreview = useCallback(async () => {
    if (stagedChangeCount === 0) return;
    setPreviewLoading(true);
    setApplyResult(null);
    setVanguardAck(false);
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
    if (needsVanguardAck && !vanguardAck) return;
    setApplying(true);
    try {
      const stamp = new Date().toISOString().slice(11, 19);
      const res = await applyGpuSecurity(
        desiredPayload,
        needsVanguardAck ? vanguardAck : false,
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
            res.reboot_required ? " · Reboot required." : "."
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
  }, [
    customExes,
    desiredPayload,
    hydrate,
    needsVanguardAck,
    onApplied,
    onNotify,
    vanguardAck,
  ]);

  const isAmd = Boolean(liveState?.gpu_vendor === "amd" && liveState.amd);
  const hasNvidiaGpuName = Boolean(
    liveState?.gpu_name?.toLowerCase().includes("nvidia")
  );
  const nvComponents = useMemo(
    () => liveState?.nv_components ?? [],
    [liveState]
  );
  const nvEssentialComponents = useMemo(
    () => nvComponents.filter((c) => c.essential),
    [nvComponents]
  );
  const nvOptionalComponents = useMemo(
    () => nvComponents.filter((c) => !c.essential),
    [nvComponents]
  );
  const nvOptionalPkgCount = useMemo(
    () => nvOptionalComponents.filter((c) => c.category === "Package").length,
    [nvOptionalComponents]
  );
  const nvOptionalSvcTaskCount = useMemo(
    () =>
      nvOptionalComponents.filter(
        (c) => c.category === "Service" || c.category === "Task"
      ).length,
    [nvOptionalComponents]
  );
  const showNvidiaTelemetryRow = Boolean(
    liveState?.nvapi_available ||
      liveState?.nv_telemetry_any_installed ||
      nvComponents.length > 0
  );
  const rebootStaged =
    desiredPayload.vbs_hvci_enabled !== null ||
    desiredPayload.amd_ulps_enabled !== null;
  const nonEmptyCacheDirs = useMemo(
    () => shaderScan?.dirs.filter((d) => d.file_count > 0) ?? [],
    [shaderScan]
  );

  useModalDismiss(modalOpen, applying, () => setModalOpen(false));
  useModalDismiss(nvModalOpen, false, () => setNvModalOpen(false));

  if (loading && !liveState) {
    return (
      <div className="flex h-full min-h-0 min-w-0 w-full items-center justify-center gap-2 text-[12px] text-zinc-400">
        <Loader2 className="h-4 w-4 animate-spin text-violet-400" />
        Reading GPU driver profile capabilities and VBS/HVCI security state...
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col gap-2.5 overflow-hidden">
      {/* Header strip */}
      <div className="mafius-header flex shrink-0 min-w-0 items-center justify-between gap-3">
        <div className="min-w-0">
          <h1 className="truncate">
            GPU Driver Profiles &amp; Core Isolation Security
          </h1>
          <p className="mafius-desc mt-0.5">
            Tune native NVIDIA DRS power/cache profiles, prune optional telemetry, and configure VBS/HVCI Memory Integrity.
          </p>
        </div>

        <div className="flex shrink-0 items-center gap-2">
          {lastSnapshotBanner && (
            <Tooltip side="bottom" content={`Latest verified snapshot: ${lastSnapshotBanner.id}`}>
              <Badge
                tone={lastSnapshotBanner.verified ? "ok" : "danger"}
              >
                <CheckCircle2 className="h-3 w-3 shrink-0" />
                <span className="font-mono max-w-[130px] truncate">{lastSnapshotBanner.id}</span>
              </Badge>
            </Tooltip>
          )}
          <Tooltip
            side="bottom"
            content={
              liveState?.nvapi_available
                ? "Re-query nvapi64.dll DRS profiles, NVIDIA telemetry status, and live VBS/HVCI state"
                : "Re-query GPU driver capabilities and live VBS/HVCI Core Isolation state"
            }
          >
            <Button
              onClick={() => void loadState(customExes, true)}
              disabled={loading || applying || previewLoading}
              className="shrink-0"
            >
              <RefreshCw className={`h-3 w-3 ${loading ? "animate-spin" : ""}`} />
              Read live
            </Button>
          </Tooltip>
        </div>
      </div>

      {/* Main 2-column zero-scroll console */}
      {liveState && (
        <div className="grid min-h-0 min-w-0 flex-1 grid-cols-12 gap-3 overflow-hidden">
          {/* LEFT COLUMN: NVIDIA DRS Profiles & Telemetry */}
          <section className="col-span-7 flex min-h-0 min-w-0 flex-col gap-2 overflow-hidden">
            <div className="flex shrink-0 items-center justify-between gap-2 px-0.5">
              <div className="flex items-center gap-1.5">
                <span className="mafius-icon-well">
                  <Monitor className="h-3.5 w-3.5 text-violet-300" />
                </span>
                <span className="mafius-title">
                  {liveState.nvapi_available
                    ? "NVIDIA Driver Profiles (NVAPI DRS)"
                    : isAmd
                    ? "AMD Radeon Controls (Native Registry)"
                    : "GPU Driver Profiles"}
                </span>
              </div>
              {liveState.gpu_name ? (
                <span className="truncate text-right font-sans tabular-nums text-[10px] text-zinc-400">
                  {liveState.gpu_name}
                </span>
              ) : isAmd && liveState.amd ? (
                <span className="truncate text-right font-sans tabular-nums text-[10px] text-zinc-400">
                  {liveState.amd.adapter_name}
                </span>
              ) : (
                <span className="text-[10.5px] font-medium text-zinc-500">
                  {liveState.gpu_vendor === "intel" ? "Intel (Read-Only)" : "Non-NVIDIA"}
                </span>
              )}
            </div>

            {!liveState.nvapi_available && isAmd && liveState.amd ? (
              <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-hidden">
                {/* AMD ULPS toggle (strictly only editable when EnableUlps already exists) */}
                <Card
                  className={`shrink-0 px-3 py-2.5 ${
                    desiredPayload.amd_ulps_enabled !== null
                      ? "border-violet-500/60"
                      : ""
                  }`}
                >
                  {liveState.amd.ulps_present &&
                  liveState.amd.ulps_enabled !== null ? (
                    <div className="mafius-tweak-row">
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                          <span className="mafius-title">
                            AMD ULPS (Ultra Low Power State)
                          </span>
                          {liveState.amd.ulps_enabled === false ? <StatusCheck /> : (
                            <StatusRecBadge
                              isOptimal={false}
                              liveLabel={
                                liveState.amd.ulps_enabled ? "Enabled" : "Disabled"
                              }
                              recLabel="Disabled"
                              warnWhenSuboptimal={liveState.amd.ulps_enabled === true}
                            />
                          )}
                          <Tooltip
                            side="top"
                            content="Modifies the existing EnableUlps DWORD under the active display adapter registry key (0 = Disabled, 1 = Enabled). Never creates missing keys and never touches EnableUlps_NA. Requires a reboot."
                          >
                            <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                          </Tooltip>
                          <Badge tone="warn">
                            <AlertTriangle className="h-2.5 w-2.5" />
                            Reboot
                          </Badge>
                        </div>
                        <p className="mafius-desc mt-0.5">
                          Prevents aggressive secondary-GPU / low-power sleep transitions that can cause wake-up frame spikes.
                        </p>
                      </div>
                      <ToggleSwitch
                        checked={stagedAmdUlps ?? liveState.amd.ulps_enabled}
                        ariaLabel="AMD ULPS"
                        onChange={setStagedAmdUlps}
                      />
                    </div>
                  ) : (
                    <div className="flex flex-col gap-1">
                      <div className="flex items-center justify-between gap-2">
                        <span className="mafius-title">
                          AMD ULPS (Ultra Low Power State)
                        </span>
                        <Badge tone="neutral">
                          Not Present
                        </Badge>
                      </div>
                      <p className="mafius-desc">
                        EnableUlps does not exist as a DWORD on this adapter. Mafius never creates missing ULPS keys and never modifies EnableUlps_NA.
                      </p>
                    </div>
                  )}
                </Card>

                {/* AMD UMD\ShaderCache selector */}
                <Card
                  className={`shrink-0 px-3 py-2.5 ${
                    desiredPayload.amd_shader_cache_mode !== null
                      ? "border-violet-500/60"
                      : ""
                  }`}
                >
                  {liveState.amd.umd_present ? (
                    <div className="flex flex-col gap-2">
                      <div className="flex items-center justify-between gap-2">
                        <div className="flex min-w-0 items-center gap-1.5">
                          <span className="mafius-title">
                            AMD Shader Cache (UMD)
                          </span>
                          <Badge tone="neutral">
                            {liveState.amd.shader_cache_mode !== null
                              ? `Live: ${amdCacheLabel(liveState.amd.shader_cache_mode)}`
                              : liveState.amd.shader_cache_hex
                              ? `Custom (${liveState.amd.shader_cache_hex})`
                              : "Not Set"}
                          </Badge>
                          <Tooltip
                            side="top"
                            content="Writes REG_BINARY UMD\\ShaderCache: 30 00 (Off), 31 00 (AMD Optimized — driver default), or 32 00 (Always On). Not forced by Load Recommended."
                          >
                            <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                          </Tooltip>
                        </div>
                      </div>
                      <p className="mafius-desc">
                        AMD Optimized lets Adrenalin decide per title; Always On forces disk caching even when a game profile leaves it disabled.
                      </p>
                      <SegmentedControl
                        value={stagedAmdShader ?? -1}
                        ariaLabel="AMD Shader Cache Mode"
                        fullWidth
                        onChange={(val) => setStagedAmdShader(val)}
                        options={[
                          { value: AMD_CACHE_OFF, label: "Off (30 00)" },
                          { value: AMD_CACHE_OPTIMIZED, label: "AMD Optimized (31 00)" },
                          { value: AMD_CACHE_ALWAYS_ON, label: "Always On (32 00)" },
                        ]}
                      />
                    </div>
                  ) : (
                    <div className="flex flex-col gap-1">
                      <div className="flex items-center justify-between gap-2">
                        <span className="mafius-title">
                          AMD Shader Cache (UMD)
                        </span>
                        <Badge tone="neutral">
                          No UMD Key
                        </Badge>
                      </div>
                      <p className="mafius-desc">
                        The UMD subkey was not found under this display adapter. Mafius refuses to create it automatically.
                      </p>
                    </div>
                  )}
                </Card>

                {/* AMD safety & scope card */}
                <Card className="flex min-h-0 flex-1 flex-col justify-between gap-2 px-3.5 py-3">
                  <div className="flex flex-col gap-2">
                    <div className="flex items-center gap-1.5">
                      <Info className="h-3.5 w-3.5 text-violet-300" />
                      <span className="mafius-title">Adapter Scope &amp; Safety</span>
                    </div>
                    <p className="mafius-desc">
                      Changes target only the active discrete Radeon registry instance through Preview, Snapshot, and verified readback. Exact previous DWORD / REG_BINARY values are restored on rollback.
                    </p>
                    <div className="rounded-md border border-white/[0.05] bg-raised px-2.5 py-1.5 font-mono text-[10px] text-zinc-400 break-all">
                      HKLM\{liveState.amd.adapter_path}
                    </div>
                  </div>
                  <div className="flex items-center justify-between border-t border-white/[0.05] pt-2 text-[10px] text-zinc-500">
                    <span>Vendor mode</span>
                    <span>AMD native · NVAPI skipped</span>
                  </div>
                </Card>
              </div>
            ) : !liveState.nvapi_available ? (
              <Card className="flex min-h-0 flex-1 flex-col justify-between gap-3 px-4 py-3.5">
                <div className="flex flex-col gap-2.5">
                  <div className="flex items-center gap-2">
                    <span className="mafius-icon-well">
                      <Info className="h-3.5 w-3.5 text-violet-300" />
                    </span>
                    <div className="min-w-0">
                      <div className="mafius-title">
                        {hasNvidiaGpuName
                          ? "NVIDIA Driver Interface Not Ready"
                          : "NVIDIA DRS Profiles Not Applicable"}
                      </div>
                      {liveState.gpu_name && (
                        <div className="font-sans tabular-nums text-[10px] text-zinc-400">
                          Detected adapter: {liveState.gpu_name}
                        </div>
                      )}
                    </div>
                  </div>
                  <p className="mafius-desc">
                    {hasNvidiaGpuName
                      ? "An NVIDIA GPU was detected, but nvapi64.dll could not be initialized. Install or reinstall the GeForce driver to enable native DRS power and shader cache tuning."
                      : "Native NVAPI DRS driver profile controls (Global Power Management, Shader Disk Cache, and per-game overrides) apply exclusively to NVIDIA GPUs. Use AMD Software: Adrenalin Edition or Intel Graphics Software for vendor-specific driver settings."}
                  </p>
                  <div className="flex flex-col gap-1.5 pt-1">
                    <div className="flex items-center justify-between gap-2 rounded-md bg-raised px-2.5 py-1.5 text-[11px]">
                      <span className="text-zinc-300">Core Isolation (VBS / HVCI)</span>
                      <span className="inline-flex shrink-0 items-center gap-1 font-sans tabular-nums text-[10px] font-medium text-emerald-300">
                        <CheckCircle2 className="h-3 w-3" />
                        Active
                      </span>
                    </div>
                    <div className="flex items-center justify-between gap-2 rounded-md bg-raised px-2.5 py-1.5 text-[11px]">
                      <span className="text-zinc-300">HAGS &amp; Windowed Optimizations</span>
                      <span className="font-sans tabular-nums text-[10px] text-zinc-400">
                        Gaming &amp; Scheduler tab
                      </span>
                    </div>
                    <div className="flex items-center justify-between gap-2 rounded-md bg-raised px-2.5 py-1.5 text-[11px]">
                      <span className="text-zinc-300">GPU MSI Mode &amp; IRQ Affinity</span>
                      <span className="font-sans tabular-nums text-[10px] text-zinc-400">
                        IRQ &amp; Affinity tab
                      </span>
                    </div>
                  </div>
                </div>
                <div className="flex items-center justify-between border-t border-white/[0.05] pt-2 text-[10px] text-zinc-500">
                  <span>Vendor scope</span>
                  <span>Zero vendor-specific registry hacks applied</span>
                </div>
              </Card>
            ) : (
              <>
                {/* Global Power Management */}
                <Card
                  className={`mafius-tweak-row shrink-0 px-3 py-2 ${
                    stagedPower !== liveState.global_power_mode
                      ? "border-violet-500/60"
                      : ""
                  }`}
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <span className="mafius-title">
                        Global Power Management
                      </span>
                      {liveState.global_power_mode === NV_POWER_NORMAL ? <StatusCheck /> : (
                        <StatusRecBadge
                          isOptimal={false}
                          liveLabel={
                            liveState.global_power_mode === NV_POWER_MAX_PERF
                              ? "Max Perf"
                              : liveState.global_power_mode === NV_POWER_ADAPTIVE
                              ? "Adaptive"
                              : "Normal"
                          }
                          recLabel="Normal"
                        />
                      )}
                      <Tooltip
                        side="top"
                        content="NVDRS Base Profile setting 0x1057EB71 (5 = Normal, 0 = Adaptive, 1 = Prefer Max Performance). Keeping Global on Normal preserves low idle wattage and temps while per-game overrides boost targeted games."
                      >
                        <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                      </Tooltip>
                    </div>
                    <p className="mafius-desc mt-0.5">
                      Normal keeps desktop idle clocks sane; use per-game overrides below for max boost.
                    </p>
                  </div>
                  <SegmentedControl
                    value={stagedPower}
                    ariaLabel="Global Power Management"
                    onChange={setStagedPower}
                    options={[
                      { value: NV_POWER_NORMAL, label: "Normal", recommended: true },
                      { value: NV_POWER_ADAPTIVE, label: "Adaptive" },
                      { value: NV_POWER_MAX_PERF, label: "Max Perf" },
                    ]}
                  />
                </Card>

                {/* Global Shader Disk Cache Size */}
                <Card
                  className={`mafius-tweak-row shrink-0 px-3 py-2 ${
                    stagedShader !== liveState.shader_cache_size
                      ? "border-violet-500/60"
                      : ""
                  }`}
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <span className="mafius-title">
                        Global Shader Cache Size
                      </span>
                      {liveState.shader_cache_size === SHADER_10GB ? <StatusCheck /> : (
                        <StatusRecBadge
                          isOptimal={false}
                          liveLabel={
                            liveState.shader_cache_size === SHADER_UNLIMITED
                              ? "Unlimited"
                              : liveState.shader_cache_size === SHADER_10GB
                              ? "10 GB"
                              : "Default"
                          }
                          recLabel="10 GB"
                        />
                      )}
                      <Tooltip
                        side="top"
                        content="NVDRS Base Profile setting 0x00AC8497 (plus ensures 0x00198FFF = 1 enabled). 10 GB prevents repeated shader recompilation stutter without unbounded disk usage."
                      >
                        <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                      </Tooltip>
                    </div>
                    <p className="mafius-desc mt-0.5">
                      Larger disk cache cuts mid-game shader compilation hitching on DX12/Vulkan titles.
                    </p>
                  </div>
                  <SegmentedControl
                    value={stagedShader}
                    ariaLabel="Global Shader Cache Size"
                    onChange={setStagedShader}
                    options={[
                      { value: SHADER_DEFAULT, label: "Default" },
                      { value: SHADER_10GB, label: "10 GB", recommended: true },
                      { value: SHADER_UNLIMITED, label: "Unlimited" },
                    ]}
                  />
                </Card>

                {/* Per-Game Max Perf Overrides */}
                <Card className="flex min-h-0 flex-col gap-2 overflow-hidden px-3 py-2">
                  <div className="flex shrink-0 items-center justify-between gap-2">
                    <div className="flex items-center gap-1.5">
                      <Gamepad2 className="h-3.5 w-3.5 text-violet-400" />
                      <span className="mafius-title">
                        Per-Game Max Perf Overrides
                      </span>
                      <Tooltip
                        side="top"
                        content="Sets 0x1057EB71 = 1 (Prefer Max Performance) ONLY on the selected game's DRS app profile. Toggling OFF deletes the override so it inherits Global."
                      >
                        <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                      </Tooltip>
                    </div>
                    <span className="text-[10.5px] text-zinc-500">
                      Highlighted = max performance
                    </span>
                  </div>

                  {/* Preset + custom chips */}
                  <div className="mafius-inner-scroll flex min-h-0 flex-wrap content-start gap-1.5 overflow-y-auto pr-0.5">
                    {liveState.game_overrides.map((game) => {
                      const active = stagedGames[game.exe_name] ?? game.current_max_perf;
                      const dirty = active !== game.current_max_perf;
                      return (
                        <Tooltip
                          key={game.exe_name}
                          side="top"
                          content={`${game.profile_name} (${game.exe_name}) — Live: ${
                            game.current_max_perf ? "Max Perf" : "Inherit Global"
                          }`}
                        >
                          <Button aria-pressed={active}
                            onClick={() =>
                              setStagedGames((prev) => ({
                                ...prev,
                                [game.exe_name]: !active,
                              }))
                            }
                            className={dirty ? "ring-1 ring-violet-400/50" : ""}
                          >
                            <span className="font-mono text-[10.5px] font-semibold">
                              {game.exe_name}
                            </span>
                          </Button>
                        </Tooltip>
                      );
                    })}
                  </div>

                  {quickAdds.length > 0 && (
                    <div className="flex shrink-0 flex-wrap items-center gap-1.5">
                      <span className="mr-1 text-[11px] text-zinc-400">Quick add</span>
                      {quickAdds.map(([name, exe]) => (
                        <Tooltip key={exe} content={exe}>
                          <Button
                            className="h-6 px-2 text-[10.5px]"
                            onClick={() => handleAddCustomExe(exe)}
                          >
                            <Plus size={11} /> {name}
                          </Button>
                        </Tooltip>
                      ))}
                    </div>
                  )}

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
                        className="h-7 min-w-0 flex-1 rounded-[7px] border border-line bg-black/40 px-2.5 font-mono text-[10.5px] text-zinc-100 placeholder:text-zinc-500 focus:border-violet-500/60 focus:outline-none"
                      />
                      <Button
                        onClick={() => handleAddCustomExe()}
                        className="shrink-0"
                      >
                        <Plus className="h-3 w-3" />
                        Add exe
                      </Button>
                    </div>
                    {customError && (
                      <span className="text-[10px] text-rose-300">{customError}</span>
                    )}
                  </div>
                </Card>
              </>
            )}

            {/* Compact NVIDIA Component Manager row */}
            {showNvidiaTelemetryRow && (
              <Card
                className={`mafius-tweak-row shrink-0 px-3 py-2 ${
                  liveState.nv_telemetry_any_installed &&
                  stagedTelDisabled !== liveState.nv_telemetry_all_disabled
                    ? "border-violet-500/60"
                    : ""
                }`}
              >
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="mafius-title">
                      NVIDIA Component Manager
                    </span>
                    {!liveState.nv_telemetry_any_installed ||
                    liveState.nv_telemetry_all_disabled ? (
                      <StatusCheck tooltip="Zero optional NVIDIA telemetry services or tasks are active." />
                    ) : (
                      <StatusRecBadge
                        isOptimal={false}
                        liveLabel="Telemetry On"
                        recLabel="Disabled"
                        warnWhenSuboptimal
                      />
                    )}
                    <Tooltip
                      side="top"
                      content="Inspect essential locked driver components (Driver, Display Container LS, PhysX) alongside optional telemetry services (NvTelemetryContainer, FvSvc), scheduled tasks, and user-space packages."
                    >
                      <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                    </Tooltip>
                  </div>
                  <p className="mafius-desc mt-0.5 truncate">
                    {nvEssentialComponents.length} essential locked ·{" "}
                    {nvOptionalSvcTaskCount === 0 && nvOptionalPkgCount === 0
                      ? "No optional telemetry or bloat packages detected"
                      : `${nvOptionalSvcTaskCount} optional svc/task(s)${
                          nvOptionalPkgCount > 0
                            ? ` · ${nvOptionalPkgCount} package(s)`
                            : ""
                        }`}
                  </p>
                </div>
                <div className="flex shrink-0 items-center gap-2">
                  <Button
                    onClick={() => setNvModalOpen(true)}
                    className="!h-6 !px-2 !text-[10.5px]"
                  >
                    Inspect
                  </Button>
                  {liveState.nv_telemetry_any_installed && (
                    <ToggleSwitch
                      checked={!stagedTelDisabled}
                      ariaLabel="NVIDIA optional telemetry services and tasks"
                      onChange={(enabled) => setStagedTelDisabled(!enabled)}
                    />
                  )}
                </div>
              </Card>
            )}
          </section>

          {/* RIGHT COLUMN: Core Isolation (VBS / HVCI) */}
          <section className="col-span-5 flex min-h-0 min-w-0 flex-col gap-2 overflow-hidden">
            <div className="flex shrink-0 items-center justify-between gap-2 px-0.5">
              <div className="flex items-center gap-1.5">
                <span className="mafius-icon-well">
                  <ShieldCheck className="h-3.5 w-3.5 text-violet-300" />
                </span>
                <span className="mafius-title">
                  Core Isolation (VBS / HVCI)
                </span>
              </div>
              <Tooltip
                side="bottom"
                content="Toggling EnableVirtualizationBasedSecurity and HypervisorEnforcedCodeIntegrity\Enabled always requires a full Windows reboot."
              >
                <Badge tone="warn">
                  <AlertTriangle className="h-2.5 w-2.5" />
                  Reboot
                </Badge>
              </Tooltip>
            </div>

            {/* Live Hardware/OS status pills */}
            <div className="grid shrink-0 grid-cols-2 gap-2">
              <Card className="flex flex-col items-start gap-1 px-3 py-2">
                <span className="text-[11px] font-medium text-zinc-500">
                  VBS Live State
                </span>
                <Badge tone={(liveState.vbs_running_cim ?? liveState.vbs_enabled_reg) ? "accent" : "neutral"}>
                  {(liveState.vbs_running_cim ?? liveState.vbs_enabled_reg)
                    ? "VBS Running"
                    : "VBS Off"}
                </Badge>
              </Card>
              <Card className="flex flex-col items-start gap-1 px-3 py-2">
                <span className="text-[11px] font-medium text-zinc-500">
                  HVCI Live State
                </span>
                <Badge tone={(liveState.hvci_running_cim ?? liveState.hvci_enabled_reg) ? "accent" : "neutral"}>
                  {(liveState.hvci_running_cim ?? liveState.hvci_enabled_reg)
                    ? "HVCI Running"
                    : "HVCI Off"}
                </Badge>
              </Card>
            </div>

            {/* Clean Memory Integrity segmented toggle */}
            <Card
              className={`flex shrink-0 flex-col gap-2 px-3 py-2 ${
                stagedVbsOn !== liveState.vbs_hvci_enabled
                  ? "border-violet-500/60"
                  : ""
              }`}
            >
              <div className="mafius-tweak-row">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="mafius-title">
                      Memory Integrity
                    </span>
                    {!liveState.vbs_hvci_enabled ? <StatusCheck /> : (
                      <StatusRecBadge
                        isOptimal={false}
                        liveLabel={liveState.vbs_hvci_enabled ? "On" : "Off"}
                        recLabel="Off"
                        warnWhenSuboptimal={liveState.vbs_hvci_enabled}
                      />
                    )}
                    <Tooltip
                      side="top"
                      content="Atomically toggles EnableVirtualizationBasedSecurity & HypervisorEnforcedCodeIntegrity\Enabled. Disabling removes hypervisor overhead for lower latency. Note: some enforced Vanguard accounts may require HVCI ON."
                    >
                      <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                    </Tooltip>
                  </div>
                  <p className="mafius-desc mt-0.5">
                    {stagedVbsOn
                      ? "Kernel isolation enabled via Windows hypervisor."
                      : "Removes hypervisor overhead for lower latency. Note: some enforced Vanguard accounts require HVCI ON."}
                  </p>
                </div>
                <ToggleSwitch
                  checked={stagedVbsOn}
                  ariaLabel="VBS / HVCI Memory Integrity"
                  onChange={setStagedVbsOn}
                />
              </div>
            </Card>

            {/* Windows Update Driver Guardrail */}
            <Card
              className={`flex shrink-0 flex-col gap-1.5 px-3 py-2 ${
                stagedWuExclude !== liveState.wu_exclude_drivers_enabled
                  ? "border-violet-500/60"
                  : ""
              }`}
            >
              <div className="mafius-tweak-row">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="mafius-title">
                      Exclude WU Drivers
                    </span>
                    {!liveState.windows_is_home ? (
                      liveState.wu_exclude_drivers_enabled ? <StatusCheck /> : (
                        <StatusRecBadge
                          isOptimal={false}
                          liveLabel={liveState.wu_exclude_drivers_enabled ? "On" : "Off"}
                          recLabel="On"
                        />
                      )
                    ) : (
                      <Tooltip
                        side="top"
                        content={`Detected ${liveState.windows_edition_name ?? "Windows Home"}. Home editions may ignore Windows Update Group Policy keys like ExcludeWUDriversInQualityUpdate.`}
                      >
                        <Badge tone="neutral">
                          Home SKU
                        </Badge>
                      </Tooltip>
                    )}
                    <Tooltip
                      side="top"
                      content={
                        <div className="flex flex-col gap-0.5 text-[10.5px]">
                          <span>
                            Prevents Windows Update quality updates from overwriting GPU/chipset/NIC drivers.
                          </span>
                          <span className="font-mono text-[10px] text-violet-300">
                            HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate::ExcludeWUDriversInQualityUpdate
                          </span>
                          {liveState.windows_is_home && (
                            <span className="text-amber-300">
                              Note: Windows 11 Home may ignore Windows Update policy keys.
                            </span>
                          )}
                        </div>
                      }
                    >
                      <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                    </Tooltip>
                  </div>
                  <p className="mafius-desc mt-0.5">
                    Blocks Windows Update from silently overwriting vendor GPU or chipset drivers.
                  </p>
                </div>
                <ToggleSwitch
                  checked={stagedWuExclude}
                  ariaLabel="Exclude Driver Updates from Windows Update"
                  onChange={setStagedWuExclude}
                  tooltip={stagedWuExclude ? "Windows default (allow WU driver updates)" : liveState.windows_is_home
                        ? "Writes ExcludeWUDriversInQualityUpdate=1 (Home edition may ignore this policy)"
                        : "Recommended: excludes drivers from Windows Update quality updates"}
                />
              </div>
              {liveState.windows_is_home && (
                <p className="text-[10.5px] leading-snug text-amber-300/90">
                  {liveState.windows_edition_name ?? "Windows 11 Home"} detected — Home editions may ignore Windows Update policy keys.
                </p>
              )}
            </Card>

            {/* Clean balanced Universal Shader Cache Cleaner card */}
            <Card className="flex shrink-0 flex-col gap-1.5 px-3 py-2">
              <div className="flex items-center justify-between gap-2">
                <div className="flex min-w-0 items-center gap-1.5">
                  <span className="mafius-icon-well">
                    <Eraser className="h-3.5 w-3.5 text-violet-300" />
                  </span>
                  <span className="mafius-title">Universal Shader Cache</span>
                  <Tooltip
                    side="top"
                    content="Clears files inside the 8 allowlisted %LOCALAPPDATA% shader cache directories (D3DSCache, NVIDIA, AMD, Intel). Preserves parent folders, skips locked files, and never deletes game saves. Expect brief shader recompilation on next game launch."
                  >
                    <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                  </Tooltip>
                </div>
                <Tooltip side="top" content="Rescan %LOCALAPPDATA% shader cache folders">
                  <Button
                    aria-label="Rescan shader caches"
                    disabled={shaderScanning || shaderCleaning}
                    onClick={() => void loadShaderScan(true)}
                    className="!h-6 !w-6 !p-0"
                  >
                    <RefreshCw
                      className={`h-3 w-3 ${shaderScanning ? "animate-spin" : ""}`}
                    />
                  </Button>
                </Tooltip>
              </div>

              <div className="flex items-center justify-between gap-2 rounded-md border border-white/[0.05] bg-raised px-2.5 py-1.5">
                <div className="min-w-0">
                  <div className="flex items-baseline gap-1.5 font-sans tabular-nums">
                    <span className="mafius-title">
                      {shaderScanning && !shaderScan
                        ? "—"
                        : `${(shaderScan?.total_mb ?? 0).toLocaleString(undefined, {
                            minimumFractionDigits: 1,
                            maximumFractionDigits: 1,
                          })} MB`}
                    </span>
                    <span className="text-[10.5px] text-zinc-400">reclaimable</span>
                  </div>
                  <div className="flex items-center gap-1.5 font-sans text-[10px] text-zinc-500 tabular-nums">
                    <span>
                      {(shaderScan?.total_files ?? 0).toLocaleString()} file
                      {(shaderScan?.total_files ?? 0) === 1 ? "" : "s"}
                    </span>
                    {nonEmptyCacheDirs.length > 0 && (
                      <>
                        <span className="text-zinc-600">·</span>
                        <Tooltip
                          side="top"
                          content={
                            <div className="flex flex-col gap-0.5 font-sans tabular-nums text-[10px]">
                              {nonEmptyCacheDirs.map((d) => (
                                <div
                                  key={d.rel_path}
                                  className="flex items-center justify-between gap-3"
                                >
                                  <span className="text-zinc-300">{d.label}</span>
                                  <span className="text-zinc-400 tabular-nums">
                                    {(d.total_bytes / 1_048_576).toFixed(1)} MB ({d.file_count})
                                  </span>
                                </div>
                              ))}
                            </div>
                          }
                        >
                          <span className="cursor-default text-violet-300/85">
                            {nonEmptyCacheDirs.length} folder
                            {nonEmptyCacheDirs.length === 1 ? "" : "s"}
                          </span>
                        </Tooltip>
                      </>
                    )}
                  </div>
                </div>

                <Tooltip
                  side="top"
                  content="Deletes cached shader files only (parent folders preserved, locked files skipped). Expect brief shader recompilation on next game launch."
                >
                  <Button
                    onClick={() => void handleCleanCaches()}
                    disabled={
                      shaderCleaning ||
                      shaderScanning ||
                      (shaderScan?.total_files ?? 0) === 0
                    }
                    className="!h-7 shrink-0 !px-2.5 !text-[11px]"
                  >
                    {shaderCleaning ? (
                      <Loader2 className="h-3 w-3 animate-spin" />
                    ) : (
                      <Eraser className="h-3 w-3" />
                    )}
                    {shaderCleaning ? "Cleaning..." : "Clean Caches"}
                  </Button>
                </Tooltip>
              </div>

              {lastCleanResult && (
                <div className="truncate font-sans text-[10px] text-zinc-400 tabular-nums">
                  {lastCleanResult.message}
                </div>
              )}
            </Card>

            {/* Clean balanced System Security Notes card */}
            <Card className="mafius-inner-scroll flex min-h-0 flex-1 flex-col justify-between gap-1.5 overflow-y-auto px-3 py-2">
              <div className="flex flex-col gap-1.5">
                <div className="flex items-center gap-1.5">
                  <ShieldCheck className="h-3.5 w-3.5 text-violet-400" />
                  <span className="mafius-title">System Security Notes</span>
                </div>
                <p className="mafius-desc">
                  Core display container services and installed kernel anti-cheat drivers remain permanently protected and are never stopped or disabled.
                </p>

                <div className="flex flex-col gap-1.5 pt-0.5">
                  <div className="flex items-center justify-between gap-2 rounded-md bg-raised px-2.5 py-1.5">
                    <span className="break-all font-sans tabular-nums text-[10px] text-zinc-300">
                      {showNvidiaTelemetryRow
                        ? "NvDisplay.ContainerLocalSystem"
                        : "Display & GPU Driver Services"}
                    </span>
                    <span className="inline-flex shrink-0 items-center gap-1 text-[10px] font-medium text-emerald-300">
                      <Lock className="h-2.5 w-2.5" />
                      Protected
                    </span>
                  </div>

                  <div className="flex items-center justify-between gap-2 rounded-md bg-raised px-2.5 py-1.5">
                    <span className="font-sans tabular-nums text-[10px] text-zinc-300">
                      {liveState.anti_cheat_names.length > 0
                        ? liveState.anti_cheat_names.join(" · ")
                        : "vgk / vgc / EAC / BattlEye"}
                    </span>
                    <span className="inline-flex shrink-0 items-center gap-1 text-[10px] font-medium text-zinc-400">
                      <Lock className="h-2.5 w-2.5 text-violet-300" />
                      {liveState.anti_cheat_names.length > 0 ? "Detected" : "None"}
                    </span>
                  </div>
                </div>
              </div>

              <div className="flex shrink-0 items-center justify-between gap-2 border-t border-white/[0.05] pt-1.5 text-[10px] text-zinc-500">
                <span>Rollback safety</span>
                <span>
                  Snapshot restores VBS/HVCI
                </span>
              </div>
            </Card>
          </section>
        </div>
      )}

      {/* Bottom Action Bar */}
      <footer className="mafius-dock min-w-0">
        <div className="flex min-w-0 items-center gap-2">
          <Tooltip
            side="top"
            content={
              liveState?.nvapi_available
                ? `Stages Normal Global Power, 10 GB Shader Cache, NVIDIA telemetry cleanup${
                    vanguardPresent ? "" : ", Memory Integrity OFF"
                  }${
                    liveState.windows_is_home ? "" : ", and Exclude WU Drivers ON"
                  }.${
                    vanguardPresent
                      ? " Leaves Memory Integrity unchanged while Riot Vanguard is detected."
                      : ""
                  }`
                : isAmd && liveState?.amd?.ulps_present
                ? `Stages AMD ULPS Disabled${
                    vanguardPresent ? "" : ", Memory Integrity OFF"
                  }${
                    liveState.windows_is_home ? "" : ", and Exclude WU Drivers ON"
                  }. Leaves AMD Shader Cache untouched.`
                : `${
                    vanguardPresent
                      ? "Keeps Memory Integrity unchanged while Riot Vanguard is detected"
                      : "Stages Memory Integrity OFF"
                  }${
                    liveState?.windows_is_home ? "" : " and Exclude WU Drivers ON"
                  }.`
            }
          >
            <Button
              disabled={applying || previewLoading}
              onClick={handleLoadRecommended}
              className="shrink-0"
            >
              <Sparkles className="h-3.5 w-3.5 text-violet-300" />
              Load recommended
            </Button>
          </Tooltip>
          <Button variant="ghost"
            onClick={handleResetStaged}
            disabled={stagedChangeCount === 0 || applying || previewLoading}
            className="shrink-0"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            Reset staged
          </Button>
          <span className="hidden truncate pl-1 text-[11px] text-zinc-400 xl:inline">
            {stagedChangeCount === 0
              ? "All staged GPU & security settings match live state."
              : `${stagedChangeCount} change${stagedChangeCount === 1 ? "" : "s"} staged${
                  rebootStaged ? " · reboot required." : " · snapshot protected."
                }`}
          </span>
        </div>

        <Button variant={stagedChangeCount > 0 ? "primary" : "secondary"}
          type="button"
          onClick={handleOpenPreview}
          disabled={previewLoading || stagedChangeCount === 0}
          className="shrink-0"
        >
          {previewLoading ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          ) : (
            <ShieldCheck className="h-3.5 w-3.5" />
          )}
          Preview &amp; apply ({stagedChangeCount}{" "}
          {stagedChangeCount === 1 ? "change" : "changes"})
        </Button>
      </footer>

      {/* Dry-Run Diff Modal */}
      {modalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-label="Dry-Run GPU and Security Diff Preview"
          onClick={(e) => {
            if (e.target === e.currentTarget && !applying) setModalOpen(false);
          }}
        >
          <div className="flex max-h-[82vh] w-full max-w-3xl flex-col overflow-hidden rounded-2xl border border-violet-500/35 bg-card shadow-[0_0_60px_rgba(147,51,234,0.2)]">
            <div className="flex shrink-0 items-center justify-between border-b border-white/[0.08] bg-raised px-5 py-3.5">
              <div>
                <h2 className="mafius-title">
                  {applyResult
                    ? "Verification Report"
                    : "Dry-Run GPU & Security Diff"}
                </h2>
                <p className="mt-0.5 text-[11px] text-zinc-400">
                  {applyResult
                    ? applyResult.snapshot_id
                      ? `Snapshot saved: ${applyResult.snapshot_id}${
                          applyResult.reboot_required ? " · Reboot required." : ""
                        }`
                      : "No modifications were required."
                    : `Review exact NVAPI DRS IDs, registry paths, and reboot flags (${diffs.length} item${
                        diffs.length === 1 ? "" : "s"
                      }).`}
                </p>
              </div>
              <button
                type="button"
                disabled={applying}
                onClick={() => setModalOpen(false)}
                aria-label="Close diff modal"
                className="rounded-lg p-1.5 text-zinc-400 transition enabled:cursor-pointer enabled:hover:bg-white/10 enabled:hover:text-zinc-100 disabled:cursor-not-allowed disabled:opacity-40"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="mafius-inner-scroll flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-4">
              {!applyResult ? (
                <>
                  {isNative && !isAdmin && diffs.length > 0 && (
                    <div className="flex items-center gap-2 rounded-xl border border-amber-500/40 bg-amber-500/10 px-3.5 py-2.5 text-[11px] text-amber-200">
                      <AlertTriangle className="h-4 w-4 shrink-0 text-amber-400" />
                      <span>
                        Administrator elevation is required to modify NVIDIA telemetry services,
                        scheduled tasks, AMD Radeon driver registry values, and VBS/HVCI registry keys.
                      </span>
                    </div>
                  )}

                  {needsVanguardAck && diffs.length > 0 && (
                    <div className="flex flex-col gap-2 rounded-xl border border-amber-500/40 bg-amber-500/10 px-3.5 py-2.5 text-[11.5px] text-amber-200">
                      <div className="flex items-start gap-2">
                        <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-amber-400" />
                        <div className="leading-snug">
                          <span className="font-semibold text-amber-100">
                            Riot Vanguard VAN:RESTRICTION Warning:
                          </span>{" "}
                          Disabling VBS / HVCI (Memory Integrity) can cause Riot Vanguard to block
                          VALORANT or League of Legends from launching on accounts that enforce HVCI
                          until re-enabled and rebooted.
                        </div>
                      </div>
                      <label className="flex cursor-pointer items-center gap-2 pl-6 text-[11px] font-medium text-amber-100 select-none">
                        <input
                          type="checkbox"
                          checked={vanguardAck}
                          disabled={applying}
                          onChange={(e) => setVanguardAck(e.target.checked)}
                          className="h-3.5 w-3.5 shrink-0 cursor-pointer accent-amber-400"
                        />
                        <span>
                          I understand the Riot Vanguard VAN:RESTRICTION risk and want to disable VBS/HVCI.
                        </span>
                      </label>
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
                        className="flex flex-col gap-1.5 rounded-xl border border-white/[0.08] bg-raised px-3.5 py-2.5"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <div className="flex min-w-0 items-center gap-2">
                            <Badge tone="accent">
                              {d.target.startsWith("NVDRS_")
                                ? "NVDRS"
                                : d.target.startsWith("TASK::")
                                ? "TASK"
                                : d.hive}
                            </Badge>
                            <span className="truncate text-[12px] font-semibold text-zinc-100">
                              {d.tweak_label}
                            </span>
                            <span className="truncate font-mono text-[10px] text-zinc-400">
                              {d.value_name}
                            </span>
                          </div>
                          {d.requires_reboot && (
                            <Badge tone="warn">
                              <AlertTriangle className="h-2.5 w-2.5" />
                              Reboot
                            </Badge>
                          )}
                        </div>
                        <div className="truncate font-mono text-[10px] text-zinc-500">
                          {d.path}
                        </div>
                        <div className="flex flex-wrap items-center gap-2 font-sans tabular-nums text-[10px]">
                          <span className="text-zinc-400"><DiffValue value={d.current_display} /></span>
                          <span className="text-violet-400">→</span>
                          <span className="break-all text-violet-300"><DiffValue value={d.proposed_display} /></span>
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
                        VBS/HVCI or AMD ULPS changes take effect after a full Windows reboot.
                      </span>
                    </div>
                  )}
                  {applyResult.results.map((r, idx) => (
                    <div
                      key={idx}
                      className="flex items-center justify-between gap-2 rounded-xl border border-white/[0.08] bg-raised px-3.5 py-2"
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
                          <div className="truncate font-mono text-[10px] text-zinc-500">
                            {r.target}
                          </div>
                        </div>
                      </div>
                      <Badge
                        tone={r.ok ? "ok" : "danger"}
                      >
                        {formatStatus(r.status)}
                      </Badge>
                    </div>
                  ))}
                </>
              )}
            </div>

            <div className="flex shrink-0 items-center justify-between border-t border-white/[0.08] bg-raised px-5 py-3">
              <span className="text-[11px] text-zinc-400">
                {applyResult
                  ? `${applyResult.results.filter((r) => r.ok).length}/${applyResult.results.length} verified read-after-write`
                  : "Atomic snapshot captures NVDRS settings, registry DWORDs, and task states."}
              </span>
              <div className="flex items-center gap-2">
                {!applyResult ? (
                  <>
                    <Button variant="ghost"
                      disabled={applying}
                      onClick={() => setModalOpen(false)}

                    >
                      Cancel
                    </Button>
                    <Button variant="primary"
                      onClick={handleConfirmApply}
                      disabled={
                        applying ||
                        diffs.length === 0 ||
                        (needsVanguardAck && !vanguardAck)
                      }

                    >
                      {applying ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <ShieldCheck className="h-3.5 w-3.5" />
                      )}
                      {applying ? "Applying..." : "Confirm & snapshot apply"}
                    </Button>
                  </>
                ) : (
                  <Button
                    onClick={() => setModalOpen(false)}

                  >
                    Done
                  </Button>
                )}
              </div>
            </div>
          </div>
        </div>
      )}

      {/* NVIDIA Component Manager Inspect Modal */}
      {nvModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-label="NVIDIA Component Manager"
          onClick={(e) => {
            if (e.target === e.currentTarget) setNvModalOpen(false);
          }}
        >
          <div className="flex max-h-[82vh] w-full max-w-2xl flex-col overflow-hidden rounded-2xl border border-violet-500/35 bg-card shadow-[0_0_60px_rgba(147,51,234,0.2)]">
            <div className="flex shrink-0 items-center justify-between border-b border-white/[0.08] bg-raised px-5 py-3.5">
              <div>
                <h2 className="mafius-title">NVIDIA Component Manager</h2>
                <p className="mt-0.5 text-[11px] text-zinc-400">
                  Essential driver components are permanently locked. Optional services and tasks use transactional rollback snapshots.
                </p>
              </div>
              <button
                type="button"
                onClick={() => setNvModalOpen(false)}
                aria-label="Close NVIDIA component inspector"
                className="cursor-pointer rounded-lg p-1.5 text-zinc-400 transition hover:bg-white/10 hover:text-zinc-100"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="mafius-inner-scroll flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-4">
              {/* Section 1: Essential Locked */}
              <div className="flex flex-col gap-1.5">
                <div className="flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wider text-zinc-400">
                  <Lock className="h-3 w-3 text-emerald-400" />
                  Essential Driver Components (Locked)
                </div>
                {nvEssentialComponents.length === 0 ? (
                  <div className="rounded-xl border border-dashed border-white/[0.1] px-3.5 py-4 text-[11.5px] text-zinc-500">
                    No essential NVIDIA driver entries detected.
                  </div>
                ) : (
                  nvEssentialComponents.map((comp) => (
                    <div
                      key={comp.id}
                      className="flex items-center justify-between gap-3 rounded-xl border border-white/[0.08] bg-raised px-3.5 py-2.5"
                    >
                      <div className="flex min-w-0 items-start gap-2.5">
                        <Lock className="mt-0.5 h-3.5 w-3.5 shrink-0 text-emerald-400" />
                        <div className="min-w-0">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span className="text-[12px] font-semibold text-zinc-100">
                              {comp.name}
                            </span>
                            <Badge tone="neutral">{comp.category}</Badge>
                          </div>
                          <div className="mt-0.5 text-[11px] text-zinc-400">
                            {comp.detail}
                          </div>
                        </div>
                      </div>
                      <Badge tone="ok">Protected</Badge>
                    </div>
                  ))
                )}
              </div>

              {/* Section 2: Optional Services, Tasks & Packages */}
              <div className="flex flex-col gap-1.5">
                <div className="flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wider text-zinc-400">
                  Optional Services, Tasks &amp; Packages
                </div>
                {nvOptionalComponents.length === 0 ? (
                  <div className="rounded-xl border border-dashed border-white/[0.1] px-3.5 py-6 text-center text-[11.5px] text-zinc-400">
                    Clean install — no optional NVIDIA telemetry or bloat detected
                  </div>
                ) : (
                  nvOptionalComponents.map((comp) => (
                    <div
                      key={comp.id}
                      className="flex items-center justify-between gap-3 rounded-xl border border-white/[0.08] bg-raised px-3.5 py-2.5"
                    >
                      <div className="min-w-0">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <span className="truncate text-[12px] font-semibold text-zinc-100">
                            {comp.name}
                          </span>
                          <Badge tone="neutral">{comp.category}</Badge>
                        </div>
                        <div className="mt-0.5 text-[11px] text-zinc-400">
                          {comp.detail}
                        </div>
                        <div className="mt-0.5 truncate font-mono text-[10px] text-zinc-500">
                          {comp.target}
                        </div>
                      </div>
                      {comp.enabled === null ? (
                        <Badge tone="neutral">Read-Only</Badge>
                      ) : comp.enabled ? (
                        <Badge tone="warn">Enabled</Badge>
                      ) : (
                        <Badge tone="ok">Disabled</Badge>
                      )}
                    </div>
                  ))
                )}
              </div>
            </div>

            <div className="flex shrink-0 items-center justify-between border-t border-white/[0.08] bg-raised px-5 py-3">
              <span className="text-[11px] text-zinc-400">
                DriverStore files are never deleted directly. Toggle optional services/tasks from the main card.
              </span>
              <Button onClick={() => setNvModalOpen(false)}>Done</Button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
