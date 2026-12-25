import { Badge, StatusCheck, Button, Card, formatStatus } from "./ui";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Check,
  CircuitBoard,
  Cpu,
  ExternalLink,
  HardDrive,
  Info,
  Keyboard,
  Loader2,
  Monitor,
  Mouse,
  Network,
  RefreshCw,
  Volume2,
} from "lucide-react";
import type {
  DriverRow,
  DriversFirmwareState,
  HealthStatus,
  PeripheralRow,
} from "../types";
import {
  getCachedDriversFirmwareState,
  getDriversFirmwareState,
  openExternalUrl,
} from "../lib/api";
import { Tooltip } from "./Tooltip";

interface DriversFirmwareViewProps {
  isNative: boolean;
  cachedState?: DriversFirmwareState | null;
  onStateChange?: (state: DriversFirmwareState) => void;
  onNotify: (tone: "success" | "warning" | "error", message: string) => void;
}

function HealthBadge({ status, label }: { status: HealthStatus; label?: string }) {
  if (status === "ok" && !label) return <StatusCheck tooltip="Healthy / up to date" />;
  const tone = status === "ok" ? "ok" : status === "outdated" ? "danger" :
    status === "warning" || status === "aging" ? "warn" : "neutral";
  const statusLabel = status === "not_applicable" ? "N/A"
    : status.charAt(0).toUpperCase() + status.slice(1);
  return <Badge tone={tone}>{label ? formatStatus(label) : statusLabel}</Badge>;
}


function formatAge(days: number | null): string {
  if (days === null) return "—";
  if (days < 0) return "0d";
  if (days >= 730) {
    const yrs = (days / 365).toFixed(1);
    return `${days}d (${yrs}y)`;
  }
  return `${days}d`;
}

function formatScanTime(iso: string): string {
  const dt = new Date(iso);
  if (Number.isNaN(dt.getTime())) return "";
  return dt.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

function DriverRowItem({ row }: { row: DriverRow }) {
  return (
    <div className="flex min-w-0 items-center justify-between gap-4 rounded-md border border-white/[0.05] bg-raised py-1.5 pl-2.5 pr-4">
      <div className="min-w-0 flex-1">
        <div className="flex min-w-0 items-center gap-1.5">
          <span className="truncate text-[11.5px] font-medium text-zinc-200">
            {row.name}
          </span>
          <Tooltip side="top" content={row.note}>
            <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
          </Tooltip>
        </div>
        <div className="mt-0.5 flex min-w-0 items-center gap-1.5 font-sans text-[10px] text-zinc-500 tabular-nums">
          {row.provider && <span className="truncate text-zinc-400">{row.provider}</span>}
          {row.provider && row.version && <span className="text-zinc-600">·</span>}
          {row.version && <span className="shrink-0">{row.version}</span>}
          {row.date && (
            <>
              <span className="text-zinc-600">·</span>
              <span className="shrink-0">{row.date}</span>
            </>
          )}
          {row.age_days !== null && (
            <span className="shrink-0 text-zinc-500">({row.age_days}d)</span>
          )}
        </div>
      </div>
      <span className="flex w-[42px] shrink-0 justify-center">
        <HealthBadge status={row.status} />
      </span>
    </div>
  );
}

function PeripheralItem({
  item,
  openingUrl,
  onOpenUrl,
}: {
  item: PeripheralRow;
  openingUrl: string | null;
  onOpenUrl: (url: string, label: string) => void;
}) {
  const Icon = item.kind === "keyboard" ? Keyboard : Mouse;
  const brand = item.brand;
  const isOpening = brand !== null && openingUrl === brand.url;

  return (
    <div className="flex min-w-0 items-center justify-between gap-2 rounded-md border border-white/[0.05] bg-raised px-2.5 py-2">
      <div className="flex min-w-0 flex-1 items-start gap-2">
        <span className="mafius-icon-well">
          <Icon className="h-3.5 w-3.5" />
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex min-w-0 items-center gap-1.5">
            <Tooltip side="top" content={item.name} className="min-w-0">
              <span className="truncate text-[11.5px] font-medium text-zinc-100">
                {item.name}
              </span>
            </Tooltip>
          </div>
          <div className="mt-1 flex flex-wrap items-center gap-1 text-[10px] text-zinc-500">
            <Tooltip side="top" content={item.bcd_note}>
              <Badge
                tone={item.bcd_meaningful ? "accent" : "neutral"}
              >
                {item.bcd_display
                  ? item.bcd_meaningful
                    ? `FW ${item.bcd_display}`
                    : `FW ${item.bcd_display} (Placeholder)`
                  : "FW N/A"}
              </Badge>
            </Tooltip>
            {item.vid_pid && <>· <span className="font-mono text-zinc-400">{item.vid_pid}</span></>}
            {brand && <span>· {brand.tool_kind}</span>}
          </div>
        </div>
      </div>

      {brand && (
        <Tooltip
          side="left"
          content={
            <div className="flex flex-col gap-0.5">
              <span className="font-semibold text-violet-200">
                {brand.brand} · {brand.tool}
              </span>
              <span className="text-zinc-300">{brand.note}</span>
              <span className="font-sans tabular-nums text-[10px] text-zinc-500">
                {brand.url}
              </span>
            </div>
          }
        >
          <Button
            disabled={isOpening}
            onClick={() => onOpenUrl(brand.url, brand.tool)}
            className="!h-7 shrink-0 !gap-1 !px-2 !text-[10.5px]"
          >
            {isOpening ? (
              <Loader2 className="h-3 w-3 animate-spin" />
            ) : (
              <ExternalLink className="h-3 w-3 text-violet-300" />
            )}
            <span className="max-w-[96px] truncate">{brand.tool}</span>
          </Button>
        </Tooltip>
      )}
    </div>
  );
}

export function DriversFirmwareView({
  isNative,
  cachedState = null,
  onStateChange,
  onNotify,
}: DriversFirmwareViewProps) {
  const initialCached = useMemo(
    () => cachedState ?? getCachedDriversFirmwareState(),
    [cachedState]
  );
  const [state, setState] = useState<DriversFirmwareState | null>(
    () => initialCached
  );
  const [loading, setLoading] = useState(() => !initialCached);
  const [openingUrl, setOpeningUrl] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const reqSeqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const loadState = useCallback(
    async (forceRefresh = false) => {
      const seq = ++reqSeqRef.current;
      setLoading(true);
      try {
        const result = await getDriversFirmwareState(forceRefresh);
        onStateChange?.(result);
        if (!mountedRef.current || seq !== reqSeqRef.current) return;
        setState(result);
      } catch (err) {
        if (!mountedRef.current || seq !== reqSeqRef.current) return;
        onNotify(
          "error",
          err instanceof Error
            ? err.message
            : "Failed to scan drivers and firmware state."
        );
      } finally {
        if (mountedRef.current && seq === reqSeqRef.current) {
          setLoading(false);
        }
      }
    },
    [onNotify, onStateChange]
  );

  useEffect(() => {
    if (!initialCached) {
      void loadState(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const handleOpenUrl = useCallback(
    async (url: string, label: string) => {
      setOpeningUrl(url);
      try {
        await openExternalUrl(url);
        if (isNative) {
          onNotify("success", `Opened ${label} in your default browser.`);
        } else {
          onNotify("warning", `Preview mode: would open ${label} (${url}).`);
        }
      } catch (err) {
        onNotify(
          "error",
          err instanceof Error
            ? err.message
            : `Could not open ${label}.`
        );
      } finally {
        setOpeningUrl(null);
      }
    },
    [isNative, onNotify]
  );

  if (loading && !state) {
    return (
      <div className="flex h-full min-h-0 min-w-0 w-full items-center justify-center gap-2 text-[12px] text-zinc-400">
        <Loader2 className="h-4 w-4 animate-spin text-violet-400" />
        Auditing GPU, chipset, BIOS/microcode, NIC, audio, peripherals, and Driver Store...
      </div>
    );
  }

  const vendorLabel =
    state?.gpu.vendor === "nvidia"
      ? "NVIDIA"
      : state?.gpu.vendor === "amd"
      ? "AMD"
      : state?.gpu.vendor === "intel"
      ? "Intel"
      : "Unknown";

  const storeBytesPct = state
    ? Math.min(100, Math.round((state.driver_store.total_mb / 6144) * 100))
    : 0;

  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col gap-2.5 overflow-hidden">
      {/* Header strip */}
      <div className="mafius-header flex shrink-0 min-w-0 items-center justify-between gap-3">
        <div className="min-w-0">
          <h1 className="truncate">
            Drivers &amp; Firmware
          </h1>
          <p className="mafius-desc mt-0.5">
            Read-only critical-stack health audit across GPU, chipset/X3D, BIOS, NIC/audio, peripherals, and Driver Store bloat.
          </p>
        </div>

        <div className="flex shrink-0 items-center gap-2">
          {state && (
            <>
              <Tooltip
                side="bottom"
                content="Tallies Aging, Warning, and Outdated entries across GPU, chipset/X3D, BIOS, NIC, audio, and Driver Store."
              >
                <Badge
                  tone={state.attention_count === 0 ? "ok" : "warn"}
                >
                  {state.attention_count === 0 ? (
                    <Check strokeWidth={2.35} className="h-3 w-3 shrink-0" />
                  ) : (
                    <AlertTriangle className="h-3 w-3 shrink-0" />
                  )}
                  {state.attention_count === 0
                    ? "All Healthy"
                    : `${state.attention_count} Attention`}
                </Badge>
              </Tooltip>
              <Tooltip
                side="bottom"
                content={`Last scanned (UTC): ${state.scanned_at_utc}`}
              >
                <span className="hidden font-sans text-[10px] text-zinc-500 tabular-nums lg:inline">
                  {formatScanTime(state.scanned_at_utc)}
                </span>
              </Tooltip>
            </>
          )}
          <Tooltip
            side="bottom"
            content="Re-run the read-only Drivers & Firmware critical-stack audit"
          >
            <Button
              onClick={() => void loadState(true)}
              disabled={loading}
              className="shrink-0"
            >
              <RefreshCw className={`h-3 w-3 ${loading ? "animate-spin" : ""}`} />
              Rescan
            </Button>
          </Tooltip>
        </div>
      </div>

      {/* Main 2-column zero-scroll layout */}
      {state && (
        <div className="grid min-h-0 min-w-0 flex-1 grid-cols-12 gap-3 overflow-hidden">
          {/* LEFT COLUMN: GPU, Chipset/X3D, BIOS/Microcode, Driver Store */}
          <section className="col-span-7 flex min-h-0 min-w-0 flex-col gap-2 overflow-hidden">
            {/* 1. GPU Driver */}
            <Card className="flex shrink-0 flex-col gap-2 px-3 py-2.5">
              <div className="flex min-w-0 items-center justify-between gap-2">
                <div className="flex min-w-0 items-center gap-1.5">
                  <span className="mafius-icon-well">
                    <Monitor className="h-3.5 w-3.5 text-violet-300" />
                  </span>
                  <span className="mafius-title">Graphics Driver</span>
                  <Badge tone="neutral">
                    {vendorLabel}
                  </Badge>
                  <HealthBadge status={state.gpu.status} />
                  <Tooltip
                    side="top"
                    content={
                      <div className="flex flex-col gap-0.5">
                        <span>{state.gpu.note}</span>
                        {state.gpu.driver_version_raw !== state.gpu.driver_version && (
                          <span className="font-sans tabular-nums text-[10px] text-zinc-400">
                            Raw registry version: {state.gpu.driver_version_raw}
                          </span>
                        )}
                      </div>
                    }
                  >
                    <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                  </Tooltip>
                </div>

                {state.gpu.official_url && state.gpu.official_label && (
                  <Tooltip side="top" content={state.gpu.official_url}>
                    <Button
                      disabled={openingUrl === state.gpu.official_url}
                      onClick={() =>
                        void handleOpenUrl(
                          state.gpu.official_url!,
                          state.gpu.official_label!
                        )
                      }
                      className="!h-6 shrink-0 !gap-1 !px-2 !text-[10.5px]"
                    >
                      {openingUrl === state.gpu.official_url ? (
                        <Loader2 className="h-3 w-3 animate-spin" />
                      ) : (
                        <ExternalLink className="h-3 w-3 text-violet-300" />
                      )}
                      {state.gpu.official_label}
                    </Button>
                  </Tooltip>
                )}
              </div>

              <div className="flex min-w-0 flex-col gap-1">
                <div className="truncate text-[12px] font-medium text-zinc-200">
                  {state.gpu.detected ? state.gpu.adapter_name : "No display adapter detected"}
                </div>
                <div className="flex flex-wrap items-center gap-x-3 gap-y-0.5 font-sans text-[10.5px] tabular-nums">
                  <span className="text-zinc-500">
                    Version{" "}
                    <span className="font-semibold text-violet-200">
                      {state.gpu.detected ? state.gpu.driver_version : "—"}
                    </span>
                  </span>
                  <span className="text-zinc-500">
                    Date{" "}
                    <span className="text-zinc-300">
                      {state.gpu.driver_date ?? "—"}
                    </span>
                  </span>
                  <span className="text-zinc-500">
                    Age{" "}
                    <span
                      className={
                        state.gpu.status === "outdated"
                          ? "font-semibold text-rose-300"
                          : state.gpu.status === "aging"
                          ? "font-semibold text-amber-300"
                          : "text-zinc-300"
                      }
                    >
                      {formatAge(state.gpu.age_days)}
                    </span>
                  </span>
                </div>
                <p className="mafius-desc truncate">{state.gpu.note}</p>
              </div>
            </Card>

            {/* 2. Chipset & Dual-CCD X3D Guard */}
            <Card className="flex shrink-0 flex-col gap-2 px-3 py-2.5">
              <div className="flex min-w-0 items-center justify-between gap-2">
                <div className="flex min-w-0 items-center gap-1.5">
                  <span className="mafius-icon-well">
                    <Cpu className="h-3.5 w-3.5 text-violet-300" />
                  </span>
                  <span className="mafius-title truncate">
                    {state.chipset.driver_label}
                  </span>
                  <HealthBadge status={state.chipset.status} />
                  <Tooltip side="top" content={state.chipset.note}>
                    <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                  </Tooltip>
                </div>

                {state.chipset.official_url && state.chipset.official_label && (
                  <Tooltip side="top" content={state.chipset.official_url}>
                    <Button
                      disabled={openingUrl === state.chipset.official_url}
                      onClick={() =>
                        void handleOpenUrl(
                          state.chipset.official_url!,
                          state.chipset.official_label!
                        )
                      }
                      className="!h-6 shrink-0 !gap-1 !px-2 !text-[10.5px]"
                    >
                      {openingUrl === state.chipset.official_url ? (
                        <Loader2 className="h-3 w-3 animate-spin" />
                      ) : (
                        <ExternalLink className="h-3 w-3 text-violet-300" />
                      )}
                      {state.chipset.official_label}
                    </Button>
                  </Tooltip>
                )}
              </div>

              <div className="flex flex-wrap items-center gap-x-3 gap-y-0.5 font-sans text-[10.5px] tabular-nums">
                <span className="text-zinc-500">
                  Version{" "}
                  <span className="font-semibold text-zinc-200">
                    {state.chipset.driver_version ?? (state.chipset.installed ? "Installed" : "Not detected")}
                  </span>
                </span>
                {state.chipset.driver_date && (
                  <span className="text-zinc-500">
                    {state.chipset.cpu_vendor === "amd" ? "Installed" : "Date"}{" "}
                    <span className="text-zinc-300">{state.chipset.driver_date}</span>
                  </span>
                )}
                {state.chipset.age_days !== null && (
                  <span className="text-zinc-500">
                    Age{" "}
                    <span className="text-zinc-300">
                      {formatAge(state.chipset.age_days)}
                    </span>
                  </span>
                )}
              </div>

              <div className="flex min-w-0 items-center justify-between gap-2 rounded-md border border-white/[0.05] bg-raised px-2.5 py-1.5">
                <div className="flex min-w-0 items-center gap-1.5">
                  <span className="shrink-0 text-[11px] font-medium text-zinc-300">
                    X3D V-Cache Guard
                  </span>
                  <span className="truncate font-sans tabular-nums text-[10px] text-zinc-500">
                    amd3dvcacheSvc
                  </span>
                  <Tooltip side="top" content={state.chipset.x3d.note}>
                    <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                  </Tooltip>
                </div>
                <HealthBadge
                  status={state.chipset.x3d.status}
                  label={state.chipset.x3d.label}
                />
              </div>
            </Card>

            {/* 3. BIOS & CPU Microcode */}
            <Card className="flex shrink-0 flex-col gap-2 px-3 py-2.5">
              <div className="flex min-w-0 items-center justify-between gap-2">
                <div className="flex min-w-0 items-center gap-1.5">
                  <span className="mafius-icon-well">
                    <CircuitBoard className="h-3.5 w-3.5 text-violet-300" />
                  </span>
                  <span className="mafius-title">BIOS &amp; Microcode</span>
                  <HealthBadge status={state.bios.status} />
                  <Tooltip side="top" content={state.bios.note}>
                    <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                  </Tooltip>
                </div>

                {state.bios.support && (
                  <Tooltip
                    side="top"
                    content={
                      <div className="flex flex-col gap-0.5">
                        <span>{state.bios.support.label}</span>
                        {state.bios.support.is_fallback && (
                          <span className="text-zinc-400">
                            Opens vendor-restricted search for your motherboard model.
                          </span>
                        )}
                      </div>
                    }
                  >
                    <Button
                      disabled={openingUrl === state.bios.support.url}
                      onClick={() =>
                        void handleOpenUrl(
                          state.bios.support!.url,
                          state.bios.support!.label
                        )
                      }
                      className="!h-6 shrink-0 !gap-1 !px-2 !text-[10.5px]"
                    >
                      {openingUrl === state.bios.support.url ? (
                        <Loader2 className="h-3 w-3 animate-spin" />
                      ) : (
                        <ExternalLink className="h-3 w-3 text-violet-300" />
                      )}
                      {state.bios.support.label}
                    </Button>
                  </Tooltip>
                )}
              </div>

              <div className="flex min-w-0 flex-col gap-1">
                <div className="truncate text-[12px] font-medium text-zinc-200">
                  {[state.bios.manufacturer, state.bios.product]
                    .filter(Boolean)
                    .join(" ") || "Motherboard info unavailable"}
                </div>
                <div className="flex flex-wrap items-center gap-x-3 gap-y-0.5 font-sans text-[10.5px] tabular-nums">
                  <span className="text-zinc-500">
                    BIOS{" "}
                    <span className="font-semibold text-zinc-200">
                      {state.bios.bios_version ?? "—"}
                    </span>
                  </span>
                  <span className="text-zinc-500">
                    Date{" "}
                    <span className="text-zinc-300">
                      {state.bios.bios_date ?? "—"}
                    </span>
                  </span>
                  <span className="text-zinc-500">
                    Age{" "}
                    <span
                      className={
                        state.bios.status === "aging"
                          ? "font-semibold text-amber-300"
                          : "text-zinc-300"
                      }
                    >
                      {formatAge(state.bios.age_days)}
                    </span>
                  </span>
                </div>
              </div>

              <div className="flex min-w-0 items-center justify-between gap-2 rounded-md border border-white/[0.05] bg-raised px-2.5 py-1.5">
                <div className="flex min-w-0 items-center gap-1.5">
                  <span className="shrink-0 text-[11px] font-medium text-zinc-300">
                    CPU Microcode
                  </span>
                  <Tooltip
                    side="top"
                    content="Active microcode patch revision reported by Windows under CentralProcessor\\0\\Update Revision."
                  >
                    <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                  </Tooltip>
                </div>
                <div className="flex shrink-0 items-center gap-1.5 font-sans text-[10.5px] tabular-nums">
                  {state.bios.microcode.changed_since_previous &&
                    state.bios.microcode.previous_revision_hex && (
                      <Tooltip
                        side="top"
                        content={`Updated from previous revision ${state.bios.microcode.previous_revision_hex}`}
                      >
                        <Badge tone="accent">
                          <code>{state.bios.microcode.previous_revision_hex}</code> → Updated
                        </Badge>
                      </Tooltip>
                    )}
                  <span className="font-semibold text-zinc-200">
                    {state.bios.microcode.revision_hex ? <code>{state.bios.microcode.revision_hex}</code> : "Unavailable"}
                  </span>
                </div>
              </div>
            </Card>

            {/* 4. GPU Driver Store Bloat */}
            <Card className="flex min-h-0 flex-1 flex-col gap-2 overflow-hidden px-3 py-2.5">
              <div className="flex shrink-0 items-center justify-between gap-2">
                <div className="flex min-w-0 items-center gap-1.5">
                  <span className="mafius-icon-well">
                    <HardDrive className="h-3.5 w-3.5 text-violet-300" />
                  </span>
                  <span className="mafius-title">GPU Driver Store</span>
                  <HealthBadge status={state.driver_store.status} />
                  <Tooltip
                    side="top"
                    content="Counts stacked GPU packages in DriverStore\\FileRepository (NVIDIA nv_disp*, AMD u0*, Intel iigd_dch*). 1 active package is healthy regardless of size. Aging: 2+ stacked packages. Outdated: 4+ stacked packages or 2+ packages over 6,144 MB. Strictly read-only."
                  >
                    <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                  </Tooltip>
                </div>

                <span
                  className={`shrink-0 font-sans text-[11px] font-semibold tabular-nums ${
                    state.driver_store.status === "outdated"
                      ? "text-rose-300"
                      : state.driver_store.exceeds_threshold
                      ? "text-amber-300"
                      : "text-zinc-300"
                  }`}
                >
                  {state.driver_store.package_count === 1
                    ? "1 package"
                    : state.driver_store.package_count === 0
                    ? "0 packages"
                    : `${state.driver_store.package_count} stacked packages`}{" "}
                  · {state.driver_store.total_mb.toLocaleString()} MB
                </span>
              </div>

              <div className="flex shrink-0 flex-col gap-1">
                <div className="h-1.5 w-full overflow-hidden rounded-full bg-white/[0.06]">
                  <div
                    className={`h-full rounded-full transition-all duration-300 ${
                      state.driver_store.status === "outdated"
                        ? "bg-rose-400"
                        : state.driver_store.exceeds_threshold
                        ? "bg-amber-400"
                        : "bg-violet-500"
                    }`}
                    style={{ width: `${storeBytesPct}%` }}
                  />
                </div>
                <div className="flex items-center justify-between gap-2 text-[10px] text-zinc-500">
                  <span className="truncate">{state.driver_store.note}</span>
                  <span className="shrink-0 font-sans tabular-nums">
                    {state.driver_store.total_mb.toLocaleString()} / 6,144 MB
                  </span>
                </div>
              </div>

              <div className="mafius-inner-scroll flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto pr-0.5">
                {state.driver_store.packages.length === 0 ? (
                  <div className="flex flex-1 items-center justify-center rounded-md border border-dashed border-white/[0.08] py-3 text-[11px] text-zinc-500">
                    {state.driver_store.scanned
                      ? "No GPU packages found in DriverStore."
                      : "DriverStore FileRepository could not be read."}
                  </div>
                ) : (
                  state.driver_store.packages.map((pkg) => (
                    <div
                      key={pkg.dir_name}
                      className="flex min-w-0 items-center justify-between gap-2 rounded-md border border-white/[0.05] bg-raised px-2.5 py-1"
                    >
                      <div className="flex min-w-0 items-center gap-2">
                        <Badge tone="neutral">
                          {pkg.vendor}
                        </Badge>
                        <Tooltip side="top" content={pkg.dir_name} className="min-w-0">
                          <span className="truncate font-mono text-[10.5px] text-zinc-300">
                            {pkg.dir_name}
                          </span>
                        </Tooltip>
                      </div>
                      <span className="shrink-0 font-sans text-[10.5px] text-zinc-400 tabular-nums">
                        {pkg.size_mb.toLocaleString()} MB
                      </span>
                    </div>
                  ))
                )}
              </div>
            </Card>
          </section>

          {/* RIGHT COLUMN: Network & Audio + Gaming Peripherals */}
          <section className="col-span-5 flex min-h-0 min-w-0 flex-col gap-2 overflow-hidden">
            {/* Primary NIC & Audio Drivers */}
            <Card className="flex shrink-0 flex-col gap-2.5 px-3 py-2.5">
              {/* NIC */}
              <div className="flex flex-col gap-1.5">
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-1.5">
                    <span className="mafius-icon-well">
                      <Network className="h-3.5 w-3.5 text-violet-300" />
                    </span>
                    <span className="mafius-title">Primary NIC Driver</span>
                  </div>
                  <span className="font-sans text-[10px] text-zinc-500 tabular-nums">
                    {state.network.length} active
                  </span>
                </div>
                {state.network.length === 0 ? (
                  <div className="rounded-md border border-dashed border-white/[0.08] px-2.5 py-2 text-[11px] text-zinc-500">
                    No active physical network adapters detected.
                  </div>
                ) : (
                  <div className="flex flex-col gap-1">
                    {state.network.slice(0, 2).map((nic) => (
                      <DriverRowItem key={nic.id} row={nic} />
                    ))}
                  </div>
                )}
              </div>

              <div className="h-px w-full bg-white/[0.06]" />

              {/* Audio */}
              <div className="flex flex-col gap-1.5">
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-1.5">
                    <span className="mafius-icon-well">
                      <Volume2 className="h-3.5 w-3.5 text-violet-300" />
                    </span>
                    <span className="mafius-title">Primary Audio Driver</span>
                  </div>
                  <span className="font-sans text-[10px] text-zinc-500 tabular-nums">
                    {state.audio.length} controller{state.audio.length === 1 ? "" : "s"}
                  </span>
                </div>
                {state.audio.length === 0 ? (
                  <div className="rounded-md border border-dashed border-white/[0.08] px-2.5 py-2 text-[11px] text-zinc-500">
                    No non-display audio controllers detected.
                  </div>
                ) : (
                  <div className="flex flex-col gap-1">
                    {state.audio.map((aud) => (
                      <DriverRowItem key={aud.id} row={aud} />
                    ))}
                  </div>
                )}
              </div>
            </Card>

            {/* Gaming Peripherals */}
            <Card className="flex min-h-0 flex-1 flex-col gap-2 overflow-hidden px-3 py-2.5">
              <div className="flex shrink-0 items-center justify-between gap-2">
                <div className="flex items-center gap-1.5">
                  <span className="mafius-icon-well">
                    <Mouse className="h-3.5 w-3.5 text-violet-300" />
                  </span>
                  <span className="mafius-title">Gaming Peripherals</span>
                  <Tooltip
                    side="top"
                    content="Reads USB HID bcdDevice descriptor versions (zero-access handles) and maps known vendor IDs to official web configurators and firmware updaters."
                  >
                    <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                  </Tooltip>
                </div>
                <span className="font-sans text-[10px] text-zinc-500 tabular-nums">
                  {state.peripherals.length} device{state.peripherals.length === 1 ? "" : "s"}
                </span>
              </div>

              <div className="mafius-inner-scroll flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto pr-0.5">
                {state.peripherals.length === 0 ? (
                  <div className="flex flex-1 items-center justify-center rounded-md border border-dashed border-white/[0.08] px-3 py-6 text-center text-[11px] text-zinc-500">
                    No USB HID gaming mice or keyboards detected.
                  </div>
                ) : (
                  state.peripherals.map((item, idx) => (
                    <PeripheralItem
                      key={`${item.kind}-${item.vid_pid ?? item.name}-${idx}`}
                      item={item}
                      openingUrl={openingUrl}
                      onOpenUrl={(url, label) => void handleOpenUrl(url, label)}
                    />
                  ))
                )}
              </div>

              <div className="flex shrink-0 items-center justify-between gap-2 border-t border-white/[0.05] pt-1.5 text-[10px] text-zinc-500">
                <span>Read-only audit · Zero DriverStore edits</span>
                <Tooltip
                  side="top"
                  content="All external buttons strictly validate HTTPS official vendor domains and launch via Win32 ShellExecuteW — never cmd /C start."
                >
                  <span className="cursor-default text-violet-300/80">
                    Allowlisted HTTPS links
                  </span>
                </Tooltip>
              </div>
            </Card>
          </section>
        </div>
      )}
    </div>
  );
}
