import { formatStatus, Badge, StatusCheck, Button, Card, SegmentedControl, SettingControl, ToggleSwitch, DiffValue, useModalDismiss } from "./ui";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  Eraser,
  Gauge,
  Globe,
  Info,
  Loader2,
  Lock,
  Network,
  RefreshCw,
  Rocket,
  RotateCcw,
  ShieldCheck,
  Sparkles,
  Wrench,
  X,
  XCircle,
} from "lucide-react";
import type {
  ApplyNetworkServicesResult,
  DnsBenchmarkResult,
  DnsState,
  NetworkServicesDesired,
  NetworkServicesPreview,
  NetworkServicesState,
  NicInfo,
  NicParamInfo,
  PhysicalNicInfo,
} from "../types";
import {
  applyDnsPreset,
  applyNetworkServices,
  benchmarkDnsResolvers,
  flushDnsCache,
  getCachedDnsState,
  getCachedNetworkServicesState,
  getDnsState,
  getNetworkServicesState,
  previewNetworkServices,
} from "../lib/api";
import { Tooltip } from "./Tooltip";
import { StatusRecBadge } from "./TweakControls";

interface NetworkServicesViewProps {
  isAdmin: boolean;
  isNative: boolean;
  activeNics?: NicInfo[];
  cachedState?: NetworkServicesState | null;
  cachedDnsState?: DnsState | null;
  onStateChange?: (state: NetworkServicesState) => void;
  onDnsStateChange?: (state: DnsState) => void;
  onApplied: (result: ApplyNetworkServicesResult) => void;
  onSnapshotCreated?: () => void;
  onProfileDirty?: () => void;
  onNotify: (tone: "success" | "warning" | "error", message: string) => void;
}

type RightTab = "services" | "tasks" | "dns" | "startup";

function nicKey(classSubkey: string, paramKey: string): string {
  return `${classSubkey}::${paramKey}`;
}

function normalizeGuid(raw: string | null | undefined): string | null {
  if (!raw) return null;
  const cleaned = raw.trim().replace(/^\{|\}$/g, "").toUpperCase();
  return cleaned.length > 0 ? cleaned : null;
}

function isNicLinkUp(nic: PhysicalNicInfo, activeNics?: NicInfo[]): boolean {
  if (typeof nic.link_up === "boolean") {
    return nic.link_up;
  }
  if (!activeNics || activeNics.length === 0) return false;
  const nicGuid = normalizeGuid(nic.net_cfg_instance_id);
  const nicNameLower = nic.name.trim().toLowerCase();
  const matched = activeNics.find((a) => {
    const aGuid = normalizeGuid(a.interface_guid);
    if (nicGuid && aGuid && nicGuid === aGuid) return true;
    const descLower = (a.interface_description ?? "").trim().toLowerCase();
    return descLower.length > 0 && descLower === nicNameLower;
  });
  return matched?.status?.trim().toLowerCase() === "up";
}

/**
 * Selects the best initial NIC tab on load:
 * 1. The active ("Up") NIC adapter (if multiple are Up, prefers the first with > 0 NDI params).
 * 2. If none are Up (or status is unavailable), the first adapter advertising > 0 tunable NDI params.
 * 3. Fallback to the first physical adapter.
 */
function pickDefaultNicKey(
  nics: PhysicalNicInfo[],
  activeNics?: NicInfo[]
): string | null {
  if (nics.length === 0) return null;
  const upNics = nics.filter((n) => isNicLinkUp(n, activeNics));
  if (upNics.length === 1) {
    return upNics[0].class_subkey;
  }
  if (upNics.length > 1) {
    return (upNics.find((n) => n.params.length > 0) ?? upNics[0]).class_subkey;
  }
  return (nics.find((n) => n.params.length > 0) ?? nics[0]).class_subkey;
}

function compactOptionLabel(param: NicParamInfo, value: string, rawLabel: string): string {
  const lower = rawLabel
    .trim()
    .toLowerCase()
    .replace(/\u0307/g, "")
    .replace(/ı/g, "i");
  if (
    lower === "disabled" ||
    lower === "deaktiviert" ||
    lower === "off" ||
    lower === "aus" ||
    lower === "devre dişi" ||
    lower === "devre disi" ||
    lower === "kapali" ||
    lower === "désactivé" ||
    lower === "desactive" ||
    lower === "deshabilitado" ||
    lower === "disabilitato" ||
    lower === "wyłączone" ||
    lower === "desativado"
  ) {
    return "Off";
  }
  if (
    lower === "enabled" ||
    lower === "aktiviert" ||
    lower === "on" ||
    lower === "ein" ||
    lower === "etkin" ||
    lower === "etkinleştirildi" ||
    lower === "etkinlestirildi" ||
    lower === "açik" ||
    lower === "acik" ||
    lower === "activé" ||
    lower === "habilitado" ||
    lower === "abilitato" ||
    lower === "włączone" ||
    lower === "ativado"
  ) {
    return "On";
  }
  if (
    lower.includes("rx & tx") ||
    lower.includes("rx und tx") ||
    lower.includes("rx ve tx") ||
    lower.includes("rx et tx") ||
    lower.includes("rx y tx")
  ) {
    return "RX+TX";
  }
  if (
    lower.includes("rx enabled") ||
    lower.includes("rx aktiviert") ||
    lower.includes("rx etkin") ||
    lower.includes("rx activ") ||
    lower.includes("rx habilit")
  ) {
    return "RX";
  }
  if (
    lower.includes("tx enabled") ||
    lower.includes("tx aktiviert") ||
    lower.includes("tx etkin") ||
    lower.includes("tx activ") ||
    lower.includes("tx habilit")
  ) {
    return "TX";
  }
  if (param.category === "flow_control") {
    if (value === "0") return "Off";
    if (value === "1") return "TX";
    if (value === "2") return "RX";
    if (value === "3") return "RX+TX";
  }
  if (param.category === "rss_queues" || param.category === "buffers") {
    return value;
  }
  if (rawLabel.length > 10) return rawLabel.slice(0, 10);
  return rawLabel;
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
  activeNics,
  cachedState = null,
  cachedDnsState = null,
  onStateChange,
  onDnsStateChange,
  onApplied,
  onSnapshotCreated,
  onProfileDirty,
  onNotify,
}: NetworkServicesViewProps) {
  const initialCached = useMemo(
    () => cachedState ?? getCachedNetworkServicesState(),
    [cachedState]
  );
  const initialDnsCached = useMemo(
    () => cachedDnsState ?? getCachedDnsState(),
    [cachedDnsState]
  );
  const mountedRef = useRef(true);
  const reqSeqRef = useRef(0);
  const dnsReqSeqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
  const [liveState, setLiveState] = useState<NetworkServicesState | null>(
    () => initialCached
  );
  const [dnsState, setDnsState] = useState<DnsState | null>(() => initialDnsCached);
  const [dnsLoading, setDnsLoading] = useState(false);
  const [dnsBenchmark, setDnsBenchmark] = useState<DnsBenchmarkResult | null>(null);
  const [benchmarkingDns, setBenchmarkingDns] = useState(false);
  const [dohEnabled, setDohEnabled] = useState(true);
  const [applyingDnsPresetId, setApplyingDnsPresetId] = useState<string | null>(null);
  const [flushingDns, setFlushingDns] = useState(false);
  const [selectedNicKey, setSelectedNicKey] = useState<string | null>(() =>
    initialCached ? pickDefaultNicKey(initialCached.nics, activeNics) : null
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
  const [stagedStartup, setStagedStartup] = useState<Record<string, boolean>>(() => {
    const nextStartup: Record<string, boolean> = {};
    if (initialCached?.startup_entries) {
      for (const e of initialCached.startup_entries) {
        nextStartup[e.id] = e.enabled;
      }
    }
    return nextStartup;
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
    const nextStartup: Record<string, boolean> = {};
    for (const e of state.startup_entries ?? []) {
      nextStartup[e.id] = e.enabled;
    }
    setStagedNic(nextNic);
    setStagedServices(nextSvc);
    setStagedTasks(nextTasks);
    setStagedStartup(nextStartup);
    setSelectedNicKey((prev) =>
      prev && state.nics.some((n) => n.class_subkey === prev)
        ? prev
        : pickDefaultNicKey(state.nics, activeNics)
    );
  }, [activeNics]);

  const loadDns = useCallback(async (forceRefresh = false) => {
    const seq = ++dnsReqSeqRef.current;
    setDnsLoading(true);
    try {
      const ds = await getDnsState(forceRefresh);
      if (!mountedRef.current || seq !== dnsReqSeqRef.current) return;
      onDnsStateChange?.(ds);
      setDnsState(ds);
    } catch (err) {
      if (!mountedRef.current || seq !== dnsReqSeqRef.current) return;
      onNotify(
        "error",
        err instanceof Error ? err.message : "Failed to read adapter DNS configuration."
      );
    } finally {
      if (mountedRef.current && seq === dnsReqSeqRef.current) {
        setDnsLoading(false);
      }
    }
  }, [onDnsStateChange, onNotify]);

  const loadState = useCallback(async (forceRefresh = false) => {
    const seq = ++reqSeqRef.current;
    setLoading(true);
    try {
      const [s, ds] = await Promise.all([
        getNetworkServicesState(forceRefresh),
        getDnsState(forceRefresh).catch(() => null),
      ]);
      if (!mountedRef.current || seq !== reqSeqRef.current) return;
      onStateChange?.(s);
      if (ds) onDnsStateChange?.(ds);
      hydrate(s);
      if (ds) setDnsState(ds);
    } catch (err) {
      if (!mountedRef.current || seq !== reqSeqRef.current) return;
      onNotify(
        "error",
        err instanceof Error
          ? err.message
          : "Failed to scan physical NIC parameters, services, and scheduled tasks."
      );
    } finally {
      if (mountedRef.current && seq === reqSeqRef.current) {
        setLoading(false);
      }
    }
  }, [hydrate, onDnsStateChange, onNotify, onStateChange]);

  useEffect(() => {
    if (!initialCached) {
      void loadState(false);
    } else if (!initialDnsCached) {
      void loadDns(false);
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

  const activeDnsAdapter = useMemo(() => {
    if (!dnsState || dnsState.adapters.length === 0) return null;
    const nicGuid = normalizeGuid(activeNic?.net_cfg_instance_id);
    if (nicGuid) {
      const matched = dnsState.adapters.find(
        (a) => normalizeGuid(a.interface_guid) === nicGuid
      );
      if (matched) return matched;
    }
    return (
      dnsState.adapters.find((a) => a.link_up) ?? dnsState.adapters[0]
    );
  }, [activeNic?.net_cfg_instance_id, dnsState]);

  const handleBenchmarkDns = useCallback(async () => {
    setBenchmarkingDns(true);
    try {
      const curIp = activeDnsAdapter?.ipv4_servers[0] ?? null;
      const res = await benchmarkDnsResolvers(curIp);
      setDnsBenchmark(res);
      const fastest = res.results.find((r) => r.id === res.fastest_id);
      if (fastest && fastest.median_ms !== null) {
        onNotify(
          "success",
          `DNS benchmark complete: fastest ${fastest.name} (${fastest.median_ms.toFixed(1)} ms median).`
        );
      } else {
        onNotify("warning", "DNS benchmark completed, but resolvers did not respond to UDP probes.");
      }
    } catch (err) {
      onNotify(
        "error",
        err instanceof Error ? err.message : "DNS benchmark failed."
      );
    } finally {
      setBenchmarkingDns(false);
    }
  }, [activeDnsAdapter?.ipv4_servers, onNotify]);

  const handleApplyDnsPreset = useCallback(
    async (presetId: string, presetName: string) => {
      if (!activeDnsAdapter) {
        onNotify("error", "No physical network adapter available for DNS configuration.");
        return;
      }
      if (isNative && !isAdmin) {
        onNotify(
          "warning",
          "Administrator elevation is required to modify DNS servers and DoH templates."
        );
        return;
      }
      setApplyingDnsPresetId(presetId);
      try {
        const stamp = new Date().toISOString().slice(11, 19);
        const wantDoh = presetId !== "dhcp" && dohEnabled && Boolean(dnsState?.doh_supported);
        const res = await applyDnsPreset(
          activeDnsAdapter.interface_index,
          presetId,
          wantDoh,
          `DNS: ${presetName} (${stamp} UTC)`
        );
        setDnsState(res.updated_state);
        onDnsStateChange?.(res.updated_state);
        if (res.snapshot_id) {
          setLastSnapshotBanner({
            id: res.snapshot_id,
            verified: res.all_verified,
          });
          onSnapshotCreated?.();
        }
        onProfileDirty?.();
        if (res.all_verified) {
          onNotify(
            res.doh_warning ? "warning" : "success",
            res.doh_warning
              ? `DNS switched to ${presetName} · ${res.doh_warning}`
              : `DNS switched to ${presetName}${wantDoh ? " (DoH + UDP fallback)" : ""} & cache flushed.`
          );
        } else {
          const msg = res.results[0]?.message ?? "DNS readback verification failed.";
          onNotify("warning", msg);
        }
      } catch (err) {
        onNotify(
          "error",
          err instanceof Error ? err.message : "Failed to apply DNS preset."
        );
      } finally {
        setApplyingDnsPresetId(null);
      }
    },
    [activeDnsAdapter, dnsState?.doh_supported, dohEnabled, isAdmin, isNative, onDnsStateChange, onNotify, onProfileDirty, onSnapshotCreated]
  );

  const handleFlushDns = useCallback(async () => {
    setFlushingDns(true);
    try {
      const res = await flushDnsCache();
      onNotify(res.ok ? "success" : "warning", res.message);
    } catch (err) {
      onNotify(
        "error",
        err instanceof Error ? err.message : "Failed to flush DNS resolver cache."
      );
    } finally {
      setFlushingDns(false);
    }
  }, [onNotify]);

  const desiredPayload = useMemo<NetworkServicesDesired>(() => {
    if (!liveState) {
      return { nic_edits: [], service_edits: [], task_edits: [], startup_edits: [] };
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

    const startup_edits = (liveState.startup_entries ?? [])
      .filter(
        (e) =>
          !e.protected &&
          stagedStartup[e.id] !== undefined &&
          stagedStartup[e.id] !== e.enabled
      )
      .map((e) => ({ scope: e.scope, name: e.name, enabled: stagedStartup[e.id] }));

    return { nic_edits, service_edits, task_edits, startup_edits };
  }, [liveState, stagedNic, stagedServices, stagedStartup, stagedTasks]);

  const stagedChangeCount =
    desiredPayload.nic_edits.length +
    desiredPayload.service_edits.length +
    desiredPayload.task_edits.length +
    (desiredPayload.startup_edits?.length ?? 0);

  const startupTaggedCount = useMemo(
    () =>
      (liveState?.startup_entries ?? []).filter(
        (e) => e.tag === "bloat" || e.tag === "peripheral_suite"
      ).length,
    [liveState?.startup_entries]
  );

  const hasNicStaged = desiredPayload.nic_edits.length > 0;

  const stagedCountByNic = useMemo(() => {
    const counts: Record<string, number> = {};
    for (const edit of desiredPayload.nic_edits) {
      counts[edit.class_subkey] = (counts[edit.class_subkey] ?? 0) + 1;
    }
    return counts;
  }, [desiredPayload.nic_edits]);

  const handleLoadRecommended = useCallback(() => {
    if (!liveState) return;
    let newlyStaged = 0;

    const nextNic = { ...stagedNic };
    for (const n of liveState.nics) {
      for (const p of n.params) {
        if (p.recommended_value !== null) {
          const k = nicKey(n.class_subkey, p.key);
          if (nextNic[k] !== p.recommended_value) {
            nextNic[k] = p.recommended_value;
            newlyStaged++;
          }
        }
      }
    }

    const nextServices = { ...stagedServices };
    for (const s of liveState.services) {
      // WSearch is optional — strictly leave it untouched!
      if (s.installed && s.recommended_disabled && !s.optional) {
        if (nextServices[s.name] !== false) {
          nextServices[s.name] = false;
          newlyStaged++;
        }
      }
    }

    const nextTasks = { ...stagedTasks };
    for (const t of liveState.tasks) {
      if (t.installed && t.recommended_disabled) {
        if (nextTasks[t.task_path] !== false) {
          nextTasks[t.task_path] = false;
          newlyStaged++;
        }
      }
    }

    setStagedNic(nextNic);
    setStagedServices(nextServices);
    setStagedTasks(nextTasks);

    if (newlyStaged === 0) {
      onNotify("success", "All recommended NIC, service, and task settings are already staged or live.");
    } else {
      onNotify(
        "success",
        `Staged recommended low-latency profile (${newlyStaged} adjustment${newlyStaged === 1 ? "" : "s"}). Windows Search & Startup apps left untouched.`
      );
    }
  }, [liveState, onNotify, stagedNic, stagedServices, stagedTasks]);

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
        if (shouldRestart && !res.nic_restarted && res.nic_restart_message) {
          onNotify(
            "warning",
            `Applied ${res.results.length} change(s), but NIC restart failed: ${res.nic_restart_message}`
          );
        } else {
          onNotify(
            "success",
            `Applied & verified ${res.results.length} change(s)${res.nic_restarted ? " · modified NIC restarted." : "."}`
          );
        }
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

  useModalDismiss(modalOpen, applying, () => setModalOpen(false));

  if (loading && !liveState) {
    return (
      <div className="flex h-full min-h-0 min-w-0 w-full items-center justify-center gap-2 text-[12px] text-zinc-400">
        <Loader2 className="h-4 w-4 animate-spin text-violet-400" />
        Discovering physical NIC driver parameters, services, and scheduled tasks...
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col gap-2.5 overflow-hidden">
      {/* Header strip */}
      <div className="mafius-header flex shrink-0 min-w-0 items-center justify-between gap-3">
        <div className="min-w-0">
          <h1 className="truncate">
            Network PHY/Interrupts &amp; Safe Service Pruning
          </h1>
          <p className="mafius-desc mt-0.5">
            Dynamically tune supported hardware NIC flags and safely disable telemetry services and scheduled tasks with full rollback snapshots.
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
                <span className="font-mono max-w-[130px] truncate">{lastSnapshotBanner.id}</span>
              </Badge>
            </Tooltip>
          )}
          <Tooltip
            side="bottom"
            content="Re-scan physical NIC NDI parameters, Windows service Start modes, and Task Scheduler states"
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

      {/* Main 2-column zero-scroll console */}
      {liveState && (
        <div className="grid min-h-0 min-w-0 flex-1 grid-cols-12 gap-3 overflow-hidden">
          {/* LEFT COLUMN: Physical NIC PHY & Interrupts */}
          <section className="col-span-6 flex min-h-0 min-w-0 flex-col gap-2 overflow-hidden">
            {/* Active Adapter Header */}
            <div className="flex shrink-0 flex-col gap-2 px-0.5">
              <div className="flex min-w-0 items-center justify-between gap-2">
                <div className="flex min-w-0 items-center gap-2">
                  <span className="mafius-icon-well text-violet-300">
                    <Network className="h-3.5 w-3.5" />
                  </span>
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <span className="mafius-title">
                        {activeNic ? activeNic.name : "No Physical NIC Detected"}
                      </span>
                      {activeNic && (
                        <Tooltip
                          side="bottom"
                          content={
                            <div className="flex flex-col gap-0.5 font-sans tabular-nums text-[10px]">
                              <span className="font-sans text-zinc-300">
                                Physical adapter. TAP, Wintun, WireGuard, Hyper-V, and WAN Miniports are excluded.
                              </span>
                              <span className="font-mono text-zinc-200">HKLM\{activeNic.reg_path}</span>
                              <span className="text-zinc-400">Component: {activeNic.component_id}</span>
                              {activeNic.net_cfg_instance_id && (
                                <span className="text-zinc-400">GUID: {activeNic.net_cfg_instance_id}</span>
                              )}
                            </div>
                          }
                        >
                          <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                        </Tooltip>
                      )}
                    </div>
                    {activeNic && (
                      <div className="flex items-center gap-2 font-sans tabular-nums text-[9.5px] text-zinc-400">
                        <span>Driver {activeNic.driver_version}</span>
                        <span className="text-zinc-600">·</span>
                        <span>{activeNic.params.length} supported param(s)</span>
                      </div>
                    )}
                  </div>
                </div>
              </div>

              {/* Adapter switcher when >1 physical NIC */}
              {liveState.nics.length > 1 && (
                <SegmentedControl ariaLabel="Adapter" value={activeNic?.class_subkey ?? ""} onChange={setSelectedNicKey}
                  options={liveState.nics.map(nic => {
                    const count = stagedCountByNic[nic.class_subkey] ?? 0;
                    const pending = nic.class_subkey !== activeNic?.class_subkey && count > 0;
                    return {
                      value: nic.class_subkey,
                      label: <><span className="font-sans text-[12px] font-medium normal-case tracking-normal">{nic.name}</span>{pending && <Badge tone="accent">{count}</Badge>}</>,
                      tooltip: pending ? count + " staged changes pending on " + nic.name : undefined,
                    };
                  })} />
              )}
            </div>

            {/* Dynamic parameter cards (subtle internal scroll only when >5 params) */}
            <div className="mafius-inner-scroll mafius-list-fade flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto pr-0.5 pb-3">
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
                    <Card
                      key={key}
                      className={`mafius-tweak-row shrink-0 px-3 py-2 ${
                        dirty ? "border-violet-500/60" : ""
                      }`}
                    >
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                          <span className="mafius-title">
                            {param.display_name}
                          </span>
                          {param.recommended_value !== null && (
                            param.current_value === param.recommended_value ? <StatusCheck /> : (
                              <StatusRecBadge
                                isOptimal={false}
                                recLabel={compactOptionLabel(
                                  param,
                                  param.recommended_value,
                                  param.options.find((o) => o.value === param.recommended_value)?.label ??
                                    param.recommended_value
                                )}
                              />
                            )
                          )}
                          <Tooltip
                            side="top"
                            content={
                              <div className="flex flex-col gap-0.5 font-sans tabular-nums text-[10px]">
                                <span className="font-sans text-[10.5px] font-semibold text-zinc-100">
                                  {param.display_name}
                                </span>
                                <span className="font-mono text-violet-300">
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
                            <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                          </Tooltip>
                          {dirty && (
                            <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-violet-400 shadow-[0_0_8px_rgba(192,132,252,0.9)]" />
                          )}
                        </div>
                        <p className="mafius-desc mt-0.5">
                          {param.description}
                        </p>
                      </div>

                      <SettingControl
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
                    </Card>
                  );
                })
              )}
            </div>
          </section>

          {/* RIGHT COLUMN: Background Services, Scheduled Tasks, DNS/DoH & Startup */}
          <section className="col-span-6 flex min-h-0 min-w-0 flex-col gap-2 overflow-hidden">
            <SegmentedControl fullWidth ariaLabel="Services, tasks, DNS, and startup" value={rightTab}
              onChange={tab => {
                setRightTab(tab);
                if (tab === "dns" && !dnsState && !dnsLoading) void loadDns(false);
              }}
              options={[
                { value: "services", label: <><Wrench size={12} /> Services <span className="font-sans tabular-nums">{liveState.services.filter(s => s.installed).length}</span></>, recommended: desiredPayload.service_edits.length > 0 },
                { value: "tasks", label: <><Clock size={12} /> Tasks <span className="font-sans tabular-nums">{liveState.tasks.filter(t => t.installed).length}</span></>, recommended: desiredPayload.task_edits.length > 0 },
                { value: "dns", label: <><Globe size={12} /> DNS</> },
                { value: "startup", label: <><Rocket size={12} /> Startup <span className="font-sans tabular-nums">{(liveState.startup_entries ?? []).length}</span></>, recommended: (desiredPayload.startup_edits?.length ?? 0) > 0 },
              ]} />

            {/* Rows list */}
            <div className="mafius-inner-scroll flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto pr-0.5">
              {rightTab === "dns" ? (
                <div className="flex min-h-0 flex-1 flex-col gap-1.5">
                  {/* Active DNS + Benchmark + Flush Bar */}
                  <Card className="flex shrink-0 flex-col gap-1.5 px-3 py-2">
                    <div className="flex min-w-0 items-center justify-between gap-2">
                      <div className="flex min-w-0 items-center gap-1.5">
                        <span className="truncate text-[11.5px] font-semibold text-zinc-200">
                          {activeDnsAdapter
                            ? activeDnsAdapter.ipv4_dhcp
                              ? <>DHCP ({activeDnsAdapter.ipv4_servers.length ? <code>{activeDnsAdapter.ipv4_servers[0]}</code> : "Automatic"})</>
                              : <code>{activeDnsAdapter.ipv4_servers.join(", ")}</code>
                            : dnsLoading
                            ? "Reading DNS..."
                            : "No active adapter"}
                        </span>
                        {activeDnsAdapter?.doh_enabled && (
                          <Badge tone="ok">
                            DoH
                          </Badge>
                        )}
                        <Tooltip
                          side="bottom"
                          content="DNS improves domain lookup speed, launcher responsiveness, and CDN/patch routing — it does not lower in-game UDP server ping."
                        >
                          <Info className="h-3 w-3 shrink-0 text-violet-400/80" />
                        </Tooltip>
                      </div>

                      <div className="flex shrink-0 items-center gap-1.5">
                        <Tooltip
                          side="bottom"
                          content="Send 3 concurrent pure-Rust UDP DNS probes per resolver (1200ms timeout) to measure median lookup RTT"
                        >
                          <Button
                            onClick={() => void handleBenchmarkDns()}
                            disabled={benchmarkingDns}
                            className="!h-6 !px-2 !text-[10.5px]"
                          >
                            {benchmarkingDns ? (
                              <Loader2 className="h-3 w-3 animate-spin text-violet-300" />
                            ) : (
                              <Gauge className="h-3 w-3 text-violet-300" />
                            )}
                            <span>{benchmarkingDns ? "Probing..." : "Benchmark"}</span>
                          </Button>
                        </Tooltip>
                        <Tooltip
                          side="bottom"
                          content="Flush the local Windows DNS resolver cache immediately (dnsapi.dll)"
                        >
                          <Button
                            onClick={() => void handleFlushDns()}
                            disabled={flushingDns}
                            className="!h-6 !px-2 !text-[10.5px]"
                          >
                            {flushingDns ? (
                              <Loader2 className="h-3 w-3 animate-spin" />
                            ) : (
                              <Eraser className="h-3 w-3 text-zinc-400" />
                            )}
                            <span>Flush DNS</span>
                          </Button>
                        </Tooltip>
                      </div>
                    </div>

                    {/* Win11 DoH Toggle Row */}
                    <div className="flex items-center justify-between gap-2 border-t border-white/[0.06] pt-1.5">
                      <div className="flex min-w-0 items-center gap-1.5">
                        <span className="text-[11px] font-medium text-zinc-300">
                          Win11 DoH
                        </span>
                        <span className="truncate text-[10px] text-zinc-500">
                          Encrypted preferred · UDP fallback
                        </span>
                        <Tooltip
                          side="top"
                          content="Registers native Win11 DoH templates with autoupgrade=yes and udpfallback=yes so strict firewalls or captive portals never break internet. Never edits undocumented DohFlags blobs."
                        >
                          <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                        </Tooltip>
                      </div>
                      <ToggleSwitch
                        checked={dohEnabled}
                        ariaLabel="Native Win11 DoH encrypted preferred with UDP fallback"
                        disabled={!dnsState?.doh_supported}
                        onChange={(v) => setDohEnabled(v)}
                        tooltip={dohEnabled ? "Standard unencrypted UDP/TCP DNS only" : "Encrypted preferred · UDP fallback (autoupgrade=yes udpfallback=yes)"}
                      />
                    </div>
                  </Card>

                  {/* Preset Cards */}
                  {(dnsState?.presets ?? []).map((preset) => {
                    const isDhcp = preset.id === "dhcp";
                    const isActive =
                      activeDnsAdapter?.active_preset_id === preset.id &&
                      (isDhcp ||
                        !dnsState?.doh_supported ||
                        activeDnsAdapter?.doh_enabled === dohEnabled);
                    const isBasePresetMatch =
                      activeDnsAdapter?.active_preset_id === preset.id;
                    const benchItem = dnsBenchmark?.results.find((r) =>
                      isDhcp ? r.id === "current" : r.id === preset.id
                    );
                    const isFastest =
                      Boolean(benchItem) &&
                      dnsBenchmark?.fastest_id === benchItem?.id;
                    const isApplyingThis = applyingDnsPresetId === preset.id;

                    return (
                      <Card
                        key={preset.id}
                        className={`flex shrink-0 items-center justify-between gap-2 px-3 py-1.5 ${
                          isBasePresetMatch ? "border-violet-500/45" : ""
                        }`}
                      >
                        <div className="min-w-0">
                          <div className="flex min-w-0 items-center gap-1.5">
                            <span className="truncate text-[12px] font-semibold text-zinc-100">
                              {preset.name}
                            </span>
                            <Tooltip
                              side="top"
                              content={
                                <div className="flex flex-col gap-0.5 font-sans tabular-nums text-[10px]">
                                  <span className="font-sans text-[10.5px] font-semibold text-zinc-100">
                                    {preset.name}
                                  </span>
                                  <span className="font-sans text-zinc-300">
                                    {preset.description}
                                  </span>
                                  {preset.ipv4.length > 0 && (
                                    <span className="text-violet-300">
                                      IPv4: <code>{preset.ipv4.join(", ")}</code>
                                    </span>
                                  )}
                                  {preset.ipv6.length > 0 && (
                                    <span className="text-zinc-400">
                                      IPv6: <code>{preset.ipv6.join(", ")}</code>
                                    </span>
                                  )}
                                  {preset.doh_template && (
                                    <span className="text-emerald-300">
                                      DoH: {preset.doh_template}
                                    </span>
                                  )}
                                </div>
                              }
                            >
                              <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                            </Tooltip>
                          </div>
                          <div className="truncate font-sans tabular-nums text-[9.5px] text-zinc-400">
                            {isDhcp
                              ? "Resets IPv4 & IPv6 DNS to DHCP on selected adapter"
                              : <><code>{preset.ipv4.join(" · ")}</code>{preset.ipv6.length > 0 && " · IPv6"}</>}
                          </div>
                        </div>

                        <div className="flex shrink-0 items-center gap-2">
                          {benchItem && (
                            <Tooltip
                              side="top"
                              content={
                                benchItem.median_ms !== null
                                  ? `UDP ${dnsBenchmark?.domain}: median ${benchItem.median_ms.toFixed(
                                      1
                                    )} ms · min ${(benchItem.min_ms ?? benchItem.median_ms).toFixed(
                                      1
                                    )} ms (${benchItem.probes_ok}/${benchItem.probes_sent} probes)`
                                  : `No UDP DNS reply from ${benchItem.server_ip} (${benchItem.probes_ok}/${benchItem.probes_sent} probes)`
                              }
                            >
                              <Badge
                                tone={benchItem.median_ms === null ? "danger" : isFastest ? "ok" : "neutral"}
                              >
                                {benchItem.median_ms !== null
                                  ? `${benchItem.median_ms.toFixed(1)} ms`
                                  : "Timeout"}
                              </Badge>
                            </Tooltip>
                          )}

                          {isActive ? (
                            <Badge tone="ok">
                              <CheckCircle2 className="h-3 w-3" />
                              Active
                            </Badge>
                          ) : (
                            <Tooltip
                              side="left"
                              content={`Apply ${preset.name} to ${
                                activeDnsAdapter?.adapter_name ?? "selected adapter"
                              } (records snapshot for rollback)`}
                            >
                              <Button
                                onClick={() =>
                                  void handleApplyDnsPreset(preset.id, preset.name)
                                }
                                disabled={
                                  applyingDnsPresetId !== null || !activeDnsAdapter
                                }
                                className="!h-6 !px-2.5 !text-[10.5px]"
                              >
                                {isApplyingThis ? (
                                  <Loader2 className="h-3 w-3 animate-spin text-violet-300" />
                                ) : null}
                                <span>
                                  {isApplyingThis
                                    ? "Saving..."
                                    : isBasePresetMatch
                                    ? "Update DoH"
                                    : "Apply"}
                                </span>
                              </Button>
                            </Tooltip>
                          )}
                        </div>
                      </Card>
                    );
                  })}
                </div>
              ) : rightTab === "startup" ? (
                <div className="flex min-h-0 flex-1 flex-col gap-1.5">
                  <Card className="flex shrink-0 items-center justify-between gap-2 px-3 py-1.5 text-[10.5px] text-zinc-400">
                    <span className="truncate">
                      Non-destructive <span className="font-mono text-zinc-300">StartupApproved</span> toggles — original Run paths stay intact.
                    </span>
                    <Tooltip
                      side="top"
                      content="Load recommended NEVER disables user startup apps. Toggle entries explicitly and apply through Snapshot Preview."
                    >
                      <span className="inline-flex shrink-0 items-center gap-1 font-medium text-amber-300/90">
                        {startupTaggedCount > 0 ? `${startupTaggedCount} tagged` : "Manual only"}
                        <Info className="h-3 w-3 text-violet-400/75" />
                      </span>
                    </Tooltip>
                  </Card>
                  {(liveState.startup_entries ?? []).length === 0 ? (
                    <div className="flex flex-1 items-center justify-center rounded-lg border border-dashed border-white/[0.08] px-4 text-center text-[11px] text-zinc-500">
                      No registry Run startup entries discovered across HKCU / HKLM / WOW6432Node.
                    </div>
                  ) : (
                    (liveState.startup_entries ?? []).map((entry) => {
                      const stagedEnabled = stagedStartup[entry.id] ?? entry.enabled;
                      const dirty = !entry.protected && stagedEnabled !== entry.enabled;
                      const scopeLabel =
                        entry.scope === "hklm_run32"
                          ? "HKLM32"
                          : entry.scope === "hklm_run"
                          ? "HKLM"
                          : "HKCU";
                      const rawHex = entry.approved_raw
                        ? entry.approved_raw
                            .map((b) => b.toString(16).toUpperCase().padStart(2, "0"))
                            .join(" ")
                        : "absent (enabled)";
                      return (
                        <Card
                          key={entry.id}
                          className={`flex shrink-0 items-center justify-between gap-2 px-3 py-1.5 ${
                            dirty ? "border-violet-500/60" : ""
                          } ${entry.protected ? "opacity-80" : ""}`}
                        >
                          <div className="min-w-0 flex-1">
                            <div className="flex min-w-0 flex-wrap items-center gap-1.5">
                              <span className="truncate text-[12px] font-semibold text-zinc-100">
                                {entry.name}
                              </span>
                              <Badge tone="neutral">
                                {scopeLabel}
                              </Badge>
                              {entry.protected ? (
                                <Tooltip
                                  side="top"
                                  content={`Hard-protected: ${entry.tag_reason ?? "Anti-cheat / Security / Core Audio"}. Never toggleable.`}
                                >
                                  <Badge tone="neutral">
                                    <Lock className="h-2.5 w-2.5" />
                                    Protected
                                  </Badge>
                                </Tooltip>
                              ) : entry.tag === "bloat" || entry.tag === "peripheral_suite" ? (
                                <Tooltip
                                  side="top"
                                  content={entry.tag_reason ?? "Known background overlay/RGB suite."}
                                >
                                  <Badge
                                    tone="warn"
                                  >
                                    {entry.tag_label ?? "Overlay / RGB"}
                                  </Badge>
                                </Tooltip>
                              ) : null}
                              {dirty && (
                                <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-violet-400 shadow-[0_0_8px_rgba(192,132,252,0.9)]" />
                              )}
                            </div>
                            <Tooltip
                              side="top"
                              className="block max-w-full"
                              content={
                                <div className="flex flex-col gap-0.5 font-sans tabular-nums text-[10px]">
                                  <span className="break-all text-zinc-200">
                                    Run: <code>{entry.command}</code>
                                  </span>
                                  <span className="break-all text-violet-300">
                                    <code>{entry.hive}\{entry.approval_path}::{entry.name}</code>
                                  </span>
                                  <span className="text-zinc-400">
                                    <code>StartupApproved: {rawHex}</code>
                                  </span>
                                </div>
                              }
                            >
                              <div className="truncate font-mono text-[9.5px] text-zinc-500">
                                {entry.command}
                              </div>
                            </Tooltip>
                          </div>

                          {entry.protected ? (
                            <Tooltip
                              side="left"
                              content={`Read-only: ${entry.tag_reason ?? "Protected system or anti-cheat startup entry"}`}
                            >
                              <Badge tone="neutral">
                                <Lock className="h-3 w-3 text-emerald-400" />
                                Locked
                              </Badge>
                            </Tooltip>
                          ) : (
                            <ToggleSwitch
                              checked={stagedEnabled}
                              ariaLabel={`Startup entry ${entry.name}`}
                              onChange={(nextVal) =>
                                setStagedStartup((prev) => ({
                                  ...prev,
                                  [entry.id]: nextVal,
                                }))
                              }
                              tooltip={stagedEnabled ? "Writes StartupApproved [03 00 ...] — keeps Run path intact" : "Writes StartupApproved [02 00 ...] — Task Manager native"}
                            />
                          )}
                        </Card>
                      );
                    })
                  )}
                </div>
              ) : rightTab === "services"
                ? liveState.services.map((svc) => {
                    const stagedEnabled = stagedServices[svc.name] ?? svc.enabled;
                    const dirty = svc.installed && stagedEnabled !== svc.enabled;
                    return (
                      <Card
                        key={svc.name}
                        className={`mafius-tweak-row shrink-0 px-3 py-2 ${
                          !svc.installed ? "opacity-55" : dirty ? "border-violet-500/60" : ""
                        }`}
                      >
                        <div className="min-w-0">
                          <div className="flex items-center gap-1.5">
                            <span className="mafius-title">
                              {svc.display_name}
                            </span>
                            {svc.optional && (
                              <Tooltip
                                side="top"
                                content="Optional tweak — NOT included in Load recommended. Disabling slows File Explorer & Start menu search."
                              >
                                <Badge tone="neutral">
                                  Optional
                                </Badge>
                              </Tooltip>
                            )}
                            {svc.installed && svc.recommended_disabled && !svc.optional && (
                              !svc.enabled ? <StatusCheck /> : (
                                <StatusRecBadge
                                  isOptimal={false}
                                  recLabel="Disabled"
                                />
                              )
                            )}
                            <Tooltip
                              side="top"
                              content={
                                <div className="flex flex-col gap-0.5 font-sans tabular-nums text-[10px]">
                                  <span className="font-mono text-violet-300">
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
                              <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                            </Tooltip>
                            {dirty && (
                              <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-violet-400 shadow-[0_0_8px_rgba(192,132,252,0.9)]" />
                            )}
                          </div>
                          <p className="mafius-desc mt-0.5">
                            {svc.description}
                          </p>
                        </div>

                        {svc.installed ? (
                          <ToggleSwitch
                            checked={stagedEnabled}
                            ariaLabel={svc.display_name}
                            onChange={(nextVal) =>
                              setStagedServices((prev) => ({
                                ...prev,
                                [svc.name]: nextVal,
                              }))
                            }
                          />
                        ) : (
                          <Badge tone="neutral">
                            N/A
                          </Badge>
                        )}
                      </Card>
                    );
                  })
                : liveState.tasks.map((task) => {
                    const stagedEnabled = stagedTasks[task.task_path] ?? task.enabled;
                    const dirty = task.installed && stagedEnabled !== task.enabled;
                    return (
                      <Card
                        key={task.task_path}
                        className={`mafius-tweak-row shrink-0 px-3 py-2 ${
                          !task.installed ? "opacity-55" : dirty ? "border-violet-500/60" : ""
                        }`}
                      >
                        <div className="min-w-0">
                          <div className="flex items-center gap-1.5">
                            <span className="mafius-title">
                              {task.display_name}
                            </span>
                            {task.installed && task.recommended_disabled && (
                              !task.enabled ? <StatusCheck /> : (
                                <StatusRecBadge
                                  isOptimal={false}
                                  recLabel="Disabled"
                                />
                              )
                            )}
                            <Tooltip
                              side="top"
                              content={
                                <div className="flex flex-col gap-0.5 font-sans tabular-nums text-[10px]">
                                  <span className="font-mono text-violet-300">{task.task_path}</span>
                                  <span className="text-zinc-400">
                                    {task.installed
                                      ? `Live: ${task.enabled ? "Enabled" : "Disabled"}`
                                      : "Task not present on this Windows build"}
                                  </span>
                                </div>
                              }
                            >
                              <Info className="h-3 w-3 shrink-0 text-violet-400/75" />
                            </Tooltip>
                            {dirty && (
                              <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-violet-400 shadow-[0_0_8px_rgba(192,132,252,0.9)]" />
                            )}
                          </div>
                          <p className="mafius-desc mt-0.5">
                            {task.description}
                          </p>
                        </div>

                        {task.installed ? (
                          <ToggleSwitch
                            checked={stagedEnabled}
                            ariaLabel={task.display_name}
                            onChange={(nextVal) =>
                              setStagedTasks((prev) => ({
                                ...prev,
                                [task.task_path]: nextVal,
                              }))
                            }
                          />
                        ) : (
                          <Badge tone="neutral">
                            N/A
                          </Badge>
                        )}
                      </Card>
                    );
                  })}
            </div>

            {/* Locked bottom guardrail banner */}
            <Tooltip
              side="top"
              content={`Hard-locked allowlist enforced in preview & apply: ${liveState.protected_services.join(", ")}`}
            >
              <div className="flex shrink-0 items-center gap-1.5 px-0.5 text-[10.5px] text-zinc-500">
                <Lock className="h-3.5 w-3.5 shrink-0 text-emerald-400" />
                <span>
                  Anti-Cheat (vgk/vgc/EAC/BattlEye) &amp; Core OS Services Protected
                </span>
              </div>
            </Tooltip>
          </section>
        </div>
      )}

      {/* Bottom Action Bar */}
      <footer className="mafius-dock min-w-0">
        <div className="flex min-w-0 items-center gap-2">
          <Tooltip
            side="top"
            content="Stages safe NIC latency flags + recommended telemetry services & tasks while leaving Windows Search (WSearch), RSS Queues, Rx/Tx Buffers, and ALL Startup entries untouched."
          >
            <Button
              disabled={applying || previewLoading}
              onClick={handleLoadRecommended}
              className="shrink-0"
            >
              <Sparkles className="h-3.5 w-3.5 text-violet-300" />
              Load recommended
            </Button>
          </Tooltip>
          <Button variant="ghost"
            onClick={handleResetStaged}
            disabled={stagedChangeCount === 0 || applying || previewLoading}
            className="shrink-0"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            Reset staged
          </Button>
          <span className="hidden truncate pl-1 text-[11px] text-zinc-400 xl:inline">
            {stagedChangeCount === 0
              ? "All staged NIC, service, and task settings match live state."
              : `${stagedChangeCount} change${stagedChangeCount === 1 ? "" : "s"} staged${hasNicStaged ? " · NIC restart available (no reboot)." : " · instant snapshot apply."}`}
          </span>
        </div>

        <Button variant={stagedChangeCount > 0 ? "primary" : "secondary"}
          type="button"
          onClick={handleOpenPreview}
          disabled={previewLoading || stagedChangeCount === 0}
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
          aria-label="Dry-Run Network and Services Diff Preview"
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
                  {isNative &&
                    !isAdmin &&
                    (previewData?.diffs.some(
                      (d) => d.hive !== "HKCU" || d.target.startsWith("TASK::")
                    ) ??
                      false) && (
                      <div className="flex items-center gap-2 rounded-xl border border-amber-500/40 bg-amber-500/10 px-3.5 py-2.5 text-[11px] text-amber-200">
                        <AlertTriangle className="h-4 w-4 shrink-0 text-amber-400" />
                        <span>
                          Administrator elevation is required to modify NIC parameters, Windows services, scheduled tasks, or HKLM startup approvals.
                        </span>
                      </div>
                    )}

                  {previewData?.has_nic_changes && (
                    <label className="flex cursor-pointer items-center gap-2.5 rounded-xl border border-violet-500/35 bg-violet-500/10 px-3.5 py-2.5 text-[11.5px] text-violet-100">
                      <input
                        type="checkbox"
                        checked={restartNic}
                        disabled={applying}
                        onChange={(e) => setRestartNic(e.target.checked)}
                        className="h-4 w-4 accent-violet-500 disabled:opacity-50"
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
                        className="flex flex-col gap-1.5 rounded-xl border border-white/[0.08] bg-raised px-3.5 py-2.5"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <div className="flex min-w-0 items-center gap-2">
                            <Badge tone="accent">
                              {d.target.startsWith("TASK::") ? "Task" : d.hive}
                            </Badge>
                            <span className="truncate text-[12px] font-semibold text-zinc-100">
                              {d.tweak_label}
                            </span>
                            <span className="truncate font-mono text-[10px] text-zinc-400">
                              {d.value_name}
                            </span>
                          </div>
                        </div>
                        <div className="truncate font-mono text-[10px] text-zinc-500">
                          {d.target.startsWith("TASK::") ? d.path : `${d.hive}\\${d.path}`}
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
                      <Badge
                        tone={r.ok ? "ok" : "danger"}
                      >
                        {formatStatus(r.status)}
                      </Badge>
                    </div>
                  ))}
                </>
              )}
            </div>

            <div className="flex shrink-0 items-center justify-between border-t border-white/[0.08] bg-raised px-5 py-3">
              <span className="text-[11px] text-zinc-400">
                {applyResult
                  ? `${applyResult.results.filter((r) => r.ok).length}/${applyResult.results.length} verified read-after-write`
                  : "Pre-write JSON snapshot captures NIC values, service Start DWORDs, task states, and StartupApproved bytes."}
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
                      disabled={applying || !previewData || previewData.diffs.length === 0}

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
