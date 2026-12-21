import {
  ArrowRight,
  CheckCircle2,
  Cpu,
  Database,
  Gauge,
  HardDrive,
  Info,
  Lock,
  MemoryStick,
  Monitor,
  MonitorPlay,
  Network,
  ShieldAlert,
  ShieldCheck,
  Usb,
  AlertTriangle,
} from "lucide-react";
import type { NavTab, SystemProfile } from "../types";
import { Tooltip } from "./Tooltip";

interface OverviewViewProps {
  profile: SystemProfile | null;
  loading: boolean;
  snapshotCount: number;
  snapshotDir: string;
  isNative: boolean;
  onNavigate?: (tab: NavTab) => void;
}

function StatusRow({
  label,
  value,
  tone = "neutral",
}: {
  label: string;
  value: string;
  tone?: "good" | "warn" | "neutral" | "accent";
}) {
  const pillClass =
    tone === "good"
      ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
      : tone === "warn"
      ? "border-amber-500/40 bg-amber-500/12 text-amber-300"
      : tone === "accent"
      ? "border-purple-500/40 bg-purple-500/12 text-purple-200"
      : "border-white/[0.08] bg-white/[0.03] text-zinc-300";

  return (
    <div className="flex min-w-0 items-center justify-between gap-2 rounded-lg border border-white/[0.05] bg-[#07060d]/90 px-2.5 py-1.5">
      <span className="truncate text-[11px] text-zinc-400">{label}</span>
      <span
        className={`max-w-[58%] shrink-0 truncate rounded-md border px-1.5 py-0.5 font-mono-tech text-[10px] font-semibold uppercase tabular-nums ${pillClass}`}
      >
        {value}
      </span>
    </div>
  );
}

function SpecCard({
  icon: Icon,
  label,
  primary,
  secondary,
  detail,
  tooltip,
}: {
  icon: React.ComponentType<{ className?: string }>;
  label: string;
  primary: string;
  secondary?: string;
  detail?: string;
  tooltip?: string;
}) {
  const content = (
    <div className="flex h-full min-w-0 flex-col justify-between gap-1 rounded-xl border border-white/[0.07] bg-[#0c0b14]/90 px-3 py-2.5 transition hover:border-purple-500/35">
      <div className="flex items-center justify-between gap-1.5">
        <span className="flex items-center gap-1.5 text-[10px] font-semibold uppercase tracking-[0.12em] text-zinc-400">
          <Icon className="h-3.5 w-3.5 shrink-0 text-purple-400" />
          <span className="truncate">{label}</span>
        </span>
      </div>
      <div className="min-w-0">
        <div className="truncate text-[13px] font-semibold text-zinc-100">
          {primary}
        </div>
        {(secondary || detail) && (
          <div className="mt-0.5 flex min-w-0 items-center gap-1.5 font-mono-tech text-[10px] tabular-nums">
            {secondary && (
              <span className="shrink-0 font-medium text-purple-300/90">
                {secondary}
              </span>
            )}
            {secondary && detail && (
              <span className="text-zinc-600">·</span>
            )}
            {detail && (
              <span className="truncate text-zinc-500">{detail}</span>
            )}
          </div>
        )}
      </div>
    </div>
  );

  return tooltip ? (
    <Tooltip side="bottom" className="flex h-full w-full min-w-0" content={tooltip}>
      {content}
    </Tooltip>
  ) : (
    content
  );
}

function cleanCpuShortName(name: string): string {
  return name
    .replace(/\(R\)/gi, "")
    .replace(/\(TM\)/gi, "")
    .replace(/\s+\d+-Core Processor/i, "")
    .replace(/\s+Processor$/i, "")
    .trim();
}

export function OverviewView({
  profile,
  loading,
  snapshotCount,
  snapshotDir,
  isNative,
  onNavigate,
}: OverviewViewProps) {
  const primaryGpu = profile?.gpus[0] ?? null;
  const sortedDisplays = profile
    ? [...profile.displays].sort((a, b) => b.refresh_hz - a.refresh_hz)
    : [];
  const primaryNic =
    profile?.active_nics.find((n) => n.status?.toLowerCase() === "up") ??
    profile?.active_nics[0] ??
    null;

  const qs = profile?.quick_status;
  const mem = profile?.memory;
  const mobo = profile?.motherboard;

  const memPrimary = mem && mem.total_gb > 0
    ? `${mem.total_gb} GB${mem.memory_type ? ` ${mem.memory_type}` : ""}${
        mem.speed_mts ? `-${mem.speed_mts}` : ""
      }`
    : loading
    ? "Scanning..."
    : "Unavailable";
  const memSecondary =
    mem && mem.stick_count > 0 && mem.stick_size_gb
      ? `${mem.stick_count} × ${mem.stick_size_gb} GB`
      : undefined;
  const memDetail = mem?.part_number ?? undefined;

  const boardPrimary = mobo?.product ?? (loading ? "Scanning..." : "Motherboard");
  const boardSecondary = mobo?.bios_version ? `BIOS ${mobo.bios_version}` : undefined;
  const boardDetail = mobo?.manufacturer ?? mobo?.bios_date ?? undefined;

  const gpuDriverDisplay = primaryGpu
    ? primaryGpu.driver_short_version
      ? `Driver ${primaryGpu.driver_short_version}`
      : `Driver ${primaryGpu.driver_version}`
    : undefined;

  const buildStr = profile
    ? `${profile.windows.product_name.replace("Windows 11 ", "Win 11 ")}`
    : loading
    ? "Scanning..."
    : "Windows";
  const buildSub = profile
    ? `${profile.windows.display_version} · ${profile.windows.build_number}${
        profile.windows.ubr !== null ? `.${profile.windows.ubr}` : ""
      }`
    : undefined;

  const hasVanguard =
    profile?.anti_cheats.some((ac) => ac.id === "vanguard") ?? false;

  const formatCpuList = (cpus: number[] | undefined) =>
    cpus && cpus.length > 0 ? `CPU ${cpus.join(",")}` : "DEFAULT";

  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col gap-2.5 overflow-hidden">
      {/* Header strip */}
      <div className="flex shrink-0 min-w-0 items-center justify-between gap-3 border-b border-white/[0.06] pb-2">
        <div className="min-w-0">
          <h1 className="truncate text-[15px] font-semibold tracking-wide text-zinc-100">
            Hardware Profile &amp; Readiness Overview
          </h1>
          <p className="mt-0.5 truncate text-[11px] text-zinc-400">
            Native hardware specs, live gaming/power readiness, USB-to-IRQ topology, and anti-cheat guardrails.
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          {profile && (
            <Tooltip
              side="bottom"
              content={`Last hardware scan completed at ${new Date(
                profile.scan_timestamp_utc
              ).toLocaleTimeString()}`}
            >
              <span className="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-white/[0.07] bg-[#0c0b14]/90 px-2.5 py-1 text-[11px] text-zinc-400 tabular-nums">
                <Info className="h-3 w-3 text-purple-400" />
                {new Date(profile.scan_timestamp_utc).toLocaleTimeString([], {
                  hour: "2-digit",
                  minute: "2-digit",
                  second: "2-digit",
                })}
              </span>
            </Tooltip>
          )}
        </div>
      </div>

      {/* Top Row: Evenly spaced 3×2 Hardware Spec Grid */}
      <div className="grid shrink-0 grid-cols-3 gap-3">
        <SpecCard
          icon={Cpu}
          label="CPU"
          primary={
            profile ? cleanCpuShortName(profile.cpu.name) : loading ? "Scanning..." : "Unknown"
          }
          secondary={
            profile ? `${profile.cpu.physical_cores}C / ${profile.cpu.logical_threads}T` : undefined
          }
          detail={profile?.cpu.topology_hint.replace(/_/g, " ")}
          tooltip={profile ? `${profile.cpu.name} — ${profile.cpu.topology_label}` : undefined}
        />
        <SpecCard
          icon={Monitor}
          label="GPU"
          primary={primaryGpu?.name ?? (loading ? "Scanning..." : "Unknown")}
          secondary={gpuDriverDisplay}
          detail={primaryGpu?.driver_date ?? undefined}
          tooltip={
            primaryGpu
              ? `${primaryGpu.name} (WDDM ${primaryGpu.driver_version})`
              : undefined
          }
        />
        <SpecCard
          icon={MemoryStick}
          label="MEMORY"
          primary={memPrimary}
          secondary={memSecondary}
          detail={memDetail}
          tooltip={
            mem
              ? `SMBIOS Type 17: ${mem.total_gb} GB${mem.memory_type ? ` ${mem.memory_type}` : ""}${mem.speed_mts ? ` @ ${mem.speed_mts} MT/s` : ""}${mem.part_number ? ` · ${mem.part_number}` : ""}`
              : undefined
          }
        />
        <SpecCard
          icon={HardDrive}
          label="MOTHERBOARD"
          primary={boardPrimary}
          secondary={boardSecondary}
          detail={boardDetail}
          tooltip={
            mobo
              ? [mobo.manufacturer, mobo.product, mobo.bios_version && `BIOS ${mobo.bios_version}`, mobo.bios_date]
                  .filter(Boolean)
                  .join(" · ")
              : undefined
          }
        />
        <Tooltip
          side="bottom"
          className="flex h-full w-full min-w-0"
          content={
            sortedDisplays.length > 0
              ? sortedDisplays
                  .map((d) => `${d.name}: ${d.width}×${d.height} @ ${d.refresh_hz} Hz${d.primary ? " (Primary)" : ""}`)
                  .join(" | ")
              : "Active monitors detected via Windows Display API & EDID"
          }
        >
          <div className="flex h-full min-w-0 w-full flex-col justify-between gap-1 rounded-xl border border-white/[0.07] bg-[#0c0b14]/90 px-3 py-2.5 transition hover:border-purple-500/35">
            <div className="flex items-center justify-between gap-1.5">
              <span className="flex items-center gap-1.5 text-[10px] font-semibold uppercase tracking-[0.12em] text-zinc-400">
                <MonitorPlay className="h-3.5 w-3.5 shrink-0 text-purple-400" />
                <span className="truncate">DISPLAYS</span>
              </span>
              {sortedDisplays.length > 0 && (
                <span className="shrink-0 rounded border border-white/[0.07] bg-[#07060d] px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold text-zinc-400 tabular-nums">
                  {sortedDisplays.length} ACTIVE
                </span>
              )}
            </div>
            {sortedDisplays.length === 0 ? (
              <div className="text-[12.5px] font-semibold text-zinc-100">
                {loading ? "Scanning..." : "Unknown"}
              </div>
            ) : (
              <div className="flex min-w-0 flex-col gap-1">
                {sortedDisplays.map((d, idx) => (
                  <div
                    key={`${d.name}-${idx}`}
                    className="flex min-w-0 items-center justify-between gap-2 text-[11px]"
                  >
                    <div className="flex min-w-0 items-center gap-1.5">
                      <span className="truncate font-semibold text-zinc-100">
                        {d.name}
                      </span>
                      <span className="shrink-0 text-zinc-600">·</span>
                      <span className="shrink-0 font-mono-tech text-[10px] text-zinc-400 tabular-nums">
                        {d.width}×{d.height}
                      </span>
                    </div>
                    <span className="shrink-0 rounded border border-purple-500/35 bg-purple-500/12 px-1.5 py-0.5 font-mono-tech text-[9.5px] font-semibold text-purple-200 tabular-nums">
                      {d.refresh_hz} Hz
                    </span>
                  </div>
                ))}
              </div>
            )}
          </div>
        </Tooltip>
        <SpecCard
          icon={ShieldCheck}
          label="WINDOWS"
          primary={buildStr}
          secondary={buildSub}
          detail={profile?.windows.edition}
          tooltip={
            profile
              ? `${profile.windows.product_name} ${profile.windows.display_version} Build ${profile.windows.build_number}${profile.windows.ubr !== null ? `.${profile.windows.ubr}` : ""}`
              : undefined
          }
        />
      </div>

      {/* Main Row: 3 Clean Diagnostic & Jump Cards */}
      <div className="grid min-h-0 min-w-0 flex-1 grid-cols-3 gap-3 overflow-hidden">
        {/* Card 1: Gaming & Power */}
        <section className="flex min-h-0 min-w-0 flex-col justify-between overflow-hidden rounded-xl border border-white/[0.07] bg-[#0c0b14]/90 p-3.5 transition hover:border-purple-500/35">
          <div className="flex min-h-0 flex-col gap-2">
            <div className="flex shrink-0 items-center justify-between gap-2 border-b border-white/[0.06] pb-2">
              <div className="flex min-w-0 items-center gap-2">
                <Gauge className="h-4 w-4 shrink-0 text-purple-400" />
                <h2 className="truncate text-[11.5px] font-semibold uppercase tracking-[0.1em] text-zinc-200">
                  Gaming &amp; Power
                </h2>
              </div>
              <span className="shrink-0 rounded-md border border-white/[0.07] bg-[#07060d] px-1.5 py-0.5 font-mono-tech text-[9px] uppercase text-zinc-400">
                LIVE
              </span>
            </div>

            <div className="flex flex-col gap-1.5">
              <StatusRow
                label="Power Plan"
                value={qs?.power_plan_name || "Scanning..."}
                tone={
                  qs?.power_plan_name.toLowerCase().includes("mafius")
                    ? "good"
                    : "neutral"
                }
              />
              <StatusRow
                label="Game Mode"
                value={qs?.game_mode_enabled ? "ON" : "OFF"}
                tone={qs?.game_mode_enabled ? "good" : "warn"}
              />
              <StatusRow
                label="Game Bar DVR"
                value={qs?.game_dvr_off ? "OFF" : "ON"}
                tone={qs?.game_dvr_off ? "good" : "warn"}
              />
              <StatusRow
                label="HAGS"
                value={qs?.hags_enabled ? "ON" : "OFF"}
                tone={qs?.hags_enabled ? "good" : "neutral"}
              />
              <StatusRow
                label="Windowed Opts"
                value={qs?.windowed_opt_enabled ? "ON" : "OFF"}
                tone={qs?.windowed_opt_enabled ? "good" : "neutral"}
              />
              <StatusRow
                label="Win32Priority"
                value={qs?.priority_separation_hex || "0x02"}
                tone={
                  qs?.priority_separation_hex === "0x26" ||
                  qs?.priority_separation_hex === "0x2A"
                    ? "good"
                    : "accent"
                }
              />
              <StatusRow
                label="Memory Integrity"
                value={qs?.memory_integrity_on ? "ON" : "OFF"}
                tone={qs?.memory_integrity_on ? "warn" : "good"}
              />
            </div>
          </div>

          <div className="mt-2.5 flex shrink-0 items-center justify-between gap-2 border-t border-white/[0.06] pt-2.5">
            <button
              type="button"
              onClick={() => onNavigate?.("gaming")}
              className="inline-flex cursor-pointer items-center gap-1 rounded-lg border border-purple-500/35 bg-purple-500/10 px-2.5 py-1 text-[10.5px] font-semibold text-purple-200 transition hover:border-purple-400/60 hover:bg-purple-500/20"
            >
              <span>Tune Gaming</span>
              <ArrowRight className="h-3 w-3" />
            </button>
            <button
              type="button"
              onClick={() => onNavigate?.("power")}
              className="inline-flex cursor-pointer items-center gap-1 rounded-lg border border-white/[0.08] bg-white/[0.03] px-2.5 py-1 text-[10.5px] font-semibold text-zinc-300 transition hover:border-purple-500/35 hover:text-zinc-100"
            >
              <span>Power</span>
              <ArrowRight className="h-3 w-3" />
            </button>
          </div>
        </section>

        {/* Card 2: USB & IRQ Topology */}
        <section className="flex min-h-0 min-w-0 flex-col justify-between overflow-hidden rounded-xl border border-white/[0.07] bg-[#0c0b14]/90 p-3.5 transition hover:border-purple-500/35">
          <div className="flex min-h-0 flex-col gap-2">
            <div className="flex shrink-0 items-center justify-between gap-2 border-b border-white/[0.06] pb-2">
              <div className="flex min-w-0 items-center gap-2">
                <Usb className="h-4 w-4 shrink-0 text-purple-400" />
                <h2 className="truncate text-[11.5px] font-semibold uppercase tracking-[0.1em] text-zinc-200">
                  USB &amp; IRQ Topology
                </h2>
              </div>
              <span
                className={`inline-flex shrink-0 items-center gap-1 rounded-md border px-1.5 py-0.5 font-mono-tech text-[9.5px] font-semibold ${
                  qs?.core0_free ?? true
                    ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                    : "border-amber-500/40 bg-amber-500/12 text-amber-300"
                }`}
              >
                {qs?.core0_free ?? true ? (
                  <>
                    <CheckCircle2 className="h-2.5 w-2.5" />
                    CORE 0 FREE
                  </>
                ) : (
                  <>
                    <AlertTriangle className="h-2.5 w-2.5" />
                    CORE 0 BUSY
                  </>
                )}
              </span>
            </div>

            <div className="flex flex-col gap-2">
              {/* Mouse highlight */}
              <div className="flex flex-col gap-1 rounded-lg border border-emerald-500/25 bg-emerald-500/[0.05] px-2.5 py-2">
                <div className="flex items-center justify-between gap-2">
                  <span className="font-mono-tech text-[9.5px] font-semibold uppercase tracking-wider text-emerald-300">
                    Mouse
                  </span>
                  <div className="flex items-center gap-1">
                    {qs?.mouse_controller_bus && (
                      <span
                        className={`rounded border px-1 py-0.5 font-mono-tech text-[8.5px] font-semibold ${
                          qs.mouse_controller_bus === "CPU DIRECT"
                            ? "border-emerald-500/35 bg-emerald-500/12 text-emerald-200"
                            : "border-white/[0.1] bg-white/[0.04] text-zinc-300"
                        }`}
                      >
                        {qs.mouse_controller_bus}
                      </span>
                    )}
                    <span className="rounded border border-purple-500/35 bg-purple-500/12 px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold text-purple-200 tabular-nums">
                      {formatCpuList(qs?.mouse_irq_cpus)}
                    </span>
                  </div>
                </div>
                <div className="truncate text-[12px] font-medium text-zinc-100">
                  {qs?.mouse_device_name ?? "No USB mouse detected"}
                </div>
              </div>

              {/* Keyboard highlight */}
              <div className="flex flex-col gap-1 rounded-lg border border-sky-500/25 bg-sky-500/[0.05] px-2.5 py-2">
                <span className="font-mono-tech text-[9.5px] font-semibold uppercase tracking-wider text-sky-300">
                  Keyboard
                </span>
                <div className="truncate text-[12px] font-medium text-zinc-100">
                  {qs?.keyboard_device_name ?? "No USB keyboard detected"}
                </div>
              </div>

              {/* GPU IRQ pin */}
              <StatusRow
                label="GPU Interrupt Pin"
                value={formatCpuList(qs?.gpu_irq_cpus)}
                tone={
                  qs?.gpu_irq_cpus && qs.gpu_irq_cpus.length > 0
                    ? qs.gpu_irq_cpus.includes(0)
                      ? "warn"
                      : "good"
                    : "neutral"
                }
              />
              <StatusRow
                label="Core 0 Isolation"
                value={qs?.core0_free ?? true ? "CLEAN" : "CONFLICT"}
                tone={qs?.core0_free ?? true ? "good" : "warn"}
              />
            </div>
          </div>

          <div className="mt-2.5 flex shrink-0 items-center justify-between border-t border-white/[0.06] pt-2.5">
            <span className="truncate text-[10px] text-zinc-500">
              View live xHCI tree &amp; pins
            </span>
            <button
              type="button"
              onClick={() => onNavigate?.("irq")}
              className="inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-lg border border-purple-500/35 bg-purple-500/10 px-2.5 py-1 text-[10.5px] font-semibold text-purple-200 transition hover:border-purple-400/60 hover:bg-purple-500/20"
            >
              <span>Open IRQ Map</span>
              <ArrowRight className="h-3 w-3" />
            </button>
          </div>
        </section>

        {/* Card 3: Network & Anti-Cheat */}
        <section className="flex min-h-0 min-w-0 flex-col justify-between overflow-hidden rounded-xl border border-white/[0.07] bg-[#0c0b14]/90 p-3.5 transition hover:border-purple-500/35">
          <div className="flex min-h-0 flex-col gap-2">
            <div className="flex shrink-0 items-center justify-between gap-2 border-b border-white/[0.06] pb-2">
              <div className="flex min-w-0 items-center gap-2">
                {hasVanguard ? (
                  <ShieldAlert className="h-4 w-4 shrink-0 text-amber-400" />
                ) : (
                  <Network className="h-4 w-4 shrink-0 text-purple-400" />
                )}
                <h2 className="truncate text-[11.5px] font-semibold uppercase tracking-[0.1em] text-zinc-200">
                  Network &amp; Anti-Cheat
                </h2>
              </div>
              <span
                className={`shrink-0 rounded-md border px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold uppercase ${
                  primaryNic?.status?.toLowerCase() === "up"
                    ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                    : "border-white/[0.08] bg-zinc-900 text-zinc-400"
                }`}
              >
                {primaryNic?.status ?? "NIC"}
              </span>
            </div>

            {/* Active Physical NIC */}
            <div className="flex flex-col gap-1 rounded-lg border border-white/[0.06] bg-[#07060d] px-2.5 py-2">
              <div className="flex items-center justify-between gap-2">
                <span className="truncate text-[12px] font-semibold text-zinc-100">
                  {primaryNic?.interface_description ?? primaryNic?.name ?? "No active physical NIC"}
                </span>
                {primaryNic?.link_speed && (
                  <span className="shrink-0 font-mono-tech text-[10px] font-semibold text-purple-300 tabular-nums">
                    {primaryNic.link_speed}
                  </span>
                )}
              </div>
              {primaryNic?.driver_version && (
                <div className="font-mono-tech text-[10px] text-zinc-400">
                  Driver {primaryNic.driver_version}
                </div>
              )}
            </div>

            {/* Anti-cheat detections */}
            <div className="lf-inner-scroll flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto pr-0.5">
              {profile && profile.anti_cheats.length > 0 ? (
                profile.anti_cheats.map((ac) => (
                  <div
                    key={ac.service_name}
                    className="flex min-w-0 items-center justify-between gap-2 rounded-lg border border-amber-500/25 bg-amber-500/[0.06] px-2.5 py-1.5"
                  >
                    <div className="flex min-w-0 items-center gap-1.5">
                      <Lock className="h-3 w-3 shrink-0 text-amber-400" />
                      <Tooltip content={ac.note} side="top" className="min-w-0">
                        <span className="truncate text-[11px] font-medium text-amber-200">
                          {ac.name}{" "}
                          <span className="font-mono-tech text-[9.5px] text-amber-300/80">
                            {ac.service_name}
                          </span>
                        </span>
                      </Tooltip>
                    </div>
                    <span
                      className={`shrink-0 rounded border px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold uppercase ${
                        ac.running
                          ? "border-amber-500/40 bg-amber-500/15 text-amber-200"
                          : "border-white/[0.08] bg-zinc-900 text-zinc-400"
                      }`}
                    >
                      {ac.running ? "RUNNING" : "INSTALLED"}
                    </span>
                  </div>
                ))
              ) : (
                <div className="flex items-center gap-2 rounded-lg border border-emerald-500/25 bg-emerald-500/[0.05] px-2.5 py-2 text-[11px] text-emerald-300">
                  <CheckCircle2 className="h-3.5 w-3.5 shrink-0" />
                  <span className="leading-snug">
                    No kernel anti-cheat services detected.
                  </span>
                </div>
              )}
            </div>
          </div>

          <div className="mt-2.5 flex shrink-0 items-center justify-between border-t border-white/[0.06] pt-2.5">
            <span className="truncate text-[10px] text-zinc-500">
              PHY tuning &amp; telemetry
            </span>
            <button
              type="button"
              onClick={() => onNavigate?.("network")}
              className="inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-lg border border-purple-500/35 bg-purple-500/10 px-2.5 py-1 text-[10.5px] font-semibold text-purple-200 transition hover:border-purple-400/60 hover:bg-purple-500/20"
            >
              <span>Tune Network</span>
              <ArrowRight className="h-3 w-3" />
            </button>
          </div>
        </section>
      </div>

      {/* Bottom Safety Architecture Bar */}
      <footer className="flex shrink-0 min-w-0 items-center justify-between gap-3 rounded-xl border border-white/[0.07] bg-[#0c0b14]/90 px-4 py-2">
        <div className="flex min-w-0 items-center gap-3 overflow-hidden">
          <div className="flex shrink-0 items-center gap-2">
            <span className="h-2 w-2 rounded-full bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.75)]" />
            <span className="text-[11px] font-semibold uppercase tracking-wider text-emerald-300">
              Snapshot Engine Ready
            </span>
          </div>
          <span className="h-3.5 w-px shrink-0 bg-white/[0.08]" />
          <Tooltip content={snapshotDir} side="top">
            <div className="flex shrink-0 items-center gap-1.5 text-[11px] text-zinc-400">
              <Database className="h-3.5 w-3.5 text-zinc-500" />
              <span className="font-mono-tech text-zinc-200 tabular-nums">
                {snapshotCount}
              </span>
              <span>saved snapshot{snapshotCount === 1 ? "" : "s"}</span>
            </div>
          </Tooltip>
        </div>

        <div className="flex shrink-0 items-center gap-2">
          {profile?.scan_notes && profile.scan_notes.length > 0 && (
            <Tooltip
              side="top"
              content={
                <div className="flex flex-col gap-1">
                  {profile.scan_notes.map((n, i) => (
                    <div key={i}>{n}</div>
                  ))}
                </div>
              }
            >
              <span className="rounded-md border border-white/[0.08] bg-[#07060d] px-2 py-0.5 text-[10px] font-medium text-zinc-400">
                {profile.scan_notes.length} note
                {profile.scan_notes.length === 1 ? "" : "s"}
              </span>
            </Tooltip>
          )}
          <span
            className={`rounded-md border px-2 py-0.5 font-mono-tech text-[10px] font-semibold uppercase tracking-wider ${
              isNative
                ? "border-purple-500/40 bg-purple-500/12 text-purple-300"
                : "border-amber-500/40 bg-amber-500/10 text-amber-300"
            }`}
          >
            {isNative ? "TAURI NATIVE" : "PREVIEW MOCK"}
          </span>
        </div>
      </footer>
    </div>
  );
}
