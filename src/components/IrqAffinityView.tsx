import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Cpu,
  Headphones,
  Info,
  Loader2,
  Monitor,
  Network,
  RefreshCw,
  RotateCcw,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Usb,
  Keyboard,
  Mouse,
  X,
  XCircle,
} from "lucide-react";
import type {
  ApplyIrqTweaksResult,
  AttachedUsbDevice,
  IrqAffinityMode,
  IrqCategory,
  IrqDevice,
  IrqDeviceEdit,
  IrqState,
  PeripheralKind,
  TweakDiffItem,
} from "../types";
import {
  applyIrqTweaks,
  getCachedIrqState,
  getIrqState,
  previewIrqTweaks,
} from "../lib/api";
import { Tooltip } from "./Tooltip";
import { interruptRoles, planGamingPins, type PinPlan } from "../lib/irqSimple";
import { RecSegmentedControl, OptimalBadge, StatusRecBadge } from "./TweakControls";

function peripheralMeta(kind: PeripheralKind): {
  tag: string;
  chipClass: string;
  icon: React.ComponentType<{ className?: string }>;
} {
  switch (kind) {
    case "mouse":
      return {
        tag: "MOUSE",
        chipClass: "text-emerald-300",
        icon: Mouse,
      };
    case "keyboard":
      return {
        tag: "KB",
        chipClass: "text-sky-300",
        icon: Keyboard,
      };
    case "audio":
      return {
        tag: "AUDIO",
        chipClass: "text-cyan-300",
        icon: Headphones,
      };
    default:
      return {
        tag: "USB",
        chipClass: "text-zinc-400",
        icon: Usb,
      };
  }
}

function PeripheralChip({ p, compact = false }: { p: AttachedUsbDevice; compact?: boolean }) {
  const meta = peripheralMeta(p.kind);
  const PIcon = meta.icon;
  return (
    <Tooltip
      side="top"
      content={
        <div className="flex flex-col gap-0.5 text-[10px]">
          <span className="font-semibold text-zinc-100">{p.name}</span>
          {p.vid_pid && (
            <span className="font-mono-tech text-zinc-400">USB {p.vid_pid}</span>
          )}
        </div>
      }
    >
      <span
        className={`inline-flex max-w-full min-w-0 items-center gap-1 rounded-[5px] bg-white/[0.04] px-1.5 py-0.5 ${
          compact ? "text-[10px]" : "text-[10.5px]"
        } font-medium text-zinc-300`}
      >
        <PIcon className={`h-2.5 w-2.5 shrink-0 ${meta.chipClass}`} />
        <span className="break-words">{p.name}</span>
      </span>
    </Tooltip>
  );
}

function BusTopologyBadge({ busType }: { busType: string | null }) {
  if (!busType) return null;
  const isCpuDirect = busType === "CPU DIRECT";
  return (
    <span
      className={`shrink-0 font-mono-tech text-[10px] ${
        isCpuDirect ? "text-emerald-300" : "text-zinc-500"
      }`}
    >
      {busType}
    </span>
  );
}

function canUseMsi(dev: IrqDevice): boolean {
  return dev.msi_supported ?? dev.msi_supported_raw !== null;
}

function HealthTile({
  ok,
  label,
  detail,
}: {
  ok: boolean | null;
  label: string;
  detail: string;
}) {
  return (
    <div className="mafius-card flex min-w-0 items-center gap-2.5 px-3 py-2.5">
      {ok === true ? (
        <CheckCircle2 className="h-5 w-5 shrink-0 text-emerald-400" />
      ) : ok === false ? (
        <AlertTriangle className="h-5 w-5 shrink-0 text-amber-400" />
      ) : (
        <Info className="h-5 w-5 shrink-0 text-zinc-500" />
      )}
      <div className="min-w-0">
        <div className="mafius-title">{label}</div>
        <div className="mafius-desc">{detail}</div>
      </div>
    </div>
  );
}

interface SimplePanelProps {
  devices: IrqDevice[];
  stagedMap: Record<string, IrqDeviceEdit>;
  check: {
    core0Free: boolean;
    core0Users: string[];
    mousePinned: boolean;
    gpuPinned: boolean;
    isolated: boolean;
    sharedMouseGpu: number[];
  };
  plan: PinPlan;
  onStageMsi: (targets: IrqDevice[]) => void;
  onIsolate: () => void;
  onWindowsDefault: () => void;
}

function SimplePanel({
  devices,
  stagedMap,
  check,
  plan,
  onStageMsi,
  onIsolate,
  onWindowsDefault,
}: SimplePanelProps) {
  const roles = interruptRoles(devices);
  const groups = [
    { label: "Graphics card", devs: roles.gpu, icon: Monitor },
    { label: "Mouse USB controller", devs: roles.mouse, icon: Mouse },
    { label: "Keyboard USB controller", devs: roles.keyboard, icon: Keyboard },
    { label: "Network adapter", devs: roles.nic, icon: Network },
  ];

  const rows: Array<{
    key: string;
    label: string;
    dev: IrqDevice | null;
    icon: React.ComponentType<{ className?: string }>;
  }> = [];
  for (const group of groups) {
    if (group.devs.length === 0) {
      rows.push({ key: group.label, label: group.label, dev: null, icon: group.icon });
    }
    for (const dev of group.devs) {
      const shared = rows.find((r) => r.key === dev.instance_id);
      if (shared) {
        shared.label = "Mouse & keyboard USB controller";
      } else {
        rows.push({ key: dev.instance_id, label: group.label, dev, icon: group.icon });
      }
    }
  }

  const msiOn = (d: IrqDevice) => stagedMap[d.instance_id]?.msi_enabled ?? d.msi_enabled;
  const gaming = rows.flatMap((r) => (r.dev ? [r.dev] : []));
  const eligible = (d: IrqDevice) => canUseMsi(d) && !msiOn(d);
  const undeclared = (d: IrqDevice) => !canUseMsi(d) && !msiOn(d);
  const gamingNeedMsi = gaming.filter(eligible).length;
  const gamingUndeclared = gaming.filter(undeclared).length;
  const bothPinned = check.mousePinned && check.gpuPinned;

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-2.5 overflow-hidden">
      <div className="grid shrink-0 grid-cols-3 gap-2.5">
        <HealthTile
          ok={gamingNeedMsi > 0 ? false : gaming.length === 0 || gamingUndeclared > 0 ? null : true}
          label={
            gamingNeedMsi > 0
              ? "Needs MSI"
              : gaming.length === 0 || gamingUndeclared > 0
              ? "MSI Unconfirmed"
              : "MSI Enabled"
          }
          detail={
            gamingNeedMsi > 0
              ? `${gamingNeedMsi} gaming device${gamingNeedMsi === 1 ? "" : "s"} on legacy interrupts`
              : gaming.length === 0
              ? "No gaming devices detected"
              : gamingUndeclared > 0
              ? `${gamingUndeclared} without detected MSI support`
              : "All detected gaming devices"
          }
        />
        <HealthTile
          ok={check.core0Free}
          label={check.core0Free ? "Core 0 Free" : "Core 0 Used"}
          detail={
            check.core0Free
              ? "Nothing is pinned to CPU 0"
              : `Pinned there: ${check.core0Users.join(", ")}`
          }
        />
        <HealthTile
          ok={!check.isolated ? false : bothPinned ? true : null}
          label={
            !check.isolated
              ? "Mouse & GPU Share a Thread"
              : bothPinned
              ? "Mouse & GPU Isolated"
              : "Mouse & GPU Not Pinned"
          }
          detail={
            !check.isolated
              ? `Both use CPU ${check.sharedMouseGpu.join(", ")}`
              : bothPinned
              ? "Each has its own CPU thread"
              : "Windows chooses at least one thread"
          }
        />
      </div>

      <div className="grid min-h-0 flex-1 grid-cols-12 gap-3 overflow-hidden">
        <section className="col-span-7 flex min-h-0 min-w-0 flex-col gap-1.5 overflow-hidden">
          <div className="flex shrink-0 items-center justify-between px-0.5">
            <span className="mafius-title">Hardware Interrupt Health</span>
            <span className="mafius-desc">Includes staged changes</span>
          </div>
          <div className="mafius-inner-scroll flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto pr-0.5">
            {rows.map((row) => {
              const Icon = row.icon;
              const dev = row.dev;
              const edit = dev ? stagedMap[dev.instance_id] : undefined;
              const on = dev ? msiOn(dev) : false;
              const staged = dev ? isDeviceDirty(dev, edit) : false;
              const mode = edit?.affinity_mode ?? dev?.affinity_mode;
              const cpus = edit?.affinity_cpus ?? dev?.affinity_cpus ?? [];
              return (
                <div key={row.key} className="mafius-card flex shrink-0 items-center gap-2.5 px-3 py-2">
                  <span className="mafius-icon-well text-purple-300">
                    <Icon className="h-3.5 w-3.5" />
                  </span>
                  <div className="min-w-0 flex-1">
                    <div className="mafius-title">{row.label}</div>
                    <div className="mafius-desc truncate">
                      {dev ? dev.display_name.replace(/\s*\([^)]*\)/g, "") : "Not detected"}
                    </div>
                  </div>
                  {dev && (
                    <div className="flex shrink-0 flex-col items-end gap-0.5 text-[11px]">
                      <span className={`font-medium ${on ? "text-emerald-300" : "text-amber-300"}`}>
                        {on ? "MSI Enabled" : !canUseMsi(dev) ? "MSI not detected" : "Needs MSI"}
                      </span>
                      <span className="text-zinc-400">
                        {mode !== "specified"
                          ? "Windows default"
                          : cpus.length > 0
                          ? `CPU ${cpus.join(", ")}`
                          : "No thread picked"}
                        {staged && <span className="text-purple-300"> (staged)</span>}
                      </span>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </section>

        <section className="mafius-inner-scroll col-span-5 flex min-h-0 min-w-0 flex-col gap-2 overflow-y-auto">
          <div className="mafius-card flex shrink-0 flex-col gap-2 p-3">
            <div className="mafius-title">Message Signaled Interrupts (MSI)</div>
            <p className="mafius-desc">
              Gives each device its own way to signal the CPU instead of sharing an interrupt line.
            </p>
            <button
              type="button"
              onClick={() => onStageMsi(gaming.filter(eligible))}
              disabled={gamingNeedMsi === 0}
              className="mafius-btn mafius-btn-primary"
            >
              <Sparkles className="h-3.5 w-3.5" />
              {gamingNeedMsi === 0
                ? "No eligible devices to change"
                : `Stage MSI on for ${gamingNeedMsi} device${gamingNeedMsi === 1 ? "" : "s"}`}
            </button>
            {gamingUndeclared > 0 && (
              <p className="mafius-desc">
                Skips {gamingUndeclared} device{gamingUndeclared === 1 ? "" : "s"} without detected MSI support.
              </p>
            )}
          </div>

          <div className="mafius-card flex shrink-0 flex-col gap-2 p-3">
            <div className="mafius-title">Auto-Isolate Gaming Interrupts</div>
            <p className="mafius-desc">
              Puts your graphics card, mouse and keyboard controllers on their own threads, away from CPU 0.
            </p>
            {plan.ok ? (
              plan.notes.map((note) => (
                <p key={note} className="text-[11px] text-amber-200">
                  {note}
                </p>
              ))
            ) : (
              <p className="text-[11px] text-amber-200">{plan.reason}</p>
            )}
            <button
              type="button"
              onClick={onIsolate}
              disabled={!plan.ok}
              className="mafius-btn mafius-btn-primary"
            >
              <Cpu className="h-3.5 w-3.5" />
              Stage safe CPU pins
            </button>
            <button type="button" onClick={onWindowsDefault} className="mafius-btn">
              <RotateCcw className="h-3.5 w-3.5" />
              Reset to Windows Default
            </button>
            <p className="mafius-desc">
              Reset stages default CPU steering for every listed device. MSI settings stay as they are.
            </p>
          </div>

          <p className="mafius-desc shrink-0 px-0.5">
            Nothing changes until you choose Preview &amp; apply. Restart Windows afterwards.
          </p>
        </section>
      </div>

      <div className="flex shrink-0 items-center gap-1.5 px-0.5 text-[10.5px] text-zinc-500">
        <ShieldAlert className="h-3.5 w-3.5 shrink-0 text-amber-400/85" />
        <span>NVMe/SATA storage &amp; PCIe root bridges are locked and excluded.</span>
      </div>
    </div>
  );
}

interface IrqAffinityViewProps {
  topologyHint?: string;
  isAdmin: boolean;
  isNative: boolean;
  onApplied: (result: ApplyIrqTweaksResult) => void;
  onNotify: (tone: "success" | "warning" | "error", message: string) => void;
}

type CategoryFilter = "all" | IrqCategory;

const FILTER_TABS: Array<{ id: CategoryFilter; label: string }> = [
  { id: "all", label: "ALL" },
  { id: "gpu", label: "GPU" },
  { id: "usb_xhci", label: "USB xHCI" },
  { id: "nic", label: "NIC" },
  { id: "audio", label: "AUDIO" },
];

const CATEGORY_META: Record<
  IrqCategory,
  { label: string; icon: React.ComponentType<{ className?: string }> }
> = {
  gpu: { label: "GPU", icon: Monitor },
  usb_xhci: { label: "USB xHCI", icon: Usb },
  nic: { label: "NIC", icon: Network },
  audio: { label: "AUDIO", icon: Headphones },
};

const MSI_SUBKEY_REL =
  "Device Parameters\\Interrupt Management\\MessageSignaledInterruptProperties";
const AFF_SUBKEY_REL = "Device Parameters\\Interrupt Management\\Affinity Policy";

function deviceToEdit(dev: IrqDevice): IrqDeviceEdit {
  return {
    instance_id: dev.instance_id,
    msi_enabled: dev.msi_enabled,
    affinity_mode: dev.affinity_mode,
    affinity_cpus: [...dev.affinity_cpus].sort((a, b) => a - b),
  };
}

function encodeKaffinityLe(cpus: number[]): {
  maskHex: string;
  leBytesHex: string;
  bytes: number[];
} {
  if (cpus.length === 0) {
    return { maskHex: "0x0", leBytesHex: "—", bytes: [] };
  }
  let mask = 0n;
  for (const cpu of cpus) {
    if (cpu >= 0 && cpu < 64) {
      mask |= 1n << BigInt(cpu);
    }
  }
  const bytes: number[] = [];
  let v = mask;
  for (let i = 0; i < 8; i++) {
    bytes.push(Number(v & 0xffn));
    v >>= 8n;
  }
  while (bytes.length > 1 && bytes[bytes.length - 1] === 0) {
    bytes.pop();
  }
  return {
    maskHex: `0x${mask.toString(16).toUpperCase()}`,
    leBytesHex: bytes
      .map((b) => b.toString(16).toUpperCase().padStart(2, "0"))
      .join(" "),
    bytes,
  };
}

function sameCpuSet(a: number[], b: number[]): boolean {
  const sa = [...new Set(a)].sort((x, y) => x - y);
  const sb = [...new Set(b)].sort((x, y) => x - y);
  if (sa.length !== sb.length) return false;
  return sa.every((v, idx) => v === sb[idx]);
}

function isDeviceDirty(live: IrqDevice, edit: IrqDeviceEdit | undefined): boolean {
  if (!edit) return false;
  if (edit.msi_enabled !== live.msi_enabled) return true;
  if (edit.affinity_mode !== live.affinity_mode) return true;
  if (edit.affinity_mode === "specified") {
    return !sameCpuSet(edit.affinity_cpus, live.affinity_cpus);
  }
  return false;
}

function friendlyControllerTitle(dev: IrqDevice): {
  title: string;
  subtitle: string | null;
} {
  if (dev.category !== "usb_xhci") {
    return { title: dev.display_name, subtitle: null };
  }
  const hasMouse = dev.attached_peripherals.some((p) => p.kind === "mouse");
  const hasKb = dev.attached_peripherals.some((p) => p.kind === "keyboard");
  const hasAudio = dev.attached_peripherals.some((p) => p.kind === "audio");
  const roleTitle = hasMouse
    ? "Mouse USB Controller"
    : hasKb
    ? "Keyboard USB Controller"
    : hasAudio
    ? "Audio USB Controller"
    : dev.attached_peripherals.length > 0
    ? "USB Device Controller"
    : "Unused USB Controller";

  const hwShort = dev.display_name
    .replace(/\s*Controller\s*/i, " ")
    .replace(/\s*\(([^)]*)\)\s*/, (_, inner: string) => ` ${inner.split("·")[0].trim()}`)
    .replace(/\s+/g, " ")
    .trim();
  const subtitle = dev.pci_location ? `${hwShort} · PCI ${dev.pci_location}` : hwShort;
  return { title: roleTitle, subtitle };
}

function formatAffinityChip(mode: IrqAffinityMode, cpus: number[]): string {
  if (mode === "default" || cpus.length === 0) return "DEFAULT";
  const sorted = [...cpus].sort((a, b) => a - b);
  if (sorted.length <= 2) return `CPU ${sorted.join(",")}`;
  return `${sorted.length} CPUS`;
}

interface SegmentedOption<T extends string | boolean> {
  value: T;
  label: string;
  recommended?: boolean;
  warning?: boolean;
  tooltip?: string;
}

interface SegmentedControlProps<T extends string | boolean> {
  value: T;
  options: SegmentedOption<T>[];
  onChange: (next: T) => void;
  ariaLabel: string;
}

function SegmentedControl<T extends string | boolean>({
  value,
  options,
  onChange,
  ariaLabel,
}: SegmentedControlProps<T>) {
  return (
    <RecSegmentedControl
      value={value}
      options={options}
      onChange={onChange}
      ariaLabel={ariaLabel}
    />
  );
}

export function IrqAffinityView({
  isAdmin,
  isNative,
  onApplied,
  onNotify,
  topologyHint,
}: IrqAffinityViewProps) {
  const [viewMode, setViewMode] = useState<"simple" | "advanced">("simple");
  const initialCached = useMemo(() => getCachedIrqState(), []);
  const [liveState, setLiveState] = useState<IrqState | null>(() => initialCached);
  const [stagedMap, setStagedMap] = useState<Record<string, IrqDeviceEdit>>(() => {
    if (!initialCached) return {};
    const nextMap: Record<string, IrqDeviceEdit> = {};
    for (const dev of initialCached.devices) {
      nextMap[dev.instance_id] = deviceToEdit(dev);
    }
    return nextMap;
  });
  const [filter, setFilter] = useState<CategoryFilter>("all");
  const [selectedId, setSelectedId] = useState<string | null>(
    () => initialCached?.devices[0]?.instance_id ?? null
  );

  const [loading, setLoading] = useState(() => !initialCached);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [applying, setApplying] = useState(false);

  const [modalOpen, setModalOpen] = useState(false);
  const [diffs, setDiffs] = useState<TweakDiffItem[]>([]);
  const [applyResult, setApplyResult] = useState<ApplyIrqTweaksResult | null>(
    null
  );
  const [lastSnapshotBanner, setLastSnapshotBanner] = useState<{
    id: string;
    verified: boolean;
  } | null>(null);

  const hydrateFromState = useCallback((state: IrqState) => {
    setLiveState(state);
    const nextMap: Record<string, IrqDeviceEdit> = {};
    for (const dev of state.devices) {
      nextMap[dev.instance_id] = deviceToEdit(dev);
    }
    setStagedMap(nextMap);
    setSelectedId((prev) =>
      prev && state.devices.some((d) => d.instance_id === prev)
        ? prev
        : state.devices[0]?.instance_id ?? null
    );
  }, []);

  const loadState = useCallback(async (forceRefresh = false) => {
    setLoading(true);
    try {
      const s = await getIrqState(forceRefresh);
      hydrateFromState(s);
    } catch (err) {
      onNotify(
        "error",
        err instanceof Error
          ? err.message
          : "Failed to scan PCI IRQ / MSI / Affinity state"
      );
    } finally {
      setLoading(false);
    }
  }, [hydrateFromState, onNotify]);

  useEffect(() => {
    if (!initialCached) {
      void loadState(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const categoryCounts = useMemo(() => {
    const counts: Record<CategoryFilter, number> = {
      all: 0,
      gpu: 0,
      usb_xhci: 0,
      nic: 0,
      audio: 0,
    };
    if (!liveState) return counts;
    counts.all = liveState.devices.length;
    for (const d of liveState.devices) {
      counts[d.category]++;
    }
    return counts;
  }, [liveState]);

  const filteredDevices = useMemo(() => {
    if (!liveState) return [];
    if (filter === "all") return liveState.devices;
    return liveState.devices.filter((d) => d.category === filter);
  }, [liveState, filter]);

  const selectedDevice = useMemo(() => {
    if (!liveState || !selectedId) return null;
    return (
      liveState.devices.find((d) => d.instance_id === selectedId) ??
      liveState.devices[0] ??
      null
    );
  }, [liveState, selectedId]);

  const selectedEdit = selectedDevice
    ? stagedMap[selectedDevice.instance_id]
    : undefined;

  const dirtyEdits = useMemo(() => {
    if (!liveState) return [];
    return liveState.devices
      .filter((dev) => isDeviceDirty(dev, stagedMap[dev.instance_id]))
      .map((dev) => stagedMap[dev.instance_id]);
  }, [liveState, stagedMap]);

  const invalidEmptyMaskDevices = useMemo(() => {
    if (!liveState) return [];
    return liveState.devices.filter((dev) => {
      const edit = stagedMap[dev.instance_id];
      return edit?.affinity_mode === "specified" && edit.affinity_cpus.length === 0;
    });
  }, [liveState, stagedMap]);

  const stagedChangeCount = useMemo(() => {
    if (!liveState) return 0;
    let count = 0;
    for (const dev of liveState.devices) {
      const edit = stagedMap[dev.instance_id];
      if (!edit) continue;
      if (edit.msi_enabled !== dev.msi_enabled) count++;
      if (edit.affinity_mode !== dev.affinity_mode) {
        if (edit.affinity_mode === "specified") {
          count += edit.affinity_cpus.length > 0 ? 2 : 0;
        } else {
          if (dev.device_policy_raw !== null) count++;
          if (dev.affinity_raw_bytes !== null) count++;
        }
      } else if (
        edit.affinity_mode === "specified" &&
        edit.affinity_cpus.length > 0 &&
        !sameCpuSet(edit.affinity_cpus, dev.affinity_cpus)
      ) {
        count++;
      }
    }
    return count;
  }, [liveState, stagedMap]);

  const updateSelectedEdit = useCallback(
    (updater: (cur: IrqDeviceEdit) => IrqDeviceEdit) => {
      if (!selectedDevice) return;
      const id = selectedDevice.instance_id;
      setStagedMap((prev) => {
        const cur = prev[id] ?? deviceToEdit(selectedDevice);
        return { ...prev, [id]: updater(cur) };
      });
    },
    [selectedDevice]
  );

  const toggleCpuBit = useCallback(
    (cpu: number) => {
      updateSelectedEdit((cur) => {
        const exists = cur.affinity_cpus.includes(cpu);
        const next = exists
          ? cur.affinity_cpus.filter((c) => c !== cpu)
          : [...cur.affinity_cpus, cpu].sort((a, b) => a - b);
        return { ...cur, affinity_cpus: next };
      });
    },
    [updateSelectedEdit]
  );

  const handleRecommendMsiOn = useCallback(() => {
    if (!liveState) return;
    const next = { ...stagedMap };
    let stagedCount = 0;
    for (const dev of liveState.devices) {
      const cur = next[dev.instance_id] ?? deviceToEdit(dev);
      // Only devices that can do MSI; others stay as they are.
      if (canUseMsi(dev) && !cur.msi_enabled) {
        next[dev.instance_id] = { ...cur, msi_enabled: true };
        stagedCount++;
      }
    }
    setStagedMap(next);
    if (stagedCount === 0) {
      onNotify("success", "No eligible devices need an MSI change.");
    } else {
      onNotify(
        "success",
        `Staged MSI ON for ${stagedCount} legacy device${stagedCount === 1 ? "" : "s"}. Affinities left unchanged.`
      );
    }
  }, [liveState, stagedMap, onNotify]);

  // Simple mode: only the gaming devices listed in its health panel.
  const handleStageGamingMsi = (targets: IrqDevice[]) => {
    const next = { ...stagedMap };
    for (const dev of targets) {
      next[dev.instance_id] = {
        ...(next[dev.instance_id] ?? deviceToEdit(dev)),
        msi_enabled: true,
      };
    }
    setStagedMap(next);
    onNotify(
      "success",
      `Staged MSI ON for ${targets.length} gaming device${targets.length === 1 ? "" : "s"}.`
    );
  };

  const handleResetStaged = useCallback(() => {
    if (!liveState) return;
    const nextMap: Record<string, IrqDeviceEdit> = {};
    for (const dev of liveState.devices) {
      nextMap[dev.instance_id] = deviceToEdit(dev);
    }
    setStagedMap(nextMap);
  }, [liveState]);

  const handleOpenPreview = useCallback(async () => {
    if (dirtyEdits.length === 0 || invalidEmptyMaskDevices.length > 0) return;
    setPreviewLoading(true);
    setApplyResult(null);
    try {
      const items = await previewIrqTweaks(dirtyEdits);
      setDiffs(items);
      setModalOpen(true);
    } catch (err) {
      onNotify(
        "error",
        err instanceof Error ? err.message : "Failed to compute IRQ dry-run diff"
      );
    } finally {
      setPreviewLoading(false);
    }
  }, [dirtyEdits, invalidEmptyMaskDevices.length, onNotify]);

  const handleConfirmApply = useCallback(async () => {
    if (dirtyEdits.length === 0) return;
    setApplying(true);
    try {
      const stamp = new Date().toISOString().slice(11, 19);
      const res = await applyIrqTweaks(
        dirtyEdits,
        `IRQ, MSI & Affinity (${stamp} UTC)`
      );
      setApplyResult(res);
      hydrateFromState(res.updated_state);
      if (res.snapshot_id) {
        setLastSnapshotBanner({
          id: res.snapshot_id,
          verified: res.all_verified,
        });
      }
      onApplied(res);
      if (res.all_verified) {
        onNotify(
          "warning",
          `Applied & verified ${res.results.length} IRQ/MSI change(s). Reboot Windows to activate.`
        );
      } else {
        onNotify(
          "error",
          "One or more IRQ/MSI registry writes failed verification."
        );
      }
    } catch (err) {
      onNotify(
        "error",
        err instanceof Error ? err.message : "Failed to apply IRQ/MSI tweaks"
      );
    } finally {
      setApplying(false);
    }
  }, [dirtyEdits, hydrateFromState, onApplied, onNotify]);

  const threadCount = Math.min(liveState?.logical_threads ?? 16, 64);
  const cpuIndices = useMemo(
    () => Array.from({ length: threadCount }, (_, i) => i),
    [threadCount]
  );

  const maskInfo = useMemo(
    () => encodeKaffinityLe(selectedEdit?.affinity_cpus ?? []),
    [selectedEdit?.affinity_cpus]
  );

  // Cross-device thread occupancy map (excludes currently selected device)
  const threadOccupants = useMemo(() => {
    const map = new Map<
      number,
      Array<{ tag: string; colorClass: string; name: string }>
    >();
    const add = (
      cpu: number,
      tag: string,
      colorClass: string,
      name: string
    ) => {
      const list = map.get(cpu) ?? [];
      if (!list.some((item) => item.tag === tag && item.name === name)) {
        list.push({ tag, colorClass, name });
        map.set(cpu, list);
      }
    };

    add(0, "OS", "text-amber-300/95", "Windows timer / DPC core");

    if (!liveState) return map;
    for (const dev of liveState.devices) {
      if (selectedDevice && dev.instance_id === selectedDevice.instance_id) {
        continue;
      }
      const edit = stagedMap[dev.instance_id];
      const mode = edit ? edit.affinity_mode : dev.affinity_mode;
      const cpus = edit ? edit.affinity_cpus : dev.affinity_cpus;
      if (mode !== "specified" || cpus.length === 0) continue;

      let tag = "DEV";
      let colorClass = "text-zinc-300";
      if (dev.category === "gpu") {
        tag = "GPU";
        colorClass = "text-emerald-300";
      } else if (dev.category === "usb_xhci") {
        if (dev.attached_peripherals.some((p) => p.kind === "mouse")) {
          tag = "MOUSE";
          colorClass = "text-emerald-300";
        } else if (dev.attached_peripherals.some((p) => p.kind === "keyboard")) {
          tag = "KB";
          colorClass = "text-sky-300";
        } else if (dev.attached_peripherals.some((p) => p.kind === "audio")) {
          tag = "AUDIO";
          colorClass = "text-cyan-300";
        } else {
          tag = "USB";
          colorClass = "text-zinc-300";
        }
      } else if (dev.category === "nic") {
        tag = "NIC";
        colorClass = "text-violet-300";
      } else if (dev.category === "audio") {
        tag = "AUDIO";
        colorClass = "text-cyan-300";
      }

      const roleName = friendlyControllerTitle(dev).title;
      for (const cpu of cpus) {
        add(cpu, tag, colorClass, roleName);
      }
    }
    return map;
  }, [liveState, stagedMap, selectedDevice]);

  // Live IRQ Isolation Health Check across GPU + mouse xHCI controller
  const isolationCheck = useMemo(() => {
    if (!liveState) return null;
    const gpuDevs = liveState.devices.filter((d) => d.category === "gpu");
    const mouseDevs = liveState.devices.filter((d) =>
      d.attached_peripherals.some((p) => p.kind === "mouse")
    );
    const gpuCpus = new Set<number>();
    const mouseCpus = new Set<number>();
    const core0Users: string[] = [];

    for (const d of liveState.devices) {
      const edit = stagedMap[d.instance_id];
      const mode = edit ? edit.affinity_mode : d.affinity_mode;
      const cpus = edit ? edit.affinity_cpus : d.affinity_cpus;
      if (mode === "specified" && cpus.includes(0)) {
        core0Users.push(d.category === "gpu" ? "GPU" : d.display_name.split(" ").slice(0, 2).join(" "));
      }
    }
    for (const d of gpuDevs) {
      const edit = stagedMap[d.instance_id];
      const mode = edit ? edit.affinity_mode : d.affinity_mode;
      const cpus = edit ? edit.affinity_cpus : d.affinity_cpus;
      if (mode === "specified") cpus.forEach((c) => gpuCpus.add(c));
    }
    for (const d of mouseDevs) {
      const edit = stagedMap[d.instance_id];
      const mode = edit ? edit.affinity_mode : d.affinity_mode;
      const cpus = edit ? edit.affinity_cpus : d.affinity_cpus;
      if (mode === "specified") cpus.forEach((c) => mouseCpus.add(c));
    }

    const sharedMouseGpu: number[] = [];
    for (const c of mouseCpus) {
      if (gpuCpus.has(c)) sharedMouseGpu.push(c);
    }

    return {
      core0Free: core0Users.length === 0,
      core0Users,
      hasMouse: mouseDevs.length > 0,
      hasGpu: gpuDevs.length > 0,
      mousePinned: mouseCpus.size > 0,
      gpuPinned: gpuCpus.size > 0,
      isolated: sharedMouseGpu.length === 0,
      sharedMouseGpu: sharedMouseGpu.sort((a, b) => a - b),
      gpuCpus: [...gpuCpus].sort((a, b) => a - b),
      mouseCpus: [...mouseCpus].sort((a, b) => a - b),
    };
  }, [liveState, stagedMap]);

  const pinPlan = useMemo<PinPlan>(
    () =>
      liveState
        ? planGamingPins(liveState, topologyHint)
        : { ok: false, reason: "Hardware has not been read yet." },
    [liveState, topologyHint]
  );

  const handleAutoIsolate = () => {
    if (!liveState || !pinPlan.ok) return;
    const next = { ...stagedMap };
    for (const dev of liveState.devices) {
      const cpu = pinPlan.pins.get(dev.instance_id);
      if (cpu === undefined) continue;
      next[dev.instance_id] = {
        ...(next[dev.instance_id] ?? deviceToEdit(dev)),
        affinity_mode: "specified",
        affinity_cpus: [cpu],
      };
    }
    setStagedMap(next);
    onNotify("success", "CPU pins staged. Use Preview & apply to save them.");
  };

  const handleWindowsDefault = () => {
    if (!liveState) return;
    const next = { ...stagedMap };
    for (const dev of liveState.devices) {
      next[dev.instance_id] = {
        ...(next[dev.instance_id] ?? deviceToEdit(dev)),
        affinity_mode: "default",
        affinity_cpus: [...dev.affinity_cpus],
      };
    }
    setStagedMap(next);
    onNotify("success", "Windows default CPU steering selected for all devices.");
  };

  const gridColsClass =
    threadCount <= 8
      ? "grid-cols-4"
      : threadCount <= 16
      ? "grid-cols-8"
      : threadCount <= 24
      ? "grid-cols-8"
      : "grid-cols-8";

  if (loading && !liveState) {
    return (
      <div className="flex h-full min-h-0 min-w-0 w-full items-center justify-center gap-2 text-[12px] text-zinc-400">
        <Loader2 className="h-4 w-4 animate-spin text-purple-400" />
        Scanning allowlisted PCI devices, MSI mode, and HID-to-xHCI topology...
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col gap-2.5 overflow-hidden">
      {/* Header strip */}
      <div className="mafius-header flex shrink-0 min-w-0 items-center justify-between gap-3 pb-2">
        <div className="min-w-0">
          <h1 className="text-[15px] font-semibold tracking-[-0.011em] text-zinc-100">
            IRQ, MSI Mode &amp; Interrupt Affinity Mapper
          </h1>
          <p className="mafius-desc mt-0.5">
            Configure Message Signaled Interrupts (MSI) and pin GPU, USB xHCI, NIC, and Audio interrupts to dedicated CPU threads.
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
                <span className="max-w-[130px] truncate">
                  {lastSnapshotBanner.id}
                </span>
              </span>
            </Tooltip>
          )}
          <div
            role="group"
            aria-label="View mode"
            className="flex items-center gap-0.5 rounded-lg border border-line bg-black/40 p-0.5"
          >
            {(["simple", "advanced"] as const).map((id) => (
              <button
                key={id}
                type="button"
                aria-pressed={viewMode === id}
                onClick={() => setViewMode(id)}
                className={`h-6 cursor-pointer rounded-md border px-3 text-[11px] font-semibold capitalize transition-colors ${
                  viewMode === id
                    ? "mafius-seg-active"
                    : "border-transparent text-zinc-400 hover:bg-white/[0.04] hover:text-zinc-200"
                }`}
              >
                {id}
              </button>
            ))}
          </div>
          <Tooltip
            side="bottom"
            content="Re-scan PCI Interrupt Management registry keys and HID parent xHCI controllers"
          >
            <button
              type="button"
              onClick={() => void loadState(true)}
              disabled={loading}
              className="mafius-btn shrink-0"
            >
              <RefreshCw className={`h-3 w-3 ${loading ? "animate-spin" : ""}`} />
              Read live
            </button>
          </Tooltip>
        </div>
      </div>

      {/* Main 2-column zero-scroll hardware console (~42% / ~58%) */}
      {viewMode === "simple" && liveState && isolationCheck && (
        <SimplePanel
          devices={liveState.devices}
          stagedMap={stagedMap}
          check={isolationCheck}
          plan={pinPlan}
          onStageMsi={handleStageGamingMsi}
          onIsolate={handleAutoIsolate}
          onWindowsDefault={handleWindowsDefault}
        />
      )}

      {viewMode === "advanced" && liveState && (
        <div className="grid min-h-0 min-w-0 flex-1 grid-cols-12 gap-3 overflow-hidden">
          {/* LEFT (~42%): PCI Device List */}
          <section className="col-span-5 flex min-h-0 min-w-0 flex-col gap-2 overflow-hidden">
            <div className="flex shrink-0 items-center justify-between gap-2 px-0.5">
              <div className="flex items-center gap-1.5">
                <span className="mafius-icon-well"><Cpu className="h-3.5 w-3.5 text-purple-300" /></span>
                <span className="text-[12px] font-semibold text-zinc-300">PCI Devices</span>
              </div>
              <Tooltip
                side="bottom"
                content={`Detected ${liveState.physical_cores} physical cores / ${liveState.logical_threads} logical threads${liveState.smt_enabled ? " (SMT/HT active)" : ""}`}
              >
                <span className="font-mono-tech text-[10px] text-zinc-500 tabular-nums">
                  {liveState.physical_cores}C / {liveState.logical_threads}T
                </span>
              </Tooltip>
            </div>

            {/* Filter pills */}
            <div className="flex shrink-0 flex-wrap items-center gap-0.5 rounded-lg border border-line bg-black/40 p-0.5">
              {FILTER_TABS.map((tab) => {
                const active = filter === tab.id;
                return (
                  <button
                    key={tab.id}
                    type="button"
                    onClick={() => setFilter(tab.id)}
                    className={`inline-flex h-6 flex-1 cursor-pointer items-center justify-center gap-1 whitespace-nowrap rounded-md border px-2 text-[10.5px] font-semibold uppercase tracking-wide transition-colors ${
                      active
                        ? "mafius-seg-active"
                        : "border-transparent text-zinc-400 hover:bg-white/[0.04] hover:text-zinc-200"
                    }`}
                  >
                    <span>{tab.label}</span>
                    <span
                      className={`tabular-nums ${
                        active ? "text-purple-200/90" : "text-zinc-500"
                      }`}
                    >
                      {categoryCounts[tab.id]}
                    </span>
                  </button>
                );
              })}
            </div>

            {/* Device list (subtle internal scroll only when >6 devices) */}
            <div className="mafius-inner-scroll flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto pr-0.5">
              {filteredDevices.length === 0 ? (
                <div className="flex flex-1 items-center justify-center rounded-lg border border-dashed border-white/[0.08] px-3 text-center text-[11px] text-zinc-500">
                  No editable PCI devices found in this category.
                </div>
              ) : (
                filteredDevices.map((dev) => {
                  const meta = CATEGORY_META[dev.category];
                  const Icon = meta.icon;
                  const edit = stagedMap[dev.instance_id];
                  const dirty = isDeviceDirty(dev, edit);
                  const active = selectedDevice?.instance_id === dev.instance_id;
                  const hasPeripherals = dev.attached_peripherals.length > 0;
                  const liveAffLabel = formatAffinityChip(
                    dev.affinity_mode,
                    dev.affinity_cpus
                  );
                  const { title: cardTitle, subtitle: cardSubtitle } =
                    friendlyControllerTitle(dev);

                  return (
                    <button
                      key={dev.instance_id}
                      type="button"
                      onClick={() => setSelectedId(dev.instance_id)}
                      className={`mafius-card group flex shrink-0 cursor-pointer flex-col gap-1.5 px-3 py-2 text-left ${
                        active
                          ? "border-purple-500/70 shadow-[0_0_14px_rgba(147,51,234,0.22)]"
                          : ""
                      }`}
                    >
                      <div className="flex min-w-0 items-center justify-between gap-2">
                        <div className="flex min-w-0 items-center gap-2">
                          <span className="mafius-icon-well text-purple-300">
                            <Icon className="h-3.5 w-3.5" />
                          </span>
                          <Tooltip
                            side="top"
                            className="min-w-0"
                            content={
                              <div className="flex flex-col gap-0.5 font-mono-tech text-[10px]">
                                <span className="font-sans text-[11px] font-semibold text-zinc-100">
                                  {dev.display_name}
                                </span>
                                <span className="text-zinc-400">
                                  {dev.instance_id}
                                </span>
                              </div>
                            }
                          >
                            <div className="min-w-0">
                              <span className="mafius-title block leading-tight">
                                {cardTitle}
                              </span>
                              {cardSubtitle && (
                                <span className="mt-0.5 block break-words font-mono-tech text-[10px] text-zinc-500 tabular-nums">
                                  {cardSubtitle}
                                </span>
                              )}
                            </div>
                          </Tooltip>
                        </div>
                        {dirty && (
                          <Tooltip
                            side="top"
                            content="Staged changes pending preview & apply"
                          >
                            <span className="h-2 w-2 shrink-0 rounded-full bg-purple-400 shadow-[0_0_8px_rgba(192,132,252,0.9)]" />
                          </Tooltip>
                        )}
                      </div>

                      {/* Quiet metadata */}
                      <div className="flex flex-wrap items-center gap-2">
                        <StatusRecBadge
                          isOptimal={dev.msi_enabled}
                          liveLabel="LEGACY"
                          warnWhenSuboptimal
                        />
                        <span
                          className={`font-mono-tech text-[10px] tabular-nums ${
                            dev.affinity_mode === "specified" ? "text-violet-300" : "text-zinc-500"
                          }`}
                        >
                          {liveAffLabel}
                        </span>
                        <BusTopologyBadge busType={dev.controller_bus_type} />
                        {!cardSubtitle && dev.pci_location && (
                          <span className="font-mono-tech text-[10px] text-zinc-500 tabular-nums">
                            PCI {dev.pci_location}
                          </span>
                        )}
                      </div>

                      {/* Directly visible color-coded peripheral chips */}
                      {hasPeripherals && (
                        <div className="flex flex-wrap items-center gap-1 pt-0.5">
                          {dev.attached_peripherals.map((p, idx) => (
                            <PeripheralChip key={`${p.kind}-${p.name}-${idx}`} p={p} compact />
                          ))}
                        </div>
                      )}
                    </button>
                  );
                })
              )}
            </div>

            {/* Bottom guardrail note */}
            <div className="flex shrink-0 items-center gap-1.5 px-0.5 text-[10.5px] text-zinc-500">
              <ShieldAlert className="h-3.5 w-3.5 shrink-0 text-amber-400/85" />
              <span>
                NVMe/SATA storage &amp; PCIe root bridges are locked and excluded.
              </span>
            </div>
          </section>

          {/* RIGHT (~58%): Device Inspector */}
          <section className="col-span-7 flex min-h-0 min-w-0 flex-col gap-2.5 overflow-hidden">
            {/* Sleek IRQ Isolation Check Bar */}
            {isolationCheck && (
              <div className="mafius-card flex shrink-0 flex-wrap items-center justify-between gap-2 px-3 py-1.5">
                <span className="text-[11px] font-medium text-zinc-500">
                  Isolation check
                </span>
                <div className="flex flex-wrap items-center gap-3">
                  <Tooltip
                    side="bottom"
                    content={
                      isolationCheck.core0Free
                        ? "No pinned GPU, USB, NIC, or Audio device uses CPU 0 (Windows timer / DPC core)."
                        : `Core 0 currently pinned by: ${isolationCheck.core0Users.join(", ")}`
                    }
                  >
                    <span
                      className={`inline-flex items-center gap-1.5 text-[11px] font-medium ${
                        isolationCheck.core0Free ? "text-zinc-300" : "text-amber-300"
                      }`}
                    >
                      {isolationCheck.core0Free ? (
                        <OptimalBadge />
                      ) : (
                        <AlertTriangle className="h-3 w-3" />
                      )}
                      {isolationCheck.core0Free ? "Core 0 Free" : "Core 0 Used"}
                    </span>
                  </Tooltip>

                  <Tooltip
                    side="bottom"
                    content={
                      !isolationCheck.isolated
                        ? `Mouse controller and GPU share pinned thread(s): CPU ${isolationCheck.sharedMouseGpu.join(", ")}`
                        : isolationCheck.mousePinned && isolationCheck.gpuPinned
                        ? `Mouse on CPU ${isolationCheck.mouseCpus.join(", ")} · GPU on CPU ${isolationCheck.gpuCpus.join(", ")}`
                        : "No pinned thread overlap detected between Mouse xHCI controller and GPU."
                    }
                  >
                    <span
                      className={`inline-flex items-center gap-1.5 text-[11px] font-medium ${
                        isolationCheck.isolated ? "text-zinc-300" : "text-amber-300"
                      }`}
                    >
                      {isolationCheck.isolated ? (
                        <OptimalBadge />
                      ) : (
                        <AlertTriangle className="h-3 w-3" />
                      )}
                      {isolationCheck.isolated
                        ? isolationCheck.mousePinned && isolationCheck.gpuPinned
                          ? "Mouse & GPU Isolated"
                          : "No Thread Conflict"
                        : `Shared CPU ${isolationCheck.sharedMouseGpu.join(",")}`}
                    </span>
                  </Tooltip>
                </div>
              </div>
            )}

            {!selectedDevice || !selectedEdit ? (
              <div className="flex flex-1 items-center justify-center text-[12px] text-zinc-500">
                Select a PCI device on the left to inspect MSI and interrupt affinity settings.
              </div>
            ) : (
              <>
                {/* Inspector header */}
                <div className="flex shrink-0 min-w-0 items-start justify-between gap-3 border-b border-white/[0.06] pb-2.5">
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <Tooltip
                        side="bottom"
                        content={
                          <div className="flex flex-col gap-1 font-mono-tech text-[10px]">
                            <span className="text-zinc-200">
                              {selectedDevice.instance_id}
                            </span>
                            <span className="text-zinc-400">
                              Class: {selectedDevice.class_name} · Service:{" "}
                              {selectedDevice.service}
                            </span>
                          </div>
                        }
                      >
                        <h2 className="inline-flex max-w-full cursor-default items-center gap-1.5 text-[14px] font-semibold text-zinc-100">
                          <span>
                            {selectedDevice.display_name}
                          </span>
                          <Info className="h-3.5 w-3.5 shrink-0 text-purple-400/75" />
                        </h2>
                      </Tooltip>
                    </div>
                    <div className="mt-1 flex flex-wrap items-center gap-1.5">
                      <span className="text-[11px] font-medium text-zinc-400">
                        {CATEGORY_META[selectedDevice.category].label}
                      </span>
                      <BusTopologyBadge busType={selectedDevice.controller_bus_type} />
                      {selectedDevice.pci_location && (
                        <span className="font-mono-tech text-[10px] text-zinc-500 tabular-nums">
                          PCI {selectedDevice.pci_location}
                        </span>
                      )}
                      {selectedDevice.vid_pid && (
                        <span className="font-mono-tech text-[10px] text-zinc-500 tabular-nums">
                          {selectedDevice.vid_pid}
                        </span>
                      )}
                      <span className="font-mono-tech text-[10px] text-zinc-500">
                        {selectedDevice.service || "—"}
                      </span>
                    </div>
                    {selectedDevice.attached_peripherals.length > 0 && (
                      <div className="mt-1.5 flex flex-wrap items-center gap-1.5">
                        {selectedDevice.attached_peripherals.map((p, idx) => (
                          <PeripheralChip key={`${p.kind}-${p.name}-${idx}`} p={p} />
                        ))}
                      </div>
                    )}
                  </div>
                  <Tooltip
                    side="bottom"
                    content="All PCI MSI and interrupt affinity changes take effect on the next Windows restart. Live device restarts are intentionally blocked."
                  >
                    <span className="inline-flex shrink-0 items-center gap-1 text-[10.5px] font-medium text-amber-300/90">
                      <AlertTriangle className="h-2.5 w-2.5 shrink-0" />
                      REBOOT
                    </span>
                  </Tooltip>
                </div>

                {/* MSI Mode control card */}
                <div
                  className={`mafius-card mafius-tweak-row shrink-0 px-3 py-2 ${
                    selectedEdit.msi_enabled !== selectedDevice.msi_enabled
                      ? "border-purple-500/60"
                      : ""
                  }`}
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <span className="mafius-title">
                        MSI Mode
                      </span>
                      <StatusRecBadge
                        isOptimal={selectedDevice.msi_enabled}
                        liveLabel="LEGACY"
                        recLabel="MSI ON"
                        warnWhenSuboptimal={!selectedDevice.msi_enabled}
                      />
                      <Tooltip
                        side="top"
                        content={`HKLM\\${selectedDevice.reg_base_path}\\${MSI_SUBKEY_REL}::MSISupported (REG_DWORD: 1 = MSI ON, 0 = Legacy IRQ)`}
                      >
                        <Info className="h-3 w-3 shrink-0 text-purple-400/75" />
                      </Tooltip>
                    </div>
                    <p className="mafius-desc mt-0.5">
                      Lets this device talk directly to the CPU instead of sharing an interrupt line. Keep ON.
                    </p>
                  </div>
                  <SegmentedControl
                    value={selectedEdit.msi_enabled}
                    ariaLabel="MSI Mode"
                    onChange={(next) =>
                      updateSelectedEdit((cur) => ({ ...cur, msi_enabled: next }))
                    }
                    options={[
                      { value: false, label: "LEGACY IRQ" },
                      { value: true, label: "MSI ON", recommended: true },
                    ]}
                  />
                </div>

                {/* Affinity Policy control card */}
                <div
                  className={`mafius-card mafius-tweak-row shrink-0 px-3 py-2 ${
                    selectedEdit.affinity_mode !== selectedDevice.affinity_mode ||
                    (selectedEdit.affinity_mode === "specified" &&
                      !sameCpuSet(
                        selectedEdit.affinity_cpus,
                        selectedDevice.affinity_cpus
                      ))
                      ? "border-purple-500/60"
                      : ""
                  }`}
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <span className="mafius-title">
                        Assigned CPU Thread
                      </span>
                      <span
                        className={`font-mono-tech text-[10px] ${
                          selectedDevice.affinity_mode === "specified"
                            ? "text-violet-300"
                            : "text-zinc-500"
                        }`}
                      >
                        LIVE:{" "}
                        {formatAffinityChip(
                          selectedDevice.affinity_mode,
                          selectedDevice.affinity_cpus
                        )}
                      </span>
                      <Tooltip
                        side="top"
                        content={`HKLM\\${selectedDevice.reg_base_path}\\${AFF_SUBKEY_REL}::{DevicePolicy=4, AssignmentSetOverride=REG_BINARY LE}. Windows Default deletes both values.`}
                      >
                        <Info className="h-3 w-3 shrink-0 text-purple-400/75" />
                      </Tooltip>
                    </div>
                    <p className="mafius-desc mt-0.5">
                      Choose which CPU thread handles this device. Keep your Mouse, GPU, and Windows (CPU 0) on separate threads.
                    </p>
                  </div>
                  <SegmentedControl
                    value={selectedEdit.affinity_mode}
                    ariaLabel="Affinity Policy"
                    onChange={(next) =>
                      updateSelectedEdit((cur) => ({
                        ...cur,
                        affinity_mode: next,
                        affinity_cpus:
                          next === "specified"
                            ? cur.affinity_cpus
                            : [...selectedDevice.affinity_cpus],
                      }))
                    }
                    options={[
                      { value: "default", label: "WINDOWS DEFAULT" },
                      { value: "specified", label: "PINNED CORES" },
                    ]}
                  />
                </div>

                {/* CPU Thread Grid / Default Info Panel */}
                {selectedEdit.affinity_mode === "specified" ? (
                  <div className="mafius-card flex min-h-0 flex-1 flex-col justify-between gap-2 overflow-hidden p-3">
                    <div className="flex shrink-0 items-center justify-between gap-2">
                      <div className="flex items-center gap-1.5">
                        <Cpu className="h-3.5 w-3.5 text-purple-400" />
                        <span className="mafius-title">
                          Target CPU Threads
                        </span>
                        <span className="font-mono-tech text-[10px] text-zinc-500">
                          (0–{threadCount - 1})
                        </span>
                      </div>
                      <button
                        type="button"
                        onClick={() =>
                          updateSelectedEdit((cur) => ({
                            ...cur,
                            affinity_cpus: [],
                          }))
                        }
                        disabled={selectedEdit.affinity_cpus.length === 0}
                        className="mafius-btn mafius-btn-ghost !h-6"
                      >
                        Clear
                      </button>
                    </div>

                    <div
                      className={`mafius-inner-scroll grid min-h-0 flex-1 gap-1.5 overflow-y-auto content-start ${gridColsClass}`}
                    >
                      {cpuIndices.map((cpu) => {
                        const checked = selectedEdit.affinity_cpus.includes(cpu);
                        const isCpu0 = cpu === 0;
                        const occupants = threadOccupants.get(cpu) ?? [];
                        const hasOtherDevice = occupants.some((o) => o.tag !== "OS");
                        const primaryOcc =
                          occupants.find((o) => o.tag !== "OS") ?? occupants[0] ?? null;
                        const occExtra = occupants.length > 1 ? occupants.length - 1 : 0;

                        const btn = (
                          <button
                            key={cpu}
                            type="button"
                            aria-pressed={checked}
                            onClick={() => toggleCpuBit(cpu)}
                            className={`relative flex h-10 w-full cursor-pointer flex-col items-center justify-center rounded-lg border px-1.5 font-mono-tech tabular-nums transition ${
                              checked
                                ? hasOtherDevice || isCpu0
                                  ? "border-amber-400/80 bg-gradient-to-b from-purple-600/85 to-violet-700/85 text-white shadow-[0_0_12px_rgba(245,158,11,0.35)]"
                                  : "border-purple-400/75 bg-gradient-to-b from-purple-600/80 to-violet-700/80 text-white shadow-[0_0_12px_rgba(147,51,234,0.38)]"
                                : hasOtherDevice
                                ? "border-white/[0.12] bg-[#0e0d18] text-zinc-200 hover:border-purple-500/45"
                                : "border-white/[0.07] bg-[#0c0b14] text-zinc-400 hover:border-purple-500/45 hover:text-zinc-200"
                            }`}
                          >
                            <span className="whitespace-nowrap text-[10.5px] font-semibold leading-none">
                              CPU {cpu}
                            </span>
                            {primaryOcc && (
                              <span
                                className={`mt-1 whitespace-nowrap text-[8px] font-bold uppercase leading-none tracking-wider ${
                                  checked
                                    ? "text-white/90"
                                    : primaryOcc.colorClass
                                }`}
                              >
                                {primaryOcc.tag}
                                {occExtra > 0 ? `+${occExtra}` : ""}
                              </span>
                            )}
                            {isCpu0 && (
                              <span className="absolute right-1 top-1 h-[5px] w-[5px] rounded-full bg-amber-400 shadow-[0_0_6px_rgba(251,191,36,0.9)]" />
                            )}
                          </button>
                        );
                        return occupants.length > 0 ? (
                          <Tooltip
                            key={cpu}
                            side="top"
                            className="w-full"
                            content={
                              <div className="flex flex-col gap-0.5 text-[10px]">
                                <span className="font-semibold text-zinc-100">
                                  CPU {cpu} occupancy
                                </span>
                                {occupants.map((o, i) => (
                                  <span key={i} className="text-zinc-300">
                                    {o.tag}: {o.name}
                                  </span>
                                ))}
                                {isCpu0 && (
                                  <span className="mt-0.5 text-amber-300">
                                    Prefer pinning gaming devices to non-zero threads.
                                  </span>
                                )}
                              </div>
                            }
                          >
                            {btn}
                          </Tooltip>
                        ) : (
                          btn
                        );
                      })}
                    </div>

                    {/* Empty mask hint OR sleek 1-line Summary Bar */}
                    {selectedEdit.affinity_cpus.length === 0 ? (
                      <div className="flex shrink-0 items-center gap-2 rounded-lg border border-amber-500/40 bg-amber-500/10 px-2.5 py-2 text-[11px] text-amber-200">
                        <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-amber-400" />
                        <span>
                          Select at least one CPU thread before staging or applying a pinned affinity mask.
                        </span>
                      </div>
                    ) : (
                      <div className="flex shrink-0 items-center justify-between gap-2 rounded-lg bg-raised px-3 py-1.5 text-[11px]">
                        <div className="flex min-w-0 items-center gap-1.5">
                          <span className="text-zinc-400">Pinned to:</span>
                          <span className="font-mono-tech font-semibold text-purple-200 tabular-nums">
                            CPU{" "}
                            {[...selectedEdit.affinity_cpus]
                              .sort((a, b) => a - b)
                              .join(", ")}
                          </span>
                        </div>
                        <Tooltip
                          side="top"
                          content={`KAFFINITY hex mask and REG_BINARY little-endian bytes written to AssignmentSetOverride (${maskInfo.maskHex} · ${maskInfo.leBytesHex})`}
                        >
                          <span className="shrink-0 cursor-default font-mono-tech text-[10px] text-zinc-500 tabular-nums hover:text-zinc-300">
                            {maskInfo.maskHex} · LE {maskInfo.leBytesHex}
                          </span>
                        </Tooltip>
                      </div>
                    )}
                  </div>
                ) : (
                  <div className="mafius-card flex min-h-0 flex-1 flex-col items-center justify-center gap-2 px-6 text-center">
                    <span className="mafius-icon-well text-purple-300">
                      <Cpu className="h-3.5 w-3.5" />
                    </span>
                    <div className="text-[12.5px] font-semibold text-zinc-200">
                      Windows Default Interrupt Steering
                    </div>
                    <p className="max-w-md text-[11px] leading-relaxed text-zinc-400">
                      Windows dynamically assigns interrupts across available cores. Applying{" "}
                      <span className="font-mono-tech text-zinc-200">
                        WINDOWS DEFAULT
                      </span>{" "}
                      cleanly deletes{" "}
                      <span className="font-mono-tech text-zinc-300">
                        DevicePolicy
                      </span>{" "}
                      and{" "}
                      <span className="font-mono-tech text-zinc-300">
                        AssignmentSetOverride
                      </span>{" "}
                      from this device&apos;s Affinity Policy key.
                    </p>
                    <p className="text-[10px] text-zinc-500">
                      Switch to <span className="text-purple-300">PINNED CORES</span> above to pick exact CPU threads.
                    </p>
                  </div>
                )}
              </>
            )}
          </section>
        </div>
      )}

      {/* Bottom Action Bar */}
      <footer className="mafius-dock min-w-0">
        <div className="flex min-w-0 items-center gap-2">
          {viewMode === "advanced" && (
            <Tooltip
              side="top"
              content="Stages MSI ON for Legacy IRQ devices that support MSI. Leaves all CPU affinities untouched."
            >
              <button
                type="button"
                onClick={handleRecommendMsiOn}
                className="mafius-btn shrink-0"
              >
                <Sparkles className="h-3.5 w-3.5 text-purple-300" />
                Recommend MSI on
              </button>
            </Tooltip>
          )}
          <button
            type="button"
            onClick={handleResetStaged}
            disabled={dirtyEdits.length === 0}
            className="mafius-btn mafius-btn-ghost shrink-0"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            Reset staged
          </button>
          <span className="hidden truncate pl-1 text-[11px] text-zinc-400 xl:inline">
            {invalidEmptyMaskDevices.length > 0
              ? `${invalidEmptyMaskDevices.length} device(s) have an empty pinned core mask (see Advanced).`
              : stagedChangeCount === 0
              ? "All staged IRQ & affinity settings match live registry state."
              : `${stagedChangeCount} registry change${stagedChangeCount === 1 ? "" : "s"} staged — reboot required after apply.`}
          </span>
        </div>

        <button
          type="button"
          onClick={handleOpenPreview}
          disabled={
            previewLoading ||
            stagedChangeCount === 0 ||
            invalidEmptyMaskDevices.length > 0
          }
          className="mafius-btn mafius-btn-primary shrink-0"
        >
          {previewLoading ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          ) : (
            <ShieldCheck className="h-3.5 w-3.5" />
          )}
          Preview &amp; apply ({stagedChangeCount}{" "}
          {stagedChangeCount === 1 ? "change" : "changes"})
        </button>
      </footer>

      {/* Dry-Run Diff Modal */}
      {modalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-label="Dry-Run IRQ, MSI and Affinity Diff Preview"
        >
          <div className="flex max-h-[82vh] w-full max-w-3xl flex-col overflow-hidden rounded-2xl border border-purple-500/35 bg-[#0c0b14] shadow-[0_0_60px_rgba(147,51,234,0.2)]">
            <div className="flex shrink-0 items-center justify-between border-b border-white/[0.08] bg-[#08080e] px-5 py-3.5">
              <div>
                <h2 className="text-[14px] font-semibold text-zinc-100">
                  {applyResult
                    ? "Verification Report"
                    : "Dry-Run IRQ, MSI & Affinity Diff"}
                </h2>
                <p className="mt-0.5 text-[11px] text-zinc-400">
                  {applyResult
                    ? applyResult.snapshot_id
                      ? `Snapshot saved: ${applyResult.snapshot_id} · Reboot required for changes to take effect.`
                      : "No registry modifications were required."
                    : `Review exact HKLM Interrupt Management paths, REG_BINARY bytes, and reboot flags (${diffs.length} item${diffs.length === 1 ? "" : "s"}).`}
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

            <div className="mafius-inner-scroll flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-4">
              {!applyResult ? (
                <>
                  {isNative && !isAdmin && diffs.length > 0 && (
                    <div className="flex items-center gap-2 rounded-xl border border-amber-500/40 bg-amber-500/10 px-3.5 py-2.5 text-[11px] text-amber-200">
                      <AlertTriangle className="h-4 w-4 shrink-0 text-amber-400" />
                      <span>
                        Administrator elevation is required to modify{" "}
                        <span className="font-mono-tech font-semibold">
                          HKLM\...\Interrupt Management
                        </span>
                        .
                      </span>
                    </div>
                  )}

                  {diffs.length === 0 ? (
                    <div className="flex items-center justify-center rounded-xl border border-dashed border-white/[0.1] py-10 text-[12px] text-zinc-400">
                      No differences detected — live IRQ &amp; affinity values match staged configuration.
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
                              REBOOT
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
                        PCI MSI mode and interrupt affinity updates take effect after a full Windows reboot.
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
                        <span className="rounded border border-amber-500/35 bg-amber-500/10 px-1.5 py-0.5 font-mono-tech text-[9px] text-amber-300">
                          REBOOT
                        </span>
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
                  : "Pre-write registry snapshot is captured before any Interrupt Management mutation."}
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
