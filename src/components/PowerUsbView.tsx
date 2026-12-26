import { formatStatus, Badge, StatusCheck, Button, Card, SegmentedControl, ToggleSwitch, DiffValue, useModalDismiss } from "./ui";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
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
import { StatusRecBadge } from "./TweakControls";

interface PowerUsbViewProps {
  isAdmin: boolean;
  isNative: boolean;
  cachedState?: PowerTweaksState | null;
  onStateChange?: (state: PowerTweaksState) => void;
  onApplied: (result: ApplyPowerTweaksResult) => void;
  onNotify: (tone: "success" | "warning" | "error", message: string) => void;
}

const GUID_INFO = {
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

const mafiusCpu = { min_processor_state: 100, epp: 0 };

function buildRecommended(state: PowerTweaksState): PowerTweaksDesired {
  return {
    ensure_mafius_plan: true,
    ...mafiusCpu,
    core_parking_min_cores: state.core_parking_locked
      ? state.core_parking_min_cores
      : 100,
    // Keep C-States enabled (0) in recommended preset to protect PBO/Turbo boost & temps.
    idle_disable: 0,
    pcie_aspm: 0,
    usb_selective_suspend: 0,
  };
}

export function PowerUsbView({
  isAdmin,
  isNative,
  cachedState = null,
  onStateChange,
  onApplied,
  onNotify,
}: PowerUsbViewProps) {
  const initialCached = useMemo(
    () => cachedState ?? getCachedPowerTweaksState(),
    [cachedState]
  );
  const [liveState, setLiveState] = useState<PowerTweaksState | null>(
    () => initialCached
  );
  const [staged, setStaged] = useState<PowerTweaksDesired | null>(() =>
    initialCached ? stateToDesired(initialCached) : null
  );
  const [loading, setLoading] = useState(() => !initialCached);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [applying, setApplying] = useState(false);
  const mountedRef = useRef(true);
  const reqSeqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const [modalOpen, setModalOpen] = useState(false);
  const [diffs, setDiffs] = useState<TweakDiffItem[]>([]);
  const [applyResult, setApplyResult] =
    useState<ApplyPowerTweaksResult | null>(null);
  const [lastSnapshotBanner, setLastSnapshotBanner] = useState<{
    id: string;
    verified: boolean;
  } | null>(null);

  const loadState = useCallback(async (forceRefresh = false) => {
    const seq = ++reqSeqRef.current;
    setLoading(true);
    try {
      const s = await getPowerTweaksState(forceRefresh);
      if (!mountedRef.current || seq !== reqSeqRef.current) return;
      onStateChange?.(s);
      setLiveState(s);
      setStaged(stateToDesired(s));
    } catch (err) {
      if (!mountedRef.current || seq !== reqSeqRef.current) return;
      onNotify(
        "error",
        err instanceof Error
          ? err.message
          : "Failed to read power plan and USB/PCIe state"
      );
    } finally {
      if (mountedRef.current && seq === reqSeqRef.current) {
        setLoading(false);
      }
    }
  }, [onNotify, onStateChange]);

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
      <StatusCheck />
    ) : (
      <StatusRecBadge
        isOptimal={false}
        liveLabel={liveLabel}
        recLabel={recLabel}
        warnWhenSuboptimal={warn}
      />
    );

  useModalDismiss(modalOpen, applying, () => setModalOpen(false));

  if (loading && !liveState) {
    return (
      <div className="flex h-full min-h-0 min-w-0 w-full items-center justify-center gap-2 text-[12px] text-zinc-400">
        <Loader2 className="h-4 w-4 animate-spin text-violet-400" />
        Reading active power plan, CPU idle policy, and PCIe/USB power settings...
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col gap-2.5 overflow-hidden">
      {/* Header strip */}
      <div className="mafius-header flex shrink-0 min-w-0 items-center justify-between gap-3">
        <div className="min-w-0">
          <h1 className="truncate">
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
              <Badge
                tone={lastSnapshotBanner.verified ? "ok" : "danger"}
              >
                <CheckCircle2 className="h-3 w-3 shrink-0" />
                <span className="font-mono max-w-[140px] truncate">
                  {lastSnapshotBanner.id}
                </span>
              </Badge>
            </Tooltip>
          )}
          <Tooltip
            side="bottom"
            content="Re-read active power plan AC indices"
          >
            <Button
              onClick={() => void loadState(true)}
              disabled={loading || applying || previewLoading}
              className="shrink-0"
            >
              <RefreshCw
                className={`h-3 w-3 ${loading ? "animate-spin" : ""}`}
              />
              Read live
            </Button>
          </Tooltip>
        </div>
      </div>

      {/* Main 2-column zero-scroll workspace */}
      {liveState && staged && (
        <div className="grid min-h-0 min-w-0 flex-1 grid-cols-2 gap-3.5 overflow-hidden">
          {/* LEFT COLUMN: Power Plan & CPU Idle Policy */}
          <div className="flex min-h-0 min-w-0 flex-col gap-3.5 overflow-hidden">
            <div className="flex shrink-0 items-center justify-between px-0.5">
              <div className="flex items-center gap-1.5">
                <span className="mafius-icon-well"><Cpu className="h-3.5 w-3.5 text-violet-300" /></span>
                <span className="mafius-title">
                  Power Plan &amp; CPU Idle Policy
                </span>
              </div>
              <span className="font-sans tabular-nums text-[10px] text-zinc-500">
                AC only
              </span>
            </div>

            {/* Active Power Plan Card */}
            <Card
              className={`flex min-h-0 flex-[1.2] flex-col justify-center px-4 py-3.5 ${
                staged.ensure_mafius_plan &&
                (!liveState.is_using_mafius_plan || needsPlanRebuild ||
                  staged.min_processor_state !== liveState.min_processor_state || staged.epp !== liveState.epp)
                  ? "border-violet-500/60"
                  : needsPlanRebuild
                  ? "border-amber-500/40"
                  : ""
              }`}
            >
              <div className="mafius-tweak-row">
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-1.5 leading-none">
                    <Zap className="h-3.5 w-3.5 shrink-0 text-violet-400" />
                    <span className="whitespace-nowrap mafius-title !leading-none">
                      Active Power Plan
                    </span>
                    <Badge tone={liveState.is_using_mafius_plan ? "ok" : "neutral"}>
                      <span className="max-w-[155px] truncate">{liveState.active_scheme_name}</span>
                    </Badge>
                    <Tooltip
                      side="top"
                      className="min-w-0 leading-none"
                      content={
                        <span className="font-sans tabular-nums text-[10px]">
                          {liveState.active_scheme_name} · Active GUID: {liveState.active_scheme_guid}
                          {liveState.mafius_plan_guid
                            ? ` · Mafius GUID: ${liveState.mafius_plan_guid}`
                            : " · Will build cleanly from Windows Balanced"}
                          {liveState.mafius_plan_duplicates > 0
                            ? ` · Duplicates: ${liveState.mafius_plan_duplicates}`
                            : ""}
                        </span>
                      }
                    >
                      <Info className="h-3 w-3 shrink-0 text-violet-400/70" />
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
                        <Badge tone="warn">
                          <AlertTriangle className="h-2.5 w-2.5 shrink-0" />
                          Legacy Plan
                        </Badge>
                      </Tooltip>
                    )}
                  </div>
                  <p className="mafius-desc">
                    {needsPlanRebuild
                      ? "Rebuild Mafius replaces older or duplicate plans with a clean profile."
                      : liveState.is_using_mafius_plan
                      ? "Mafius Performance is active. Stock Windows plans stay untouched."
                      : liveState.mafius_plan_exists
                      ? "Use Mafius Plan switches to the existing performance profile."
                      : "Use Mafius Plan creates a performance profile from Windows Balanced."}
                  </p>
                </div>
                <SegmentedControl
                  value={staged.ensure_mafius_plan}
                  ariaLabel="Power plan target"
                  onChange={(next) =>
                    setStaged((prev) =>
                      prev ? {
                        ...prev,
                        ensure_mafius_plan: next,
                        min_processor_state: next ? mafiusCpu.min_processor_state : liveState.min_processor_state,
                        epp: next ? mafiusCpu.epp : liveState.epp,
                      } : prev
                    )
                  }
                  options={[
                    { value: false, label: "Keep Current" },
                    {
                      value: true,
                      label: needsPlanRebuild
                        ? "Rebuild Mafius"
                        : "Use Mafius Plan",
                      tooltip:
                        "Sets minimum CPU to 100% and EPP to 0. Builds a clean Mafius Performance plan from Windows Balanced [mafius-v2] (USB 3 LPM off, NVMe/AHCI/disk idle 0, boost policy 100%, deep sleep resiliency off, C-States enabled, default 15 ms perf check). Preserves your display-off & sleep timers when migrating from a non-Mafius plan.",
                    },
                  ]}
                />
              </div>
              <div className="mt-2 flex items-center gap-2 text-[12px] text-zinc-300 tabular-nums">
                <span>Min CPU: {liveState.min_processor_state}%</span>
                <span className="text-zinc-600">·</span>
                <span>EPP: {liveState.epp}</span>
                {liveState.epp !== 0 && <span className="text-zinc-400">(Mafius sets 0)</span>}
              </div>
            </Card>

            {/* Core Parking */}
            <Card
              className={`flex min-h-0 flex-1 flex-col justify-center px-4 py-3.5 ${
                liveState.core_parking_locked
                  ? "border-amber-500/40"
                  : staged.core_parking_min_cores !==
                    liveState.core_parking_min_cores
                  ? "border-violet-500/60"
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
                        <Badge tone="neutral">
                          <Lock className="h-2.5 w-2.5" />
                          Locked
                        </Badge>
                      </Tooltip>
                    ) : (
                      statusBadge(
                        liveState.core_parking_min_cores >= 100,
                        liveState.core_parking_min_cores >= 100
                          ? "Off"
                          : "Default",
                        "Off"
                      )
                    )}
                    <Tooltip
                      side="top"
                      content={`CPMINCORES (${GUID_INFO.coreParking}). Safe on single-CCD CPUs (e.g. 9800X3D). Automatically locked on dual-CCD X3D and Intel hybrid P/E CPUs.`}
                    >
                      <Info className="h-3 w-3 shrink-0 text-violet-400/70" />
                    </Tooltip>
                  </div>
                  <p className="mafius-desc mt-0.5 truncate">
                    {liveState.core_parking_locked
                      ? "Protected: dual-CCD X3D / Intel hybrid CPUs rely on parking for scheduling."
                      : "Keeps all cores awake on single-CCD CPUs for consistent frame pacing."}
                  </p>
                </div>
                <ToggleSwitch checked={staged.core_parking_min_cores < 100}
                  disabled={liveState.core_parking_locked} ariaLabel="Core Parking"
                  onChange={enabled => setStaged(prev => prev ? { ...prev, core_parking_min_cores: enabled ? 5 : 100 } : prev)}
                />
              </div>
            </Card>

            {/* CPU C-States (IDLEDISABLE) */}
            <Card
              className={`flex min-h-0 flex-1 flex-col justify-center px-4 py-3.5 ${
                staged.idle_disable !== 0
                  ? "border-amber-500/55"
                  : staged.idle_disable !== liveState.idle_disable
                  ? "border-violet-500/60"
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
                      liveState.idle_disable === 0 ? "Enabled" : "Disabled",
                      "Enabled",
                      liveState.idle_disable !== 0
                    )}
                    {staged.idle_disable !== 0 && (
                      <Badge tone="warn">
                        <AlertTriangle className="h-2.5 w-2.5" />
                        Opt-In
                      </Badge>
                    )}
                    <Tooltip
                      side="top"
                      content={`IDLEDISABLE (${GUID_INFO.idleDisable}). Recommended enabled (0). Disabling C-States can lower peak PBO/Turbo boost clocks and raise idle temps & wattage.`}
                    >
                      <Info className="h-3 w-3 shrink-0 text-violet-400/70" />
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
                <ToggleSwitch
                  checked={staged.idle_disable === 0}
                  ariaLabel="CPU C-States"
                  onChange={(next) =>
                    setStaged((prev) =>
                      prev ? { ...prev, idle_disable: next ? 0 : 1 } : prev
                    )
                  }
                />
              </div>
            </Card>
          </div>

          {/* RIGHT COLUMN: PCIe & USB Power Management */}
          <div className="flex min-h-0 min-w-0 flex-col gap-3.5 overflow-hidden">
            <div className="flex shrink-0 items-center justify-between px-0.5">
              <div className="flex items-center gap-1.5">
                <span className="mafius-icon-well"><Cable className="h-3.5 w-3.5 text-violet-300" /></span>
                <span className="mafius-title">
                  PCIe &amp; USB Power Management
                </span>
              </div>
            </div>

            {/* PCIe ASPM */}
            <Card
              className={`flex min-h-0 flex-1 flex-col justify-center px-4 py-3.5 ${
                staged.pcie_aspm !== liveState.pcie_aspm
                  ? "border-violet-500/60"
                  : ""
              }`}
            >
              <div className="mafius-tweak-row">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="mafius-title">
                      PCIe ASPM
                    </span>
                    {statusBadge(
                      liveState.pcie_aspm === 0,
                      liveState.pcie_aspm === 0
                        ? "Off"
                        : liveState.pcie_aspm === 1
                        ? "Moderate"
                        : "Max",
                      "Off"
                    )}
                    <Tooltip
                      side="top"
                      content={`PCIe Link State Power Management · Subgroup ${GUID_INFO.subPcie} · ASPM (${GUID_INFO.aspm}). 0=Off, 1=Moderate, 2=Max Savings.`}
                    >
                      <Info className="h-3.5 w-3.5 shrink-0 text-violet-400/70" />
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
                    { value: 0, label: "Off", recommended: true },
                    { value: 1, label: "Moderate" },
                    { value: 2, label: "Max" },
                  ]}
                />
              </div>
            </Card>

            {/* USB Selective Suspend */}
            <Card
              className={`flex min-h-0 flex-1 flex-col justify-center px-4 py-3.5 ${
                staged.usb_selective_suspend !== liveState.usb_selective_suspend
                  ? "border-violet-500/60"
                  : ""
              }`}
            >
              <div className="mafius-tweak-row">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <Usb className="h-3.5 w-3.5 shrink-0 text-violet-400" />
                    <span className="mafius-title">
                      USB Selective Suspend
                    </span>
                    {statusBadge(
                      liveState.usb_selective_suspend === 0,
                      liveState.usb_selective_suspend === 0 ? "Off" : "On",
                      "Off"
                    )}
                    <Tooltip
                      side="top"
                      content={`Subgroup ${GUID_INFO.subUsb} · USBSELECTIVESUSPEND (${GUID_INFO.usbSuspend}). Global power plan flag.`}
                    >
                      <Info className="h-3.5 w-3.5 shrink-0 text-violet-400/70" />
                    </Tooltip>
                  </div>
                  <p className="mafius-desc mt-0.5">
                    Prevents Windows from suspending idle USB hubs, mice, keyboards, and wireless dongles during gameplay.
                  </p>
                </div>
                <ToggleSwitch
                  checked={staged.usb_selective_suspend !== 0}
                  ariaLabel="USB Selective Suspend"
                  onChange={(next) =>
                    setStaged((prev) =>
                      prev ? { ...prev, usb_selective_suspend: next ? 1 : 0 } : prev
                    )
                  }
                />
              </div>
            </Card>

            {/* Read-only: parity settings bundled with the Mafius Performance plan */}
            <Card className="flex min-h-0 flex-[1.2] flex-col justify-center gap-2.5 px-4 py-3.5">
              <div className="flex flex-col gap-1">
                <div className="flex items-center gap-1.5">
                  <ShieldCheck className="size-4 shrink-0 text-violet-400" />
                  <span className="mafius-title">Included in Mafius Performance</span>
                  {!staged.ensure_mafius_plan && <Badge tone="neutral">Not Staged</Badge>}
                </div>
                <p className="mafius-desc leading-snug">
                  Built cleanly from Windows Balanced. Display-off, sleep timers, DC battery, and brightness stay untouched.
                </p>
              </div>
              <ul className="grid grid-cols-2 gap-x-3 gap-y-2 text-[12px] text-zinc-300 tabular-nums">
                {[
                  "Min/Max CPU: 100% · EPP: 0",
                  "USB 3 Link PM: Off",
                  "NVMe idle timeout: 0",
                  "AHCI HIPM/DIPM: Off",
                  "Deep Sleep: Off",
                  "CPU boost: 100%",
                ].map(line => (
                  <li key={line} className="flex items-center gap-2">
                    <CheckCircle2 className={staged.ensure_mafius_plan ? "size-3 text-emerald-300" : "size-3 text-zinc-500"} />
                    {line}
                  </li>
                ))}
              </ul>
            </Card>
          </div>
        </div>
      )}

      {/* Bottom Action & Dry-Run Diff Bar */}
      <footer className="mafius-dock min-w-0">
        <div className="flex min-w-0 items-center gap-2">
          <Button
            disabled={applying || previewLoading}
            onClick={() => liveState && setStaged(buildRecommended(liveState))}
            className="shrink-0"
          >
            <Sparkles className="h-3.5 w-3.5 text-violet-300" />
            Load recommended
          </Button>
          <Button variant="ghost"
            onClick={() => liveState && setStaged(stateToDesired(liveState))}
            disabled={stagedDiffCount === 0 || applying || previewLoading}
            className="shrink-0"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            Reset staged
          </Button>
          <span className="hidden truncate pl-1 text-[11px] text-zinc-400 xl:inline">
            {stagedDiffCount === 0
              ? "All staged power settings match live Windows state."
              : `${stagedDiffCount} change${stagedDiffCount === 1 ? "" : "s"} staged — zero writes until confirmed.`}
          </span>
        </div>

        <Button variant={stagedDiffCount > 0 ? "primary" : "secondary"}
          type="button"
          onClick={handleOpenPreview}
          disabled={previewLoading || stagedDiffCount === 0}
          className="shrink-0"
        >
          {previewLoading ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          ) : (
            <ShieldCheck className="h-3.5 w-3.5" />
          )}
          Preview &amp; apply ({stagedDiffCount}{" "}
          {stagedDiffCount === 1 ? "change" : "changes"})
        </Button>
      </footer>

      {/* Dry-Run Diff Modal */}
      {modalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-label="Dry-Run Power Plan Diff Preview"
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
                        className="flex flex-col gap-1.5 rounded-xl border border-white/[0.08] bg-raised px-3.5 py-2.5"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <div className="flex min-w-0 items-center gap-2">
                            <Badge
                              tone="accent"
                            >
                              {d.target.startsWith("POWERCFG") ? "POWERCFG" : d.hive}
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
                              Replug / Reboot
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
                        One or more changes need a Windows reboot for full effect.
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
                      <div className="flex shrink-0 items-center gap-2">
                        {r.requires_reboot && (
                          <Badge tone="warn">
                            Replug
                          </Badge>
                        )}
                        <Badge
                          tone={r.ok ? "ok" : "danger"}
                        >
                          {formatStatus(r.status)}
                        </Badge>
                      </div>
                    </div>
                  ))}
                </>
              )}
            </div>

            <div className="flex shrink-0 items-center justify-between border-t border-white/[0.08] bg-raised px-5 py-3">
              <span className="text-[11px] text-zinc-400">
                {applyResult
                  ? `${applyResult.results.filter((r) => r.ok).length}/${applyResult.results.length} verified read-after-write`
                  : "Previous active scheme and AC values are snapshotted before applying."}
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
                      disabled={applying || diffs.length === 0}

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
    </div>
  );
}
