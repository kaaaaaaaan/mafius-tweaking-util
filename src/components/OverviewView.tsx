import { useCallback, useState } from "react";
import {
  ArrowRight,
  CheckCircle2,
  Cpu,
  Database,
  FileDown,
  Gauge,
  HardDrive,
  Info,
  Loader2,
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
import { exportDiagnosticReport } from "../lib/api";
import { Tooltip } from "./Tooltip";

interface OverviewViewProps {
  profile: SystemProfile | null;
  loading: boolean;
  snapshotCount: number;
  snapshotDir: string;
  isNative: boolean;
  onNavigate?: (tab: NavTab) => void;
  onNotify?: (tone: "success" | "warning" | "error", message: string) => void;
}

function StatusRow({
  label,
  value,
  tone = "neutral",
  mono = true,
  uppercase = false,
}: {
  label: string;
  value: string;
  tone?: "good" | "warn" | "neutral" | "accent";
  mono?: boolean;
  uppercase?: boolean;
}) {
  const valueClass =
    tone === "good"
      ? "text-emerald-300"
      : tone === "warn"
      ? "text-amber-300"
      : tone === "accent"
      ? "text-purple-300"
      : "text-zinc-200";

  return (
    <div className="flex h-[26px] min-w-0 shrink-0 items-center justify-between gap-2">
      <span className="truncate text-[11.5px] text-zinc-400">{label}</span>
      <span
        className={`max-w-[60%] shrink-0 truncate text-[11px] font-medium tabular-nums ${
          mono ? "font-mono-tech" : ""
        } ${uppercase ? "uppercase" : ""} ${valueClass}`}
      >
        {value}
      </span>
    </div>
  );
}

function formatIsoDate(raw: string | null | undefined): string | undefined {
  if (!raw) return undefined;
  const s = raw.trim();
  if (!s) return undefined;
  const isoMatch = s.match(/^(\d{4})[-/.](\d{1,2})[-/.](\d{1,2})/);
  if (isoMatch) {
    return `${isoMatch[1]}-${isoMatch[2].padStart(2, "0")}-${isoMatch[3].padStart(2, "0")}`;
  }
  const compactMatch = s.match(/^(\d{4})(\d{2})(\d{2})/);
  if (compactMatch) {
    return `${compactMatch[1]}-${compactMatch[2]}-${compactMatch[3]}`;
  }
  const mdyMatch = s.match(/^(\d{1,2})[-/](\d{1,2})[-/](\d{4})$/);
  if (mdyMatch) {
    let a = Number(mdyMatch[1]);
    let b = Number(mdyMatch[2]);
    if (a > 12 && b <= 12) {
      [a, b] = [b, a];
    }
    return `${mdyMatch[3]}-${String(a).padStart(2, "0")}-${String(b).padStart(2, "0")}`;
  }
  return s;
}

function formatPriorityHex(hex: string | null | undefined): string {
  if (!hex) return "0x02";
  const cleaned = hex.trim().replace(/^0[xX]/, "");
  if (!/^[0-9a-fA-F]+$/.test(cleaned)) return hex.trim();
  return `0x${cleaned.toUpperCase().padStart(2, "0")}`;
}

function formatTopologyShort(hint: string | undefined): string | undefined {
  if (!hint) return undefined;
  switch (hint) {
    case "single_ccd_or_uniform":
      return "Single CCD";
    case "likely_dual_ccd_x3d":
      return "Dual-CCD X3D";
    case "hybrid_p_e":
      return "Hybrid P/E";
    default:
      return hint
        .replace(/_/g, " ")
        .replace(/\b\w/g, (c) => c.toUpperCase());
  }
}

function normalizeDisplayName(raw: string | null | undefined): string {
  if (!raw) return "";
  return raw.replace(/\s+/g, " ").trim();
}

function SpecCard({
  icon: Icon,
  label,
  primary,
  secondary,
  detail,
  badge,
  tooltip,
}: {
  icon: React.ComponentType<{ className?: string }>;
  label: string;
  primary: string;
  secondary?: string;
  detail?: string;
  badge?: React.ReactNode;
  tooltip?: string;
}) {
  const body = (
    <div className="flex min-w-0 w-full flex-col justify-end">
      <div className="mafius-title truncate leading-tight">{primary}</div>
      <div className="mt-1 flex min-h-[14px] min-w-0 items-center gap-1.5 font-mono-tech text-[10px] leading-none tabular-nums">
        {secondary && (
          <span className="shrink-0 font-medium text-purple-300/90">
            {secondary}
          </span>
        )}
        {secondary && detail && <span className="text-zinc-600">·</span>}
        {detail && <span className="truncate text-zinc-500">{detail}</span>}
      </div>
    </div>
  );

  return (
    <div className="mafius-card flex h-full min-h-[78px] w-full min-w-0 flex-col justify-between gap-2 px-3 py-2.5">
      <div className="flex h-[18px] min-w-0 shrink-0 items-center justify-between gap-1.5">
        <span className="flex min-w-0 items-center gap-1.5 text-[11px] font-medium text-zinc-500">
          <span className="mafius-icon-well">
            <Icon className="h-3.5 w-3.5 shrink-0 text-purple-300" />
          </span>
          <span className="truncate">{label}</span>
        </span>
        {badge && <div className="shrink-0">{badge}</div>}
      </div>
      {tooltip ? (
        <Tooltip side="bottom" className="min-w-0 w-full" content={tooltip}>
          {body}
        </Tooltip>
      ) : (
        body
      )}
    </div>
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
  onNotify,
}: OverviewViewProps) {
  const [exportingDiag, setExportingDiag] = useState(false);

  const handleExportDiag = useCallback(async () => {
    setExportingDiag(true);
    try {
      const res = await exportDiagnosticReport();
      let copied = false;
      try {
        if (navigator.clipboard?.writeText) {
          await navigator.clipboard.writeText(res.summary);
          copied = true;
        }
      } catch {
        // clipboard may be unavailable in restricted contexts
      }
      onNotify?.(
        "success",
        `Saved ${res.file_name} (${(res.byte_len / 1024).toFixed(1)} KB) to ${res.file_path}${
          copied ? " · summary copied." : ""
        }`
      );
    } catch (err) {
      onNotify?.(
        "error",
        err instanceof Error ? err.message : "Failed to export diagnostic bundle."
      );
    } finally {
      setExportingDiag(false);
    }
  }, [onNotify]);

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
  const boardDetail = mobo?.manufacturer ?? formatIsoDate(mobo?.bios_date);

  const gpuDriverDisplay = primaryGpu
    ? primaryGpu.driver_short_version
      ? `Driver ${primaryGpu.driver_short_version}`
      : `Driver ${primaryGpu.driver_version}`
    : undefined;
  const gpuDateIso = formatIsoDate(primaryGpu?.driver_date);

  const gpuPcieBadge = (() => {
    if (!primaryGpu || !primaryGpu.pcie_current_width) return undefined;
    const curW = primaryGpu.pcie_current_width;
    const maxW = primaryGpu.pcie_max_width ?? curW;
    const curG = primaryGpu.pcie_current_speed;
    const maxG = primaryGpu.pcie_max_speed;
    const genDetail =
      curG && maxG
        ? ` · Gen ${curG} (Max Gen ${maxG} — idle Gen drop is normal)`
        : maxG
        ? ` · Max Gen ${maxG}`
        : "";
    if (primaryGpu.pcie_width_warning) {
      return (
        <Tooltip
          side="bottom"
          content={`PCIe link width degraded: running at x${curW} instead of x${maxW}${genDetail}. Check GPU slot seating or motherboard M.2 lane sharing.`}
        >
          <span className="inline-flex items-center gap-1 rounded border border-amber-500/40 bg-amber-500/15 px-1.5 py-0.5 font-mono-tech text-[9.5px] font-semibold text-amber-300 tabular-nums">
            <AlertTriangle className="h-2.5 w-2.5 shrink-0" />
            PCIe x{curW}/x{maxW}
          </span>
        </Tooltip>
      );
    }
    return (
      <Tooltip
        side="bottom"
        content={`PCIe Link: x${curW} / x${maxW}${genDetail}`}
      >
        <span className="inline-flex items-center rounded border border-white/[0.08] bg-white/[0.04] px-1.5 py-0.5 font-mono-tech text-[9.5px] font-medium text-zinc-300 tabular-nums">
          PCIe x{curW}
        </span>
      </Tooltip>
    );
  })();

  const memXmpBadge = mem?.xmp_warning ? (
    <Tooltip
      side="bottom"
      content={`Memory is running at base JEDEC speed (${mem.speed_mts} MT/s ${mem.memory_type}). Enter BIOS/UEFI to verify EXPO / XMP / DOCP is enabled for full bandwidth and stronger 1% lows.`}
    >
      <span className="inline-flex items-center gap-1 rounded border border-amber-500/40 bg-amber-500/15 px-1.5 py-0.5 font-mono-tech text-[9.5px] font-semibold text-amber-300">
        <AlertTriangle className="h-2.5 w-2.5 shrink-0" />
        JEDEC / XMP OFF?
      </span>
    </Tooltip>
  ) : undefined;

  const timerRes = profile?.timer_resolution ?? null;
  const timerBadge = timerRes ? (
    <Tooltip
      side="bottom"
      content={`Live Windows kernel timer resolution (NtQueryTimerResolution): Current ${timerRes.current_ms.toFixed(
        3
      )} ms · Finest ${timerRes.finest_ms.toFixed(
        3
      )} ms · Coarsest ${timerRes.coarsest_ms.toFixed(3)} ms`}
    >
      <span className="inline-flex items-center rounded border border-purple-500/25 bg-purple-500/10 px-1.5 py-0.5 font-mono-tech text-[9.5px] font-medium text-purple-200 tabular-nums">
        Timer: {timerRes.current_ms.toFixed(2)} ms
      </span>
    </Tooltip>
  ) : undefined;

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

  const powerPlanDisplay = qs?.power_plan_name
    ? normalizeDisplayName(qs.power_plan_name)
    : "Scanning...";
  const priorityHexDisplay = formatPriorityHex(qs?.priority_separation_hex);

  const msiTotal = qs?.msi_total_count ?? 0;
  const msiNeeded = qs?.msi_needed_count ?? 0;
  const msiUndeclared = qs?.msi_undeclared_count ?? 0;
  const msiSummaryValue =
    msiNeeded > 0
      ? `${msiNeeded} need MSI`
      : msiTotal === 0 && msiUndeclared === 0
      ? "No gaming devices"
      : msiUndeclared > 0
      ? "MSI unconfirmed"
      : "All gaming devices";
  const msiSummaryTone: "good" | "warn" | "neutral" =
    msiNeeded > 0
      ? "warn"
      : msiTotal === 0 || msiUndeclared > 0
      ? "neutral"
      : "good";

  const dnsLabel = qs?.active_dns_label ?? null;
  const dnsServers = qs?.active_dns_servers ?? [];
  const dnsDoh = qs?.active_dns_doh ?? false;
  const dnsDhcp = qs?.active_dns_dhcp ?? false;
  const dnsPrimaryDisplay = dnsLabel
    ? dnsServers.length > 0
      ? `${dnsLabel} · ${dnsServers.slice(0, 2).join(" / ")}`
      : dnsLabel
    : dnsServers.length > 0
    ? dnsServers.slice(0, 2).join(" / ")
    : "Automatic (DHCP)";

  const groupedAntiCheats = (() => {
    if (!profile?.anti_cheats.length) return [];
    const map = new Map<
      string,
      { id: string; name: string; note: string; services: { service_name: string; running: boolean }[] }
    >();
    for (const ac of profile.anti_cheats) {
      const existing = map.get(ac.id);
      if (existing) {
        if (!existing.services.some((s) => s.service_name === ac.service_name)) {
          existing.services.push({ service_name: ac.service_name, running: ac.running });
        }
      } else {
        map.set(ac.id, {
          id: ac.id,
          name: ac.name,
          note: ac.note,
          services: [{ service_name: ac.service_name, running: ac.running }],
        });
      }
    }
    return Array.from(map.values());
  })();

  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col gap-2.5 overflow-hidden">
      {/* Header strip */}
      <div className="mafius-header flex shrink-0 min-w-0 items-center justify-between gap-3 pb-2">
        <div className="min-w-0">
          <h1 className="truncate text-[15px] font-semibold tracking-[-0.011em] text-zinc-100">
            Hardware Profile &amp; Readiness Overview
          </h1>
          <p className="mafius-desc mt-0.5 truncate">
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
              <span className="inline-flex shrink-0 items-center gap-1.5 text-[11px] text-zinc-500 tabular-nums">
                <Info className="h-3 w-3 text-purple-400" />
                {new Date(profile.scan_timestamp_utc).toLocaleTimeString([], {
                  hour: "2-digit",
                  minute: "2-digit",
                  second: "2-digit",
                })}
              </span>
            </Tooltip>
          )}
          <Tooltip
            side="bottom"
            content="Export sanitized diagnostic JSON bundle (hardware, bottleneck audits, IRQ, NIC, DNS & anti-cheats — user paths & MACs stripped)"
          >
            <button
              type="button"
              onClick={() => void handleExportDiag()}
              disabled={exportingDiag || loading}
              className="mafius-btn shrink-0"
            >
              {exportingDiag ? (
                <Loader2 className="h-3 w-3 animate-spin text-purple-300" />
              ) : (
                <FileDown className="h-3 w-3 text-purple-300" />
              )}
              <span>{exportingDiag ? "Exporting..." : "Export Diag"}</span>
            </button>
          </Tooltip>
        </div>
      </div>

      {/* Top Row: Evenly spaced 3×2 Hardware Spec Grid */}
      <div className="grid w-full shrink-0 grid-cols-3 gap-3">
        <SpecCard
          icon={Cpu}
          label="CPU"
          primary={
            profile ? cleanCpuShortName(profile.cpu.name) : loading ? "Scanning..." : "Unknown"
          }
          secondary={
            profile ? `${profile.cpu.physical_cores}C / ${profile.cpu.logical_threads}T` : undefined
          }
          detail={formatTopologyShort(profile?.cpu.topology_hint)}
          tooltip={profile ? `${profile.cpu.name} — ${profile.cpu.topology_label}` : undefined}
        />
        <SpecCard
          icon={Monitor}
          label="GPU"
          primary={primaryGpu?.name ?? (loading ? "Scanning..." : "Unknown")}
          secondary={gpuDriverDisplay}
          detail={gpuDateIso}
          badge={gpuPcieBadge}
          tooltip={
            primaryGpu
              ? `${primaryGpu.name} (WDDM ${primaryGpu.driver_version})${
                  primaryGpu.pcie_current_width
                    ? ` · PCIe x${primaryGpu.pcie_current_width}/${
                        primaryGpu.pcie_max_width ?? primaryGpu.pcie_current_width
                      }${
                        primaryGpu.pcie_current_speed
                          ? ` Gen ${primaryGpu.pcie_current_speed}${
                              primaryGpu.pcie_max_speed
                                ? ` (Max Gen ${primaryGpu.pcie_max_speed})`
                                : ""
                            }`
                          : ""
                      }`
                    : ""
                }`
              : undefined
          }
        />
        <SpecCard
          icon={MemoryStick}
          label="Memory"
          primary={memPrimary}
          secondary={memSecondary}
          detail={memDetail}
          badge={memXmpBadge}
          tooltip={
            mem
              ? `SMBIOS Type 17: ${mem.total_gb} GB${mem.memory_type ? ` ${mem.memory_type}` : ""}${mem.speed_mts ? ` @ ${mem.speed_mts} MT/s` : ""}${mem.part_number ? ` · ${mem.part_number}` : ""}`
              : undefined
          }
        />
        <SpecCard
          icon={HardDrive}
          label="Motherboard"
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
        <div className="mafius-card flex h-full min-h-[78px] min-w-0 w-full flex-col justify-between gap-2 px-3 py-2.5">
          <div className="flex h-[18px] min-w-0 shrink-0 items-center justify-between gap-1.5">
            <span className="flex min-w-0 items-center gap-1.5 text-[11px] font-medium text-zinc-500">
              <span className="mafius-icon-well">
                <MonitorPlay className="h-3.5 w-3.5 text-purple-300" />
              </span>
              <span className="truncate">Displays</span>
            </span>
            {sortedDisplays.some((d) => d.refresh_trap) && (
              <Tooltip
                side="bottom"
                content="60 Hz Display Trap detected: a high-refresh monitor (>=120 Hz) is currently set to <=60 Hz. Open Windows Display Settings → Advanced Display to raise its refresh rate."
              >
                <span className="inline-flex shrink-0 items-center gap-1 rounded border border-amber-500/40 bg-amber-500/15 px-1.5 py-0.5 font-mono-tech text-[9.5px] font-semibold text-amber-300">
                  <AlertTriangle className="h-2.5 w-2.5 shrink-0" />
                  60 Hz TRAP
                </span>
              </Tooltip>
            )}
          </div>
          {sortedDisplays.length === 0 ? (
            <div className="text-[12.5px] font-semibold text-zinc-100">
              {loading ? "Scanning..." : "Unknown"}
            </div>
          ) : (
            <div className="flex min-w-0 flex-col gap-1">
              {sortedDisplays.map((d, idx) => (
                <Tooltip
                  key={`${d.name}-${idx}`}
                  side="bottom"
                  className="w-full min-w-0"
                  content={
                    d.refresh_trap && d.max_refresh_hz
                      ? `${d.name}: ${d.width}×${d.height} @ ${d.refresh_hz} Hz (Max ${d.max_refresh_hz} Hz available — raise in Windows Display Settings)`
                      : `${d.name}: ${d.width}×${d.height} @ ${d.refresh_hz} Hz${
                          d.max_refresh_hz && d.max_refresh_hz > d.refresh_hz
                            ? ` (Max ${d.max_refresh_hz} Hz)`
                            : ""
                        }${d.primary ? " (Primary)" : ""}`
                  }
                >
                  <div className="flex w-full min-w-0 items-center justify-between gap-2 text-[11px]">
                    <div className="flex min-w-0 items-center gap-1.5">
                      <span className="truncate font-semibold text-zinc-100">
                        {d.name}
                      </span>
                      <span className="shrink-0 text-zinc-600">·</span>
                      <span className="shrink-0 font-mono-tech text-[10px] text-zinc-400 tabular-nums">
                        {d.width}×{d.height}
                      </span>
                    </div>
                    {d.refresh_trap && d.max_refresh_hz ? (
                      <span className="shrink-0 font-mono-tech text-[10.5px] font-semibold text-amber-300 tabular-nums">
                        {d.refresh_hz}/{d.max_refresh_hz} Hz
                      </span>
                    ) : (
                      <span className="shrink-0 font-mono-tech text-[10.5px] font-semibold text-purple-300 tabular-nums">
                        {d.refresh_hz} Hz
                      </span>
                    )}
                  </div>
                </Tooltip>
              ))}
            </div>
          )}
        </div>
        <SpecCard
          icon={ShieldCheck}
          label="Windows"
          primary={buildStr}
          secondary={buildSub}
          detail={profile?.windows.edition}
          badge={timerBadge}
          tooltip={
            profile
              ? `${profile.windows.product_name} ${profile.windows.display_version} Build ${profile.windows.build_number}${profile.windows.ubr !== null ? `.${profile.windows.ubr}` : ""}${
                  timerRes ? ` · Kernel Timer ${timerRes.current_ms.toFixed(3)} ms` : ""
                }`
              : undefined
          }
        />
      </div>

      {/* Main Row: 3 Clean Diagnostic & Jump Cards */}
      <div className="grid min-h-0 min-w-0 flex-1 grid-cols-3 gap-3 overflow-hidden">
        {/* Card 1: Gaming & Power */}
        <section className="mafius-card flex min-h-0 min-w-0 flex-col justify-between overflow-hidden p-3">
          <div className="flex min-h-0 flex-col gap-2">
            <div className="flex shrink-0 items-center justify-between gap-2 border-b border-white/[0.06] pb-2">
              <div className="flex min-w-0 items-center gap-2">
                <span className="mafius-icon-well"><Gauge className="h-3.5 w-3.5 text-purple-300" /></span>
                <h2 className="mafius-title truncate">
                  Gaming &amp; Power
                </h2>
              </div>
            </div>

            <div className="flex min-h-0 flex-col divide-y divide-line">
              <StatusRow
                label="Power Plan"
                value={powerPlanDisplay}
                mono={false}
                tone={
                  powerPlanDisplay.toLowerCase().includes("mafius")
                    ? "good"
                    : "neutral"
                }
              />
              <StatusRow
                label="Game Mode"
                value={qs?.game_mode_enabled ? "ON" : "OFF"}
                tone={qs?.game_mode_enabled ? "good" : "warn"}
                uppercase
              />
              <StatusRow
                label="Game Bar DVR"
                value={qs?.game_dvr_off ? "OFF" : "ON"}
                tone={qs?.game_dvr_off ? "good" : "warn"}
                uppercase
              />
              <StatusRow
                label="HAGS"
                value={qs?.hags_enabled ? "ON" : "OFF"}
                tone={qs?.hags_enabled ? "good" : "neutral"}
                uppercase
              />
              <StatusRow
                label="Windowed Opts"
                value={qs?.windowed_opt_enabled ? "ON" : "OFF"}
                tone={qs?.windowed_opt_enabled ? "good" : "neutral"}
                uppercase
              />
              <StatusRow
                label="Win32Priority"
                value={priorityHexDisplay}
                tone={
                  priorityHexDisplay === "0x26" ||
                  priorityHexDisplay === "0x2A"
                    ? "good"
                    : "accent"
                }
              />
              <StatusRow
                label="Memory Integrity"
                value={qs?.memory_integrity_on ? "ON" : "OFF"}
                tone={qs?.memory_integrity_on ? "warn" : "good"}
                uppercase
              />
            </div>
          </div>

          <div className="mt-2.5 flex shrink-0 items-center justify-between gap-2 border-t border-white/[0.06] pt-2.5">
            <button
              type="button"
              onClick={() => onNavigate?.("power")}
              className="mafius-btn mafius-btn-ghost shrink-0"
            >
              <span>Power</span>
              <ArrowRight className="h-3 w-3" />
            </button>
            <button
              type="button"
              onClick={() => onNavigate?.("gaming")}
              className="mafius-btn shrink-0"
            >
              <span>Tune Gaming</span>
              <ArrowRight className="h-3 w-3" />
            </button>
          </div>
        </section>

        {/* Card 2: USB & IRQ Topology */}
        <section className="mafius-card flex min-h-0 min-w-0 flex-col justify-between overflow-hidden p-3">
          <div className="flex min-h-0 flex-col gap-2">
            <div className="flex shrink-0 items-center justify-between gap-2 border-b border-white/[0.06] pb-2">
              <div className="flex min-w-0 items-center gap-2">
                <span className="mafius-icon-well"><Usb className="h-3.5 w-3.5 text-purple-300" /></span>
                <h2 className="mafius-title truncate">
                  USB &amp; IRQ Topology
                </h2>
              </div>
              <span
                className={`inline-flex shrink-0 items-center gap-1 text-[10.5px] font-medium ${
                  qs?.core0_free ?? true ? "text-emerald-300" : "text-amber-300"
                }`}
              >
                {qs?.core0_free ?? true ? (
                  <>
                    <CheckCircle2 className="h-2.5 w-2.5" />
                    Core 0 free
                  </>
                ) : (
                  <>
                    <AlertTriangle className="h-2.5 w-2.5" />
                    Core 0 busy
                  </>
                )}
              </span>
            </div>

            <div className="flex flex-col gap-2">
              {/* Mouse highlight */}
              <div className="flex flex-col gap-0.5 rounded-lg bg-raised px-2.5 py-1.5">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-[10.5px] font-medium text-emerald-300">
                    Mouse
                  </span>
                  <div className="flex items-center gap-1">
                    {qs?.mouse_controller_bus && (
                      <span
                        className={`mr-1 font-mono-tech text-[10px] ${
                          qs.mouse_controller_bus === "CPU DIRECT" ? "text-emerald-300" : "text-zinc-500"
                        }`}
                      >
                        {qs.mouse_controller_bus}
                      </span>
                    )}
                    <span className="font-mono-tech text-[10.5px] font-semibold text-purple-300 tabular-nums">
                      {formatCpuList(qs?.mouse_irq_cpus)}
                    </span>
                  </div>
                </div>
                <div className="truncate text-[12px] font-medium text-zinc-100">
                  {qs?.mouse_device_name ?? "No USB mouse detected"}
                </div>
              </div>

              {/* Keyboard highlight */}
              <div className="flex flex-col gap-0.5 rounded-lg bg-raised px-2.5 py-1.5">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-[10.5px] font-medium text-sky-300">
                    Keyboard
                  </span>
                  <div className="flex items-center gap-1">
                    {qs?.keyboard_controller_bus && (
                      <span
                        className={`mr-1 font-mono-tech text-[10px] ${
                          qs.keyboard_controller_bus === "CPU DIRECT"
                            ? "text-emerald-300"
                            : "text-zinc-500"
                        }`}
                      >
                        {qs.keyboard_controller_bus}
                      </span>
                    )}
                    <span className="font-mono-tech text-[10.5px] font-semibold text-purple-300 tabular-nums">
                      {formatCpuList(qs?.keyboard_irq_cpus)}
                    </span>
                  </div>
                </div>
                <div className="truncate text-[12px] font-medium text-zinc-100">
                  {qs?.keyboard_device_name ?? "No USB keyboard detected"}
                </div>
              </div>

              {/* GPU IRQ pin & summary rows */}
              <div className="flex flex-col divide-y divide-line">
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
                  uppercase
                />
                <StatusRow
                  label="Core 0 Isolation"
                  value={qs?.core0_free ?? true ? "CLEAN" : "CONFLICT"}
                  tone={qs?.core0_free ?? true ? "good" : "warn"}
                  uppercase
                />
                <StatusRow
                  label="MSI Mode"
                  value={msiSummaryValue}
                  mono={false}
                  tone={msiSummaryTone}
                />
              </div>
            </div>
          </div>

          <div className="mt-2.5 flex shrink-0 items-center justify-between border-t border-white/[0.06] pt-2.5">
            <span className="truncate text-[10px] text-zinc-500">
              View live xHCI tree &amp; pins
            </span>
            <button
              type="button"
              onClick={() => onNavigate?.("irq")}
              className="mafius-btn shrink-0"
            >
              <span>Open IRQ Map</span>
              <ArrowRight className="h-3 w-3" />
            </button>
          </div>
        </section>

        {/* Card 3: Network & Anti-Cheat */}
        <section className="mafius-card flex min-h-0 min-w-0 flex-col justify-between overflow-hidden p-3">
          <div className="flex min-h-0 flex-col gap-2">
            <div className="flex shrink-0 items-center justify-between gap-2 border-b border-white/[0.06] pb-2">
              <div className="flex min-w-0 items-center gap-2">
                <span className="mafius-icon-well">
                  {hasVanguard ? (
                    <ShieldAlert className="h-3.5 w-3.5 text-amber-400" />
                  ) : (
                    <Network className="h-3.5 w-3.5 text-purple-300" />
                  )}
                </span>
                <h2 className="mafius-title truncate">
                  Network &amp; Anti-Cheat
                </h2>
              </div>
              <span
                className={`shrink-0 text-[10.5px] font-medium ${
                  primaryNic?.status?.toLowerCase() === "up" ? "text-emerald-300" : "text-zinc-500"
                }`}
              >
                {primaryNic?.status ?? "NIC"}
              </span>
            </div>

            {/* Active Physical NIC */}
            <div className="flex flex-col gap-0.5 rounded-lg bg-raised px-2.5 py-1.5">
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
                <div className="font-mono-tech text-[10px] text-zinc-400 tabular-nums">
                  Driver {primaryNic.driver_version}
                </div>
              )}
            </div>

            {/* Active DNS */}
            <div className="flex min-w-0 items-center justify-between gap-2 rounded-lg bg-raised px-2.5 py-1.5">
              <div className="flex min-w-0 flex-col gap-0.5">
                <span className="text-[10.5px] font-medium text-zinc-400">
                  Active DNS
                </span>
                <span className="truncate font-mono-tech text-[11px] font-medium text-zinc-100 tabular-nums">
                  {dnsPrimaryDisplay}
                </span>
              </div>
              <div className="flex shrink-0 items-center gap-1">
                {dnsDoh ? (
                  <span className="inline-flex h-[18px] items-center rounded-[5px] border border-emerald-500/35 bg-emerald-500/12 px-1.5 font-mono-tech text-[9.5px] font-semibold text-emerald-300">
                    DoH ON
                  </span>
                ) : dnsDhcp ? (
                  <span className="inline-flex h-[18px] items-center rounded-[5px] border border-white/[0.08] bg-white/[0.04] px-1.5 font-mono-tech text-[9.5px] font-medium text-zinc-400">
                    DHCP
                  </span>
                ) : (
                  <span className="inline-flex h-[18px] items-center rounded-[5px] border border-zinc-600/40 bg-white/[0.03] px-1.5 font-mono-tech text-[9.5px] font-medium text-zinc-400">
                    DoH OFF
                  </span>
                )}
              </div>
            </div>

            {/* Consolidated Anti-Cheat detections */}
            <div className="mafius-inner-scroll flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto pr-0.5">
              {groupedAntiCheats.length > 0 ? (
                groupedAntiCheats.map((group) => (
                  <div
                    key={group.id}
                    className="flex min-w-0 flex-col gap-1.5 rounded-lg border border-amber-500/25 bg-amber-500/[0.06] px-2.5 py-2"
                  >
                    <div className="flex min-w-0 items-center justify-between gap-2">
                      <div className="flex min-w-0 items-center gap-1.5">
                        <Lock className="h-3 w-3 shrink-0 text-amber-400" />
                        <Tooltip content={group.note} side="top" className="min-w-0">
                          <span className="truncate text-[11.5px] font-medium text-amber-200">
                            {group.name}
                          </span>
                        </Tooltip>
                      </div>
                      <span
                        className={`shrink-0 font-mono-tech text-[9.5px] font-semibold uppercase ${
                          group.services.some((s) => s.running)
                            ? "text-amber-300"
                            : "text-zinc-400"
                        }`}
                      >
                        {group.services.some((s) => s.running) ? "Active" : "Installed"}
                      </span>
                    </div>
                    <div className="flex flex-wrap items-center gap-1.5">
                      {group.services.map((svc) => (
                        <span
                          key={svc.service_name}
                          className={`inline-flex h-[18px] items-center gap-1 rounded-[5px] border px-1.5 font-mono-tech text-[9.5px] leading-none ${
                            svc.running
                              ? "border-amber-400/40 bg-amber-500/15 text-amber-200"
                              : "border-white/[0.08] bg-black/30 text-zinc-400"
                          }`}
                        >
                          <span
                            className={`h-1.5 w-1.5 rounded-full ${
                              svc.running ? "bg-amber-300" : "bg-zinc-500"
                            }`}
                          />
                          <span>{svc.service_name}</span>
                          <span className="text-[8.5px] uppercase opacity-75">
                            {svc.running ? "RUN" : "IDLE"}
                          </span>
                        </span>
                      ))}
                    </div>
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
              className="mafius-btn shrink-0"
            >
              <span>Tune Network</span>
              <ArrowRight className="h-3 w-3" />
            </button>
          </div>
        </section>
      </div>

      {/* Bottom Safety Architecture Bar */}
      <footer className="mafius-dock min-w-0">
        <div className="flex min-w-0 items-center gap-3 overflow-hidden">
          <div className="flex shrink-0 items-center gap-2">
            <span className="h-1.5 w-1.5 rounded-full bg-emerald-400" />
            <span className="text-[11.5px] font-medium text-zinc-200">
              Snapshot engine ready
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
              <span className="text-[11px] text-zinc-400">
                {profile.scan_notes.length} note
                {profile.scan_notes.length === 1 ? "" : "s"}
              </span>
            </Tooltip>
          )}
          <span
            className={`text-[11px] font-medium ${
              isNative ? "text-zinc-500" : "text-amber-300"
            }`}
          >
            {isNative ? "Tauri native" : "Preview mock"}
          </span>
        </div>
      </footer>
    </div>
  );
}
