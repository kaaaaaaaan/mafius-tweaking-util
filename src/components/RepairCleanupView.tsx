import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  HardDrive,
  Info,
  Loader2,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Terminal,
  Trash2,
  Wifi,
  Wrench,
  X,
} from "lucide-react";
import type {
  CleanupTargetInfo,
  RepairCleanupState,
  RepairLogEvent,
} from "../types";
import {
  cleanRepairTarget,
  flushDnsCache,
  getCachedRepairCleanupState,
  getRepairCleanupState,
  resetBcdTimers,
  runNetworkStackReset,
  runSystemIntegrityRepair,
} from "../lib/api";
import { Badge, Button, Card, StatusCheck, useModalDismiss } from "./ui";
import { Tooltip } from "./Tooltip";

interface RepairCleanupViewProps {
  isAdmin: boolean;
  isNative: boolean;
  cachedState?: RepairCleanupState | null;
  logs: RepairLogEvent[];
  busyAction: string | null;
  onBusyActionChange: (action: string | null) => void;
  onAppendLog: (ev: RepairLogEvent) => void;
  onClearLogs: () => void;
  onStateChange?: (state: RepairCleanupState) => void;
  onNotify: (tone: "success" | "warning" | "error", message: string) => void;
}

type ConfirmModalKind =
  | null
  | { kind: "bcd"; flags: string[] }
  | { kind: "winsock" }
  | { kind: "winsxs"; note: string };

function formatBytesMb(bytes: number | null, truncated = false): string {
  if (bytes === null) return "—";
  const plus = truncated ? "+" : "";
  const mb = bytes / 1_048_576;
  if (mb >= 1024) {
    return `${(mb / 1024).toFixed(2)}${plus} GB`;
  }
  return `${mb.toFixed(1)}${plus} MB`;
}

function logLevelClass(level: string): string {
  switch (level) {
    case "ok":
      return "text-emerald-300";
    case "warn":
      return "text-amber-300";
    case "error":
      return "text-rose-300";
    default:
      return "text-zinc-300";
  }
}

export function RepairCleanupView({
  isAdmin,
  isNative,
  cachedState = null,
  logs,
  busyAction,
  onBusyActionChange,
  onAppendLog,
  onClearLogs,
  onStateChange,
  onNotify,
}: RepairCleanupViewProps) {
  const initialCached = useMemo(
    () => cachedState ?? getCachedRepairCleanupState(),
    [cachedState]
  );

  const [state, setState] = useState<RepairCleanupState | null>(
    () => initialCached
  );
  const [loading, setLoading] = useState(() => !initialCached);
  const [confirmModal, setConfirmModal] = useState<ConfirmModalKind>(null);

  const mountedRef = useRef(true);
  const reqSeqRef = useRef(0);
  const logEndRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const appendLocalLog = useCallback(
    (source: string, level: RepairLogEvent["level"], line: string) => {
      onAppendLog({
        timestamp_utc: new Date().toISOString().slice(11, 19),
        source,
        level,
        line,
      });
    },
    [onAppendLog]
  );

  useEffect(() => {
    logEndRef.current?.scrollIntoView({ block: "end" });
  }, [logs]);

  const loadState = useCallback(
    async (forceRefresh = false) => {
      const seq = ++reqSeqRef.current;
      setLoading(true);
      try {
        const next = await getRepairCleanupState(forceRefresh);
        if (!mountedRef.current || seq !== reqSeqRef.current) return;
        onStateChange?.(next);
        setState(next);
      } catch (err) {
        if (!mountedRef.current || seq !== reqSeqRef.current) return;
        onNotify(
          "error",
          err instanceof Error
            ? err.message
            : "Failed to inspect repair and cleanup status."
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

  const isBusy = busyAction !== null || Boolean(state?.operation_running);

  useModalDismiss(confirmModal !== null, isBusy, () => setConfirmModal(null));

  const handleIntegrity = useCallback(
    async (mode: "dism_sfc" | "sfc_only") => {
      onBusyActionChange(mode);
      try {
        const res = await runSystemIntegrityRepair(mode, onAppendLog);
        onNotify(res.ok ? "success" : "warning", res.summary);
        await loadState(true);
      } catch (err) {
        const msg =
          err instanceof Error ? err.message : "System integrity check failed.";
        appendLocalLog(mode === "dism_sfc" ? "DISM" : "SFC", "error", msg);
        onNotify("error", msg);
      } finally {
        onBusyActionChange(null);
      }
    },
    [appendLocalLog, loadState, onAppendLog, onBusyActionChange, onNotify]
  );

  const handleFlushDns = useCallback(async () => {
    onBusyActionChange("flush_dns");
    try {
      const res = await flushDnsCache();
      appendLocalLog("DNS", res.ok ? "ok" : "warn", res.message);
      onNotify(res.ok ? "success" : "warning", res.message);
    } catch (err) {
      const msg = err instanceof Error ? err.message : "DNS flush failed.";
      appendLocalLog("DNS", "error", msg);
      onNotify("error", msg);
    } finally {
      onBusyActionChange(null);
    }
  }, [appendLocalLog, onBusyActionChange, onNotify]);

  const handleConfirmWinsock = useCallback(async () => {
    setConfirmModal(null);
    onBusyActionChange("winsock");
    try {
      const res = await runNetworkStackReset(onAppendLog);
      onNotify(res.ok ? "warning" : "error", res.summary);
      await loadState(true);
    } catch (err) {
      const msg =
        err instanceof Error ? err.message : "Network stack reset failed.";
      appendLocalLog("NETSH", "error", msg);
      onNotify("error", msg);
    } finally {
      onBusyActionChange(null);
    }
  }, [appendLocalLog, loadState, onAppendLog, onBusyActionChange, onNotify]);

  const handleConfirmBcdReset = useCallback(
    async (flags: string[]) => {
      setConfirmModal(null);
      onBusyActionChange("bcd");
      try {
        const res = await resetBcdTimers(flags, onAppendLog);
        onNotify(res.ok ? "warning" : "error", res.summary);
        await loadState(true);
      } catch (err) {
        const msg =
          err instanceof Error ? err.message : "BCD timer reset failed.";
        appendLocalLog("BCD", "error", msg);
        onNotify("error", msg);
      } finally {
        onBusyActionChange(null);
      }
    },
    [appendLocalLog, loadState, onAppendLog, onBusyActionChange, onNotify]
  );

  const handleCleanTarget = useCallback(
    async (target: CleanupTargetInfo) => {
      if (target.id === "winsxs") {
        setConfirmModal({
          kind: "winsxs",
          note:
            target.confirm_note ??
            "Installed Windows updates become permanent and cannot be uninstalled.",
        });
        return;
      }
      if (target.id !== "wu_cache" && target.id !== "temp_files") {
        onNotify("error", `Unsupported cleanup target: ${target.id}`);
        return;
      }
      const tid = target.id;
      onBusyActionChange(tid);
      try {
        const res = await cleanRepairTarget(tid, onAppendLog);
        onNotify(res.ok ? "success" : "warning", res.summary);
        await loadState(true);
      } catch (err) {
        const msg = err instanceof Error ? err.message : "Cleanup failed.";
        appendLocalLog(tid.toUpperCase(), "error", msg);
        onNotify("error", msg);
      } finally {
        onBusyActionChange(null);
      }
    },
    [appendLocalLog, loadState, onAppendLog, onBusyActionChange, onNotify]
  );

  const handleConfirmWinsxs = useCallback(async () => {
    setConfirmModal(null);
    onBusyActionChange("winsxs");
    try {
      const res = await cleanRepairTarget("winsxs", onAppendLog);
      onNotify(res.ok ? "success" : "warning", res.summary);
      await loadState(true);
    } catch (err) {
      const msg =
        err instanceof Error ? err.message : "WinSxS component cleanup failed.";
      appendLocalLog("DISM", "error", msg);
      onNotify("error", msg);
    } finally {
      onBusyActionChange(null);
    }
  }, [appendLocalLog, loadState, onAppendLog, onBusyActionChange, onNotify]);

  const rebootMarkersTooltip = useMemo(() => {
    if (!state) return "";
    const pr = state.pending_reboot;
    const parts = [
      `CBS RebootPending: ${pr.cbs_reboot_pending ? "Yes" : "No"}`,
      `CBS PackagesPending: ${pr.cbs_packages_pending ? "Yes" : "No"}`,
      `Windows Update RebootRequired: ${pr.wu_reboot_required ? "Yes" : "No"}`,
      `ComputerName Rename Pending: ${pr.computer_rename_pending ? "Yes" : "No"}`,
    ];
    if (pr.pending_file_rename_count > 0) {
      parts.push(
        `PendingFileRenameOperations (info only, not a reboot trigger): ${pr.pending_file_rename_count}`
      );
    }
    return parts.join(" · ");
  }, [state]);

  const bcdTooltip = useMemo(() => {
    if (!state) return "";
    const b = state.bcd_timers;
    if (!b.read_ok) return b.detail;
    const summary = [
      `useplatformclock: ${b.useplatformclock === null ? "unset" : b.useplatformclock ? "Yes" : "No"}`,
      `useplatformtick: ${b.useplatformtick === null ? "unset" : b.useplatformtick ? "Yes" : "No"}`,
      `disabledynamictick: ${b.disabledynamictick === null ? "unset" : b.disabledynamictick ? "Yes" : "No"}`,
      `tscsyncpolicy: ${b.tscsyncpolicy ?? "unset"}`,
    ].join(" · ");
    return `${summary} — ${b.detail}`;
  }, [state]);

  if (loading && !state) {
    return (
      <div className="flex h-full min-h-0 min-w-0 w-full items-center justify-center gap-2 text-[12px] text-zinc-400">
        <Loader2 className="h-4 w-4 animate-spin text-violet-400" />
        Auditing servicing state, System Protection, BCD timers, and cleanup targets...
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col gap-2.5 overflow-hidden">
      {/* Header Strip */}
      <div className="mafius-header flex shrink-0 min-w-0 items-center justify-between gap-3">
        <div className="min-w-0">
          <h1 className="truncate">Repair &amp; Cleanup</h1>
          <p className="mafius-desc mt-0.5 truncate">
            Windows servicing integrity, BCD timer audit, tiered network recovery, and safe storage cleanup.
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          {isNative && !isAdmin && (
            <Tooltip
              side="bottom"
              content="BCD reset, DISM/SFC, Winsock reset, Windows Update cache, and WinSxS cleanup require Administrator elevation."
            >
              <Badge tone="warn">Standard Mode</Badge>
            </Tooltip>
          )}
          <Tooltip
            side="bottom"
            content="Re-run servicing, System Protection, BCD timer, and cleanup size probes"
          >
            <Button
              onClick={() => void loadState(true)}
              disabled={loading || isBusy}
              className="shrink-0"
            >
              <RefreshCw
                className={`h-3 w-3 ${loading ? "animate-spin" : ""}`}
              />
              Rescan
            </Button>
          </Tooltip>
        </div>
      </div>

      {state && (
        <>
          {/* Top Compact Health Strip */}
          <div className="grid shrink-0 grid-cols-3 gap-2.5">
            {/* Card 1: Servicing & Reboot */}
            <Card className="flex min-w-0 flex-col justify-between gap-1.5 px-3 py-2">
              <div className="flex items-center justify-between gap-2">
                <div className="flex min-w-0 items-center gap-1.5">
                  <span className="mafius-title truncate">
                    Servicing &amp; Reboot
                  </span>
                  <Tooltip side="bottom" content={rebootMarkersTooltip}>
                    <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                  </Tooltip>
                </div>
                {state.pending_reboot.reboot_pending ? (
                  <Badge tone="warn">Reboot Pending</Badge>
                ) : (
                  <span className="inline-flex shrink-0 items-center gap-1 text-[11.5px] font-medium text-emerald-300">
                    <StatusCheck tooltip={rebootMarkersTooltip} />
                    Clean
                  </span>
                )}
              </div>
              <p className="mafius-desc truncate text-[11px]">
                {state.pending_reboot.reboot_pending
                  ? state.pending_reboot.markers.join(", ")
                  : state.pending_reboot.pending_file_rename_count > 0
                  ? `No CBS/WU lock · ${state.pending_reboot.pending_file_rename_count} rename(s) info`
                  : "No pending CBS, WU, or rename markers."}
              </p>
            </Card>

            {/* Card 2: System Protection */}
            <Card className="flex min-w-0 flex-col justify-between gap-1.5 px-3 py-2">
              <div className="flex items-center justify-between gap-2">
                <div className="flex min-w-0 items-center gap-1.5">
                  <span className="mafius-title truncate">
                    System Protection
                  </span>
                  <Tooltip
                    side="bottom"
                    content={`${state.system_protection.detail} Required for Windows System Restore Points.`}
                  >
                    <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                  </Tooltip>
                </div>
                {state.system_protection.enabled ? (
                  <span className="inline-flex shrink-0 items-center gap-1 text-[11.5px] font-medium text-emerald-300">
                    <StatusCheck tooltip={state.system_protection.detail} />
                    Enabled
                  </span>
                ) : (
                  <Badge tone="warn">Disabled</Badge>
                )}
              </div>
              <p className="mafius-desc truncate text-[11px]">
                {state.system_protection.disabled_by_policy
                  ? "Blocked by DisableSR Group Policy."
                  : state.system_protection.enabled
                  ? "Restore Points ready (RPSessionInterval=1)."
                  : "Enable in sysdm.cpl for Restore Points."}
              </p>
            </Card>

            {/* Card 3: BCD Boot Timers */}
            <Card className="flex min-w-0 flex-col justify-between gap-1.5 px-3 py-2">
              <div className="flex items-center justify-between gap-2">
                <div className="flex min-w-0 items-center gap-1.5">
                  <span className="mafius-title truncate">BCD Boot Timers</span>
                  <Tooltip side="bottom" content={bcdTooltip}>
                    <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                  </Tooltip>
                </div>
                <div className="flex shrink-0 items-center gap-1.5">
                  {!state.bcd_timers.read_ok ? (
                    <Badge tone="neutral">Admin Req.</Badge>
                  ) : state.bcd_timers.status === "action" ? (
                    <Badge tone="warn">Action</Badge>
                  ) : state.bcd_timers.status === "info" ? (
                    <Badge tone="neutral">Non-Default</Badge>
                  ) : (
                    <span className="inline-flex shrink-0 items-center gap-1 text-[11.5px] font-medium text-emerald-300">
                      <StatusCheck tooltip={bcdTooltip} />
                      Stock
                    </span>
                  )}
                  {state.bcd_timers.read_ok &&
                    state.bcd_timers.removable_flags.length > 0 && (
                      <Button
                        disabled={isBusy || (isNative && !isAdmin)}
                        onClick={() =>
                          setConfirmModal({
                            kind: "bcd",
                            flags: state.bcd_timers.removable_flags,
                          })
                        }
                        className="!h-[22px] !px-2 !text-[10.5px]"
                      >
                        Reset
                      </Button>
                    )}
                </div>
              </div>
              <p className="mafius-desc truncate text-[11px]">
                {!state.bcd_timers.read_ok
                  ? "Relaunch as Administrator to read BCD flags."
                  : state.bcd_timers.flags.length > 0
                  ? state.bcd_timers.flags
                      .map((f) => `${f.name}=${f.raw_value}`)
                      .join(" · ")
                  : "Stock invariant-TSC boot timer configuration."}
              </p>
            </Card>
          </div>

          {/* Middle 2-Column Grid */}
          <div className="grid min-h-0 min-w-0 flex-1 grid-cols-12 gap-3 overflow-hidden">
            {/* LEFT COLUMN: OS & Network Repair */}
            <div className="col-span-6 flex min-h-0 min-w-0 flex-col gap-2.5 overflow-hidden">
              <div className="flex shrink-0 items-center gap-1.5 px-0.5">
                <span className="mafius-icon-well">
                  <Wrench className="h-3.5 w-3.5 text-violet-300" />
                </span>
                <span className="mafius-title">OS &amp; Network Recovery</span>
              </div>

              {/* Windows System Integrity Card */}
              <Card className="flex shrink-0 flex-col justify-between gap-2.5 px-3.5 py-3">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <ShieldCheck className="h-3.5 w-3.5 shrink-0 text-violet-400" />
                    <span className="mafius-title">
                      Windows System Integrity
                    </span>
                    <Tooltip
                      side="top"
                      content="Strictly executes DISM /Online /Cleanup-Image /RestoreHealth first, then runs SFC /scannow only if DISM succeeds (exit code 0). Fixes corrupted OS files; does not boost FPS on a healthy install."
                    >
                      <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                    </Tooltip>
                  </div>
                  <p className="mafius-desc mt-1">
                    Runs DISM /RestoreHealth first, then SFC /scannow (5–15 min). Fixes corrupted OS files, not healthy FPS.
                  </p>
                </div>

                <div className="flex flex-wrap items-center gap-2 pt-0.5">
                  <Button
                    variant="primary"
                    disabled={isBusy || (isNative && !isAdmin)}
                    onClick={() => void handleIntegrity("dism_sfc")}
                  >
                    {busyAction === "dism_sfc" ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <ShieldCheck className="h-3.5 w-3.5" />
                    )}
                    Run DISM + SFC
                  </Button>
                  <Button
                    disabled={isBusy || (isNative && !isAdmin)}
                    onClick={() => void handleIntegrity("sfc_only")}
                  >
                    {busyAction === "sfc_only" ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Wrench className="h-3.5 w-3.5" />
                    )}
                    SFC Only
                  </Button>
                </div>
              </Card>

              {/* Network Stack Recovery Card */}
              <Card className="flex min-h-0 flex-1 flex-col gap-3 px-3.5 py-3">
                <div className="flex items-center gap-1.5">
                  <Wifi className="h-3.5 w-3.5 shrink-0 text-violet-400" />
                  <span className="mafius-title">Network Stack Recovery</span>
                </div>

                {/* Tier 1: Safe DNS Flush */}
                <div className="flex items-center justify-between gap-3">
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <span className="text-[12.5px] font-medium text-zinc-200">
                        Flush DNS Resolver Cache
                      </span>
                    </div>
                    <p className="mafius-desc mt-0.5">
                      Clears stale cached DNS entries via Win32 DnsFlushResolverCache with zero downtime.
                    </p>
                  </div>
                  <Button
                    disabled={isBusy}
                    onClick={() => void handleFlushDns()}
                    className="min-w-[108px] shrink-0 justify-center"
                  >
                    {busyAction === "flush_dns" ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <RefreshCw className="h-3.5 w-3.5" />
                    )}
                    Flush DNS
                  </Button>
                </div>

                <div className="border-t border-white/[0.06]" />

                {/* Tier 2: Winsock & TCP/IP Reset */}
                <div className="flex items-center justify-between gap-3">
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <span className="text-[12.5px] font-medium text-zinc-200">
                        Reset Winsock &amp; TCP/IP
                      </span>
                      <Badge tone="warn">
                        <AlertTriangle className="h-2.5 w-2.5" />
                        Reboot
                      </Badge>
                    </div>
                    <p className="mafius-desc mt-0.5">
                      Runs netsh winsock &amp; int ip reset. Reverts static IP/DNS to DHCP and may affect VPNs.
                    </p>
                  </div>
                  <Button
                    disabled={isBusy || (isNative && !isAdmin)}
                    onClick={() => setConfirmModal({ kind: "winsock" })}
                    className="min-w-[108px] shrink-0 justify-center"
                  >
                    {busyAction === "winsock" ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <RotateCcw className="h-3.5 w-3.5" />
                    )}
                    Stack Reset
                  </Button>
                </div>
              </Card>
            </div>

            {/* RIGHT COLUMN: Safe Storage Cleanup */}
            <div className="col-span-6 flex min-h-0 min-w-0 flex-col gap-2.5 overflow-hidden">
              <div className="flex shrink-0 items-center justify-between gap-2 px-0.5">
                <div className="flex items-center gap-1.5">
                  <span className="mafius-icon-well">
                    <HardDrive className="h-3.5 w-3.5 text-violet-300" />
                  </span>
                  <span className="mafius-title">Storage &amp; Update Cleanup</span>
                </div>
                <span className="text-[10.5px] text-zinc-500">
                  Symlinks &amp; locked files skipped
                </span>
              </div>

              <Card className="flex min-h-0 flex-1 flex-col justify-between px-3.5 py-2.5">
                {state.cleanup_targets.map((target, idx) => {
                  const needsAdmin =
                    isNative &&
                    !isAdmin &&
                    (target.id === "wu_cache" || target.id === "winsxs");
                  const isCleaning = busyAction === target.id;
                  const tooltipText =
                    target.id === "wu_cache"
                      ? "Uses native Win32 SCM to pause running wuauserv, bits, and cryptsvc, deletes cached files safely, then guarantees restarting every previously running service."
                      : target.id === "temp_files"
                      ? "Clears files inside %TEMP% and C:\\Windows\\Temp while preserving parent folders and skipping symlinks or locked files."
                      : "Executes DISM /Online /Cleanup-Image /StartComponentCleanup. Installed Windows updates become permanent.";

                  return (
                    <div
                      key={target.id}
                      className={`flex flex-1 items-center justify-between gap-3 py-2 ${
                        idx > 0 ? "border-t border-white/[0.06]" : ""
                      }`}
                    >
                      <div className="min-w-0">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <span className="mafius-title">{target.label}</span>
                          <Tooltip side="top" content={tooltipText}>
                            <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                          </Tooltip>
                          {target.requires_confirm && (
                            <Badge tone="neutral">Confirm</Badge>
                          )}
                        </div>
                        <p className="mafius-desc mt-0.5 leading-snug">
                          {target.description}
                        </p>
                        <div className="mt-1 flex items-center gap-1.5 font-sans text-[10.5px] text-zinc-400 tabular-nums">
                          {target.total_bytes !== null ? (
                            <>
                              {target.scan_truncated ? (
                                <Tooltip
                                  side="top"
                                  content="Quick scan cap reached — actual reclaimable size is at least this amount."
                                >
                                  <span className="font-medium text-zinc-200 underline decoration-dotted decoration-zinc-500 underline-offset-2">
                                    {formatBytesMb(target.total_bytes, true)}
                                  </span>
                                </Tooltip>
                              ) : (
                                <span className="font-medium text-zinc-200">
                                  {formatBytesMb(target.total_bytes, false)}
                                </span>
                              )}
                              <span className="text-zinc-600">·</span>
                              <span>
                                {(target.file_count ?? 0).toLocaleString()}
                                {target.scan_truncated ? "+" : ""} file
                                {target.file_count === 1 && !target.scan_truncated
                                  ? ""
                                  : "s"}
                              </span>
                            </>
                          ) : (
                            <span className="text-zinc-500">
                              Analyzed &amp; reclaimed via DISM
                            </span>
                          )}
                        </div>
                      </div>

                      <Button
                        disabled={isBusy || needsAdmin}
                        onClick={() => void handleCleanTarget(target)}
                        className="shrink-0"
                      >
                        {isCleaning ? (
                          <Loader2 className="h-3.5 w-3.5 animate-spin" />
                        ) : (
                          <Trash2 className="h-3.5 w-3.5" />
                        )}
                        Clean
                      </Button>
                    </div>
                  );
                })}
              </Card>
            </div>
          </div>

          {/* Bottom Compact Live Activity Log */}
          <Card className="flex h-[112px] shrink-0 flex-col overflow-hidden">
            <div className="flex shrink-0 items-center justify-between border-b border-white/[0.06] px-3 py-1.5">
              <div className="flex items-center gap-1.5">
                <Terminal className="h-3.5 w-3.5 text-violet-400" />
                <span className="text-[12px] font-medium text-zinc-200">
                  Activity Log
                </span>
                {isBusy && (
                  <span className="inline-flex items-center gap-1 text-[10.5px] text-violet-300">
                    <Loader2 className="h-3 w-3 animate-spin" />
                    Running…
                  </span>
                )}
              </div>
              <Button
                variant="ghost"
                disabled={logs.length === 0}
                onClick={onClearLogs}
                className="!h-[22px] !px-2 !text-[10.5px]"
              >
                Clear
              </Button>
            </div>

            <div className="mafius-inner-scroll min-h-0 flex-1 overflow-y-auto bg-raised px-3 py-1.5">
              {logs.length === 0 ? (
                <div className="flex h-full items-start pt-2 text-[11px] text-zinc-500">
                  Ready. Run a repair or cleanup action above to stream live output.
                </div>
              ) : (
                <div className="flex flex-col gap-0.5 font-mono text-[10.5px] leading-snug">
                  {logs.map((entry, idx) => (
                    <div key={idx} className="flex min-w-0 items-baseline gap-2">
                      <span className="shrink-0 text-zinc-500 tabular-nums">
                        {entry.timestamp_utc}
                      </span>
                      <span className="shrink-0 font-semibold text-violet-300">
                        [{entry.source}]
                      </span>
                      <span
                        className={`min-w-0 break-words ${logLevelClass(
                          entry.level
                        )}`}
                      >
                        {entry.line}
                      </span>
                    </div>
                  ))}
                  <div ref={logEndRef} />
                </div>
              )}
            </div>
          </Card>
        </>
      )}

      {/* Confirmation Modals */}
      {confirmModal && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-label="Confirm Repair Action"
          onClick={(e) => {
            if (e.target === e.currentTarget && !isBusy) setConfirmModal(null);
          }}
        >
          <div className="flex w-full max-w-lg flex-col overflow-hidden rounded-2xl border border-violet-500/35 bg-card shadow-[0_0_60px_rgba(147,51,234,0.2)]">
            <div className="flex items-center justify-between border-b border-white/[0.08] bg-raised px-5 py-3.5">
              <div className="flex items-center gap-2">
                <AlertTriangle className="h-4 w-4 text-amber-400" />
                <h2 className="mafius-title">
                  {confirmModal.kind === "winsock"
                    ? "Confirm Network Stack Reset"
                    : confirmModal.kind === "winsxs"
                    ? "Confirm WinSxS Component Cleanup"
                    : "Confirm BCD Boot Timer Reset"}
                </h2>
              </div>
              <button
                type="button"
                disabled={isBusy}
                onClick={() => setConfirmModal(null)}
                aria-label="Close confirmation modal"
                className="rounded-lg p-1 text-zinc-400 enabled:cursor-pointer enabled:hover:bg-white/10 enabled:hover:text-zinc-100 disabled:cursor-not-allowed disabled:opacity-40"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="flex flex-col gap-3 p-5 text-[12px] text-zinc-300">
              {confirmModal.kind === "winsock" && (
                <>
                  <p className="leading-relaxed">
                    This runs <code className="text-violet-300">netsh winsock reset</code> and{" "}
                    <code className="text-violet-300">netsh int ip reset</code>. Review before continuing:
                  </p>
                  <ul className="flex flex-col gap-1.5 rounded-xl border border-amber-500/30 bg-amber-500/10 p-3 text-[11.5px] text-amber-100">
                    <li>1. A full Windows reboot is required to finish recovery.</li>
                    <li>2. Static IPv4 addresses and custom DNS settings revert to DHCP.</li>
                    <li>3. VPN clients, ExitLag, or virtual tunnels may require repair or reinstall.</li>
                  </ul>
                </>
              )}

              {confirmModal.kind === "winsxs" && (
                <>
                  <p className="leading-relaxed">
                    This executes{" "}
                    <code className="text-violet-300">
                      DISM.exe /Online /Cleanup-Image /StartComponentCleanup
                    </code>
                    .
                  </p>
                  <div className="rounded-xl border border-amber-500/30 bg-amber-500/10 p-3 text-[11.5px] text-amber-100">
                    {confirmModal.note}
                  </div>
                </>
              )}

              {confirmModal.kind === "bcd" && (
                <>
                  <p className="leading-relaxed">
                    The following commands will restore stock Windows invariant-TSC timer behavior. A reboot is required afterward:
                  </p>
                  <div className="flex flex-col gap-1 rounded-xl border border-white/[0.08] bg-raised p-3 font-mono text-[11px] text-violet-200">
                    {confirmModal.flags.map((flag) => (
                      <div key={flag}>
                        bcdedit.exe /deletevalue {"{current}"} {flag}
                      </div>
                    ))}
                  </div>
                </>
              )}
            </div>

            <div className="flex items-center justify-end gap-2 border-t border-white/[0.08] bg-raised px-5 py-3">
              <Button variant="ghost" disabled={isBusy} onClick={() => setConfirmModal(null)}>
                Cancel
              </Button>
              <Button
                variant="primary"
                disabled={isBusy}
                onClick={() => {
                  if (confirmModal.kind === "winsock") {
                    void handleConfirmWinsock();
                  } else if (confirmModal.kind === "winsxs") {
                    void handleConfirmWinsxs();
                  } else {
                    void handleConfirmBcdReset(confirmModal.flags);
                  }
                }}
              >
                {confirmModal.kind === "winsock"
                  ? "Confirm Stack Reset"
                  : confirmModal.kind === "winsxs"
                  ? "Confirm Cleanup"
                  : "Confirm BCD Reset"}
              </Button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
