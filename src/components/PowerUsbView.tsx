import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Cable,
  CheckCircle2,
  Cpu,
  Info,
  Loader2,
  Lock,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Sparkles,
  Usb,
  X,
  XCircle,
  Zap,
} from "lucide-react";
import type {
  ApplyPowerTweaksResult,
  PowerTweaksDesired,
  PowerTweaksState,
  TweakDiffItem,
} from "../types";
import {
  applyPowerTweaks,
  getCachedPowerTweaksState,
  getPowerTweaksState,
  previewPowerTweaks,
} from "../lib/api";
import { Tooltip } from "./Tooltip";
import { RecSegmentedControl, StatusRecBadge } from "./TweakControls";

interface PowerUsbViewProps {
  isAdmin: boolean;
  isNative: boolean;
  onApplied: (result: ApplyPowerTweaksResult) => void;
  onNotify: (tone: "success" | "warning" | "error", message: string) => void;
}

const GUID_INFO = {
  subProcessor: "54533251-82be-4824-96c1-47b60b740d00",
  minState: "893dee8e-2bef-41e0-89c6-b55d0929964c",
  epp: "36687f9e-e3a5-4dbf-b1dc-15eb381c6863",
  perfCheck: "4d2b0152-7d5c-498b-88e2-34345392a2c5",
  coreParking: "0cc5b647-c1df-4637-891a-dec35c318583",
  idleDisable: "5d76a2ca-e8c0-402f-a133-2158492d58ad",
  subPcie: "501a4d13-42af-4429-9fd1-a8218c268e20",
  aspm: "ee12f906-d277-404b-b6da-e5fa1a576df5",
  subUsb: "2a737441-1930-4402-8d77-b2bebba308a3",
  usbSuspend: "48e6b7a6-50f5-4782-a5d4-53bb8f07e226",
};

function stateToDesired(s: PowerTweaksState): PowerTweaksDesired {
  return {
    ensure_mafius_plan: s.is_using_mafius_plan,
    min_processor_state: s.min_processor_state,
    epp: s.epp,
    perf_check_interval_ms: s.perf_check_interval_ms,
    core_parking_min_cores: s.core_parking_min_cores,
    idle_disable: s.idle_disable,
    pcie_aspm: s.pcie_aspm,
    usb_selective_suspend: s.usb_selective_suspend,
    usb_enhanced_pm_off: s.usb_enhanced_pm_all_off,
  };
}

function buildRecommended(state: PowerTweaksState): PowerTweaksDesired {
  return {
    ensure_mafius_plan: true,
    min_processor_state: 100,
    epp: 0,
    perf_check_interval_ms: 5000,
    core_parking_min_cores: state.core_parking_locked
      ? state.core_parking_min_cores
      : 100,
    // Keep C-States enabled (0) in recommended preset to protect PBO/Turbo boost & temps.
    idle_disable: 0,
    pcie_aspm: 0,
    usb_selective_suspend: 0,
    usb_enhanced_pm_off: true,
  };
}

interface SegmentedOption<T extends string | number | boolean> {
  value: T;
  label: string;
  recommended?: boolean;
  warning?: boolean;
  disabled?: boolean;
  tooltip?: string;
}

interface SegmentedControlProps<T extends string | number | boolean> {
  value: T;
  options: SegmentedOption<T>[];
  onChange: (next: T) => void;
  ariaLabel: string;
  disabled?: boolean;
}

function SegmentedControl<T extends string | number | boolean>({
  value,
  options,
  onChange,
  ariaLabel,
  disabled = false,
}: SegmentedControlProps<T>) {
  return (
    <RecSegmentedControl
      value={value}
      options={options}
      onChange={onChange}
      ariaLabel={ariaLabel}
      disabled={disabled}
    />
  );
}

export function PowerUsbView({
  isAdmin,
  isNative,
  onApplied,
  onNotify,
}: PowerUsbViewProps) {
  const initialCached = useMemo(() => getCachedPowerTweaksState(), []);
  const [liveState, setLiveState] = useState<PowerTweaksState | null>(
    () => initialCached
  );
  const [staged, setStaged] = useState<PowerTweaksDesired | null>(() =>
    initialCached ? stateToDesired(initialCached) : null
  );
  const [loading, setLoading] = useState(() => !initialCached);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [applying, setApplying] = useState(false);

  const [modalOpen, setModalOpen] = useState(false);
  const [devicesModalOpen, setDevicesModalOpen] = useState(false);
  const [diffs, setDiffs] = useState<TweakDiffItem[]>([]);
  const [applyResult, setApplyResult] =
    useState<ApplyPowerTweaksResult | null>(null);
  const [lastSnapshotBanner, setLastSnapshotBanner] = useState<{
    id: string;
    verified: boolean;
  } | null>(null);

  const loadState = useCallback(async (forceRefresh = false) => {
    setLoading(true);
    try {
      const s = await getPowerTweaksState(forceRefresh);
      setLiveState(s);
      setStaged(stateToDesired(s));
    } catch (err) {
      onNotify(
        "error",
        err instanceof Error
          ? err.message
          : "Failed to read power plan and USB/PCIe state"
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
    if (staged.ensure_mafius_plan && !liveState.is_using_mafius_plan) count++;
    if (staged.min_processor_state !== liveState.min_processor_state) count++;
    if (staged.epp !== liveState.epp) count++;
    const effectiveCheck =
      staged.min_processor_state >= 100 ? staged.perf_check_interval_ms : 15;
    if (effectiveCheck !== liveState.perf_check_interval_ms) count++;
    if (
      !liveState.core_parking_locked &&
      staged.core_parking_min_cores !== liveState.core_parking_min_cores
    ) {
      count++;
    }
    if (staged.idle_disable !== liveState.idle_disable) count++;
    if (staged.pcie_aspm !== liveState.pcie_aspm) count++;
    if (staged.usb_selective_suspend !== liveState.usb_selective_suspend)
      count++;

    if (staged.usb_enhanced_pm_off) {
      count += liveState.usb_devices.filter((d) => d.raw_value !== 0).length;
    } else {
      count += liveState.usb_devices.filter((d) => d.raw_value === 0).length;
    }
    return count;
  }, [liveState, staged]);

  const handleOpenPreview = useCallback(async () => {
    if (!staged) return;
    setPreviewLoading(true);
    setApplyResult(null);
    try {
      const items = await previewPowerTweaks(staged);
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
  }, [staged, onNotify]);

  const handleConfirmApply = useCallback(async () => {
    if (!staged) return;
    setApplying(true);
    try {
      const stamp = new Date().toISOString().slice(11, 19);
      const result = await applyPowerTweaks(
        staged,
        `Power & USB/PCIe (${stamp} UTC)`
      );
      setApplyResult(result);
      setLiveState(result.updated_state);
      setStaged(stateToDesired(result.updated_state));
      if (result.snapshot_id) {
        setLastSnapshotBanner({
          id: result.snapshot_id,
          verified: result.all_verified,
        });
      }
      onApplied(result);
      if (result.all_verified) {
        onNotify(
          result.reboot_required ? "warning" : "success",
          result.reboot_required
            ? `Applied & verified (${result.results.length} changes). Replug USB devices or reboot for hardware PM changes.`
            : `Applied & verified ${result.results.length} power setting(s).`
        );
      } else {
        onNotify(
          "error",
          "One or more power/USB changes failed read-after-write verification."
        );
      }
    } catch (err) {
      onNotify(
        "error",
        err instanceof Error
          ? err.message
          : "Failed to apply power & USB/PCIe tweaks"
      );
    } finally {
      setApplying(false);
    }
  }, [staged, onApplied, onNotify]);

  const statusBadge = (
    isOptimal: boolean,
    liveLabel: string,
    recLabel: string,
    warn = false
  ) => (
    <StatusRecBadge
      isOptimal={isOptimal}
      liveLabel={liveLabel}
      recLabel={recLabel}
      warnWhenSuboptimal={warn}
    />
  );

  const visibleDevices = useMemo(
    () => (liveState ? liveState.usb_devices.slice(0, 5) : []),
    [liveState]
  );

  const usbPendingCount = useMemo(() => {
    if (!liveState || !staged) return 0;
    return staged.usb_enhanced_pm_off
      ? liveState.usb_devices.filter((d) => d.raw_value !== 0).length
      : liveState.usb_devices.filter((d) => d.raw_value === 0).length;
  }, [liveState, staged]);

  if (loading && !liveState) {
    return (
      <div className="flex h-full min-h-0 min-w-0 w-full items-center justify-center gap-2 text-[12px] text-zinc-400">
        <Loader2 className="h-4 w-4 animate-spin text-purple-400" />
        Reading active power plan, CPU idle policy, PCIe ASPM, and USB power devices...
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col gap-2.5 overflow-hidden">
      {/* Header strip */}
      <div className="flex shrink-0 min-w-0 items-center justify-between gap-3 border-b border-white/[0.06] pb-2">
        <div className="min-w-0">
          <h1 className="truncate text-[15px] font-semibold tracking-wide text-zinc-100">
            Power Plan, CPU Idle Guardrails, PCIe ASPM &amp; USB Power
          </h1>
          <p className="mt-0.5 truncate text-[11px] text-zinc-400">
            Clones your plan into a dedicated Mafius profile so stock Windows power plans stay untouched. AC settings only.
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
            content="Re-read active power plan AC indices and USB device power flags"
          >
            <button
              type="button"
              onClick={() => void loadState(true)}
              disabled={loading}
              className="inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-white/[0.09] bg-[#0c0b14] px-2.5 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-zinc-200 transition hover:border-purple-500/40 hover:bg-purple-500/10 disabled:opacity-50"
            >
              <RefreshCw
                className={`h-3 w-3 ${loading ? "animate-spin" : ""}`}
              />
              READ LIVE
            </button>
          </Tooltip>
        </div>
      </div>

      {/* Main 2-column zero-scroll workspace */}
      {liveState && staged && (
        <div className="grid min-h-0 min-w-0 flex-1 grid-cols-2 gap-3 overflow-hidden">
          {/* LEFT COLUMN: Power Plan & CPU Idle Policy */}
          <div className="flex min-h-0 min-w-0 flex-col gap-2 overflow-hidden">
            <div className="flex shrink-0 items-center justify-between px-0.5">
              <div className="flex items-center gap-1.5">
                <Cpu className="h-3.5 w-3.5 text-purple-400" />
                <span className="text-[11px] font-semibold uppercase tracking-[0.12em] text-zinc-300">
                  Power Plan &amp; CPU Idle Policy
                </span>
              </div>
              <span className="font-mono-tech text-[10px] text-zinc-500">
                AC Index Only
              </span>
            </div>

            {/* Active Power Plan Card */}
            <div
              className={`shrink-0 rounded-xl border bg-[#0c0b14]/90 px-3.5 py-2 transition ${
                staged.ensure_mafius_plan && !liveState.is_using_mafius_plan
                  ? "border-purple-500/65 shadow-[0_0_16px_rgba(147,51,234,0.18)]"
                  : "border-white/[0.08] hover:border-purple-500/35"
              }`}
            >
              <div className="flex items-center justify-between gap-2.5">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <Zap className="h-3.5 w-3.5 shrink-0 text-purple-400" />
                    <span className="truncate text-[12px] font-semibold text-zinc-100">
                      Active Power Plan
                    </span>
                    <Tooltip
                      side="top"
                      content={
                        <span className="font-mono-tech text-[10px]">
                          Active GUID: {liveState.active_scheme_guid}
                          {liveState.mafius_plan_guid
                            ? ` · Mafius GUID: ${liveState.mafius_plan_guid}`
                            : " · Will clone active scheme into Mafius Performance"}
                        </span>
                      }
                    >
                      <span className="inline-flex shrink-0 items-center gap-1 rounded-md border border-emerald-500/35 bg-emerald-500/10 px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold text-emerald-300">
                        {liveState.active_scheme_name}
                        <Info className="h-2.5 w-2.5" />
                      </span>
                    </Tooltip>
                  </div>
                  <p className="mt-0.5 truncate text-[10px] text-zinc-400">
                    {liveState.mafius_plan_exists
                      ? "Dedicated Mafius Performance plan detected — reused with zero duplicates."
                      : "Clones your active scheme safely instead of mutating stock Windows plans."}
                  </p>
                </div>
                <SegmentedControl
                  value={staged.ensure_mafius_plan}
                  ariaLabel="Power plan target"
                  onChange={(next) =>
                    setStaged((prev) =>
                      prev ? { ...prev, ensure_mafius_plan: next } : prev
                    )
                  }
                  options={[
                    { value: false, label: "Keep Current" },
                    {
                      value: true,
                      label: liveState.mafius_plan_exists
                        ? "Use Mafius Plan"
                        : "Create Mafius",
                      recommended: true,
                      tooltip:
                        "Clones a dedicated Mafius Performance plan with USB 3 Link PM off, NVMe/disk idle off, 100% idle thresholds, deep sleep off, no PC sleep (10 min display off), and C-States kept enabled for peak Turbo/PBO boost.",
                    },
                  ]}
                />
              </div>
            </div>

            {/* Min Processor State */}
            <div
              className={`flex min-h-0 flex-1 flex-col justify-center rounded-xl border bg-[#0c0b14]/90 px-3.5 py-2 transition ${
                staged.min_processor_state !== liveState.min_processor_state
                  ? "border-purple-500/65 shadow-[0_0_16px_rgba(147,51,234,0.16)]"
                  : "border-white/[0.08] hover:border-purple-500/35"
              }`}
            >
              <div className="flex items-center justify-between gap-2.5">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="text-[12px] font-semibold text-zinc-100">
                      Min Processor State
                    </span>
                    {statusBadge(
                      liveState.min_processor_state >= 100,
                      `${liveState.min_processor_state}%`,
                      "100%"
                    )}
                    <Tooltip
                      side="top"
                      content={`Subgroup ${GUID_INFO.subProcessor} · PROCTHROTTLEMIN (${GUID_INFO.minState})`}
                    >
                      <Info className="h-3 w-3 shrink-0 text-purple-400/70" />
                    </Tooltip>
                  </div>
                  <p className="mt-0.5 truncate text-[10px] text-zinc-400">
                    Prevents aggressive downclocking between game frames while plugged into AC power.
                  </p>
                </div>
                <SegmentedControl
                  value={staged.min_processor_state >= 100 ? 100 : 5}
                  ariaLabel="Min Processor State"
                  onChange={(next) =>
                    setStaged((prev) =>
                      prev
                        ? {
                            ...prev,
                            min_processor_state: next,
                            perf_check_interval_ms:
                              next >= 100 ? prev.perf_check_interval_ms : 15,
                          }
                        : prev
                    )
                  }
                  options={[
                    { value: 5, label: "5%" },
                    { value: 100, label: "100%", recommended: true },
                  ]}
                />
              </div>
            </div>

            {/* Energy Perf Preference (EPP) */}
            <div
              className={`flex min-h-0 flex-1 flex-col justify-center rounded-xl border bg-[#0c0b14]/90 px-3.5 py-2 transition ${
                staged.epp !== liveState.epp
                  ? "border-purple-500/65 shadow-[0_0_16px_rgba(147,51,234,0.16)]"
                  : "border-white/[0.08] hover:border-purple-500/35"
              }`}
            >
              <div className="flex items-center justify-between gap-2.5">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="text-[12px] font-semibold text-zinc-100">
                      Energy Perf Preference
                    </span>
                    {statusBadge(
                      liveState.epp === 0,
                      liveState.epp === 0 ? "0" : `${liveState.epp}`,
                      "0"
                    )}
                    <Tooltip
                      side="top"
                      content={`CPPC / SpeedShift bias. PERFEPP (${GUID_INFO.epp}). 0 favors peak boost latency; 50 balances power.`}
                    >
                      <Info className="h-3 w-3 shrink-0 text-purple-400/70" />
                    </Tooltip>
                  </div>
                  <p className="mt-0.5 truncate text-[10px] text-zinc-400">
                    Tells CPU firmware to prioritize immediate clock boost over energy savings.
                  </p>
                </div>
                <SegmentedControl
                  value={staged.epp}
                  ariaLabel="Energy Perf Preference"
                  onChange={(next) =>
                    setStaged((prev) => (prev ? { ...prev, epp: next } : prev))
                  }
                  options={[
                    { value: 0, label: "0 MAX", recommended: true },
                    { value: 50, label: "50 BAL" },
                  ]}
                />
              </div>
            </div>

            {/* Perf Check Interval */}
            <div
              className={`flex min-h-0 flex-1 flex-col justify-center rounded-xl border bg-[#0c0b14]/90 px-3.5 py-2 transition ${
                staged.perf_check_interval_ms !==
                liveState.perf_check_interval_ms
                  ? "border-purple-500/65 shadow-[0_0_16px_rgba(147,51,234,0.16)]"
                  : "border-white/[0.08] hover:border-purple-500/35"
              }`}
            >
              <div className="flex items-center justify-between gap-2.5">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="text-[12px] font-semibold text-zinc-100">
                      Perf Check Interval
                    </span>
                    {statusBadge(
                      liveState.perf_check_interval_ms >= 5000,
                      `${liveState.perf_check_interval_ms} ms`,
                      "5000 ms"
                    )}
                    <Tooltip
                      side="top"
                      content={`PERFCHECK (${GUID_INFO.perfCheck}). 5000 ms lowers timer polling overhead and is only staged alongside Min Processor State = 100%.`}
                    >
                      <Info className="h-3 w-3 shrink-0 text-purple-400/70" />
                    </Tooltip>
                  </div>
                  <p className="mt-0.5 truncate text-[10px] text-zinc-400">
                    {staged.min_processor_state >= 100
                      ? "Pairs with Min State 100% to cut unnecessary power-state polling."
                      : "Locked to 15 ms while Min State is 5% so clock ramp stays responsive."}
                  </p>
                </div>
                <SegmentedControl
                  value={
                    staged.min_processor_state >= 100 &&
                    staged.perf_check_interval_ms >= 5000
                      ? 5000
                      : 15
                  }
                  disabled={staged.min_processor_state < 100}
                  ariaLabel="Perf Check Interval"
                  onChange={(next) =>
                    setStaged((prev) =>
                      prev ? { ...prev, perf_check_interval_ms: next } : prev
                    )
                  }
                  options={[
                    { value: 15, label: "15 ms" },
                    {
                      value: 5000,
                      label: "5000 ms",
                      recommended: true,
                      tooltip:
                        staged.min_processor_state < 100
                          ? "Requires Min Processor State = 100%"
                          : "Low-overhead polling interval",
                    },
                  ]}
                />
              </div>
            </div>

            {/* Core Parking */}
            <div
              className={`flex min-h-0 flex-1 flex-col justify-center rounded-xl border bg-[#0c0b14]/90 px-3.5 py-2 transition ${
                liveState.core_parking_locked
                  ? "border-amber-500/40 bg-amber-500/[0.03]"
                  : staged.core_parking_min_cores !==
                    liveState.core_parking_min_cores
                  ? "border-purple-500/65 shadow-[0_0_16px_rgba(147,51,234,0.16)]"
                  : "border-white/[0.08] hover:border-purple-500/35"
              }`}
            >
              <div className="flex items-center justify-between gap-2.5">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="text-[12px] font-semibold text-zinc-100">
                      Core Parking
                    </span>
                    {liveState.core_parking_locked ? (
                      <Tooltip
                        side="top"
                        content={
                          liveState.core_parking_lock_reason ??
                          "Locked by CPU topology guard."
                        }
                      >
                        <span className="inline-flex shrink-0 items-center gap-1 rounded-md border border-amber-500/45 bg-amber-500/15 px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold uppercase text-amber-300">
                          <Lock className="h-2.5 w-2.5" />
                          LOCKED
                        </span>
                      </Tooltip>
                    ) : (
                      statusBadge(
                        liveState.core_parking_min_cores >= 100,
                        liveState.core_parking_min_cores >= 100
                          ? "OFF"
                          : "DEFAULT",
                        "OFF"
                      )
                    )}
                    <Tooltip
                      side="top"
                      content={`CPMINCORES (${GUID_INFO.coreParking}). Safe on single-CCD CPUs (e.g. 9800X3D). Automatically locked on dual-CCD X3D and Intel hybrid P/E CPUs.`}
                    >
                      <Info className="h-3 w-3 shrink-0 text-purple-400/70" />
                    </Tooltip>
                  </div>
                  <p className="mt-0.5 truncate text-[10px] text-zinc-400">
                    {liveState.core_parking_locked
                      ? "Protected: dual-CCD X3D / Intel hybrid CPUs rely on parking for scheduling."
                      : "Keeps all cores awake on single-CCD CPUs for consistent frame pacing."}
                  </p>
                </div>
                <SegmentedControl
                  value={staged.core_parking_min_cores >= 100 ? 100 : 5}
                  disabled={liveState.core_parking_locked}
                  ariaLabel="Core Parking"
                  onChange={(next) =>
                    setStaged((prev) =>
                      prev ? { ...prev, core_parking_min_cores: next } : prev
                    )
                  }
                  options={[
                    { value: 5, label: "Default" },
                    {
                      value: 100,
                      label: "OFF",
                      recommended: !liveState.core_parking_locked,
                      tooltip: liveState.core_parking_locked
                        ? "Blocked by CPU topology guard"
                        : "Disables core parking (100% min unparked)",
                    },
                  ]}
                />
              </div>
            </div>

            {/* CPU C-States (IDLEDISABLE) */}
            <div
              className={`flex min-h-0 flex-1 flex-col justify-center rounded-xl border bg-[#0c0b14]/90 px-3.5 py-2 transition ${
                staged.idle_disable !== 0
                  ? "border-amber-500/55 bg-amber-500/[0.04]"
                  : staged.idle_disable !== liveState.idle_disable
                  ? "border-purple-500/65 shadow-[0_0_16px_rgba(147,51,234,0.16)]"
                  : "border-white/[0.08] hover:border-purple-500/35"
              }`}
            >
              <div className="flex items-center justify-between gap-2.5">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="text-[12px] font-semibold text-zinc-100">
                      CPU C-States (Idle Sleep)
                    </span>
                    {statusBadge(
                      liveState.idle_disable === 0,
                      liveState.idle_disable === 0 ? "ENABLED" : "DISABLED",
                      "ENABLED",
                      liveState.idle_disable !== 0
                    )}
                    {staged.idle_disable !== 0 && (
                      <span className="inline-flex shrink-0 items-center gap-0.5 rounded-md border border-amber-500/45 bg-amber-500/15 px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold text-amber-300">
                        <AlertTriangle className="h-2.5 w-2.5" />
                        OPT-IN
                      </span>
                    )}
                    <Tooltip
                      side="top"
                      content={`IDLEDISABLE (${GUID_INFO.idleDisable}). Recommended ENABLED (0). Disabling C-States can lower peak PBO/Turbo boost clocks and raise idle temps & wattage.`}
                    >
                      <Info className="h-3 w-3 shrink-0 text-purple-400/70" />
                    </Tooltip>
                  </div>
                  <p
                    className={`mt-0.5 truncate text-[10px] ${
                      staged.idle_disable !== 0
                        ? "text-amber-300/90"
                        : "text-zinc-400"
                    }`}
                  >
                    {staged.idle_disable !== 0
                      ? "Warning: may reduce peak PBO/Turbo boost clocks and increase idle heat/wattage."
                      : "Recommended enabled — lets idle cores sleep so active cores hit max boost clocks."}
                  </p>
                </div>
                <SegmentedControl
                  value={staged.idle_disable !== 0 ? 1 : 0}
                  ariaLabel="CPU C-States"
                  onChange={(next) =>
                    setStaged((prev) =>
                      prev ? { ...prev, idle_disable: next } : prev
                    )
                  }
                  options={[
                    { value: 0, label: "ENABLED", recommended: true },
                    { value: 1, label: "DISABLED", warning: true },
                  ]}
                />
              </div>
            </div>
          </div>

          {/* RIGHT COLUMN: PCIe & USB Power Management */}
          <div className="flex min-h-0 min-w-0 flex-col gap-2.5 overflow-hidden">
            <div className="flex shrink-0 items-center justify-between px-0.5">
              <div className="flex items-center gap-1.5">
                <Cable className="h-3.5 w-3.5 text-purple-400" />
                <span className="text-[11px] font-semibold uppercase tracking-[0.12em] text-zinc-300">
                  PCIe &amp; USB Power Management
                </span>
              </div>
              <span className="font-mono-tech text-[10px] text-zinc-500">
                Link &amp; Peripheral Latency
              </span>
            </div>

            {/* PCIe ASPM */}
            <div
              className={`shrink-0 rounded-xl border bg-[#0c0b14]/90 px-3.5 py-2.5 transition ${
                staged.pcie_aspm !== liveState.pcie_aspm
                  ? "border-purple-500/65 shadow-[0_0_16px_rgba(147,51,234,0.16)]"
                  : "border-white/[0.08] hover:border-purple-500/35"
              }`}
            >
              <div className="flex items-start justify-between gap-3">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="text-[13px] font-semibold text-zinc-100">
                      PCIe Link State Power Mgmt (ASPM)
                    </span>
                    {statusBadge(
                      liveState.pcie_aspm === 0,
                      liveState.pcie_aspm === 0
                        ? "OFF"
                        : liveState.pcie_aspm === 1
                        ? "MOD"
                        : "MAX",
                      "OFF"
                    )}
                    <Tooltip
                      side="top"
                      content={`Subgroup ${GUID_INFO.subPcie} · ASPM (${GUID_INFO.aspm}). 0=Off, 1=Moderate, 2=Max Savings.`}
                    >
                      <Info className="h-3.5 w-3.5 shrink-0 text-purple-400/70" />
                    </Tooltip>
                  </div>
                  <p className="mt-1 text-[11px] leading-snug text-zinc-400">
                    Stops PCIe lanes for GPUs, NVMe drives, and NICs from dropping into low-power sleep states and introducing wake latency.
                  </p>
                </div>
              </div>
                    <div className="flex items-center justify-between gap-2 border-t border-white/[0.05] pt-2">
                <SegmentedControl
                  value={
                    staged.pcie_aspm === 0
                      ? 0
                      : staged.pcie_aspm === 1
                      ? 1
                      : 2
                  }
                  ariaLabel="PCIe ASPM"
                  onChange={(next) =>
                    setStaged((prev) =>
                      prev ? { ...prev, pcie_aspm: next } : prev
                    )
                  }
                  options={[
                    { value: 0, label: "OFF", recommended: true },
                    { value: 1, label: "MODERATE" },
                    { value: 2, label: "MAX" },
                  ]}
                />
              </div>
            </div>

            {/* USB Selective Suspend */}
            <div
              className={`shrink-0 rounded-xl border bg-[#0c0b14]/90 px-3.5 py-2.5 transition ${
                staged.usb_selective_suspend !== liveState.usb_selective_suspend
                  ? "border-purple-500/65 shadow-[0_0_16px_rgba(147,51,234,0.16)]"
                  : "border-white/[0.08] hover:border-purple-500/35"
              }`}
            >
              <div className="flex items-start justify-between gap-3">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <Usb className="h-3.5 w-3.5 shrink-0 text-purple-400" />
                    <span className="text-[13px] font-semibold text-zinc-100">
                      USB Selective Suspend
                    </span>
                    {statusBadge(
                      liveState.usb_selective_suspend === 0,
                      liveState.usb_selective_suspend === 0 ? "OFF" : "ON",
                      "OFF"
                    )}
                    <Tooltip
                      side="top"
                      content={`Subgroup ${GUID_INFO.subUsb} · USBSELECTIVESUSPEND (${GUID_INFO.usbSuspend}). Global power plan flag.`}
                    >
                      <Info className="h-3.5 w-3.5 shrink-0 text-purple-400/70" />
                    </Tooltip>
                  </div>
                  <p className="mt-1 text-[11px] leading-snug text-zinc-400">
                    Prevents Windows from suspending idle USB hubs, mice, keyboards, and wireless dongles during gameplay.
                  </p>
                </div>
                <SegmentedControl
                  value={staged.usb_selective_suspend === 0 ? 0 : 1}
                  ariaLabel="USB Selective Suspend"
                  onChange={(next) =>
                    setStaged((prev) =>
                      prev ? { ...prev, usb_selective_suspend: next } : prev
                    )
                  }
                  options={[
                    { value: 0, label: "OFF", recommended: true },
                    { value: 1, label: "ON" },
                  ]}
                />
              </div>
            </div>

            {/* Per-Device USB Enhanced Power Management */}
            <div
              className={`flex min-h-0 flex-1 flex-col justify-between overflow-hidden rounded-xl border bg-[#0c0b14]/90 px-3.5 py-2.5 transition ${
                usbPendingCount > 0
                  ? "border-purple-500/65 shadow-[0_0_16px_rgba(147,51,234,0.16)]"
                  : "border-white/[0.08] hover:border-purple-500/35"
              }`}
            >
              <div className="flex shrink-0 items-start justify-between gap-3">
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="text-[13px] font-semibold text-zinc-100">
                      USB Device Enhanced Power Mgmt
                    </span>
                    <Tooltip
                      side="top"
                      content="HKLM\\SYSTEM\\CurrentControlSet\\Enum\\USB\\...\\Device Parameters\\EnhancedPowerManagementEnabled. Filtered strictly to Root Hubs, xHCI controllers, and HID input devices."
                    >
                      <span>
                        <StatusRecBadge
                          isOptimal={liveState.usb_enhanced_pm_all_off}
                          liveLabel={`${liveState.usb_enhanced_pm_disabled_count}/${liveState.usb_devices.length} OFF`}
                          recLabel="ALL OFF"
                          warnWhenSuboptimal={!liveState.usb_enhanced_pm_all_off}
                        />
                      </span>
                    </Tooltip>
                  </div>
                  <p className="mt-0.5 text-[10px] text-zinc-400">
                    Disables per-device sleep on USB Root Hubs, xHCI controllers, and gaming HID devices.
                  </p>
                </div>
                <SegmentedControl
                  value={staged.usb_enhanced_pm_off}
                  ariaLabel="USB Device Enhanced Power Management"
                  onChange={(next) =>
                    setStaged((prev) =>
                      prev ? { ...prev, usb_enhanced_pm_off: next } : prev
                    )
                  }
                  options={[
                    { value: true, label: "OFF", recommended: true },
                    { value: false, label: "DEFAULT" },
                  ]}
                />
              </div>

              {/* Compact zero-scroll preview list */}
              <div className="mt-2 flex min-h-0 flex-1 flex-col gap-1 overflow-hidden">
                {liveState.usb_devices.length === 0 ? (
                  <div className="flex flex-1 items-center justify-center rounded-lg border border-dashed border-white/[0.08] text-[11px] text-zinc-500">
                    No matching USB Hub / xHCI / HID devices detected.
                  </div>
                ) : (
                  visibleDevices.map((dev) => {
                    const isOff = dev.raw_value === 0;
                    return (
                      <div
                        key={dev.instance_id}
                        className="flex min-w-0 items-center justify-between gap-2 rounded-lg border border-white/[0.06] bg-[#08080e] px-2.5 py-1.5"
                      >
                        <div className="flex min-w-0 items-center gap-2">
                          <span className="shrink-0 rounded border border-purple-500/30 bg-purple-500/10 px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold uppercase text-purple-300">
                            {dev.service}
                          </span>
                          <Tooltip side="top" content={dev.instance_id}>
                            <span className="truncate text-[11px] text-zinc-200">
                              {dev.device_name}
                            </span>
                          </Tooltip>
                        </div>
                        <span
                          className={`shrink-0 rounded border px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold uppercase ${
                            isOff
                              ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                              : dev.raw_value === null
                              ? "border-white/[0.08] bg-white/[0.03] text-zinc-400"
                              : "border-amber-500/35 bg-amber-500/10 text-amber-300"
                          }`}
                        >
                          {isOff
                            ? "OFF"
                            : dev.raw_value === null
                            ? "DEFAULT"
                            : "ON"}
                        </span>
                      </div>
                    );
                  })
                )}
              </div>

              {/* Footer */}
              <div className="mt-2 flex shrink-0 items-center justify-between gap-2 border-t border-white/[0.05] pt-1.5 text-[10px] text-zinc-500">
                <span className="inline-flex items-center gap-1 truncate text-amber-300/80">
                  <AlertTriangle className="h-3 w-3 shrink-0" />
                  Replug USB devices or reboot to apply to active hardware.
                </span>
                {liveState.usb_devices.length > 0 && (
                  <button
                    type="button"
                    onClick={() => setDevicesModalOpen(true)}
                    className="shrink-0 cursor-pointer rounded-md border border-purple-500/35 bg-purple-500/10 px-2 py-0.5 font-mono-tech text-[9px] font-semibold uppercase text-purple-200 transition hover:bg-purple-500/20"
                  >
                    VIEW DEVICES ({liveState.usb_devices.length})
                  </button>
                )}
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Bottom Action & Dry-Run Diff Bar */}
      <footer className="flex shrink-0 min-w-0 items-center justify-between gap-3 rounded-xl border border-white/[0.08] bg-[#0c0b14]/90 px-3.5 py-2">
        <div className="flex min-w-0 items-center gap-2">
          <button
            type="button"
            onClick={() => liveState && setStaged(buildRecommended(liveState))}
            className="inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-purple-500/35 bg-purple-500/10 px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-purple-200 transition hover:border-purple-400/55 hover:bg-purple-500/20"
          >
            <Sparkles className="h-3.5 w-3.5 text-purple-300" />
            LOAD RECOMMENDED
          </button>
          <button
            type="button"
            onClick={() => liveState && setStaged(stateToDesired(liveState))}
            disabled={stagedDiffCount === 0}
            className="inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-white/[0.09] bg-white/[0.03] px-2.5 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-zinc-300 transition hover:border-white/20 hover:bg-white/[0.06] disabled:cursor-not-allowed disabled:opacity-40"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            RESET STAGED
          </button>
          <span className="hidden truncate pl-1 text-[11px] text-zinc-400 xl:inline">
            {stagedDiffCount === 0
              ? "All staged power settings match live Windows state."
              : `${stagedDiffCount} change${stagedDiffCount === 1 ? "" : "s"} staged — zero writes until confirmed.`}
          </span>
        </div>

        <button
          type="button"
          onClick={handleOpenPreview}
          disabled={previewLoading || stagedDiffCount === 0}
          className="inline-flex shrink-0 cursor-pointer items-center gap-2 rounded-lg bg-gradient-to-r from-purple-600 to-violet-600 px-4 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-white shadow-[0_0_20px_rgba(147,51,234,0.28)] transition hover:from-purple-500 hover:to-violet-500 disabled:cursor-not-allowed disabled:opacity-40 disabled:shadow-none"
        >
          {previewLoading ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          ) : (
            <ShieldCheck className="h-3.5 w-3.5" />
          )}
          PREVIEW &amp; APPLY ({stagedDiffCount}{" "}
          {stagedDiffCount === 1 ? "CHANGE" : "CHANGES"})
        </button>
      </footer>

      {/* All USB Devices Modal */}
      {devicesModalOpen && liveState && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-label="Detected USB Power Devices"
        >
          <div className="flex max-h-[80vh] w-full max-w-2xl flex-col overflow-hidden rounded-2xl border border-purple-500/35 bg-[#0c0b14] shadow-[0_0_60px_rgba(147,51,234,0.2)]">
            <div className="flex shrink-0 items-center justify-between border-b border-white/[0.08] bg-[#08080e] px-5 py-3">
              <div>
                <h2 className="text-[14px] font-semibold text-zinc-100">
                  Detected USB Hubs, xHCI Controllers &amp; HID Devices
                </h2>
                <p className="mt-0.5 text-[11px] text-zinc-400">
                  Storage, printers, webcams, audio, and Bluetooth devices are excluded automatically.
                </p>
              </div>
              <button
                type="button"
                onClick={() => setDevicesModalOpen(false)}
                aria-label="Close devices list"
                className="rounded-lg p-1.5 text-zinc-400 transition hover:bg-white/10 hover:text-zinc-100"
              >
                <X className="h-4 w-4" />
              </button>
            </div>
            <div className="lf-inner-scroll flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto p-4">
              {liveState.usb_devices.map((dev) => {
                const isOff = dev.raw_value === 0;
                return (
                  <div
                    key={dev.instance_id}
                    className="flex items-center justify-between gap-3 rounded-xl border border-white/[0.08] bg-[#08080e] px-3.5 py-2"
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="shrink-0 rounded border border-purple-500/35 bg-purple-500/10 px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold uppercase text-purple-300">
                          {dev.service}
                        </span>
                        <span className="truncate text-[12px] font-medium text-zinc-100">
                          {dev.device_name}
                        </span>
                      </div>
                      <div className="mt-0.5 truncate font-mono-tech text-[10px] text-zinc-500">
                        {dev.instance_id}
                      </div>
                    </div>
                    <span
                      className={`shrink-0 rounded-md border px-2 py-0.5 font-mono-tech text-[9px] font-semibold uppercase ${
                        isOff
                          ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                          : dev.raw_value === null
                          ? "border-white/[0.08] bg-white/[0.03] text-zinc-400"
                          : "border-amber-500/35 bg-amber-500/10 text-amber-300"
                      }`}
                    >
                      {isOff
                        ? "OFF (0)"
                        : dev.raw_value === null
                        ? "DEFAULT"
                        : `ON (${dev.raw_value})`}
                    </span>
                  </div>
                );
              })}
            </div>
            <div className="flex shrink-0 justify-end border-t border-white/[0.08] bg-[#08080e] px-5 py-2.5">
              <button
                type="button"
                onClick={() => setDevicesModalOpen(false)}
                className="rounded-lg bg-gradient-to-r from-purple-600 to-violet-600 px-4 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-white hover:from-purple-500 hover:to-violet-500"
              >
                CLOSE
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Dry-Run Diff Modal */}
      {modalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-label="Dry-Run Power and USB Diff Preview"
        >
          <div className="flex max-h-[82vh] w-full max-w-3xl flex-col overflow-hidden rounded-2xl border border-purple-500/35 bg-[#0c0b14] shadow-[0_0_60px_rgba(147,51,234,0.2)]">
            <div className="flex shrink-0 items-center justify-between border-b border-white/[0.08] bg-[#08080e] px-5 py-3.5">
              <div>
                <h2 className="text-[14px] font-semibold text-zinc-100">
                  {applyResult
                    ? "Verification Report"
                    : "Dry-Run Power Plan & USB/PCIe Diff"}
                </h2>
                <p className="mt-0.5 text-[11px] text-zinc-400">
                  {applyResult
                    ? applyResult.snapshot_id
                      ? `Snapshot saved: ${applyResult.snapshot_id}`
                      : "No power plan or USB modifications were required."
                    : `Review exact power scheme, AC setting, and USB device changes before snapshot capture (${diffs.length} item${diffs.length === 1 ? "" : "s"}).`}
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

            <div className="lf-inner-scroll flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-4">
              {!applyResult ? (
                <>
                  {isNative && !isAdmin && diffs.length > 0 && (
                    <div className="flex items-center gap-2 rounded-xl border border-amber-500/40 bg-amber-500/10 px-3.5 py-2.5 text-[11px] text-amber-200">
                      <AlertTriangle className="h-4 w-4 shrink-0 text-amber-400" />
                      <span>
                        Administrator elevation is required to create/switch power plans and modify <span className="font-mono-tech font-semibold">HKLM</span> USB power flags.
                      </span>
                    </div>
                  )}

                  {diffs.length === 0 ? (
                    <div className="flex items-center justify-center rounded-xl border border-dashed border-white/[0.1] py-10 text-[12px] text-zinc-400">
                      No differences detected — live power &amp; USB settings already match staged values.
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
                                d.target.startsWith("POWERCFG")
                                  ? "border-violet-500/45 bg-violet-500/15 text-violet-300"
                                  : "border-purple-500/40 bg-purple-500/15 text-purple-300"
                              }`}
                            >
                              {d.target.startsWith("POWERCFG") ? "POWERCFG" : d.hive}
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
                              Replug / Reboot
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
                        One or more USB devices had <span className="font-mono-tech">EnhancedPowerManagementEnabled</span> updated. Replug those devices or reboot Windows for full effect.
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
                            REPLUG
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
                  : "Previous active scheme, AC values, and USB keys are snapshotted before applying."}
              </span>
              <div className="flex items-center gap-2">
                {!applyResult ? (
                  <>
                    <button
                      type="button"
                      onClick={() => setModalOpen(false)}
                      className="rounded-lg border border-white/[0.1] px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-zinc-300 hover:bg-white/[0.06]"
                    >
                      CANCEL
                    </button>
                    <button
                      type="button"
                      onClick={handleConfirmApply}
                      disabled={applying || diffs.length === 0}
                      className="inline-flex items-center gap-1.5 rounded-lg bg-gradient-to-r from-purple-600 to-violet-600 px-4 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-white shadow-[0_0_20px_rgba(147,51,234,0.3)] transition hover:from-purple-500 hover:to-violet-500 disabled:opacity-45"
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
                    className="rounded-lg bg-gradient-to-r from-purple-600 to-violet-600 px-4 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-white shadow-[0_0_16px_rgba(147,51,234,0.28)] hover:from-purple-500 hover:to-violet-500"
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
