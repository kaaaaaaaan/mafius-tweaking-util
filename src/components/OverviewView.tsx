import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  Cpu,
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
} from "lucide-react";
import type { LiveTelemetrySample, NavTab, SystemProfile } from "../types";
import { exportDiagnosticReport, getLiveTelemetry } from "../lib/api";
import { Tooltip } from "./Tooltip";

interface OverviewViewProps {
  profile: SystemProfile | null;
  loading: boolean;
  onNavigate?: (tab: NavTab) => void;
  onNotify?: (tone: "success" | "warning" | "error", message: string) => void;
}

/**
 * Lightweight 380ms ease-out tween updating a DOM span directly via ref (zero React re-renders).
 * Completely stops once the target value is reached or on unmount.
 */
function useSmoothNumberRef(
  target: number | null,
  format: (value: number) => string,
  fallback: string
) {
  const elRef = useRef<HTMLSpanElement | null>(null);
  const currentRef = useRef<number | null>(null);
  const formatRef = useRef(format);
  formatRef.current = format;

  useEffect(() => {
    const node = elRef.current;
    if (!node) return;

    if (target === null || !Number.isFinite(target)) {
      currentRef.current = null;
      node.textContent = fallback;
      return;
    }

    const reducedMotion =
      typeof window !== "undefined" &&
      window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;

    if (reducedMotion || currentRef.current === null) {
      currentRef.current = target;
      node.textContent = formatRef.current(target);
      return;
    }

    const from = currentRef.current;
    if (Math.abs(target - from) < 0.05) {
      currentRef.current = target;
      node.textContent = formatRef.current(target);
      return;
    }

    const durationMs = 380;
    const start = performance.now();
    let rafId = 0;

    const tick = (now: number) => {
      const progress = Math.min(1, (now - start) / durationMs);
      const eased = 1 - Math.pow(1 - progress, 3);
      const next = from + (target - from) * eased;
      currentRef.current = next;
      if (elRef.current) {
        elRef.current.textContent = formatRef.current(next);
      }
      if (progress < 1) {
        rafId = window.requestAnimationFrame(tick);
      } else {
        currentRef.current = target;
        if (elRef.current) {
          elRef.current.textContent = formatRef.current(target);
        }
        rafId = 0;
      }
    };

    rafId = window.requestAnimationFrame(tick);
    return () => {
      if (rafId) {
        window.cancelAnimationFrame(rafId);
      }
    };
  }, [target, fallback]);

  return elRef;
}

function TelemetryRing({
  percent,
  centerText,
  centerIcon: CenterIcon,
}: {
  percent: number | null;
  centerText?: string;
  centerIcon?: React.ComponentType<{ className?: string }>;
}) {
  const gradId = useId();
  const size = 88;
  const strokeWidth = 6.5;
  const center = size / 2;
  const radius = center - strokeWidth - 2;
  const circumference = 2 * Math.PI * radius;
  const clamped =
    percent !== null && Number.isFinite(percent)
      ? Math.max(0, Math.min(100, percent))
      : 0;
  // Keep a tiny luminous cap visible at very low non-null load so active telemetry feels alive.
  const visualPct = percent === null ? 0 : Math.max(clamped, 1.5);
  const offset = circumference * (1 - visualPct / 100);

  return (
    <div className="relative flex h-[88px] w-[88px] shrink-0 items-center justify-center">
      <svg
        width={size}
        height={size}
        viewBox={`0 0 ${size} ${size}`}
        className="overflow-visible"
        aria-hidden="true"
      >
        <defs>
          <linearGradient id={gradId} x1="0%" y1="0%" x2="100%" y2="100%">
            <stop offset="0%" stopColor="#d8b4fe" />
            <stop offset="52%" stopColor="#a855f7" />
            <stop offset="100%" stopColor="#6d28d9" />
          </linearGradient>
        </defs>
        {/* Track */}
        <circle
          cx={center}
          cy={center}
          r={radius}
          fill="none"
          stroke="rgba(255, 255, 255, 0.065)"
          strokeWidth={strokeWidth}
        />
        {/* Animated arc */}
        <circle
          cx={center}
          cy={center}
          r={radius}
          fill="none"
          stroke={`url(#${gradId})`}
          strokeWidth={strokeWidth}
          strokeLinecap="round"
          strokeDasharray={circumference}
          strokeDashoffset={offset}
          transform={`rotate(-90 ${center} ${center})`}
          className="mafius-ring-arc"
          style={{
            filter:
              percent !== null
                ? "drop-shadow(0 0 6px rgba(168, 85, 247, 0.48))"
                : "none",
          }}
        />
      </svg>
      <div className="pointer-events-none absolute inset-0 flex items-center justify-center">
        {centerText ? (
          <span className="font-mono-tech text-[12px] font-semibold tracking-tight text-zinc-200 tabular-nums">
            {centerText}
          </span>
        ) : CenterIcon ? (
          <CenterIcon className="h-4 w-4 text-purple-300/75" />
        ) : null}
      </div>
    </div>
  );
}

function TelemetryHeroCard({
  icon: Icon,
  label,
  badges,
  primaryNode,
  subtitle,
  subtitleTooltip,
  percent,
  ringCenterText,
  ringCenterIcon,
}: {
  icon: React.ComponentType<{ className?: string }>;
  label: string;
  badges?: React.ReactNode;
  primaryNode: React.ReactNode;
  subtitle: string;
  subtitleTooltip?: string;
  percent: number | null;
  ringCenterText?: string;
  ringCenterIcon?: React.ComponentType<{ className?: string }>;
}) {
  const loadFactor =
    percent !== null && Number.isFinite(percent)
      ? Math.max(0, Math.min(100, percent)) / 100
      : 0;
  const glowOpacity = 0.16 + loadFactor * 0.34;

  const subtitleEl = (
    <div className="truncate font-mono-tech text-[10.5px] leading-tight text-zinc-400 tabular-nums">
      {subtitle}
    </div>
  );

  return (
    <div className="mafius-telemetry-card flex h-[162px] w-full min-w-0 items-center justify-between gap-3 px-4 py-3.5">
      {/* Subtle radial violet bottom ambient glow scaling gently with load */}
      <div
        aria-hidden="true"
        className="mafius-telemetry-glow pointer-events-none absolute inset-x-0 bottom-0 h-20"
        style={{
          opacity: glowOpacity,
          background:
            "radial-gradient(ellipse 80% 95% at 50% 108%, rgba(139, 92, 246, 0.52), rgba(109, 40, 217, 0.16) 54%, transparent 82%)",
        }}
      />

      {/* Left Column: Label + Live Metric + Hardware Subtitle */}
      <div className="relative z-10 flex h-full min-w-0 flex-1 flex-col justify-between">
        <div className="flex min-w-0 items-center gap-1.5">
          <span className="mafius-icon-well">
            <Icon className="h-3.5 w-3.5 shrink-0 text-purple-300" />
          </span>
          <span className="shrink-0 text-[12px] font-medium tracking-[-0.005em] text-zinc-300">
            {label}
          </span>
          {badges && (
            <div className="ml-0.5 flex min-w-0 items-center gap-1">
              {badges}
            </div>
          )}
        </div>

        <div className="my-auto flex min-w-0 items-baseline gap-1.5">
          {primaryNode}
        </div>

        {subtitleTooltip ? (
          <Tooltip side="bottom" className="min-w-0 w-full" content={subtitleTooltip}>
            {subtitleEl}
          </Tooltip>
        ) : (
          subtitleEl
        )}
      </div>

      {/* Right Column: 88px Animated Ring Gauge */}
      <div className="relative z-10 shrink-0">
        <TelemetryRing
          percent={percent}
          centerText={ringCenterText}
          centerIcon={ringCenterIcon}
        />
      </div>
    </div>
  );
}

function SystemStripCell({
  icon: Icon,
  label,
  value,
  badge,
  tooltip,
}: {
  icon: React.ComponentType<{ className?: string }>;
  label: string;
  value: string;
  badge?: React.ReactNode;
  tooltip?: string;
}) {
  const valueNode = (
    <div className="truncate font-mono-tech text-[11px] font-medium text-zinc-200 tabular-nums">
      {value}
    </div>
  );

  return (
    <div className="mafius-card flex h-[56px] w-full min-w-0 flex-col justify-center gap-1 px-3 py-2">
      <div className="flex min-w-0 items-center justify-between gap-1.5">
        <span className="flex min-w-0 items-center gap-1.5 text-[10.5px] font-medium text-zinc-500">
          <Icon className="h-3 w-3 shrink-0 text-purple-300/90" />
          <span className="truncate">{label}</span>
        </span>
        {badge && <div className="shrink-0">{badge}</div>}
      </div>
      {tooltip ? (
        <Tooltip side="bottom" className="min-w-0 w-full" content={tooltip}>
          {valueNode}
        </Tooltip>
      ) : (
        valueNode
      )}
    </div>
  );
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
    <div className="flex h-[32px] min-w-0 shrink-0 items-center justify-between gap-2">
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

function formatPriorityHex(hex: string | null | undefined): string {
  if (!hex) return "0x02";
  const cleaned = hex.trim().replace(/^0[xX]/, "");
  if (!/^[0-9a-fA-F]+$/.test(cleaned)) return hex.trim();
  return `0x${cleaned.toUpperCase().padStart(2, "0")}`;
}

function normalizeDisplayName(raw: string | null | undefined): string {
  if (!raw) return "";
  return raw.replace(/\s+/g, " ").trim();
}

function cleanCpuShortName(name: string): string {
  return name
    .replace(/\(R\)/gi, "")
    .replace(/\(TM\)/gi, "")
    .replace(/\s+\d+-Core Processor/i, "")
    .replace(/\s+Processor$/i, "")
    .trim();
}

function shortenMonitorModel(name: string): string {
  return name
    .replace(/^(ASUS|ROG|MSI|LG|Dell|Samsung|BenQ|ZOWIE|Acer|AOC|Gigabyte)\s+/i, "")
    .trim() || name;
}

let lastKnownTelemetry: LiveTelemetrySample | null = null;

export function OverviewView({
  profile,
  loading,
  onNavigate,
  onNotify,
}: OverviewViewProps) {
  const [exportingDiag, setExportingDiag] = useState(false);
  const [telemetry, setTelemetry] = useState<LiveTelemetrySample | null>(
    () => lastKnownTelemetry
  );

  // Poll get_live_telemetry() every 1000 ms ONLY while Overview is mounted, visible, and focused.
  useEffect(() => {
    let intervalId: number | null = null;
    let inFlight = false;
    let disposed = false;

    const sampleOnce = async () => {
      if (disposed || inFlight) return;
      inFlight = true;
      try {
        const next = await getLiveTelemetry();
        lastKnownTelemetry = next;
        if (!disposed) {
          setTelemetry(next);
        }
      } catch {
        // Keep last sample on transient telemetry error
      } finally {
        inFlight = false;
      }
    };

    const stopPolling = () => {
      if (intervalId !== null) {
        window.clearInterval(intervalId);
        intervalId = null;
      }
    };

    const startPolling = () => {
      if (disposed) return;
      const active =
        document.visibilityState === "visible" &&
        (typeof document.hasFocus !== "function" || document.hasFocus());
      if (!active) {
        stopPolling();
        return;
      }
      if (intervalId === null) {
        void sampleOnce();
        intervalId = window.setInterval(() => {
          void sampleOnce();
        }, 1000);
      }
    };

    const handleVisibilityOrFocus = () => {
      startPolling();
    };

    const handleBlur = () => {
      stopPolling();
    };

    startPolling();
    document.addEventListener("visibilitychange", handleVisibilityOrFocus);
    window.addEventListener("focus", handleVisibilityOrFocus);
    window.addEventListener("blur", handleBlur);

    return () => {
      disposed = true;
      stopPolling();
      document.removeEventListener("visibilitychange", handleVisibilityOrFocus);
      window.removeEventListener("focus", handleVisibilityOrFocus);
      window.removeEventListener("blur", handleBlur);
    };
  }, []);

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

  // Smooth zero-rerender DOM number refs
  const cpuPctValue = telemetry ? telemetry.cpu_usage_pct : null;
  const gpuPctValue = telemetry?.gpu_usage_pct ?? null;
  const ramUsedValue = telemetry ? telemetry.ram_used_gb : null;
  const ramPctValue = telemetry ? telemetry.ram_usage_pct : null;

  const cpuValueRef = useSmoothNumberRef(
    cpuPctValue,
    (v) => `${Math.round(v)}%`,
    "—"
  );
  const gpuValueRef = useSmoothNumberRef(
    gpuPctValue,
    (v) => `${Math.round(v)}%`,
    "—"
  );
  const ramUsedRef = useSmoothNumberRef(
    ramUsedValue,
    (v) => `${v.toFixed(1)} GB`,
    "—"
  );

  const primaryGpu = profile?.gpus[0] ?? null;
  const sortedDisplays = useMemo(
    () =>
      profile
        ? [...profile.displays].sort((a, b) => b.refresh_hz - a.refresh_hz)
        : [],
    [profile]
  );
  const primaryNic =
    profile?.active_nics.find((n) => n.status?.toLowerCase() === "up") ??
    profile?.active_nics[0] ??
    null;

  const qs = profile?.quick_status;
  const mem = profile?.memory;
  const mobo = profile?.motherboard;
  const timerRes = profile?.timer_resolution ?? null;

  // CPU subtitle: "AMD Ryzen 7 9800X3D · 8C/16T"
  const cpuSubtitle = profile
    ? `${cleanCpuShortName(profile.cpu.name)} · ${profile.cpu.physical_cores}C/${profile.cpu.logical_threads}T`
    : loading
    ? "Scanning processor..."
    : "Processor unavailable";

  // GPU subtitle & compact badges (PCIe x16 + live temp when NVML provides it)
  const gpuSubtitle =
    primaryGpu?.name ?? (loading ? "Scanning GPU..." : "GPU unavailable");

  const gpuBadges = (() => {
    const items: React.ReactNode[] = [];
    if (primaryGpu?.pcie_current_width) {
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
      items.push(
        primaryGpu.pcie_width_warning ? (
          <Tooltip
            key="pcie"
            side="bottom"
            content={`PCIe link width degraded: running at ×${curW} instead of ×${maxW}${genDetail}. Check GPU slot seating or motherboard M.2 lane sharing.`}
          >
            <span className="inline-flex h-[18px] items-center gap-1 rounded-[5px] border border-amber-500/40 bg-amber-500/15 px-1.5 font-mono-tech text-[9.5px] font-semibold text-amber-300 tabular-nums">
              <AlertTriangle className="h-2.5 w-2.5 shrink-0" />
              PCIe ×{curW}/×{maxW}
            </span>
          </Tooltip>
        ) : (
          <Tooltip
            key="pcie"
            side="bottom"
            content={`PCIe Link: ×${curW} / ×${maxW}${genDetail}`}
          >
            <span className="inline-flex h-[18px] items-center rounded-[5px] border border-white/[0.08] bg-white/[0.04] px-1.5 font-mono-tech text-[9.5px] font-medium text-zinc-300 tabular-nums">
              PCIe ×{curW}
            </span>
          </Tooltip>
        )
      );
    }

    if (telemetry?.gpu_temp_c !== null && telemetry?.gpu_temp_c !== undefined) {
      const tempC = telemetry.gpu_temp_c;
      const tempTone =
        tempC >= 82
          ? "border-amber-500/35 bg-amber-500/12 text-amber-300"
          : "border-purple-400/25 bg-purple-500/10 text-purple-200";
      items.push(
        <Tooltip
          key="temp"
          side="bottom"
          content={`Live GPU core temperature via NVML (${tempC}°C)`}
        >
          <span
            className={`inline-flex h-[18px] items-center rounded-[5px] border px-1.5 font-mono-tech text-[9.5px] font-medium tabular-nums ${tempTone}`}
          >
            {tempC}°C
          </span>
        </Tooltip>
      );
    }
    return items.length > 0 ? <>{items}</> : undefined;
  })();

  // Memory readout & subtitle: "DDR5-6000 · 2 × 16 GB"
  const ramTotalDisplay =
    telemetry && telemetry.ram_total_gb > 0
      ? Math.round(telemetry.ram_total_gb)
      : mem && mem.total_gb > 0
      ? mem.total_gb
      : null;

  const memSubtitle = (() => {
    if (!mem || mem.total_gb === 0) {
      return loading ? "Scanning memory..." : "Memory specs unavailable";
    }
    const spec = `${mem.memory_type ?? "RAM"}${mem.speed_mts ? `-${mem.speed_mts}` : ""}`;
    const sticks =
      mem.stick_count > 0 && mem.stick_size_gb
        ? `${mem.stick_count} × ${mem.stick_size_gb} GB`
        : `${mem.total_gb} GB`;
    return `${spec} · ${sticks}`;
  })();

  const memXmpBadge = mem?.xmp_warning ? (
    <Tooltip
      side="bottom"
      content={`Memory is running at base JEDEC speed (${mem.speed_mts} MT/s ${mem.memory_type}). Enter BIOS/UEFI to verify EXPO / XMP / DOCP is enabled for full bandwidth and stronger 1% lows.`}
    >
      <span className="inline-flex h-[18px] items-center gap-1 rounded-[5px] border border-amber-500/40 bg-amber-500/15 px-1.5 font-mono-tech text-[9.5px] font-semibold text-amber-300">
        <AlertTriangle className="h-2.5 w-2.5 shrink-0" />
        JEDEC
      </span>
    </Tooltip>
  ) : undefined;

  // Row 2: Compact 3-column System Strip strings
  const boardStripValue = mobo
    ? [mobo.product ?? "Motherboard", mobo.bios_version ? `BIOS ${mobo.bios_version}` : null]
        .filter(Boolean)
        .join(" · ")
    : loading
    ? "Scanning..."
    : "Unavailable";

  const displaysStripValue =
    sortedDisplays.length > 0
      ? sortedDisplays
          .map((d) => `${shortenMonitorModel(d.name)} ${d.refresh_hz} Hz`)
          .join(" + ")
      : loading
      ? "Scanning..."
      : "Unknown";

  const displaysTooltip =
    sortedDisplays.length > 0
      ? sortedDisplays
          .map(
            (d) =>
              `${d.name}: ${d.width}×${d.height} @ ${d.refresh_hz} Hz${
                d.max_refresh_hz && d.max_refresh_hz > d.refresh_hz
                  ? ` (Max ${d.max_refresh_hz} Hz)`
                  : ""
              }${d.primary ? " · Primary" : ""}`
          )
          .join(" | ")
      : undefined;

  const hasRefreshTrap = sortedDisplays.some((d) => d.refresh_trap);

  const windowsStripValue = profile
    ? `${profile.windows.product_name.replace("Windows 11 ", "Win 11 ")} ${
        profile.windows.display_version
      }${timerRes ? ` · Timer ${timerRes.current_ms.toFixed(2)} ms` : ""}`
    : loading
    ? "Scanning..."
    : "Windows";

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

  const groupedAntiCheats = useMemo(() => {
    if (!profile?.anti_cheats.length) return [];
    const map = new Map<
      string,
      {
        id: string;
        name: string;
        note: string;
        services: { service_name: string; running: boolean }[];
      }
    >();
    for (const ac of profile.anti_cheats) {
      const existing = map.get(ac.id);
      if (existing) {
        if (!existing.services.some((s) => s.service_name === ac.service_name)) {
          existing.services.push({
            service_name: ac.service_name,
            running: ac.running,
          });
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
  }, [profile]);

  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col gap-2.5 overflow-hidden">
      {/* Header strip */}
      <div className="mafius-header flex shrink-0 min-w-0 items-center justify-between gap-3 pb-2">
        <div className="min-w-0">
          <h1 className="truncate text-[15px] font-semibold tracking-[-0.011em] text-zinc-100">
            Hardware Profile &amp; Readiness Overview
          </h1>
          <p className="mafius-desc mt-0.5 truncate">
            Live pure user-mode telemetry, hardware specs, gaming/power readiness, and anti-cheat guardrails.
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

      {/* Row 1: 3 Large Live Telemetry + Hardware Hero Cards (~156px tall) */}
      <div className="grid w-full shrink-0 grid-cols-3 gap-3">
        <TelemetryHeroCard
          icon={Cpu}
          label="CPU"
          primaryNode={
            <span
              ref={cpuValueRef}
              className="text-[32px] font-semibold leading-none tracking-[-0.03em] text-white tabular-nums"
            >
              —
            </span>
          }
          subtitle={cpuSubtitle}
          subtitleTooltip={
            profile
              ? `${profile.cpu.name} — ${profile.cpu.topology_label}`
              : undefined
          }
          percent={cpuPctValue}
          ringCenterIcon={Cpu}
        />

        <TelemetryHeroCard
          icon={Monitor}
          label="GPU"
          badges={gpuBadges}
          primaryNode={
            <span
              ref={gpuValueRef}
              className="text-[32px] font-semibold leading-none tracking-[-0.03em] text-white tabular-nums"
            >
              —
            </span>
          }
          subtitle={gpuSubtitle}
          subtitleTooltip={
            primaryGpu
              ? `${primaryGpu.name} (WDDM ${primaryGpu.driver_version})${
                  telemetry ? ` · Telemetry: ${telemetry.gpu_source.toUpperCase()}` : ""
                }`
              : undefined
          }
          percent={gpuPctValue}
          ringCenterIcon={Monitor}
        />

        <TelemetryHeroCard
          icon={MemoryStick}
          label="Memory"
          badges={memXmpBadge}
          primaryNode={
            <div className="flex min-w-0 items-baseline gap-1.5">
              <span
                ref={ramUsedRef}
                className="text-[28px] font-semibold leading-none tracking-[-0.03em] text-white tabular-nums"
              >
                —
              </span>
              {ramTotalDisplay !== null && (
                <span className="shrink-0 font-mono-tech text-[12px] font-medium text-zinc-500 tabular-nums">
                  / {ramTotalDisplay} GB
                </span>
              )}
            </div>
          }
          subtitle={memSubtitle}
          subtitleTooltip={
            mem
              ? `SMBIOS Type 17: ${mem.total_gb} GB${
                  mem.memory_type ? ` ${mem.memory_type}` : ""
                }${mem.speed_mts ? ` @ ${mem.speed_mts} MT/s` : ""}${
                  mem.part_number ? ` · ${mem.part_number}` : ""
                }`
              : undefined
          }
          percent={ramPctValue}
          ringCenterText={
            ramPctValue !== null ? `${Math.round(ramPctValue)}%` : undefined
          }
          ringCenterIcon={ramPctValue === null ? MemoryStick : undefined}
        />
      </div>

      {/* Row 2: Compact 3-Column System Strip (~54px tall) */}
      <div className="grid w-full shrink-0 grid-cols-3 gap-3">
        <SystemStripCell
          icon={HardDrive}
          label="Motherboard"
          value={boardStripValue}
          tooltip={
            mobo
              ? [
                  mobo.manufacturer,
                  mobo.product,
                  mobo.bios_version && `BIOS ${mobo.bios_version}`,
                  mobo.bios_date,
                ]
                  .filter(Boolean)
                  .join(" · ")
              : undefined
          }
        />
        <SystemStripCell
          icon={MonitorPlay}
          label="Displays"
          value={displaysStripValue}
          badge={
            hasRefreshTrap ? (
              <Tooltip
                side="bottom"
                content="60 Hz Display Trap detected: a high-refresh monitor (>=120 Hz) is currently set to <=60 Hz. Open Windows Display Settings → Advanced Display to raise its refresh rate."
              >
                <span className="inline-flex h-[16px] items-center gap-1 rounded border border-amber-500/40 bg-amber-500/15 px-1 font-mono-tech text-[9px] font-semibold text-amber-300">
                  <AlertTriangle className="h-2.5 w-2.5 shrink-0" />
                  60 Hz TRAP
                </span>
              </Tooltip>
            ) : undefined
          }
          tooltip={displaysTooltip}
        />
        <SystemStripCell
          icon={ShieldCheck}
          label="Windows"
          value={windowsStripValue}
          tooltip={
            profile
              ? `${profile.windows.product_name} ${profile.windows.display_version} Build ${
                  profile.windows.build_number
                }${profile.windows.ubr !== null ? `.${profile.windows.ubr}` : ""}${
                  timerRes
                    ? ` · Kernel Timer ${timerRes.current_ms.toFixed(
                        3
                      )} ms (Finest ${timerRes.finest_ms.toFixed(
                        3
                      )} ms / Coarsest ${timerRes.coarsest_ms.toFixed(3)} ms)`
                    : ""
                }`
              : undefined
          }
        />
      </div>

      {/* Row 3: Tightened 3 Diagnostic & Jump Cards */}
      <div className="grid min-h-0 min-w-0 flex-1 grid-cols-3 gap-3 overflow-hidden">
        {/* Card 1: Gaming & Power */}
        <section className="mafius-card flex min-h-0 min-w-0 flex-col justify-between overflow-hidden px-3.5 py-3">
          <div className="flex min-h-0 flex-col gap-1.5">
            <div className="flex shrink-0 items-center justify-between gap-2 border-b border-white/[0.06] pb-1.5">
              <div className="flex min-w-0 items-center gap-2">
                <span className="mafius-icon-well">
                  <Gauge className="h-3.5 w-3.5 text-purple-300" />
                </span>
                <h2 className="mafius-title truncate">Gaming &amp; Power</h2>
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
                  priorityHexDisplay === "0x26" || priorityHexDisplay === "0x2A"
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

          <div className="mt-2 flex shrink-0 items-center justify-between gap-2 border-t border-white/[0.06] pt-2">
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
        <section className="mafius-card flex min-h-0 min-w-0 flex-col justify-between overflow-hidden px-3.5 py-3">
          <div className="flex min-h-0 flex-col gap-1.5">
            <div className="flex shrink-0 items-center justify-between gap-2 border-b border-white/[0.06] pb-1.5">
              <div className="flex min-w-0 items-center gap-2">
                <span className="mafius-icon-well">
                  <Usb className="h-3.5 w-3.5 text-purple-300" />
                </span>
                <h2 className="mafius-title truncate">USB &amp; IRQ Topology</h2>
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
              <div className="flex flex-col gap-0.5 rounded-lg bg-raised px-2.5 py-2">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-[10.5px] font-medium text-emerald-300">
                    Mouse
                  </span>
                  <div className="flex items-center gap-1.5">
                    {qs?.mouse_controller_bus && (
                      <span
                        className={`font-mono-tech text-[9.5px] ${
                          qs.mouse_controller_bus === "CPU DIRECT"
                            ? "text-emerald-300"
                            : "text-zinc-500"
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
                <div className="truncate text-[11.5px] font-medium text-zinc-100">
                  {qs?.mouse_device_name ?? "No USB mouse detected"}
                </div>
              </div>

              {/* Keyboard highlight */}
              <div className="flex flex-col gap-0.5 rounded-lg bg-raised px-2.5 py-2">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-[10.5px] font-medium text-sky-300">
                    Keyboard
                  </span>
                  <div className="flex items-center gap-1.5">
                    {qs?.keyboard_controller_bus && (
                      <span
                        className={`font-mono-tech text-[9.5px] ${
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
                <div className="truncate text-[11.5px] font-medium text-zinc-100">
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

          <div className="mt-2 flex shrink-0 items-center justify-between border-t border-white/[0.06] pt-2">
            <span className="truncate text-[10px] text-zinc-500">
              xHCI tree &amp; pins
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
        <section className="mafius-card flex min-h-0 min-w-0 flex-col justify-between overflow-hidden px-3.5 py-3">
          <div className="flex min-h-0 flex-col gap-2">
            <div className="flex shrink-0 items-center justify-between gap-2 border-b border-white/[0.06] pb-1.5">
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
                  primaryNic?.status?.toLowerCase() === "up"
                    ? "text-emerald-300"
                    : "text-zinc-500"
                }`}
              >
                {primaryNic?.status ?? "NIC"}
              </span>
            </div>

            {/* Active Physical NIC (driver version omitted here — shown in Drivers & Firmware) */}
            <div className="flex items-center justify-between gap-2 rounded-lg bg-raised px-2.5 py-2">
              <Tooltip
                side="bottom"
                className="min-w-0 flex-1"
                content={
                  primaryNic
                    ? `${primaryNic.interface_description ?? primaryNic.name}${
                        primaryNic.link_speed ? ` · ${primaryNic.link_speed}` : ""
                      }`
                    : "No active physical network adapter detected"
                }
              >
                <span className="block truncate text-[11.5px] font-semibold text-zinc-100">
                  {primaryNic?.interface_description ??
                    primaryNic?.name ??
                    "No active physical NIC"}
                </span>
              </Tooltip>
              {primaryNic?.link_speed && (
                <span className="shrink-0 font-mono-tech text-[10px] font-semibold text-purple-300 tabular-nums">
                  {primaryNic.link_speed}
                </span>
              )}
            </div>

            {/* Active DNS */}
            <div className="flex min-w-0 items-center justify-between gap-2 rounded-lg bg-raised px-2.5 py-2">
              <div className="flex min-w-0 flex-col gap-0.5">
                <span className="text-[10px] font-medium text-zinc-400">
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

            {/* Compact single-line Anti-Cheat guardrails */}
            <div className="flex min-h-0 flex-col gap-1.5 pt-0.5">
              <span className="text-[10px] font-medium uppercase tracking-wider text-zinc-500">
                Anti-Cheat Guardrails
              </span>
              {groupedAntiCheats.length > 0 ? (
                <div className="flex flex-col gap-1">
                  {groupedAntiCheats.map((group) => {
                    const anyRunning = group.services.some((s) => s.running);
                    const svcSummary = group.services
                      .map((s) => `${s.service_name} (${s.running ? "RUN" : "IDLE"})`)
                      .join(", ");
                    return (
                      <Tooltip
                        key={group.id}
                        side="top"
                        className="w-full min-w-0"
                        content={`${group.name} [${svcSummary}] — ${group.note}`}
                      >
                        <div className="flex h-[28px] w-full min-w-0 items-center justify-between gap-2 rounded-md border border-amber-500/25 bg-amber-500/[0.06] px-2">
                          <div className="flex min-w-0 items-center gap-1.5">
                            <Lock className="h-3 w-3 shrink-0 text-amber-400" />
                            <span className="truncate text-[11px] font-medium text-amber-200">
                              {group.name}
                            </span>
                          </div>
                          <div className="flex shrink-0 items-center gap-1">
                            {group.services.slice(0, 2).map((svc) => (
                              <span
                                key={svc.service_name}
                                className={`inline-flex h-[17px] items-center gap-1 rounded px-1 font-mono-tech text-[9px] leading-none ${
                                  svc.running
                                    ? "bg-amber-500/20 text-amber-200"
                                    : "bg-black/35 text-zinc-400"
                                }`}
                              >
                                <span
                                  className={`h-1 w-1 rounded-full ${
                                    svc.running ? "bg-amber-300" : "bg-zinc-500"
                                  }`}
                                />
                                {svc.service_name}
                              </span>
                            ))}
                            <span
                              className={`ml-0.5 font-mono-tech text-[9px] font-semibold uppercase ${
                                anyRunning ? "text-amber-300" : "text-zinc-400"
                              }`}
                            >
                              {anyRunning ? "ON" : "IDLE"}
                            </span>
                          </div>
                        </div>
                      </Tooltip>
                    );
                  })}
                </div>
              ) : (
                <div className="flex h-[28px] items-center gap-1.5 rounded-md border border-emerald-500/25 bg-emerald-500/[0.05] px-2 text-[11px] text-emerald-300">
                  <CheckCircle2 className="h-3 w-3 shrink-0" />
                  <span className="truncate">
                    No kernel anti-cheat services detected
                  </span>
                </div>
              )}
            </div>
          </div>

          <div className="mt-2 flex shrink-0 items-center justify-between border-t border-white/[0.06] pt-2">
            <span className="truncate text-[10px] text-zinc-500">
              PHY tuning &amp; DNS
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
    </div>
  );
}
