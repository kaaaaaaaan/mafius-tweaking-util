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
import { RecSegmentedControl, OptimalBadge, StatusRecBadge } from "./TweakControls";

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
    core_parking_min_cores: s.core_parking_min_cores,
    idle_disable: s.idle_disable,
    pcie_aspm: s.pcie_aspm,
    usb_selective_suspend: s.usb_selective_suspend,
  };
}

function buildRecommended(state: PowerTweaksState): PowerTweaksDesired {
  return {
    ensure_mafius_plan: true,
    min_processor_state: 100,
    epp: 0,
    core_parking_min_cores: state.core_parking_locked
      ? state.core_parking_min_cores
      : 100,
    // Keep C-States enabled (0) in recommended preset to protect PBO/Turbo boost & temps.
    idle_disable: 0,
    pcie_aspm: 0,
    usb_selective_suspend: 0,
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

  const needsPlanRebuild =
    liveState !== null &&
    (liveState.mafius_plan_is_legacy || liveState.mafius_plan_duplicates > 0);

  const stagedDiffCount = useMemo(() => {
    if (!liveState || !staged) return 0;
    let count = 0;
    if (
      staged.ensure_mafius_plan &&
      (!liveState.is_using_mafius_plan ||
        liveState.mafius_plan_is_legacy ||
        liveState.mafius_plan_duplicates > 0)
    ) {
      count++;
    }
    if (staged.min_processor_state !== liveState.min_processor_state) count++;
    if (staged.epp !== liveState.epp) count++;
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
            ? `Applied & verified (${result.results.length} changes). Reboot Windows for full effect.`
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
  ) =>
    isOptimal ? (
      <OptimalBadge />
    ) : (
      <StatusRecBadge
        isOptimal={false}
        liveLabel={liveLabel}
        recLabel={recLabel}
        warnWhenSuboptimal={warn}
      />
    );

  if (loading && !liveState) {
    return (
      <div className="flex h-full min-h-0 min-w-0 w-full items-center justify-center gap-2 text-[12px] text-zinc-400">
        <Loader2 className="h-4 w-4 animate-spin text-purple-400" />
        Reading active power plan, CPU idle policy, and PCIe/USB power settings...
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col gap-2.5 overflow-hidden">
      {/* Header strip */}
      <div className="mafius-header flex shrink-0 min-w-0 items-center justify-between gap-3 pb-2">
        <div className="min-w-0">
          <h1 className="truncate text-[15px] font-semibold tracking-[-0.011em] text-zinc-100">
            Power Plan, CPU Idle Guardrails, PCIe ASPM &amp; USB Power
          </h1>
          <p className="mafius-desc mt-0.5 truncate">
            Builds a clean Mafius Performance profile from Windows Balanced so stock plans stay untouched. AC settings only.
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
            content="Re-read active power plan AC indices"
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
          {/* LEFT COLUMN: Power Plan & CPU Idle Policy */}
          <div className="flex min-h-0 min-w-0 flex-col gap-2 overflow-hidden">
            <div className="flex shrink-0 items-center justify-between px-0.5">
              <div className="flex items-center gap-1.5">
                <span className="mafius-icon-well"><Cpu className="h-3.5 w-3.5 text-purple-300" /></span>
                <span className="text-[12px] font-semibold text-zinc-300">
                  Power Plan &amp; CPU Idle Policy
                </span>
              </div>
              <span className="font-mono-tech text-[10px] text-zinc-500">
                AC only
              </span>
            </div>

            {/* Active Power Plan Card */}
            <div
              className={`flex flex-auto flex-col justify-center mafius-card px-3 py-1.5 ${
                staged.ensure_mafius_plan &&
                (!liveState.is_using_mafius_plan || needsPlanRebuild)
                  ? "border-purple-500/60"
                  : needsPlanRebuild
                  ? "border-amber-500/40"
                  : ""
              }`}
            >
              <div className="mafius-tweak-row">
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-1.5 leading-none">
                    <Zap className="h-3.5 w-3.5 shrink-0 text-purple-400" />
                    <span className="whitespace-nowrap mafius-title !leading-none">
                      Active Power Plan
                    </span>
                    <Tooltip
                      side="top"
                      className="min-w-0 leading-none"
                      content={
                        <span className="font-mono-tech text-[10px]">
                          Active GUID: {liveState.active_scheme_guid}
                          {liveState.mafius_plan_guid
                            ? ` · Mafius GUID: ${liveState.mafius_plan_guid}`
                            : " · Will build cleanly from Windows Balanced"}
                          {liveState.mafius_plan_duplicates > 0
                            ? ` · Duplicates: ${liveState.mafius_plan_duplicates}`
                            : ""}
                        </span>
                      }
                    >
                      <span className="inline-flex min-w-0 items-center gap-1 text-[10.5px] font-medium leading-none text-emerald-300">
                        {liveState.active_scheme_name}
                        <Info className="h-2.5 w-2.5" />
                      </span>
                    </Tooltip>
                    {needsPlanRebuild && (
                      <Tooltip
                        side="top"
                        content={
                          liveState.is_using_mafius_plan
                            ? "Older or duplicate Mafius Performance plan detected (missing [mafius-v2]). Applying creates a clean replacement from Windows Balanced, keeps Balanced display/sleep timeout defaults, activates it, and removes old GUID(s)."
                            : "Older or duplicate Mafius Performance plan detected (missing [mafius-v2]). Applying creates a clean replacement from Windows Balanced, preserves your current display/sleep timers, activates it, and removes old GUID(s)."
                        }
                      >
                        <span className="inline-flex shrink-0 items-center gap-1 rounded-md border border-amber-500/45 bg-amber-500/15 px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold leading-none text-amber-300">
                          <AlertTriangle className="h-2.5 w-2.5 shrink-0" />
                          Legacy plan — rebuilds cleanly
                        </span>
                      </Tooltip>
                    )}
                  </div>
                  <p className="mafius-desc mt-0.5 truncate">
                    {needsPlanRebuild
                      ? staged.ensure_mafius_plan
                        ? liveState.is_using_mafius_plan
                          ? "Rebuilds cleanly from Windows Balanced [mafius-v2], keeps Balanced timeout defaults, then removes old GUIDs."
                          : "Rebuilds cleanly from Windows Balanced [mafius-v2], preserves current timeouts, then removes old GUIDs."
                        : "Older or duplicate Mafius plan found. Select Rebuild Mafius to replace it cleanly."
                      : liveState.is_using_mafius_plan
                      ? "Mafius Performance is active — stock Windows power plans stay untouched."
                      : liveState.mafius_plan_exists
                      ? staged.ensure_mafius_plan
                        ? `Will switch from ${liveState.active_scheme_name} to existing Mafius Performance (no duplicate).`
                        : `Keeping ${liveState.active_scheme_name} active. Use Mafius Plan switches to the existing Mafius profile.`
                      : "Builds cleanly from Windows Balanced instead of modifying stock plans or cloning OEM junk."}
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
                      label: needsPlanRebuild
                        ? "Rebuild Mafius"
                        : liveState.mafius_plan_exists
                        ? "Use Mafius Plan"
                        : "Create Mafius",
                      recommended: true,
                      tooltip:
                        "Builds a clean Mafius Performance plan from Windows Balanced [mafius-v2] (USB 3 LPM off, NVMe/AHCI/disk idle 0, boost policy 100%, deep sleep resiliency off, C-States enabled, default 15 ms perf check). Preserves your display-off & sleep timers when migrating from a non-Mafius plan.",
                    },
                  ]}
                />
              </div>
            </div>

            {/* Min Processor State */}
            <div
              className={`flex flex-auto flex-col justify-center mafius-card px-3 py-1.5 ${
                staged.min_processor_state !== liveState.min_processor_state
                  ? "border-purple-500/60"
                  : ""
              }`}
            >
              <div className="mafius-tweak-row">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="mafius-title">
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
                  <p className="mafius-desc mt-0.5 truncate">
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
              className={`flex flex-auto flex-col justify-center mafius-card px-3 py-1.5 ${
                staged.epp !== liveState.epp
                  ? "border-purple-500/60"
                  : ""
              }`}
            >
              <div className="mafius-tweak-row">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="mafius-title">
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
                  <p className="mafius-desc mt-0.5 truncate">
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

            {/* Core Parking */}
            <div
              className={`flex flex-auto flex-col justify-center mafius-card px-3 py-1.5 ${
                liveState.core_parking_locked
                  ? "border-amber-500/40"
                  : staged.core_parking_min_cores !==
                    liveState.core_parking_min_cores
                  ? "border-purple-500/60"
                  : ""
              }`}
            >
              <div className="mafius-tweak-row">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="mafius-title">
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
                  <p className="mafius-desc mt-0.5 truncate">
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
              className={`flex flex-auto flex-col justify-center mafius-card px-3 py-1.5 ${
                staged.idle_disable !== 0
                  ? "border-amber-500/55"
                  : staged.idle_disable !== liveState.idle_disable
                  ? "border-purple-500/60"
                  : ""
              }`}
            >
              <div className="mafius-tweak-row">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="mafius-title">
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
                    className={`mafius-desc mt-0.5 truncate ${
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
          <div className="flex min-h-0 min-w-0 flex-col gap-2 overflow-hidden">
            <div className="flex shrink-0 items-center justify-between px-0.5">
              <div className="flex items-center gap-1.5">
                <span className="mafius-icon-well"><Cable className="h-3.5 w-3.5 text-purple-300" /></span>
                <span className="text-[12px] font-semibold text-zinc-300">
                  PCIe &amp; USB Power Management
                </span>
              </div>
            </div>

            {/* PCIe ASPM */}
            <div
              className={`shrink-0 mafius-card px-3 py-2 ${
                staged.pcie_aspm !== liveState.pcie_aspm
                  ? "border-purple-500/60"
                  : ""
              }`}
            >
              <div className="mafius-tweak-row">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="mafius-title">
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
                  <p className="mafius-desc mt-0.5">
                    Stops PCIe lanes for GPUs, NVMe drives, and NICs from dropping into low-power sleep states and introducing wake latency.
                  </p>
                </div>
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
              className={`shrink-0 mafius-card px-3 py-2 ${
                staged.usb_selective_suspend !== liveState.usb_selective_suspend
                  ? "border-purple-500/60"
                  : ""
              }`}
            >
              <div className="mafius-tweak-row">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <Usb className="h-3.5 w-3.5 shrink-0 text-purple-400" />
                    <span className="mafius-title">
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
                  <p className="mafius-desc mt-0.5">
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

            {/* Read-only: parity settings bundled with the Mafius Performance plan */}
            <div className="flex min-h-0 flex-1 flex-col justify-between gap-2 overflow-hidden mafius-card px-3 py-2.5">
              <div className="flex shrink-0 flex-col gap-1">
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-1.5">
                    <ShieldCheck className="h-3.5 w-3.5 shrink-0 text-purple-400" />
                    <span className="mafius-title">Included in Mafius Performance</span>
                  </div>
                  <span className="font-mono-tech text-[10px] text-zinc-500">
                    AC only · Reverted via snapshot
                  </span>
                </div>
                <p className="mafius-desc">
                  Built cleanly from Windows Balanced (never inherits OEM/Power Saver junk). Preserves your display-off &amp; sleep timers; DC (battery), brightness, and 15 ms perf check stay untouched.
                </p>
              </div>
              <div className="flex min-h-0 flex-1 flex-col justify-center gap-1.5 overflow-hidden">
                {[
                  "USB 3 Link Power Management: Off",
                  "NVMe Primary & Secondary idle timeout + latency tolerance: 0",
                  "Hard disk idle: Never · AHCI HIPM/DIPM & Adaptive: Off / 0",
                  "CPU boost: 100% · Idle demote/promote: 100% (caps idle at C1)",
                  "Latency hint EPP: 0 · Perf: 100% · Class 1 & 2 mirrors",
                  "Deep sleep (Idle Resiliency): Off",
                  liveState.core_parking_locked
                    ? "Core parking tuning skipped (dual-CCD X3D / hybrid guard active)"
                    : "Core parking: Class 1 min 100%, inc 7 / dec 20 / overutil 60%",
                ].map((line) => (
                  <div
                    key={line}
                    className="flex min-w-0 items-center gap-2 rounded-md bg-raised px-2.5 py-1 text-[11px] text-zinc-200"
                  >
                    <CheckCircle2
                      className={`h-3 w-3 shrink-0 ${
                        staged.ensure_mafius_plan ? "text-emerald-300" : "text-zinc-600"
                      }`}
                    />
                    <span className="truncate">{line}</span>
                  </div>
                ))}
              </div>
              {!staged.ensure_mafius_plan && (
                <p className="shrink-0 text-[10.5px] text-amber-300/90">
                  Not applied while &quot;Keep Current&quot; is selected.
                </p>
              )}
            </div>
          </div>
        </div>
      )}

      {/* Bottom Action & Dry-Run Diff Bar */}
      <footer className="mafius-dock min-w-0">
        <div className="flex min-w-0 items-center gap-2">
          <button
            type="button"
            onClick={() => liveState && setStaged(buildRecommended(liveState))}
            className="mafius-btn shrink-0"
          >
            <Sparkles className="h-3.5 w-3.5 text-purple-300" />
            Load recommended
          </button>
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
              ? "All staged power settings match live Windows state."
              : `${stagedDiffCount} change${stagedDiffCount === 1 ? "" : "s"} staged — zero writes until confirmed.`}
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
          aria-label="Dry-Run Power Plan Diff Preview"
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
                      : "No power plan modifications were required."
                    : `Review exact power scheme and AC setting changes before snapshot capture (${diffs.length} item${diffs.length === 1 ? "" : "s"}).`}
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
                  {isNative && !isAdmin && diffs.length > 0 && (
                    <div className="flex items-center gap-2 rounded-xl border border-amber-500/40 bg-amber-500/10 px-3.5 py-2.5 text-[11px] text-amber-200">
                      <AlertTriangle className="h-4 w-4 shrink-0 text-amber-400" />
                      <span>
                        Administrator elevation is required to create, switch, or modify power plans.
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
                        One or more changes need a Windows reboot for full effect.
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
                  : "Previous active scheme and AC values are snapshotted before applying."}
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
