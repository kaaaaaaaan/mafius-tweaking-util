import { formatStatus, Badge, Button, Card, DiffValue, formatBusPillLabel, StatusCheck, useModalDismiss } from "./ui";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Activity,
  AlertTriangle,
  Check,
  CheckCircle2,
  Cpu,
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
  IrqDevice,
  IrqDeviceEdit,
  IrqState,
  NicInfo,
  TweakDiffItem,
} from "../types";
import {
  applyIrqTweaks,
  getCachedIrqState,
  getIrqState,
  previewIrqTweaks,
} from "../lib/api";
import { Tooltip } from "./Tooltip";
import {
  hasPeripheral,
  interruptRoles,
  planGamingPins,
  type PinPlan,
} from "../lib/irqSimple";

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
    <Card className="flex min-w-0 items-center gap-2.5 px-3 py-2">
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
    </Card>
  );
}


function busRouteTooltip(busType: string | null): string | null {
  if (busType === "CPU DIRECT") {
    return "Connected directly to CPU PCIe lanes (lowest USB polling hop latency).";
  }
  if (busType === "CHIPSET") {
    return "Routed through the motherboard chipset bridge.";
  }
  return null;
}

const NIC_GENERIC_TOKENS = new Set([
  "adapter",
  "controller",
  "family",
  "card",
  "network",
  "networking",
  "connection",
  "device",
  "interface",
  "pcie",
  "pci",
  "express",
  "wireless",
  "lan",
  "ethernet",
  "wi",
  "fi",
  "wifi",
  "wlan",
  "the",
  "for",
  "and",
  "gigabit",
  "gbe",
  "gaming",
  "r",
  "tm",
  "c",
]);

function normalizeAdapterName(raw: string): string {
  return raw
    .toLowerCase()
    .replace(/\((?:r|tm|c)\)/g, " ")
    .replace(/#\d+\b/g, " ")
    .replace(/wi-?fi/g, "wifi")
    .replace(/[^a-z0-9.]+/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

function adapterTokens(normalized: string): string[] {
  return normalized
    .split(" ")
    .filter((tok) => tok.length >= 2 && !NIC_GENERIC_TOKENS.has(tok));
}

function extractPciVenDev(raw: string): string | null {
  const m = raw.toUpperCase().match(/VEN_[0-9A-F]{4}&DEV_[0-9A-F]{4}/);
  return m ? m[0] : null;
}

function extractPciSubsys(raw: string): string | null {
  const m = raw.toUpperCase().match(/SUBSYS_[0-9A-F]{8}/);
  return m ? m[0] : null;
}

function resolveNicLinkState(
  dev: IrqDevice,
  activeNics?: NicInfo[]
): { active: boolean; speed: string | null } | null {
  if (!activeNics || activeNics.length === 0) return null;
  const instUpper = dev.instance_id.trim().toUpperCase();
  const hwUpper = dev.hardware_id.trim().toUpperCase();
  const devVenDev =
    extractPciVenDev(instUpper) ?? extractPciVenDev(hwUpper);
  const devSubsys =
    extractPciSubsys(instUpper) ?? extractPciSubsys(hwUpper);
  const devNameNorm = normalizeAdapterName(dev.display_name);
  const devTokens = adapterTokens(devNameNorm);

  // Tier 1: Exact / prefix PnP instance ID match.
  let matched = activeNics.find((nic) => {
    const pnpUpper = (nic.pnp_device_id ?? "").trim().toUpperCase();
    if (!pnpUpper || pnpUpper === "UNAVAILABLE") return false;
    return (
      instUpper === pnpUpper ||
      instUpper.startsWith(pnpUpper) ||
      pnpUpper.startsWith(instUpper) ||
      (hwUpper.length > 0 &&
        (pnpUpper === hwUpper ||
          pnpUpper.includes(hwUpper) ||
          hwUpper.includes(pnpUpper)))
    );
  });

  // Tier 2: PCI VEN_XXXX&DEV_YYYY match (tie-break by SUBSYS when available).
  if (!matched && devVenDev) {
    const venDevMatches = activeNics.filter((nic) => {
      const pnpVenDev = extractPciVenDev(nic.pnp_device_id ?? "");
      return pnpVenDev !== null && pnpVenDev === devVenDev;
    });
    if (venDevMatches.length === 1) {
      matched = venDevMatches[0];
    } else if (venDevMatches.length > 1) {
      matched =
        (devSubsys
          ? venDevMatches.find(
              (nic) => extractPciSubsys(nic.pnp_device_id ?? "") === devSubsys
            )
          : undefined) ?? venDevMatches[0];
    }
  }

  // Tier 3: Normalized description / name match with distinctive token overlap.
  if (!matched && devNameNorm.length > 0) {
    let bestScore = 0;
    let bestNic: NicInfo | undefined;
    for (const nic of activeNics) {
      const candidates = [nic.interface_description ?? "", nic.name ?? ""]
        .map(normalizeAdapterName)
        .filter((s) => s.length > 0);
      for (const cand of candidates) {
        if (cand === devNameNorm) {
          bestNic = nic;
          bestScore = 100;
          break;
        }
        if (
          cand.length >= 6 &&
          devNameNorm.length >= 6 &&
          (cand.includes(devNameNorm) || devNameNorm.includes(cand))
        ) {
          if (90 > bestScore) {
            bestScore = 90;
            bestNic = nic;
          }
          continue;
        }
        const candTokens = new Set(adapterTokens(cand));
        if (devTokens.length === 0 || candTokens.size === 0) continue;
        let overlap = 0;
        for (const tok of devTokens) {
          if (candTokens.has(tok)) overlap++;
        }
        const minLen = Math.min(devTokens.length, candTokens.size);
        const ratio = overlap / minLen;
        if (overlap >= 2 && ratio >= 0.5) {
          const score = 50 + overlap * 10 + Math.round(ratio * 10);
          if (score > bestScore) {
            bestScore = score;
            bestNic = nic;
          }
        }
      }
      if (bestScore === 100) break;
    }
    matched = bestNic;
  }

  if (!matched || !matched.status || !matched.status.trim()) return null;
  return {
    active: matched.status.trim().toLowerCase() === "up",
    speed: matched.link_speed,
  };
}

function cleanControllerLabel(dev: IrqDevice): string {
  return dev.display_name
    .replace(/\s*\([^)]*\)/g, "")
    .replace(/eXtensible Host Controller/gi, "xHCI Controller")
    .trim();
}

type ThreadTagTone = "gpu" | "mouse" | "kb" | "nic" | "other";

interface ThreadOccupant {
  tag: string;
  tone: ThreadTagTone;
  deviceName: string;
  staged: boolean;
}

interface InterruptPanelProps {
  devices: IrqDevice[];
  logicalThreads: number;
  physicalCores: number;
  activeNics?: NicInfo[];
  stagedMap: Record<string, IrqDeviceEdit>;
  stagedChangeCount: number;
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

function InterruptPanel({
  devices,
  logicalThreads,
  physicalCores,
  activeNics,
  stagedMap,
  stagedChangeCount,
  check,
  plan,
  onStageMsi,
  onIsolate,
  onWindowsDefault,
}: InterruptPanelProps) {
  const roles = interruptRoles(devices);
  const nicLinkById = new Map<string, { active: boolean; speed: string | null } | null>();
  for (const dev of roles.nic) {
    nicLinkById.set(dev.instance_id, resolveNicLinkState(dev, activeNics));
  }
  const sortedNics = [...roles.nic].sort((a, b) => {
    const rank = (d: IrqDevice) => {
      const link = nicLinkById.get(d.instance_id);
      if (link?.active === true) return 0;
      if (link?.active === false) return 1;
      return 2;
    };
    return rank(a) - rank(b);
  });

  const groups: Array<{
    role: "gpu" | "mouse" | "keyboard" | "nic";
    label: string;
    devs: IrqDevice[];
    icon: React.ComponentType<{ className?: string }>;
  }> = [
    { role: "gpu", label: "Graphics card", devs: roles.gpu, icon: Monitor },
    { role: "mouse", label: "Mouse USB controller", devs: roles.mouse, icon: Mouse },
    { role: "keyboard", label: "Keyboard USB controller", devs: roles.keyboard, icon: Keyboard },
    { role: "nic", label: "Network adapter", devs: sortedNics, icon: Network },
  ];

  const rows: Array<{
    key: string;
    role: "gpu" | "mouse" | "keyboard" | "mouse_kb" | "nic";
    label: string;
    dev: IrqDevice | null;
    icon: React.ComponentType<{ className?: string }>;
  }> = [];
  for (const group of groups) {
    if (group.devs.length === 0) {
      rows.push({
        key: group.label,
        role: group.role,
        label: group.label,
        dev: null,
        icon: group.icon,
      });
    }
    for (const dev of group.devs) {
      const shared = rows.find((r) => r.key === dev.instance_id);
      if (shared) {
        shared.label = "Mouse & keyboard USB controller";
        shared.role = "mouse_kb";
      } else {
        rows.push({
          key: dev.instance_id,
          role: group.role,
          label: group.label,
          dev,
          icon: group.icon,
        });
      }
    }
  }

  const msiOn = (d: IrqDevice) => stagedMap[d.instance_id]?.msi_enabled ?? d.msi_enabled;
  const effMode = (d: IrqDevice) =>
    stagedMap[d.instance_id]?.affinity_mode ?? d.affinity_mode;
  const effCpus = (d: IrqDevice) =>
    stagedMap[d.instance_id]?.affinity_cpus ?? d.affinity_cpus;

  const gaming = rows.flatMap((r) => (r.dev ? [r.dev] : []));
  const eligible = (d: IrqDevice) => canUseMsi(d) && !msiOn(d);
  const undeclared = (d: IrqDevice) => !canUseMsi(d) && !msiOn(d);
  const gamingNeedMsi = gaming.filter(eligible).length;
  const gamingUndeclared = gaming.filter(undeclared).length;
  const gamingMsiStaged = gaming.some((d) => {
    const edit = stagedMap[d.instance_id];
    return edit !== undefined && edit.msi_enabled !== d.msi_enabled;
  });
  const bothPinned = check.mousePinned && check.gpuPinned;

  // Build live + staged thread map across all logical threads (up to 64).
  const clampedThreads = Math.max(1, Math.min(logicalThreads, 64));
  const threadIndices = Array.from({ length: clampedThreads }, (_, i) => i);
  const threadMap = new Map<number, ThreadOccupant[]>();
  let pinnedDeviceCount = 0;

  for (const dev of devices) {
    const mode = effMode(dev);
    const cpus = effCpus(dev);
    if (mode !== "specified" || cpus.length === 0) continue;
    pinnedDeviceCount++;

    const edit = stagedMap[dev.instance_id];
    const staged = isDeviceDirty(dev, edit);
    const shortName = cleanControllerLabel(dev);

    const roleTags: Array<{ tag: string; tone: ThreadTagTone; desc: string }> = [];
    if (dev.category === "gpu") {
      roleTags.push({ tag: "GPU", tone: "gpu", desc: shortName });
    } else if (dev.category === "usb_xhci") {
      const mice = dev.attached_peripherals.filter((p) => p.kind === "mouse");
      const kbs = dev.attached_peripherals.filter((p) => p.kind === "keyboard");
      if (mice.length > 0) {
        roleTags.push({
          tag: "MOUSE",
          tone: "mouse",
          desc: `${shortName} · ${mice.map((p) => p.name).join(", ")}`,
        });
      }
      if (kbs.length > 0) {
        roleTags.push({
          tag: "KB",
          tone: "kb",
          desc: `${shortName} · ${kbs.map((p) => p.name).join(", ")}`,
        });
      }
      if (roleTags.length === 0) {
        roleTags.push({ tag: "USB", tone: "other", desc: shortName });
      }
    } else if (dev.category === "nic") {
      roleTags.push({ tag: "NIC", tone: "nic", desc: shortName });
    } else {
      roleTags.push({ tag: "AUD", tone: "other", desc: shortName });
    }

    for (const cpu of cpus) {
      const list = threadMap.get(cpu) ?? [];
      for (const rt of roleTags) {
        list.push({
          tag: rt.tag,
          tone: rt.tone,
          deviceName: rt.desc,
          staged,
        });
      }
      threadMap.set(cpu, list);
    }
  }

  // Responsive grid sizing so 8, 12, 16, 24, 32 (or up to 64) threads fit cleanly without overflow.
  const mapGridCols =
    clampedThreads <= 8
      ? "grid-cols-4"
      : clampedThreads <= 12
      ? "grid-cols-6"
      : clampedThreads <= 32
      ? "grid-cols-8"
      : "grid-cols-16";
  const mapCellHeight =
    clampedThreads <= 16
      ? "h-[52px]"
      : clampedThreads <= 24
      ? "h-[36px]"
      : clampedThreads <= 32
      ? "h-[30px]"
      : "h-[26px]";
  const mapCpuPrefix = clampedThreads <= 16 ? "CPU " : clampedThreads <= 32 ? "C" : "";

  // Auto-Isolate target pin plan & already-isolated state.
  const uniqueTargets = new Map<string, IrqDevice>();
  for (const d of [...roles.gpu, ...roles.mouse, ...roles.keyboard]) {
    uniqueTargets.set(d.instance_id, d);
  }
  const targetList = Array.from(uniqueTargets.values());
  const usedTargetCpus = new Set<number>();
  let allTargetsPinnedOffCore0 = targetList.length > 0;
  let noTargetThreadOverlap = true;

  for (const d of targetList) {
    const mode = effMode(d);
    const cpus = effCpus(d);
    if (mode !== "specified" || cpus.length === 0 || cpus.includes(0)) {
      allTargetsPinnedOffCore0 = false;
      continue;
    }
    for (const c of cpus) {
      if (usedTargetCpus.has(c)) {
        noTargetThreadOverlap = false;
      }
      usedTargetCpus.add(c);
    }
  }

  const alreadySafelyIsolated =
    allTargetsPinnedOffCore0 && noTargetThreadOverlap && check.core0Free;
  const exactPlanMatch =
    plan.ok &&
    targetList.length > 0 &&
    Array.from(plan.pins.entries()).every(([id, targetCpu]) => {
      const dev = uniqueTargets.get(id);
      if (!dev) return true;
      const mode = effMode(dev);
      const cpus = effCpus(dev);
      return mode === "specified" && cpus.length === 1 && cpus[0] === targetCpu;
    });

  const sharedInputController =
    roles.mouse.length > 0 &&
    roles.keyboard.length > 0 &&
    roles.keyboard.some((kb) =>
      roles.mouse.some((m) => m.instance_id === kb.instance_id)
    );

  const planRows: Array<{
    key: string;
    label: string;
    icon: React.ComponentType<{ className?: string }>;
    dev: IrqDevice | null;
    sharedWithMouse?: boolean;
  }> = [
    { key: "gpu", label: "GPU", icon: Monitor, dev: roles.gpu[0] ?? null },
    { key: "mouse", label: "Mouse", icon: Mouse, dev: roles.mouse[0] ?? null },
    {
      key: "keyboard",
      label: "Keyboard",
      icon: Keyboard,
      dev: roles.keyboard[0] ?? null,
      sharedWithMouse:
        roles.keyboard[0] != null &&
        roles.mouse.some((m) => m.instance_id === roles.keyboard[0].instance_id),
    },
  ];

  // USB & Topology summary calculations
  const mouseBus = roles.mouse[0]?.controller_bus_type ?? null;
  const kbBus = roles.keyboard[0]?.controller_bus_type ?? null;
  const hdAudioCount = devices.filter((d) => d.category === "audio").length;
  const auxUsbCount = devices.filter(
    (d) =>
      d.category === "usb_xhci" &&
      !hasPeripheral(d, "mouse") &&
      !hasPeripheral(d, "keyboard")
  ).length;
  const untouchedCount = hdAudioCount + auxUsbCount;

  const toneStyle = (tone: ThreadTagTone, conflict: boolean) => {
    if (conflict) {
      return {
        box: "border-amber-400/55 bg-amber-500/[0.14] text-amber-200",
        tag: "text-amber-300",
      };
    }
    switch (tone) {
      case "gpu":
        return {
          box: "border-violet-400/45 bg-violet-500/[0.15] text-violet-100",
          tag: "text-violet-200",
        };
      case "mouse":
        return {
          box: "border-emerald-400/45 bg-emerald-500/[0.13] text-emerald-100",
          tag: "text-emerald-300",
        };
      case "kb":
        return {
          box: "border-sky-400/45 bg-sky-500/[0.13] text-sky-100",
          tag: "text-sky-300",
        };
      case "nic":
        return {
          box: "border-cyan-400/40 bg-cyan-500/[0.12] text-cyan-100",
          tag: "text-cyan-300",
        };
      default:
        return {
          box: "border-white/[0.15] bg-white/[0.06] text-zinc-200",
          tag: "text-zinc-300",
        };
    }
  };

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-2.5 overflow-hidden">
      {/* Top 3 Health Summary Tiles */}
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

      {/* Main 2-Column Balanced Grid (aligned top & bottom, zero scroll at 1280x760) */}
      <div className="grid min-h-0 flex-1 grid-cols-12 gap-3 overflow-hidden">
        {/* LEFT COLUMN (col-span-7): Hardware Interrupt Health + CPU Thread Interrupt Map */}
        <section className="col-span-7 flex min-h-0 min-w-0 flex-col gap-2.5 overflow-hidden">
          <div className="flex min-h-0 max-h-[296px] shrink-0 flex-col gap-1.5 overflow-hidden">
            <div className="flex shrink-0 items-center justify-between px-0.5">
              <span className="mafius-title flex items-center gap-1.5 leading-tight">
                <span className="mafius-icon-well">
                  <Activity className="h-3.5 w-3.5 text-violet-300" />
                </span>
                Hardware Interrupt Health
              </span>
              <span className="mafius-desc !leading-tight">Includes staged changes</span>
            </div>
            <Card className="mafius-inner-scroll flex min-h-0 flex-col divide-y divide-white/[0.05] overflow-y-auto">
              {rows.map((row) => {
                const Icon = row.icon;
                const dev = row.dev;
                const edit = dev ? stagedMap[dev.instance_id] : undefined;
                const on = dev ? msiOn(dev) : false;
                const staged = dev ? isDeviceDirty(dev, edit) : false;
                const mode = edit?.affinity_mode ?? dev?.affinity_mode;
                const cpus = edit?.affinity_cpus ?? dev?.affinity_cpus ?? [];
                const isInputUsb =
                  row.role === "mouse" ||
                  row.role === "keyboard" ||
                  row.role === "mouse_kb";
                const attachedInputs = dev && isInputUsb
                  ? dev.attached_peripherals.filter((p) =>
                      row.role === "mouse"
                        ? p.kind === "mouse"
                        : row.role === "keyboard"
                        ? p.kind === "keyboard"
                        : p.kind === "mouse" || p.kind === "keyboard"
                    )
                  : [];
                const nicLink =
                  dev && row.role === "nic"
                    ? nicLinkById.get(dev.instance_id) ?? null
                    : null;
                const busLabel =
                  dev && isInputUsb
                    ? formatBusPillLabel(dev.controller_bus_type)
                    : null;
                const busNote =
                  dev && isInputUsb
                    ? busRouteTooltip(dev.controller_bus_type)
                    : null;
                const shortName = dev ? cleanControllerLabel(dev) : "Not detected";
                const subtitleParts = [shortName];
                if (busLabel) subtitleParts.push(busLabel);
                if (nicLink) subtitleParts.push(nicLink.active ? "Active" : "Idle");
                if (dev && attachedInputs.length > 0) {
                  subtitleParts.push(attachedInputs.map((p) => p.name).join(", "));
                }
                const subtitleText = subtitleParts.join(" · ");
                const hasSubtitleTooltip =
                  dev !== null &&
                  (attachedInputs.length > 0 || busNote !== null || nicLink !== null);
                const placementText =
                  mode !== "specified"
                    ? "Windows default"
                    : cpus.length > 0
                    ? `CPU ${cpus.join(", ")}`
                    : "No thread picked";

                return (
                  <div
                    key={row.key}
                    className="flex shrink-0 items-center gap-3 px-3.5 py-2.5"
                  >
                    <span className="mafius-icon-well text-violet-300">
                      <Icon className="h-3.5 w-3.5" />
                    </span>
                    <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                      <span className="mafius-title truncate !leading-[1.25]">{row.label}</span>
                      {hasSubtitleTooltip ? (
                        <Tooltip
                          side="top"
                          className="min-w-0 max-w-full"
                          content={
                            <div className="flex flex-col gap-0.5 text-[10px]">
                              <span className="font-semibold text-zinc-100">
                                {dev.display_name}
                              </span>
                              {busNote && (
                                <span className="text-zinc-300">{busNote}</span>
                              )}
                              {nicLink && (
                                <span className="text-zinc-300">
                                  {nicLink.active
                                    ? nicLink.speed
                                      ? `Link Up · ${nicLink.speed}`
                                      : "Active network link"
                                    : "Adapter link is currently disconnected / idle"}
                                </span>
                              )}
                              {attachedInputs.map((p, i) => (
                                <span key={i} className="text-zinc-300">
                                  {p.kind === "mouse" ? "Mouse" : "Keyboard"}: {p.name}
                                  {p.vid_pid ? ` (${p.vid_pid})` : ""}
                                </span>
                              ))}
                            </div>
                          }
                        >
                          <div className="mafius-desc truncate !leading-[1.25]">{subtitleText}</div>
                        </Tooltip>
                      ) : (
                        <div className="mafius-desc truncate !leading-[1.25]">{subtitleText}</div>
                      )}
                    </div>
                    {dev && (
                      <div className="flex shrink-0 items-center gap-3 whitespace-nowrap">
                        <span className="font-sans text-[11.5px] font-medium text-zinc-200 tabular-nums">
                          {placementText}
                          {staged && (
                            <span className="ml-1 text-[10.5px] font-normal text-violet-300">
                              (staged)
                            </span>
                          )}
                        </span>
                        <div className="flex min-w-[58px] shrink-0 items-center justify-end">
                          {on ? (
                            <span className="inline-flex items-center gap-1 text-[11px] font-medium text-zinc-400">
                              <span>MSI</span>
                              <StatusCheck tooltip="MSI Enabled" />
                            </span>
                          ) : canUseMsi(dev) ? (
                            <Badge tone="warn">MSI Off</Badge>
                          ) : (
                            <Tooltip side="top" content="MSI support not detected for this device">
                              <Badge tone="neutral">MSI N/A</Badge>
                            </Tooltip>
                          )}
                        </div>
                      </div>
                    )}
                  </div>
                );
              })}
            </Card>
          </div>

          {/* Lower-Left: Compact CPU Thread Interrupt Map */}
          <Card className="flex min-h-0 flex-1 flex-col justify-between gap-2 overflow-hidden px-3 py-2.5">
            <div className="flex shrink-0 items-center justify-between gap-2">
              <div className="flex min-w-0 items-center gap-1.5">
                <span className="mafius-icon-well">
                  <Cpu className="h-3.5 w-3.5 text-violet-300" />
                </span>
                <span className="mafius-title truncate">CPU Thread Interrupt Map</span>
                <span className="font-sans text-[10px] text-zinc-500 tabular-nums">
                  {physicalCores}C / {logicalThreads}T
                </span>
              </div>
              <div className="flex shrink-0 items-center gap-2 font-sans tabular-nums text-[9.5px] text-zinc-400">
                <span className="inline-flex items-center gap-1">
                  <span className="h-1.5 w-1.5 rounded-full bg-violet-400" />
                  GPU
                </span>
                <span className="inline-flex items-center gap-1">
                  <span className="h-1.5 w-1.5 rounded-full bg-emerald-400" />
                  MOUSE
                </span>
                <span className="inline-flex items-center gap-1">
                  <span className="h-1.5 w-1.5 rounded-full bg-sky-400" />
                  KB
                </span>
                <span className="inline-flex items-center gap-1">
                  <span className="h-1.5 w-1.5 rounded-full bg-cyan-400" />
                  NIC
                </span>
              </div>
            </div>

            <div className="flex min-h-0 flex-1 items-center overflow-hidden">
              <div className={`grid w-full gap-2 ${mapGridCols}`}>
                {threadIndices.map((cpu) => {
                  const occ = threadMap.get(cpu) ?? [];
                  const isCpu0 = cpu === 0;
                  const uniqueTags = Array.from(new Set(occ.map((o) => o.tag)));
                  const hasGpu = uniqueTags.includes("GPU");
                  const hasMouse = uniqueTags.includes("MOUSE");
                  const hasKb = uniqueTags.includes("KB");
                  const hasConflict =
                    (isCpu0 && occ.length > 0) || (hasGpu && hasMouse);

                  let cellBox =
                    "border-white/[0.06] bg-[#0b0b12] text-zinc-500";
                  let tagText = "";
                  let tagClass = "text-zinc-600";

                  if (isCpu0) {
                    if (occ.length === 0) {
                      cellBox =
                        "border-emerald-500/35 bg-emerald-500/[0.08] text-emerald-100";
                      tagText = "FREE";
                      tagClass = "text-emerald-300";
                    } else {
                      cellBox =
                        "border-amber-400/55 bg-amber-500/[0.14] text-amber-100";
                      tagText = "BUSY";
                      tagClass = "text-amber-300";
                    }
                  } else if (occ.length > 0) {
                    const styled = toneStyle(occ[0].tone, hasConflict);
                    cellBox = styled.box;
                    tagClass = styled.tag;
                    if (uniqueTags.length === 2 && hasMouse && hasKb) {
                      tagText = "M+KB";
                    } else if (uniqueTags.length > 1) {
                      tagText = `${uniqueTags[0]}+${uniqueTags.length - 1}`;
                    } else {
                      tagText = uniqueTags[0];
                    }
                  }

                  return (
                    <Tooltip
                      key={cpu}
                      side="top"
                      className="w-full"
                      content={
                        <div className="flex flex-col gap-0.5 text-[10px]">
                          <span className="font-sans tabular-nums font-semibold text-zinc-100">
                            CPU {cpu}
                            {isCpu0 ? " · Windows Timer / DPC Core" : ""}
                          </span>
                          {occ.length === 0 ? (
                            <span className={isCpu0 ? "text-emerald-300" : "text-zinc-400"}>
                              {isCpu0
                                ? "Free — no devices pinned to Core 0."
                                : "Unpinned — available for Windows dynamic steering."}
                            </span>
                          ) : (
                            occ.map((o, idx) => (
                              <span key={idx} className="text-zinc-200">
                                <span className="font-sans tabular-nums font-semibold text-violet-200">
                                  {o.tag}
                                </span>
                                : {o.deviceName}
                                {o.staged ? " (staged)" : ""}
                              </span>
                            ))
                          )}
                        </div>
                      }
                    >
                      <div
                        className={`flex ${mapCellHeight} w-full cursor-default flex-col items-center justify-center rounded-md border px-1 font-sans tabular-nums transition-colors ${cellBox}`}
                      >
                        <span className="text-[10px] font-semibold leading-none">
                          {mapCpuPrefix}
                          {cpu}
                        </span>
                        {tagText ? (
                          <span
                            className={`mt-1 text-[8px] font-bold uppercase leading-none tracking-wider ${tagClass}`}
                          >
                            {tagText}
                          </span>
                        ) : (
                          <span className="mt-1 text-[8px] leading-none text-zinc-700">
                            —
                          </span>
                        )}
                      </div>
                    </Tooltip>
                  );
                })}
              </div>
            </div>

            <div className="flex shrink-0 items-center justify-between gap-2 text-[10px] text-zinc-500">
              <span>Live + staged thread placement · Hover any cell for device details</span>
              <span className="shrink-0 font-sans tabular-nums">
                {pinnedDeviceCount} pinned · {Math.max(0, devices.length - pinnedDeviceCount)} default
              </span>
            </div>
          </Card>
        </section>

        {/* RIGHT COLUMN (col-span-5): MSI + Auto-Isolate + USB & Topology Summary */}
        <section className="col-span-5 flex min-h-0 min-w-0 flex-col gap-2.5 overflow-hidden">
          {/* Card 1: MSI */}
          <Card className="flex shrink-0 flex-col gap-2 px-3.5 py-2.5">
            <div className="flex items-center justify-between gap-2">
              <span className="mafius-title">Message Signaled Interrupts (MSI)</span>
              {gamingMsiStaged ? (
                <Badge tone="accent">Staged</Badge>
              ) : gamingNeedMsi > 0 ? (
                <Badge tone="warn">
                  {gamingNeedMsi} Off
                </Badge>
              ) : (
                gaming.length > 0 &&
                gamingUndeclared === 0 && (
                  <StatusCheck tooltip="All eligible gaming devices have MSI enabled" />
                )
              )}
            </div>
            <p className="mafius-desc">
              Gives devices dedicated signals instead of shared interrupt lines.
            </p>
            <Button
              onClick={() => onStageMsi(gaming.filter(eligible))}
              disabled={gamingNeedMsi === 0}
            >
              <Sparkles className="h-3.5 w-3.5" />
              {gamingNeedMsi === 0
                ? "No eligible devices to change"
                : `Stage MSI on for ${gamingNeedMsi} device${gamingNeedMsi === 1 ? "" : "s"}`}
            </Button>
            {gamingUndeclared > 0 && (
              <p className="text-[10.5px] text-zinc-500">
                Skips {gamingUndeclared} device{gamingUndeclared === 1 ? "" : "s"} without detected MSI support.
              </p>
            )}
          </Card>

          {/* Card 2: Auto-Isolate Gaming Interrupts + Sleek 3-Column Target Pin Strip */}
          <Card className="flex shrink-0 flex-col gap-2 px-3.5 py-2.5">
            <div className="flex items-center justify-between gap-2">
              <span className="mafius-title">Auto-Isolate Gaming Interrupts</span>
              {alreadySafelyIsolated && (
                <StatusCheck tooltip="GPU, Mouse, and Keyboard are isolated off CPU 0" />
              )}
            </div>
            <p className="mafius-desc text-pretty">
              Pins GPU and USB inputs to separate threads off CPU&nbsp;0.
            </p>

            {/* Flat 3-column summary strip */}
            <div className="grid grid-cols-3 divide-x divide-white/[0.06] rounded-lg bg-raised px-2 py-2">
              {planRows.map((pr) => {
                const RIcon = pr.icon;
                const d = pr.dev;
                const curMode = d ? effMode(d) : "default";
                const curCpus = d ? effCpus(d) : [];
                const curLabel =
                  curMode === "specified" && curCpus.length > 0
                    ? `CPU ${curCpus.join(",")}`
                    : "Default";
                const autoCpu =
                  d && plan.ok ? plan.pins.get(d.instance_id) : undefined;
                const matchesAuto =
                  d !== null &&
                  autoCpu !== undefined &&
                  curMode === "specified" &&
                  curCpus.length === 1 &&
                  curCpus[0] === autoCpu;

                return (
                  <div
                    key={pr.key}
                    className="flex min-w-0 flex-col gap-1 px-2 first:pl-0 last:pr-0"
                  >
                    <div className="flex min-w-0 items-center gap-1 text-[10.5px] text-zinc-400">
                      <RIcon className="h-3 w-3 shrink-0 text-violet-300" />
                      <span className="truncate font-medium">{pr.label}</span>
                      {pr.sharedWithMouse && (
                        <span className="shrink-0 text-[9px] text-amber-300">
                          (shared)
                        </span>
                      )}
                    </div>
                    <div className="flex min-w-0 items-center gap-1 font-sans text-[11px] font-medium tabular-nums">
                      {!d ? (
                        <span className="truncate text-zinc-500">Not detected</span>
                      ) : autoCpu !== undefined ? (
                        matchesAuto ? (
                          <span className="inline-flex items-center gap-1 text-emerald-300">
                            CPU {autoCpu}
                            <Check strokeWidth={2.35} className="h-3 w-3 shrink-0" />
                          </span>
                        ) : (
                          <span className="truncate">
                            <span className="text-zinc-400">{curLabel}</span>
                            <span className="mx-1 text-violet-400">→</span>
                            <span className="text-violet-200">CPU {autoCpu}</span>
                          </span>
                        )
                      ) : (
                        <span className="truncate text-zinc-300">{curLabel}</span>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>

            {!plan.ok && (
              <p className="text-[10.5px] text-amber-200">{plan.reason}</p>
            )}

            <div className="grid grid-cols-2 gap-1.5">
              <Button
                onClick={onIsolate}
                disabled={!plan.ok || exactPlanMatch}
                className="w-full"
              >
                {exactPlanMatch || alreadySafelyIsolated ? (
                  <Check strokeWidth={2.35} className="h-3.5 w-3.5 text-emerald-400" />
                ) : (
                  <Cpu className="h-3.5 w-3.5" />
                )}
                {exactPlanMatch
                  ? "Already optimal"
                  : alreadySafelyIsolated
                  ? "Re-apply safe pins"
                  : "Stage safe CPU pins"}
              </Button>
              <Tooltip
                side="top"
                className="w-full"
                content="Stages Windows default CPU steering for every listed device. MSI settings stay unchanged."
              >
                <Button
                  onClick={onWindowsDefault}
                  className="w-full"
                >
                  <RotateCcw className="h-3.5 w-3.5" />
                  Windows Default
                </Button>
              </Tooltip>
            </div>
          </Card>

          {/* Card 3: USB & Topology Summary (aligns bottom edge with left column) */}
          <Card className="flex min-h-0 flex-1 flex-col gap-1.5 overflow-hidden px-3.5 py-2.5">
            <div className="flex shrink-0 items-center justify-between gap-2 pb-0.5">
              <div className="flex min-w-0 items-center gap-1.5">
                <span className="mafius-icon-well">
                  <Usb className="h-3.5 w-3.5 text-violet-300" />
                </span>
                <span className="mafius-title truncate">USB &amp; Topology Summary</span>
              </div>
              <span
                className={`shrink-0 text-[10.5px] ${
                  stagedChangeCount > 0 ? "font-medium text-amber-300" : "text-zinc-500"
                }`}
              >
                Reboot to Apply
              </span>
            </div>

            <div className="mafius-inner-scroll flex min-h-0 flex-1 flex-col justify-between divide-y divide-white/[0.05] overflow-y-auto">
              {/* 1. Input Controller Split */}
              <div className="flex flex-1 flex-col justify-center gap-0.5 py-1.5">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-[11.5px] font-medium text-zinc-200">
                    Input Controller Split
                  </span>
                  {roles.mouse.length > 0 && roles.keyboard.length > 0 ? (
                    sharedInputController ? (
                      <span className="shrink-0 text-[11.5px] font-medium text-amber-300">
                        Shared controller
                      </span>
                    ) : (
                      <span className="shrink-0 text-[11.5px] font-medium text-emerald-300">
                        Separate controllers
                      </span>
                    )
                  ) : (
                    <span className="shrink-0 text-[11.5px] font-medium text-zinc-400">
                      {roles.mouse.length + roles.keyboard.length === 0
                        ? "No USB input"
                        : "Single input"}
                    </span>
                  )}
                </div>
                <span className="text-[10.5px] leading-snug text-zinc-400">
                  {sharedInputController
                    ? "Move one input to another rear USB bank to split interrupts."
                    : roles.mouse.length > 0 && roles.keyboard.length > 0
                    ? "Mouse and keyboard use independent xHCI controllers."
                    : "Connect mouse and keyboard to inspect controller separation."}
                </span>
              </div>

              {/* 2. Bus Routing */}
              <div className="flex flex-1 items-center justify-between gap-2 py-1.5">
                <div className="flex min-w-0 items-center gap-1.5">
                  <span className="text-[11.5px] font-medium text-zinc-200">
                    Bus Routing
                  </span>
                  <Tooltip
                    side="top"
                    content="CPU Direct USB ports connect directly to CPU PCIe lanes; Chipset ports route through the motherboard PCH/FCH."
                  >
                    <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                  </Tooltip>
                </div>
                <div className="shrink-0 text-right text-[11.5px] font-medium text-zinc-200 tabular-nums">
                  {sharedInputController ? (
                    <span>
                      <span className="text-zinc-500">Mouse &amp; KB: </span>
                      {formatBusPillLabel(mouseBus) ?? "Unknown"}
                    </span>
                  ) : (
                    <span>
                      <span className="text-zinc-500">M: </span>
                      {formatBusPillLabel(mouseBus) ?? "—"}
                      <span className="mx-1.5 text-zinc-600">·</span>
                      <span className="text-zinc-500">KB: </span>
                      {formatBusPillLabel(kbBus) ?? "—"}
                    </span>
                  )}
                </div>
              </div>

              {/* 3. Safety Guardrails */}
              <div className="flex flex-1 flex-col justify-center gap-0.5 py-1.5">
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-1.5">
                    <ShieldAlert className="h-3 w-3 shrink-0 text-amber-400/90" />
                    <span className="text-[11.5px] font-medium text-zinc-200">
                      Safety Guardrails
                    </span>
                  </div>
                  <Tooltip
                    side="top"
                    content={`Permanently locked & hidden: NVMe/SATA storage controllers and PCIe root bridges. Excluded from automatic isolation: ${hdAudioCount} HD Audio controller(s)${
                      auxUsbCount > 0 ? ` and ${auxUsbCount} auxiliary USB controller(s)` : ""
                    }.`}
                  >
                    <span className="shrink-0 cursor-default text-[11.5px] font-medium text-zinc-400 tabular-nums">
                      {untouchedCount > 0
                        ? `${untouchedCount} locked · OS protected`
                        : "OS protected"}
                    </span>
                  </Tooltip>
                </div>
                <span className="truncate text-[10.5px] text-zinc-400">
                  NVMe/SATA &amp; PCIe bridges locked · {hdAudioCount} HD Audio
                  {auxUsbCount > 0 ? ` · ${auxUsbCount} aux USB` : ""} untouched
                </span>
              </div>
            </div>
          </Card>
        </section>
      </div>
    </div>
  );
}

interface IrqAffinityViewProps {
  topologyHint?: string;
  primaryGamingCores?: number[];
  activeNics?: NicInfo[];
  isAdmin: boolean;
  isNative: boolean;
  cachedState?: IrqState | null;
  onStateChange?: (state: IrqState) => void;
  onApplied: (result: ApplyIrqTweaksResult) => void;
  onNotify: (tone: "success" | "warning" | "error", message: string) => void;
}

function deviceToEdit(dev: IrqDevice): IrqDeviceEdit {
  return {
    instance_id: dev.instance_id,
    msi_enabled: dev.msi_enabled,
    affinity_mode: dev.affinity_mode,
    affinity_cpus: [...dev.affinity_cpus].sort((a, b) => a - b),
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

export function IrqAffinityView({
  isAdmin,
  isNative,
  cachedState = null,
  onStateChange,
  onApplied,
  onNotify,
  topologyHint,
  primaryGamingCores,
  activeNics,
}: IrqAffinityViewProps) {
  const initialCached = useMemo(
    () => cachedState ?? getCachedIrqState(),
    [cachedState]
  );
  const [liveState, setLiveState] = useState<IrqState | null>(() => initialCached);
  const [stagedMap, setStagedMap] = useState<Record<string, IrqDeviceEdit>>(() => {
    if (!initialCached) return {};
    const nextMap: Record<string, IrqDeviceEdit> = {};
    for (const dev of initialCached.devices) {
      nextMap[dev.instance_id] = deviceToEdit(dev);
    }
    return nextMap;
  });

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
  }, []);

  const loadState = useCallback(async (forceRefresh = false) => {
    const seq = ++reqSeqRef.current;
    setLoading(true);
    try {
      const s = await getIrqState(forceRefresh);
      if (!mountedRef.current || seq !== reqSeqRef.current) return;
      onStateChange?.(s);
      hydrateFromState(s);
    } catch (err) {
      if (!mountedRef.current || seq !== reqSeqRef.current) return;
      onNotify(
        "error",
        err instanceof Error
          ? err.message
          : "Failed to scan PCI IRQ / MSI / Affinity state"
      );
    } finally {
      if (mountedRef.current && seq === reqSeqRef.current) {
        setLoading(false);
      }
    }
  }, [hydrateFromState, onNotify, onStateChange]);

  useEffect(() => {
    if (!initialCached) {
      void loadState(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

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

  const handleStageGamingMsi = (targets: IrqDevice[]) => {
    setStagedMap((prev) => {
      const next = { ...prev };
      for (const dev of targets) {
        next[dev.instance_id] = {
          ...(next[dev.instance_id] ?? deviceToEdit(dev)),
          msi_enabled: true,
        };
      }
      return next;
    });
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
      mousePinned: mouseCpus.size > 0,
      gpuPinned: gpuCpus.size > 0,
      isolated: sharedMouseGpu.length === 0,
      sharedMouseGpu: sharedMouseGpu.sort((a, b) => a - b),
    };
  }, [liveState, stagedMap]);

  const pinPlan = useMemo<PinPlan>(
    () =>
      liveState
        ? planGamingPins(liveState, topologyHint, primaryGamingCores)
        : { ok: false, reason: "Hardware has not been read yet." },
    [liveState, topologyHint, primaryGamingCores]
  );

  const handleAutoIsolate = () => {
    if (!liveState || !pinPlan.ok) return;
    setStagedMap((prev) => {
      const next = { ...prev };
      for (const dev of liveState.devices) {
        const cpu = pinPlan.pins.get(dev.instance_id);
        if (cpu === undefined) continue;
        next[dev.instance_id] = {
          ...(next[dev.instance_id] ?? deviceToEdit(dev)),
          affinity_mode: "specified",
          affinity_cpus: [cpu],
        };
      }
      return next;
    });
    onNotify("success", "CPU pins staged. Use Preview & apply to save them.");
  };

  const handleWindowsDefault = () => {
    if (!liveState) return;
    setStagedMap((prev) => {
      const next = { ...prev };
      for (const dev of liveState.devices) {
        next[dev.instance_id] = {
          ...(next[dev.instance_id] ?? deviceToEdit(dev)),
          affinity_mode: "default",
          affinity_cpus: [...dev.affinity_cpus],
        };
      }
      return next;
    });
    onNotify("success", "Windows default CPU steering selected for all devices.");
  };

  useModalDismiss(modalOpen, applying, () => setModalOpen(false));

  if (loading && !liveState) {
    return (
      <div className="flex h-full min-h-0 min-w-0 w-full items-center justify-center gap-2 text-[12px] text-zinc-400">
        <Loader2 className="h-4 w-4 animate-spin text-violet-400" />
        Scanning allowlisted PCI devices, MSI mode, and HID-to-xHCI topology...
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col gap-2.5 overflow-hidden">
      {/* Header strip */}
      <div className="mafius-header flex shrink-0 min-w-0 items-center justify-between gap-3">
        <div className="min-w-0">
          <h1 className="truncate">
            IRQ, MSI Mode &amp; Interrupt Affinity Mapper
          </h1>
          <p className="mafius-desc mt-0.5">
            Configure Message Signaled Interrupts (MSI) and pin gaming interrupts to dedicated CPU threads.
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
                <span className="font-mono max-w-[130px] truncate">
                  {lastSnapshotBanner.id}
                </span>
              </Badge>
            </Tooltip>
          )}
          <Tooltip
            side="bottom"
            content="Re-scan PCI Interrupt Management registry keys and HID parent xHCI controllers"
          >
            <Button
              onClick={() => void loadState(true)}
              disabled={loading || applying || previewLoading}
              className="shrink-0"
            >
              <RefreshCw className={`h-3 w-3 ${loading ? "animate-spin" : ""}`} />
              Read live
            </Button>
          </Tooltip>
        </div>
      </div>

      {liveState && isolationCheck && (
        <InterruptPanel
          devices={liveState.devices}
          logicalThreads={liveState.logical_threads}
          physicalCores={liveState.physical_cores}
          activeNics={activeNics}
          stagedMap={stagedMap}
          stagedChangeCount={stagedChangeCount}
          check={isolationCheck}
          plan={pinPlan}
          onStageMsi={handleStageGamingMsi}
          onIsolate={handleAutoIsolate}
          onWindowsDefault={handleWindowsDefault}
        />
      )}

      {/* Bottom Action Bar */}
      <footer className="mafius-dock min-w-0">
        <div className="flex min-w-0 items-center gap-2">
          <Button variant="ghost"
            onClick={handleResetStaged}
            disabled={dirtyEdits.length === 0 || applying || previewLoading}
            className="shrink-0"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            Reset staged
          </Button>
          <span className="hidden truncate pl-1 text-[11px] text-zinc-400 xl:inline">
            {invalidEmptyMaskDevices.length > 0
              ? `${invalidEmptyMaskDevices.length} device(s) have an empty pinned core mask.`
              : stagedChangeCount === 0
              ? "All staged IRQ & affinity settings match live registry state."
              : `${stagedChangeCount} registry change${stagedChangeCount === 1 ? "" : "s"} staged — reboot required after apply.`}
          </span>
        </div>

        <Button variant={stagedChangeCount > 0 ? "primary" : "secondary"}
          type="button"
          onClick={handleOpenPreview}
          disabled={
            previewLoading ||
            stagedChangeCount === 0 ||
            invalidEmptyMaskDevices.length > 0
          }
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
          aria-label="Dry-Run IRQ, MSI and Affinity Diff Preview"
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
                        Administrator elevation is required to modify{" "}
                        <span className="font-mono font-semibold">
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
                        className="flex flex-col gap-1.5 rounded-xl border border-white/[0.08] bg-raised px-3.5 py-2.5"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <div className="flex min-w-0 items-center gap-2">
                            <Badge tone="accent">
                              {d.hive}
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
                          {d.hive}\{d.path}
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
                        PCI MSI mode and interrupt affinity updates take effect after a full Windows reboot.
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
                        <Badge tone="warn">
                          Reboot
                        </Badge>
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
                  : "Pre-write registry snapshot is captured before any Interrupt Management mutation."}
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
