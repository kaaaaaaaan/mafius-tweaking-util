import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  Info,
  Loader2,
  Lock,
  Network,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Sparkles,
  Wrench,
  X,
  XCircle,
} from "lucide-react";
import type {
  ApplyNetworkServicesResult,
  NetworkServicesDesired,
  NetworkServicesPreview,
  NetworkServicesState,
  NicParamInfo,
} from "../types";
import {
  applyNetworkServices,
  getCachedNetworkServicesState,
  getNetworkServicesState,
  previewNetworkServices,
} from "../lib/api";
import { Tooltip } from "./Tooltip";
import { RecSegmentedControl, StatusRecBadge } from "./TweakControls";

interface NetworkServicesViewProps {
  isAdmin: boolean;
  isNative: boolean;
  onApplied: (result: ApplyNetworkServicesResult) => void;
  onNotify: (tone: "success" | "warning" | "error", message: string) => void;
}

type RightTab = "services" | "tasks";

function nicKey(classSubkey: string, paramKey: string): string {
  return `${classSubkey}::${paramKey}`;
}

function compactOptionLabel(param: NicParamInfo, value: string, rawLabel: string): string {
  const lower = rawLabel.trim().toLowerCase();
  if (lower === "disabled" || lower === "deaktiviert" || lower === "off" || lower === "aus") {
    return "OFF";
  }
  if (lower === "enabled" || lower === "aktiviert" || lower === "on" || lower === "ein") {
    return "ON";
  }
  if (lower.includes("rx & tx") || lower.includes("rx und tx")) return "RX+TX";
  if (lower.includes("rx enabled") || lower.includes("rx aktiviert")) return "RX";
  if (lower.includes("tx enabled") || lower.includes("tx aktiviert")) return "TX";
  if (param.category === "rss_queues" || param.category === "buffers") {
    return value;
  }
  if (rawLabel.length > 10) return rawLabel.slice(0, 10);
  return rawLabel.toUpperCase();
}

function buildDisplayOptions(param: NicParamInfo) {
  if (param.param_type === "range" || param.category === "buffers" || param.category === "rss_queues") {
    const opts = [...param.options];
    if (!opts.some((o) => o.value === param.current_value)) {
      opts.push({
        value: param.current_value,
        label: `${param.current_value} (Live)`,
      });
    }
    const allNumeric = opts.every((o) => /^\d+$/.test(o.value));
    if (allNumeric) {
      opts.sort((a, b) => Number(a.value) - Number(b.value));
    }
    return opts.slice(0, 6);
  }
  return param.options.slice(0, 4);
}

export function NetworkServicesView({
  isAdmin,
  isNative,
  onApplied,
  onNotify,
}: NetworkServicesViewProps) {
  const initialCached = useMemo(() => getCachedNetworkServicesState(), []);
  const [liveState, setLiveState] = useState<NetworkServicesState | null>(
    () => initialCached
  );
  const [selectedNicKey, setSelectedNicKey] = useState<string | null>(
    () => initialCached?.nics[0]?.class_subkey ?? null
  );
  const [rightTab, setRightTab] = useState<RightTab>("services");

  const [stagedNic, setStagedNic] = useState<Record<string, string>>(() => {
    const nextNic: Record<string, string> = {};
    if (initialCached) {
      for (const n of initialCached.nics) {
        for (const p of n.params) {
          nextNic[nicKey(n.class_subkey, p.key)] = p.current_value;
        }
      }
    }
    return nextNic;
  });
  const [stagedServices, setStagedServices] = useState<Record<string, boolean>>(() => {
    const nextSvc: Record<string, boolean> = {};
    if (initialCached) {
      for (const s of initialCached.services) {
        nextSvc[s.name] = s.enabled;
      }
    }
    return nextSvc;
  });
  const [stagedTasks, setStagedTasks] = useState<Record<string, boolean>>(() => {
    const nextTasks: Record<string, boolean> = {};
    if (initialCached) {
      for (const t of initialCached.tasks) {
        nextTasks[t.task_path] = t.enabled;
      }
    }
    return nextTasks;
  });

  const [loading, setLoading] = useState(() => !initialCached);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [applying, setApplying] = useState(false);
  const [restartNic, setRestartNic] = useState(true);

  const [modalOpen, setModalOpen] = useState(false);
  const [previewData, setPreviewData] = useState<NetworkServicesPreview | null>(null);
  const [applyResult, setApplyResult] = useState<ApplyNetworkServicesResult | null>(null);
  const [lastSnapshotBanner, setLastSnapshotBanner] = useState<{
    id: string;
    verified: boolean;
  } | null>(null);

  const hydrate = useCallback((state: NetworkServicesState) => {
    setLiveState(state);
    const nextNic: Record<string, string> = {};
    for (const n of state.nics) {
      for (const p of n.params) {
        nextNic[nicKey(n.class_subkey, p.key)] = p.current_value;
      }
    }
    const nextSvc: Record<string, boolean> = {};
    for (const s of state.services) {
      nextSvc[s.name] = s.enabled;
    }
    const nextTasks: Record<string, boolean> = {};
    for (const t of state.tasks) {
      nextTasks[t.task_path] = t.enabled;
    }
    setStagedNic(nextNic);
    setStagedServices(nextSvc);
    setStagedTasks(nextTasks);
    setSelectedNicKey((prev) =>
      prev && state.nics.some((n) => n.class_subkey === prev)
        ? prev
        : state.nics[0]?.class_subkey ?? null
    );
  }, []);

  const loadState = useCallback(async (forceRefresh = false) => {
    setLoading(true);
    try {
      const s = await getNetworkServicesState(forceRefresh);
      hydrate(s);
    } catch (err) {
      onNotify(
        "error",
        err instanceof Error
          ? err.message
          : "Failed to scan physical NIC parameters, services, and scheduled tasks."
      );
    } finally {
      setLoading(false);
    }
  }, [hydrate, onNotify]);

  useEffect(() => {
    if (!initialCached) {
      void loadState(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const activeNic = useMemo(() => {
    if (!liveState || liveState.nics.length === 0) return null;
    return (
      liveState.nics.find((n) => n.class_subkey === selectedNicKey) ??
      liveState.nics[0]
    );
  }, [liveState, selectedNicKey]);

  const desiredPayload = useMemo<NetworkServicesDesired>(() => {
    if (!liveState) {
      return { nic_edits: [], service_edits: [], task_edits: [] };
    }
    const nic_edits = [];
    for (const n of liveState.nics) {
      for (const p of n.params) {
        const val = stagedNic[nicKey(n.class_subkey, p.key)];
        if (val !== undefined && val !== p.current_value) {
          nic_edits.push({
            class_subkey: n.class_subkey,
            param_key: p.key,
            value: val,
          });
        }
      }
    }
    const service_edits = liveState.services
      .filter(
        (s) =>
          s.installed &&
          stagedServices[s.name] !== undefined &&
          stagedServices[s.name] !== s.enabled
      )
      .map((s) => ({ name: s.name, enabled: stagedServices[s.name] }));

    const task_edits = liveState.tasks
      .filter(
        (t) =>
          t.installed &&
          stagedTasks[t.task_path] !== undefined &&
          stagedTasks[t.task_path] !== t.enabled
      )
      .map((t) => ({ task_path: t.task_path, enabled: stagedTasks[t.task_path] }));

    return { nic_edits, service_edits, task_edits };
  }, [liveState, stagedNic, stagedServices, stagedTasks]);

  const stagedChangeCount =
    desiredPayload.nic_edits.length +
    desiredPayload.service_edits.length +
    desiredPayload.task_edits.length;

  const hasNicStaged = desiredPayload.nic_edits.length > 0;

  const handleLoadRecommended = useCallback(() => {
    if (!liveState) return;
    let newlyStaged = 0;

    setStagedNic((prev) => {
      const next = { ...prev };
      for (const n of liveState.nics) {
        for (const p of n.params) {
          if (p.recommended_value !== null) {
            const k = nicKey(n.class_subkey, p.key);
            if (next[k] !== p.recommended_value) {
              next[k] = p.recommended_value;
              newlyStaged++;
            }
          }
        }
      }
      return next;
    });

    setStagedServices((prev) => {
      const next = { ...prev };
      for (const s of liveState.services) {
        // WSearch is optional — strictly leave it untouched!
        if (s.installed && s.recommended_disabled && !s.optional) {
          if (next[s.name] !== false) {
            next[s.name] = false;
            newlyStaged++;
          }
        }
      }
      return next;
    });

    setStagedTasks((prev) => {
      const next = { ...prev };
      for (const t of liveState.tasks) {
        if (t.installed && t.recommended_disabled) {
          if (next[t.task_path] !== false) {
            next[t.task_path] = false;
            newlyStaged++;
          }
        }
      }
      return next;
    });

    if (newlyStaged === 0) {
      onNotify("success", "All recommended NIC, service, and task settings are already staged or live.");
    } else {
      onNotify(
        "success",
        `Staged recommended low-latency profile (${newlyStaged} adjustment${newlyStaged === 1 ? "" : "s"}). Windows Search left untouched.`
      );
    }
  }, [liveState, onNotify]);

  const handleResetStaged = useCallback(() => {
    if (!liveState) return;
    hydrate(liveState);
  }, [hydrate, liveState]);

  const handleOpenPreview = useCallback(async () => {
    if (stagedChangeCount === 0) return;
    setPreviewLoading(true);
    setApplyResult(null);
    setRestartNic(true);
    try {
      const prev = await previewNetworkServices(desiredPayload);
      setPreviewData(prev);
      setModalOpen(true);
    } catch (err) {
      onNotify(
        "error",
        err instanceof Error ? err.message : "Failed to build dry-run preview diff."
      );
    } finally {
      setPreviewLoading(false);
    }
  }, [desiredPayload, onNotify, stagedChangeCount]);

  const handleConfirmApply = useCallback(async () => {
    if (stagedChangeCount === 0) return;
    setApplying(true);
    try {
      const stamp = new Date().toISOString().slice(11, 19);
      const shouldRestart = Boolean(previewData?.has_nic_changes && restartNic);
      const res = await applyNetworkServices(
        desiredPayload,
        shouldRestart,
        `Network & Services (${stamp} UTC)`
      );
      setApplyResult(res);
      hydrate(res.updated_state);
      if (res.snapshot_id) {
        setLastSnapshotBanner({
          id: res.snapshot_id,
          verified: res.all_verified,
        });
      }
      onApplied(res);
      if (res.all_verified) {
        onNotify(
          "success",
          `Applied & verified ${res.results.length} change(s)${res.nic_restarted ? " · modified NIC restarted." : "."}`
        );
      } else {
        onNotify("warning", "Some changes did not pass readback verification.");
      }
    } catch (err) {
      onNotify(
        "error",
        err instanceof Error ? err.message : "Failed to apply Network & Services tweaks."
      );
    } finally {
      setApplying(false);
    }
  }, [desiredPayload, hydrate, onApplied, onNotify, previewData?.has_nic_changes, restartNic, stagedChangeCount]);

  if (loading && !liveState) {
    return (
      <div className="flex h-full min-h-0 min-w-0 w-full items-center justify-center gap-2 text-[12px] text-zinc-400">
        <Loader2 className="h-4 w-4 animate-spin text-purple-400" />
        Discovering physical NIC driver parameters, services, and scheduled tasks...
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col gap-2.5 overflow-hidden">
      {/* Header strip */}
      <div className="flex shrink-0 min-w-0 items-center justify-between gap-3 border-b border-white/[0.06] pb-2">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <h1 className="truncate text-[15px] font-semibold tracking-wide text-zinc-100">
              Network PHY/Interrupts &amp; Safe Service Pruning
            </h1>
            {liveState && (
              <Tooltip
                side="bottom"
                content={`${liveState.nics.length} physical adapter(s), ${liveState.services.filter((s) => s.installed).length} curated services, ${liveState.tasks.filter((t) => t.installed).length} telemetry tasks detected`}
              >
                <span className="shrink-0 rounded-md border border-white/[0.08] bg-[#0c0b14] px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold text-zinc-300 tabular-nums">
                  {liveState.nics.length} NIC · {liveState.services.filter((s) => s.installed).length} SVC
                </span>
              </Tooltip>
            )}
          </div>
          <p className="mt-0.5 truncate text-[11px] text-zinc-400">
            Dynamically tune supported hardware NIC flags and safely disable telemetry services and scheduled tasks with full rollback snapshots.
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
                <span className="max-w-[130px] truncate">{lastSnapshotBanner.id}</span>
              </span>
            </Tooltip>
          )}
          <Tooltip
            side="bottom"
            content="Re-scan physical NIC NDI parameters, Windows service Start modes, and Task Scheduler states"
          >
            <button
              type="button"
              onClick={() => void loadState(true)}
              disabled={loading}
              className="inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-white/[0.09] bg-[#0c0b14] px-2.5 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-zinc-200 transition hover:border-purple-500/40 hover:bg-purple-500/10 disabled:opacity-50"
            >
              <RefreshCw className={`h-3 w-3 ${loading ? "animate-spin" : ""}`} />
              READ LIVE
            </button>
          </Tooltip>
        </div>
      </div>

      {/* Main 2-column zero-scroll console */}
      {liveState && (
        <div className="grid min-h-0 min-w-0 flex-1 grid-cols-12 gap-3 overflow-hidden">
          {/* LEFT COLUMN: Physical NIC PHY & Interrupts */}
          <section className="col-span-6 flex min-h-0 min-w-0 flex-col gap-2 overflow-hidden rounded-xl border border-white/[0.08] bg-[#0c0b14]/90 p-3">
            {/* Active Adapter Header */}
            <div className="flex shrink-0 flex-col gap-2 border-b border-white/[0.06] pb-2">
              <div className="flex min-w-0 items-center justify-between gap-2">
                <div className="flex min-w-0 items-center gap-2">
                  <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border border-purple-500/40 bg-purple-500/12 text-purple-300">
                    <Network className="h-3.5 w-3.5" />
                  </span>
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <span className="truncate text-[12px] font-semibold text-zinc-100">
                        {activeNic ? activeNic.name : "No Physical NIC Detected"}
                      </span>
                      {activeNic && (
                        <Tooltip
                          side="bottom"
                          content={
                            <div className="flex flex-col gap-0.5 font-mono-tech text-[10px]">
                              <span className="text-zinc-200">HKLM\{activeNic.reg_path}</span>
                              <span className="text-zinc-400">Component: {activeNic.component_id}</span>
                              {activeNic.net_cfg_instance_id && (
                                <span className="text-zinc-400">GUID: {activeNic.net_cfg_instance_id}</span>
                              )}
                            </div>
                          }
                        >
                          <Info className="h-3 w-3 shrink-0 text-purple-400/75" />
                        </Tooltip>
                      )}
                    </div>
                    {activeNic && (
                      <div className="flex items-center gap-2 font-mono-tech text-[9.5px] text-zinc-400">
                        <span>Driver {activeNic.driver_version}</span>
                        <span className="text-zinc-600">·</span>
                        <span>{activeNic.params.length} supported param(s)</span>
                      </div>
                    )}
                  </div>
                </div>
                <Tooltip
                  side="bottom"
                  content="Only physical PCI/USB adapters (NCF_PHYSICAL) are shown. TAP, Wintun, WireGuard, Hyper-V, and WAN Miniports are excluded."
                >
                  <span className="shrink-0 rounded-md border border-emerald-500/35 bg-emerald-500/10 px-1.5 py-0.5 font-mono-tech text-[9px] font-semibold uppercase text-emerald-300">
                    PHYSICAL
                  </span>
                </Tooltip>
              </div>

              {/* Adapter switcher when >1 physical NIC */}
              {liveState.nics.length > 1 && (
                <div className="flex flex-wrap items-center gap-1">
                  {liveState.nics.map((nic) => {
                    const active = nic.class_subkey === activeNic?.class_subkey;
                    return (
                      <button
                        key={nic.class_subkey}
                        type="button"
                        onClick={() => setSelectedNicKey(nic.class_subkey)}
                        className={`cursor-pointer truncate max-w-[240px] rounded-md border px-2 py-0.5 font-mono-tech text-[9.5px] font-semibold transition ${
                          active
                            ? "border-purple-400/65 bg-purple-600/25 text-purple-100"
                            : "border-white/[0.08] bg-[#08080e] text-zinc-400 hover:text-zinc-200"
                        }`}
                      >
                        {nic.name}
                      </button>
                    );
                  })}
                </div>
              )}
            </div>

            {/* Dynamic parameter cards (subtle internal scroll only when >5 params) */}
            <div className="lf-inner-scroll flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto pr-0.5">
              {!activeNic || activeNic.params.length === 0 ? (
                <div className="flex flex-1 items-center justify-center rounded-lg border border-dashed border-white/[0.08] px-4 text-center text-[11px] text-zinc-500">
                  No tunable NDI latency parameters were advertised by this adapter&apos;s driver.
                </div>
              ) : (
                activeNic.params.map((param) => {
                  const key = nicKey(activeNic.class_subkey, param.key);
                  const stagedVal = stagedNic[key] ?? param.current_value;
                  const dirty = stagedVal !== param.current_value;
                  const showOptions = buildDisplayOptions(param);

                  return (
                    <div
                      key={key}
                      className={`flex shrink-0 items-center justify-between gap-2.5 rounded-xl border bg-[#08080e] px-3 py-2 transition ${
                        dirty
                          ? "border-purple-500/65 shadow-[0_0_14px_rgba(147,51,234,0.16)]"
                          : "border-white/[0.07]"
                      }`}
                    >
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-1.5">
                          <span className="truncate text-[11.5px] font-semibold text-zinc-100">
                            {param.display_name}
                          </span>
                          <Tooltip
                            side="top"
                            content={
                              <div className="flex flex-col gap-0.5 font-mono-tech text-[10px]">
                                <span className="font-sans text-[10.5px] font-semibold text-zinc-100">
                                  {param.display_name}
                                </span>
                                <span className="text-purple-300">
                                  HKLM\{activeNic.reg_path}::{param.key}
                                </span>
                                <span className="text-zinc-400">
                                  Live: &quot;{param.current_value}&quot;
                                  {param.from_default ? " (driver default)" : ""}
                                  {param.default_value ? ` · Default: "${param.default_value}"` : ""}
                                </span>
                              </div>
                            }
                          >
                            <Info className="h-3 w-3 shrink-0 text-purple-400/75" />
                          </Tooltip>
                          {param.recommended_value === null ? (
                            <span className="shrink-0 rounded border border-white/[0.08] bg-white/[0.03] px-1.5 py-0.5 font-mono-tech text-[9.5px] uppercase text-zinc-400">
                              NEUTRAL
                            </span>
                          ) : (
                            <StatusRecBadge
                              isOptimal={param.current_value === param.recommended_value}
                              recLabel={compactOptionLabel(
                                param,
                                param.recommended_value,
                                param.options.find((o) => o.value === param.recommended_value)?.label ??
                                  param.recommended_value
                              )}
                            />
                          )}
                          {dirty && (
                            <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-purple-400 shadow-[0_0_8px_rgba(192,132,252,0.9)]" />
                          )}
                        </div>
                        <p className="mt-0.5 truncate text-[10px] text-zinc-400">
                          {param.description}
                        </p>
                      </div>

                      <RecSegmentedControl
                        value={stagedVal}
                        ariaLabel={param.display_name}
                        onChange={(nextVal) =>
                          setStagedNic((prev) => ({
                            ...prev,
                            [key]: nextVal,
                          }))
                        }
                        options={showOptions.map((opt) => ({
                          value: opt.value,
                          label: compactOptionLabel(param, opt.value, opt.label),
                          recommended: param.recommended_value === opt.value,
                          tooltip: `${opt.label} (REG_SZ "${opt.value}")`,
                        }))}
                      />
                    </div>
                  );
                })
              )}
            </div>
          </section>

          {/* RIGHT COLUMN: Background Services & Scheduled Tasks */}
          <section className="col-span-6 flex min-h-0 min-w-0 flex-col gap-2 overflow-hidden rounded-xl border border-white/[0.08] bg-[#0c0b14]/90 p-3">
            {/* Sub-tab switcher */}
            <div className="flex shrink-0 items-center justify-between gap-2 border-b border-white/[0.06] pb-2">
              <div
                role="tablist"
                aria-label="Services and scheduled tasks"
                className="inline-flex items-center rounded-lg border border-white/[0.09] bg-[#07060d] p-0.5"
              >
                <button
                  type="button"
                  role="tab"
                  aria-selected={rightTab === "services"}
                  onClick={() => setRightTab("services")}
                  className={`inline-flex cursor-pointer items-center gap-1.5 rounded-md px-3 py-1 text-[10px] font-semibold uppercase tracking-wider transition ${
                    rightTab === "services"
                      ? "border border-purple-400/65 bg-purple-600/25 text-purple-100 shadow-[0_0_12px_rgba(147,51,234,0.25)]"
                      : "border border-transparent text-zinc-400 hover:text-zinc-200"
                  }`}
                >
                  <Wrench className="h-3 w-3" />
                  SERVICES
                  <span className="font-mono-tech text-[9px] tabular-nums opacity-80">
                    {liveState.services.filter((s) => s.installed).length}
                  </span>
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={rightTab === "tasks"}
                  onClick={() => setRightTab("tasks")}
                  className={`inline-flex cursor-pointer items-center gap-1.5 rounded-md px-3 py-1 text-[10px] font-semibold uppercase tracking-wider transition ${
                    rightTab === "tasks"
                      ? "border border-purple-400/65 bg-purple-600/25 text-purple-100 shadow-[0_0_12px_rgba(147,51,234,0.25)]"
                      : "border border-transparent text-zinc-400 hover:text-zinc-200"
                  }`}
                >
                  <Clock className="h-3 w-3" />
                  SCHEDULED TASKS
                  <span className="font-mono-tech text-[9px] tabular-nums opacity-80">
                    {liveState.tasks.filter((t) => t.installed).length}
                  </span>
                </button>
              </div>
              <span className="font-mono-tech text-[9.5px] text-zinc-500">
                {rightTab === "services" ? "Start=4 disables" : "Locale-safe enum"}
              </span>
            </div>

            {/* Rows list */}
            <div className="lf-inner-scroll flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto pr-0.5">
              {rightTab === "services"
                ? liveState.services.map((svc) => {
                    const stagedEnabled = stagedServices[svc.name] ?? svc.enabled;
                    const dirty = svc.installed && stagedEnabled !== svc.enabled;
                    return (
                      <div
                        key={svc.name}
                        className={`flex shrink-0 items-center justify-between gap-2.5 rounded-xl border bg-[#08080e] px-3 py-2 transition ${
                          !svc.installed
                            ? "border-white/[0.04] opacity-55"
                            : dirty
                            ? "border-purple-500/65 shadow-[0_0_14px_rgba(147,51,234,0.16)]"
                            : "border-white/[0.07]"
                        }`}
                      >
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-1.5">
                            <span className="truncate text-[11.5px] font-semibold text-zinc-100">
                              {svc.display_name}
                            </span>
                            {svc.optional && (
                              <Tooltip
                                side="top"
                                content="Optional tweak — NOT included in LOAD RECOMMENDED. Disabling slows File Explorer & Start menu search."
                              >
                                <span className="inline-flex shrink-0 items-center gap-0.5 rounded border border-amber-500/45 bg-amber-500/12 px-1.5 py-0.5 font-mono-tech text-[8.5px] font-semibold uppercase text-amber-300">
                                  OPTIONAL
                                </span>
                              </Tooltip>
                            )}
                            <Tooltip
                              side="top"
                              content={
                                <div className="flex flex-col gap-0.5 font-mono-tech text-[10px]">
                                  <span className="text-purple-300">
                                    HKLM\{svc.reg_path}::Start
                                  </span>
                                  <span className="text-zinc-400">
                                    {svc.installed
                                      ? `Live Start=${svc.start_mode_raw} (Enable restores Start=${svc.default_enabled_start})`
                                      : "Service not installed on this Windows build"}
                                  </span>
                                </div>
                              }
                            >
                              <Info className="h-3 w-3 shrink-0 text-purple-400/75" />
                            </Tooltip>
                            {svc.installed && svc.recommended_disabled && !svc.optional && (
                              <StatusRecBadge
                                isOptimal={!svc.enabled}
                                recLabel="DISABLED"
                              />
                            )}
                            {dirty && (
                              <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-purple-400 shadow-[0_0_8px_rgba(192,132,252,0.9)]" />
                            )}
                          </div>
                          <p className="mt-0.5 truncate text-[10px] text-zinc-400">
                            {svc.description}
                          </p>
                        </div>

                        {svc.installed ? (
                          <RecSegmentedControl
                            value={stagedEnabled}
                            ariaLabel={svc.display_name}
                            onChange={(nextVal) =>
                              setStagedServices((prev) => ({
                                ...prev,
                                [svc.name]: nextVal,
                              }))
                            }
                            options={[
                              {
                                value: false,
                                label: "DISABLED",
                                recommended: svc.recommended_disabled && !svc.optional,
                                warning: svc.optional,
                              },
                              { value: true, label: "ENABLED" },
                            ]}
                          />
                        ) : (
                          <span className="shrink-0 rounded-md border border-white/[0.08] bg-white/[0.03] px-2 py-1 font-mono-tech text-[9px] text-zinc-500">
                            N/A
                          </span>
                        )}
                      </div>
                    );
                  })
                : liveState.tasks.map((task) => {
                    const stagedEnabled = stagedTasks[task.task_path] ?? task.enabled;
                    const dirty = task.installed && stagedEnabled !== task.enabled;
                    return (
                      <div
                        key={task.task_path}
                        className={`flex shrink-0 items-center justify-between gap-2.5 rounded-xl border bg-[#08080e] px-3 py-2 transition ${
                          !task.installed
                            ? "border-white/[0.04] opacity-55"
                            : dirty
                            ? "border-purple-500/65 shadow-[0_0_14px_rgba(147,51,234,0.16)]"
                            : "border-white/[0.07]"
                        }`}
                      >
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-1.5">
                            <span className="truncate text-[11.5px] font-semibold text-zinc-100">
                              {task.display_name}
                            </span>
                            <Tooltip
                              side="top"
                              content={
                                <div className="flex flex-col gap-0.5 font-mono-tech text-[10px]">
                                  <span className="text-purple-300">{task.task_path}</span>
                                  <span className="text-zinc-400">
                                    {task.installed
                                      ? `Live: ${task.enabled ? "ENABLED" : "DISABLED"}`
                                      : "Task not present on this Windows build"}
                                  </span>
                                </div>
                              }
                            >
                              <Info className="h-3 w-3 shrink-0 text-purple-400/75" />
                            </Tooltip>
                            {task.installed && task.recommended_disabled && (
                              <StatusRecBadge
                                isOptimal={!task.enabled}
                                recLabel="DISABLED"
                              />
                            )}
                            {dirty && (
                              <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-purple-400 shadow-[0_0_8px_rgba(192,132,252,0.9)]" />
                            )}
                          </div>
                          <p className="mt-0.5 truncate text-[10px] text-zinc-400">
                            {task.description}
                          </p>
                        </div>

                        {task.installed ? (
                          <RecSegmentedControl
                            value={stagedEnabled}
                            ariaLabel={task.display_name}
                            onChange={(nextVal) =>
                              setStagedTasks((prev) => ({
                                ...prev,
                                [task.task_path]: nextVal,
                              }))
                            }
                            options={[
                              {
                                value: false,
                                label: "DISABLED",
                                recommended: task.recommended_disabled,
                              },
                              { value: true, label: "ENABLED" },
                            ]}
                          />
                        ) : (
                          <span className="shrink-0 rounded-md border border-white/[0.08] bg-white/[0.03] px-2 py-1 font-mono-tech text-[9px] text-zinc-500">
                            N/A
                          </span>
                        )}
                      </div>
                    );
                  })}
            </div>

            {/* Locked bottom guardrail banner */}
            <Tooltip
              side="top"
              content={`Hard-locked allowlist enforced in preview & apply: ${liveState.protected_services.join(", ")}`}
            >
              <div className="flex shrink-0 items-center gap-2 rounded-lg border border-emerald-500/25 bg-emerald-500/8 px-2.5 py-1.5 text-[10px] text-emerald-200">
                <Lock className="h-3.5 w-3.5 shrink-0 text-emerald-400" />
                <span className="truncate font-medium">
                  Anti-Cheat (vgk/vgc/EAC/BattlEye) &amp; Core OS Services Protected
                </span>
              </div>
            </Tooltip>
          </section>
        </div>
      )}

      {/* Bottom Action Bar */}
      <footer className="flex shrink-0 min-w-0 items-center justify-between gap-3 rounded-xl border border-white/[0.08] bg-[#0c0b14]/90 px-3.5 py-2">
        <div className="flex min-w-0 items-center gap-2">
          <Tooltip
            side="top"
            content="Stages safe NIC latency flags + recommended telemetry services & tasks while leaving Windows Search (WSearch), RSS Queues, and Rx/Tx Buffers untouched."
          >
            <button
              type="button"
              onClick={handleLoadRecommended}
              className="inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-purple-500/35 bg-purple-500/10 px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-purple-200 transition hover:border-purple-400/55 hover:bg-purple-500/20"
            >
              <Sparkles className="h-3.5 w-3.5 text-purple-300" />
              LOAD RECOMMENDED
            </button>
          </Tooltip>
          <button
            type="button"
            onClick={handleResetStaged}
            disabled={stagedChangeCount === 0}
            className="inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-white/[0.09] bg-white/[0.03] px-2.5 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-zinc-300 transition hover:border-white/20 hover:bg-white/[0.06] disabled:cursor-not-allowed disabled:opacity-40"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            RESET STAGED
          </button>
          <span className="hidden truncate pl-1 text-[11px] text-zinc-400 xl:inline">
            {stagedChangeCount === 0
              ? "All staged NIC, service, and task settings match live state."
              : `${stagedChangeCount} change${stagedChangeCount === 1 ? "" : "s"} staged${hasNicStaged ? " · NIC restart available (no reboot)." : " · instant snapshot apply."}`}
          </span>
        </div>

        <button
          type="button"
          onClick={handleOpenPreview}
          disabled={previewLoading || stagedChangeCount === 0}
          className="inline-flex shrink-0 cursor-pointer items-center gap-2 rounded-lg bg-gradient-to-r from-purple-600 to-violet-600 px-4 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-white shadow-[0_0_20px_rgba(147,51,234,0.28)] transition hover:from-purple-500 hover:to-violet-500 disabled:cursor-not-allowed disabled:opacity-40 disabled:shadow-none"
        >
          {previewLoading ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          ) : (
            <ShieldCheck className="h-3.5 w-3.5" />
          )}
          PREVIEW &amp; APPLY ({stagedChangeCount}{" "}
          {stagedChangeCount === 1 ? "CHANGE" : "CHANGES"})
        </button>
      </footer>

      {/* Dry-Run Diff Modal */}
      {modalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-label="Dry-Run Network and Services Diff Preview"
        >
          <div className="flex max-h-[82vh] w-full max-w-3xl flex-col overflow-hidden rounded-2xl border border-purple-500/35 bg-[#0c0b14] shadow-[0_0_60px_rgba(147,51,234,0.2)]">
            <div className="flex shrink-0 items-center justify-between border-b border-white/[0.08] bg-[#08080e] px-5 py-3.5">
              <div>
                <h2 className="text-[14px] font-semibold text-zinc-100">
                  {applyResult
                    ? "Verification Report"
                    : "Dry-Run Network & Services Diff"}
                </h2>
                <p className="mt-0.5 text-[11px] text-zinc-400">
                  {applyResult
                    ? applyResult.snapshot_id
                      ? `Snapshot saved: ${applyResult.snapshot_id}${applyResult.nic_restart_message ? ` · ${applyResult.nic_restart_message}` : ""}`
                      : "No modifications were required."
                    : `Review exact registry keys and scheduled task states before applying (${previewData?.diffs.length ?? 0} item${(previewData?.diffs.length ?? 0) === 1 ? "" : "s"}).`}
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

            <div className="lf-inner-scroll flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-4">
              {!applyResult ? (
                <>
                  {isNative && !isAdmin && (previewData?.diffs.length ?? 0) > 0 && (
                    <div className="flex items-center gap-2 rounded-xl border border-amber-500/40 bg-amber-500/10 px-3.5 py-2.5 text-[11px] text-amber-200">
                      <AlertTriangle className="h-4 w-4 shrink-0 text-amber-400" />
                      <span>
                        Administrator elevation is required to modify NIC parameters, Windows services, and scheduled tasks.
                      </span>
                    </div>
                  )}

                  {previewData?.has_nic_changes && (
                    <label className="flex cursor-pointer items-center gap-2.5 rounded-xl border border-purple-500/35 bg-purple-500/10 px-3.5 py-2.5 text-[11.5px] text-purple-100">
                      <input
                        type="checkbox"
                        checked={restartNic}
                        onChange={(e) => setRestartNic(e.target.checked)}
                        className="h-4 w-4 accent-purple-500"
                      />
                      <span>
                        Restart modified NIC (~3s brief disconnect, no reboot)
                      </span>
                    </label>
                  )}

                  {!previewData || previewData.diffs.length === 0 ? (
                    <div className="flex items-center justify-center rounded-xl border border-dashed border-white/[0.1] py-10 text-[12px] text-zinc-400">
                      No differences detected — live settings match staged configuration.
                    </div>
                  ) : (
                    previewData.diffs.map((d, idx) => (
                      <div
                        key={idx}
                        className="flex flex-col gap-1.5 rounded-xl border border-white/[0.08] bg-[#08080e] px-3.5 py-2.5"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <div className="flex min-w-0 items-center gap-2">
                            <span className="shrink-0 rounded border border-purple-500/40 bg-purple-500/15 px-1.5 py-0.5 font-mono-tech text-[9px] font-bold text-purple-300">
                              {d.target.startsWith("TASK::") ? "TASK" : d.hive}
                            </span>
                            <span className="truncate text-[12px] font-semibold text-zinc-100">
                              {d.tweak_label}
                            </span>
                            <span className="truncate font-mono-tech text-[10px] text-zinc-400">
                              {d.value_name}
                            </span>
                          </div>
                        </div>
                        <div className="truncate font-mono-tech text-[10px] text-zinc-500">
                          {d.target.startsWith("TASK::") ? d.path : `${d.hive}\\${d.path}`}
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
                      <span
                        className={`shrink-0 rounded-md border px-2 py-0.5 font-mono-tech text-[9px] font-semibold uppercase ${
                          r.ok
                            ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                            : "border-rose-500/35 bg-rose-500/10 text-rose-300"
                        }`}
                      >
                        {r.status}
                      </span>
                    </div>
                  ))}
                </>
              )}
            </div>

            <div className="flex shrink-0 items-center justify-between border-t border-white/[0.08] bg-[#08080e] px-5 py-3">
              <span className="text-[11px] text-zinc-400">
                {applyResult
                  ? `${applyResult.results.filter((r) => r.ok).length}/${applyResult.results.length} verified read-after-write`
                  : "Pre-write JSON snapshot captures NIC values, service Start DWORDs, and task states."}
              </span>
              <div className="flex items-center gap-2">
                {!applyResult ? (
                  <>
                    <button
                      type="button"
                      onClick={() => setModalOpen(false)}
                      className="cursor-pointer rounded-lg border border-white/[0.1] px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-zinc-300 hover:bg-white/[0.06]"
                    >
                      CANCEL
                    </button>
                    <button
                      type="button"
                      onClick={handleConfirmApply}
                      disabled={applying || !previewData || previewData.diffs.length === 0}
                      className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-gradient-to-r from-purple-600 to-violet-600 px-4 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-white shadow-[0_0_20px_rgba(147,51,234,0.3)] transition hover:from-purple-500 hover:to-violet-500 disabled:opacity-45"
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
                    className="cursor-pointer rounded-lg bg-gradient-to-r from-purple-600 to-violet-600 px-4 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-white shadow-[0_0_16px_rgba(147,51,234,0.28)] hover:from-purple-500 hover:to-violet-500"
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
