import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  AppWindow,
  ArchiveRestore,
  Check,
  CheckCircle2,
  Clock,
  Cog,
  Database,
  FileText,
  Folder,
  Gamepad2,
  KeyRound,
  Link2,
  Loader2,
  Lock,
  Package,
  Play,
  RefreshCw,
  RotateCcw,
  Search,
  ShieldCheck,
  Trash2,
  X,
} from "lucide-react";
import type {
  AppSource,
  CleanupOptions,
  CleanupReport,
  Confidence,
  InstalledApp,
  LeftoverItem,
  LeftoverKind,
  LeftoverScanResult,
  ScanDepth,
  UninstallerBackupSummary,
  UninstallLaunchResult,
} from "../types";
import {
  cleanAppLeftovers,
  getAppIcons,
  getCachedAppIcons,
  getCachedInstalledApps,
  getCachedUninstallerBackups,
  listInstalledApps,
  listUninstallerBackups,
  restoreUninstallerRegistryBackup,
  runNativeUninstaller,
  scanAppLeftovers,
} from "../lib/api";
import {
  Badge,
  Button,
  Card,
  SegmentedControl,
  ToggleSwitch,
  useModalDismiss,
} from "./ui";
import { Tooltip } from "./Tooltip";

interface AppUninstallerViewProps {
  isAdmin: boolean;
  isNative: boolean;
  cachedApps?: InstalledApp[] | null;
  cachedBackups?: UninstallerBackupSummary[] | null;
  onAppsChange?: (apps: InstalledApp[]) => void;
  onBackupsChange?: (backups: UninstallerBackupSummary[]) => void;
  onBusyChange?: (busy: boolean) => void;
  onNotify: (tone: "success" | "warning" | "error", message: string) => void;
}

type SourceFilter = "all" | "desktop" | "steam" | "windows_app";
type SortBy = "name" | "size" | "date";
type LeftoverCategoryFilter = "all" | "files" | "registry" | "services";

type FlowStep =
  | { kind: "confirm_risk"; app: InstalledApp }
  | { kind: "native"; app: InstalledApp; requestedRestorePoint: boolean }
  | {
      kind: "review";
      app: InstalledApp;
      depth: ScanDepth;
      snapshotApps: InstalledApp[];
      afterUninstall: boolean;
    }
  | { kind: "report"; app: InstalledApp; report: CleanupReport };

function normalizeFsForNesting(raw: string): string {
  return raw
    .trim()
    .replace(/\//g, "\\")
    .replace(/^\\\\\?\\/, "")
    .replace(/\\+$/, "")
    .toLowerCase();
}

function formatSizeKb(kb: number | null): string {
  if (kb === null || kb <= 0) return "—";
  if (kb >= 1_048_576) return `${(kb / 1_048_576).toFixed(2)} GB`;
  if (kb >= 1024) return `${(kb / 1024).toFixed(1)} MB`;
  return `${kb} KB`;
}

function formatBytes(bytes: number | null, truncated = false): string {
  if (bytes === null) return "—";
  const plus = truncated ? "+" : "";
  if (bytes >= 1_073_741_824) {
    return `${(bytes / 1_073_741_824).toFixed(2)}${plus} GB`;
  }
  if (bytes >= 1_048_576) {
    return `${(bytes / 1_048_576).toFixed(1)}${plus} MB`;
  }
  if (bytes >= 1024) {
    return `${(bytes / 1024).toFixed(1)}${plus} KB`;
  }
  return `${bytes}${plus} B`;
}

function formatTimestampSafe(raw: string): string {
  const dt = new Date(raw);
  if (Number.isNaN(dt.getTime())) return raw;
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${dt.getUTCFullYear()}-${pad(dt.getUTCMonth() + 1)}-${pad(
    dt.getUTCDate()
  )} ${pad(dt.getUTCHours())}:${pad(dt.getUTCMinutes())} UTC`;
}

function sourceShortLabel(source: AppSource): string {
  switch (source) {
    case "Win32Machine":
      return "Desktop";
    case "Win32User":
      return "User";
    case "Steam":
      return "Steam";
    case "WindowsApp":
      return "AppX";
  }
}

function sourceLongLabel(source: AppSource): string {
  switch (source) {
    case "Win32Machine":
      return "Desktop (Machine)";
    case "Win32User":
      return "Desktop (User)";
    case "Steam":
      return "Steam";
    case "WindowsApp":
      return "Windows App";
  }
}

function AppIcon({
  src,
  source,
  size,
}: {
  src?: string;
  source: AppSource;
  size: "sm" | "lg";
}) {
  const boxClass =
    size === "lg"
      ? "h-8 w-8 rounded-lg"
      : "h-6 w-6 rounded-md";
  const iconClass = size === "lg" ? "h-4 w-4" : "h-3.5 w-3.5";

  if (src) {
    return (
      <img
        src={src}
        alt=""
        aria-hidden="true"
        className={`${boxClass} shrink-0 object-contain`}
      />
    );
  }

  return (
    <span
      aria-hidden="true"
      className={`${boxClass} flex shrink-0 items-center justify-center border border-white/[0.08] bg-white/[0.04] text-zinc-400`}
    >
      {source === "Steam" ? (
        <Gamepad2 className={iconClass} />
      ) : source === "WindowsApp" ? (
        <AppWindow className={iconClass} />
      ) : (
        <Package className={iconClass} />
      )}
    </span>
  );
}

function leftoverCategoryOf(item: LeftoverItem): Exclude<LeftoverCategoryFilter, "all"> {
  if (
    item.kind === "RegistryKey" ||
    item.kind === "RegistryValue" ||
    (item.kind === "StartupEntry" && item.hive !== null)
  ) {
    return "registry";
  }
  if (item.kind === "Service" || item.kind === "ScheduledTask") {
    return "services";
  }
  return "files";
}

function LeftoverKindIcon({ kind }: { kind: LeftoverKind }) {
  const cls = "h-3.5 w-3.5 shrink-0 text-zinc-400";
  switch (kind) {
    case "Directory":
      return <Folder className={cls} />;
    case "File":
      return <FileText className={cls} />;
    case "Shortcut":
      return <Link2 className={cls} />;
    case "RegistryKey":
      return <Database className={cls} />;
    case "RegistryValue":
      return <KeyRound className={cls} />;
    case "Service":
      return <Cog className={cls} />;
    case "ScheduledTask":
      return <Clock className={cls} />;
    case "StartupEntry":
      return <Play className={cls} />;
  }
}

function confidenceTone(c: Confidence): "ok" | "neutral" | "warn" {
  if (c === "High") return "ok";
  if (c === "Medium") return "neutral";
  return "warn";
}

function formatLeftoverDisplayPath(item: LeftoverItem): string {
  const base = item.hive ? `${item.hive}\\${item.path}` : item.path;
  return item.value_name ? `${base}::${item.value_name}` : base;
}

const DEFAULT_CLEANUP_OPTIONS: CleanupOptions = {
  move_to_recycle_bin: true,
  create_registry_backup: true,
  schedule_reboot_for_locked: true,
};

export function AppUninstallerView({
  isAdmin,
  isNative,
  cachedApps = null,
  cachedBackups = null,
  onAppsChange,
  onBackupsChange,
  onBusyChange,
  onNotify,
}: AppUninstallerViewProps) {
  const initialApps = useMemo(
    () => cachedApps ?? getCachedInstalledApps(),
    [cachedApps]
  );
  const initialBackups = useMemo(
    () => cachedBackups ?? getCachedUninstallerBackups(),
    [cachedBackups]
  );

  const [apps, setApps] = useState<InstalledApp[] | null>(() => initialApps);
  const [backups, setBackups] = useState<UninstallerBackupSummary[]>(
    () => initialBackups ?? []
  );
  const [icons, setIcons] = useState<Record<string, string>>(() => ({
    ...getCachedAppIcons(),
  }));
  const [loading, setLoading] = useState(() => initialApps === null);
  const [searchQuery, setSearchQuery] = useState("");
  const [sourceFilter, setSourceFilter] = useState<SourceFilter>("all");
  const [sortBy, setSortBy] = useState<SortBy>("name");
  const [selectedId, setSelectedId] = useState<string>("");

  // Inspector controls
  const [createRestorePointFirst, setCreateRestorePointFirst] = useState(true);
  const [scanDepth, setScanDepth] = useState<ScanDepth>("Moderate");

  // Uninstall & Leftover Flow Modal state
  const [flow, setFlow] = useState<FlowStep | null>(null);
  const [launchingNative, setLaunchingNative] = useState(false);
  const [launchResult, setLaunchResult] =
    useState<UninstallLaunchResult | null>(null);
  const [launchError, setLaunchError] = useState<string | null>(null);

  const [scanningLeftovers, setScanningLeftovers] = useState(false);
  const [scanResult, setScanResult] = useState<LeftoverScanResult | null>(null);
  const [scanError, setScanError] = useState<string | null>(null);
  const [leftoverFilter, setLeftoverFilter] =
    useState<LeftoverCategoryFilter>("all");
  const [selectedLeftoverIds, setSelectedLeftoverIds] = useState<Set<string>>(
    () => new Set()
  );
  const [cleanupOptions, setCleanupOptions] = useState<CleanupOptions>(
    DEFAULT_CLEANUP_OPTIONS
  );
  const [cleaningLeftovers, setCleaningLeftovers] = useState(false);

  // Registry Backups Modal state
  const [backupsOpen, setBackupsOpen] = useState(false);
  const [confirmRestoreId, setConfirmRestoreId] = useState<string | null>(null);
  const [restoringId, setRestoringId] = useState<string | null>(null);

  const mountedRef = useRef(true);
  const reqSeqRef = useRef(0);
  const backupsSeqRef = useRef(0);
  const iconSeqRef = useRef(0);
  const flowSeqRef = useRef(0);
  const flowBusyRef = useRef(false);
  const restoreBusyRef = useRef(false);
  const attemptedIconsRef = useRef<Set<string>>(
    new Set(Object.keys(getCachedAppIcons()))
  );

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      onBusyChange?.(false);
    };
  }, [onBusyChange]);

  const loadApps = useCallback(
    async (forceRefresh = false) => {
      const seq = ++reqSeqRef.current;
      setLoading(true);
      try {
        const list = await listInstalledApps(forceRefresh);
        if (!mountedRef.current || seq !== reqSeqRef.current) return;
        onAppsChange?.(list);
        setApps(list);
      } catch (err) {
        if (!mountedRef.current || seq !== reqSeqRef.current) return;
        onNotify(
          "error",
          err instanceof Error
            ? err.message
            : "Failed to enumerate installed applications."
        );
      } finally {
        if (mountedRef.current && seq === reqSeqRef.current) {
          setLoading(false);
        }
      }
    },
    [onAppsChange, onNotify]
  );

  const loadBackups = useCallback(
    async (forceRefresh = false) => {
      const seq = ++backupsSeqRef.current;
      try {
        const list = await listUninstallerBackups(forceRefresh);
        if (!mountedRef.current || seq !== backupsSeqRef.current) return;
        onBackupsChange?.(list);
        setBackups(list);
      } catch {
        // Non-blocking: backup list failure should not break app inventory
      }
    },
    [onBackupsChange]
  );

  useEffect(() => {
    if (initialApps === null) {
      void loadApps(false);
    }
    if (initialBackups === null) {
      void loadBackups(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Lazy-load app icons asynchronously in batches after apps load
  useEffect(() => {
    if (!apps || apps.length === 0) return;
    const pending = apps.filter((a) => !attemptedIconsRef.current.has(a.id));
    if (pending.length === 0) return;

    const seq = ++iconSeqRef.current;
    const BATCH_SIZE = 24;

    void (async () => {
      for (let i = 0; i < pending.length; i += BATCH_SIZE) {
        if (!mountedRef.current || seq !== iconSeqRef.current) return;
        const batch = pending.slice(i, i + BATCH_SIZE);
        try {
          const fetched = await getAppIcons(
            batch.map((a) => [a.id, a.display_icon, a.install_location])
          );
          if (!mountedRef.current || seq !== iconSeqRef.current) return;
          for (const item of batch) {
            attemptedIconsRef.current.add(item.id);
          }
          if (Object.keys(fetched).length > 0) {
            setIcons((prev) => ({ ...prev, ...fetched }));
          }
        } catch {
          if (!mountedRef.current || seq !== iconSeqRef.current) return;
          for (const item of batch) {
            attemptedIconsRef.current.add(item.id);
          }
        }
      }
    })();
  }, [apps]);

  const flowBusy = launchingNative || scanningLeftovers || cleaningLeftovers;
  const anyModalBusy = flowBusy || restoringId !== null;
  const modalOpen = flow !== null || backupsOpen;

  useEffect(() => {
    onBusyChange?.(anyModalBusy);
  }, [anyModalBusy, onBusyChange]);

  const handleRescan = useCallback(() => {
    if (flow !== null || backupsOpen || anyModalBusy) return;
    void loadApps(true);
    void loadBackups(true);
  }, [anyModalBusy, backupsOpen, flow, loadApps, loadBackups]);

  const sourceCounts = useMemo(() => {
    const list = apps ?? [];
    let desktop = 0;
    let steam = 0;
    let windowsApp = 0;
    for (const a of list) {
      if (a.source === "Win32Machine" || a.source === "Win32User") desktop++;
      else if (a.source === "Steam") steam++;
      else if (a.source === "WindowsApp") windowsApp++;
    }
    return { all: list.length, desktop, steam, windowsApp };
  }, [apps]);

  const filteredApps = useMemo(() => {
    const list = apps ?? [];
    const q = searchQuery.trim().toLowerCase();
    const filtered = list.filter((a) => {
      if (sourceFilter === "desktop") {
        if (a.source !== "Win32Machine" && a.source !== "Win32User") return false;
      } else if (sourceFilter === "steam") {
        if (a.source !== "Steam") return false;
      } else if (sourceFilter === "windows_app") {
        if (a.source !== "WindowsApp") return false;
      }
      if (!q) return true;
      return (
        a.display_name.toLowerCase().includes(q) ||
        (a.publisher?.toLowerCase().includes(q) ?? false) ||
        (a.install_location?.toLowerCase().includes(q) ?? false)
      );
    });

    const sorted = [...filtered];
    if (sortBy === "size") {
      sorted.sort(
        (a, b) =>
          (b.estimated_size_kb ?? -1) - (a.estimated_size_kb ?? -1) ||
          a.display_name.localeCompare(b.display_name)
      );
    } else if (sortBy === "date") {
      sorted.sort((a, b) => {
        const da = a.install_date ?? "";
        const db = b.install_date ?? "";
        return db.localeCompare(da) || a.display_name.localeCompare(b.display_name);
      });
    } else {
      sorted.sort((a, b) => a.display_name.localeCompare(b.display_name));
    }
    return sorted;
  }, [apps, searchQuery, sourceFilter, sortBy]);

  const totalFilteredKb = useMemo(() => {
    let sum = 0;
    for (const a of filteredApps) {
      if (a.estimated_size_kb && a.estimated_size_kb > 0) {
        sum += a.estimated_size_kb;
      }
    }
    return sum;
  }, [filteredApps]);

  const selectedApp = useMemo(() => {
    if (filteredApps.length === 0) return null;
    return filteredApps.find((a) => a.id === selectedId) ?? filteredApps[0];
  }, [filteredApps, selectedId]);

  const closeFlow = useCallback(() => {
    if (flowBusy || flowBusyRef.current) return;
    const wasReport = flow?.kind === "report";
    flowSeqRef.current += 1;
    setFlow(null);
    setLaunchResult(null);
    setLaunchError(null);
    setScanResult(null);
    setScanError(null);
    setLeftoverFilter("all");
    setSelectedLeftoverIds(new Set());
    if (wasReport) {
      void loadApps(true);
      void loadBackups(true);
    }
  }, [flow, flowBusy, loadApps, loadBackups]);

  useModalDismiss(flow !== null, flowBusy, closeFlow);
  useModalDismiss(backupsOpen, restoringId !== null, () => {
    if (restoreBusyRef.current) return;
    setBackupsOpen(false);
    setConfirmRestoreId(null);
  });

  const runLeftoverScan = useCallback(
    async (app: InstalledApp, depth: ScanDepth, afterUninstall: boolean) => {
      if (flowBusyRef.current || restoreBusyRef.current) return;
      flowBusyRef.current = true;
      const seq = ++flowSeqRef.current;
      const snapshotApps = [...(apps ?? [])];
      setFlow({ kind: "review", app, depth, snapshotApps, afterUninstall });
      setScanningLeftovers(true);
      setScanResult(null);
      setScanError(null);
      setLeftoverFilter("all");
      setSelectedLeftoverIds(new Set());
      setCleanupOptions(DEFAULT_CLEANUP_OPTIONS);
      try {
        const res = await scanAppLeftovers(app, depth, snapshotApps);
        if (!mountedRef.current || seq !== flowSeqRef.current) return;
        setScanResult(res);
        setSelectedLeftoverIds(
          afterUninstall
            ? new Set(
                res.items.filter((it) => it.default_selected).map((it) => it.id)
              )
            : new Set()
        );
      } catch (err) {
        if (!mountedRef.current || seq !== flowSeqRef.current) return;
        setScanError(
          err instanceof Error ? err.message : "Leftover scan failed."
        );
      } finally {
        if (seq === flowSeqRef.current) {
          flowBusyRef.current = false;
          if (mountedRef.current) {
            setScanningLeftovers(false);
          }
        }
      }
    },
    [apps]
  );

  const startUninstallFlow = useCallback(
    async (app: InstalledApp) => {
      if (flowBusyRef.current || restoreBusyRef.current) return;
      flowBusyRef.current = true;
      const seq = ++flowSeqRef.current;
      const shouldCreateRp =
        createRestorePointFirst && (!isNative || isAdmin);
      setFlow({
        kind: "native",
        app,
        requestedRestorePoint: shouldCreateRp,
      });
      setLaunchingNative(true);
      setLaunchResult(null);
      setLaunchError(null);
      setScanResult(null);
      setScanError(null);
      setSelectedLeftoverIds(new Set());
      try {
        const res = await runNativeUninstaller(app, shouldCreateRp, false);
        if (!mountedRef.current || seq !== flowSeqRef.current) return;
        setLaunchResult(res);
      } catch (err) {
        if (!mountedRef.current || seq !== flowSeqRef.current) return;
        setLaunchError(
          err instanceof Error
            ? err.message
            : "Failed to launch native uninstaller."
        );
      } finally {
        if (seq === flowSeqRef.current) {
          flowBusyRef.current = false;
          if (mountedRef.current) {
            setLaunchingNative(false);
          }
        }
      }
    },
    [createRestorePointFirst, isAdmin, isNative]
  );

  const handleRequestUninstall = useCallback(
    (app: InstalledApp) => {
      if (flowBusyRef.current || restoreBusyRef.current) return;
      if (app.risk_warning) {
        setLaunchResult(null);
        setLaunchError(null);
        setScanResult(null);
        setScanError(null);
        setFlow({ kind: "confirm_risk", app });
        return;
      }
      void startUninstallFlow(app);
    },
    [startUninstallFlow]
  );

  const handleCleanSelected = useCallback(async () => {
    if (flowBusyRef.current || restoreBusyRef.current) return;
    if (!flow || flow.kind !== "review" || !scanResult) return;
    const chosen = scanResult.items.filter((it) =>
      selectedLeftoverIds.has(it.id)
    );
    if (chosen.length === 0) return;

    flowBusyRef.current = true;
    const seq = ++flowSeqRef.current;
    setCleaningLeftovers(true);
    try {
      const report = await cleanAppLeftovers(
        flow.app,
        chosen,
        flow.snapshotApps,
        cleanupOptions
      );
      if (!mountedRef.current || seq !== flowSeqRef.current) return;
      setFlow({ kind: "report", app: flow.app, report });
      const totalHandled =
        report.recycled_count +
        report.deleted_count +
        report.scheduled_on_reboot.length;
      if (report.failed.length > 0) {
        onNotify(
          "warning",
          `Cleaned ${totalHandled} item(s) with ${report.failed.length} failure(s).`
        );
      } else {
        onNotify(
          "success",
          `Cleaned ${totalHandled} leftover item(s) (${formatBytes(
            report.reclaimed_bytes
          )} reclaimed).`
        );
      }
    } catch (err) {
      if (!mountedRef.current || seq !== flowSeqRef.current) return;
      onNotify(
        "error",
        err instanceof Error ? err.message : "Leftover cleanup failed."
      );
    } finally {
      if (seq === flowSeqRef.current) {
        flowBusyRef.current = false;
        if (mountedRef.current) {
          setCleaningLeftovers(false);
        }
      }
    }
  }, [cleanupOptions, flow, onNotify, scanResult, selectedLeftoverIds]);

  const handleFinishReport = useCallback(() => {
    if (flowBusy || flowBusyRef.current) return;
    flowSeqRef.current += 1;
    setFlow(null);
    setLaunchResult(null);
    setLaunchError(null);
    setScanResult(null);
    setScanError(null);
    setLeftoverFilter("all");
    setSelectedLeftoverIds(new Set());
    void loadApps(true);
    void loadBackups(true);
  }, [flowBusy, loadApps, loadBackups]);

  const handleRestoreBackup = useCallback(
    async (backup: UninstallerBackupSummary) => {
      if (restoreBusyRef.current || flowBusyRef.current) return;
      restoreBusyRef.current = true;
      setRestoringId(backup.id);
      try {
        const msg = await restoreUninstallerRegistryBackup(backup.id);
        if (!mountedRef.current) return;
        setConfirmRestoreId(null);
        onNotify("success", msg);
      } catch (err) {
        if (!mountedRef.current) return;
        onNotify(
          "error",
          err instanceof Error
            ? err.message
            : "Failed to restore registry backup."
        );
      } finally {
        restoreBusyRef.current = false;
        if (mountedRef.current) {
          setRestoringId(null);
        }
      }
    },
    [onNotify]
  );

  // Leftover review derived metrics
  const leftoverCounts = useMemo(() => {
    const items = scanResult?.items ?? [];
    let files = 0;
    let registry = 0;
    let services = 0;
    for (const it of items) {
      const cat = leftoverCategoryOf(it);
      if (cat === "files") files++;
      else if (cat === "registry") registry++;
      else services++;
    }
    return { all: items.length, files, registry, services };
  }, [scanResult]);

  const visibleLeftovers = useMemo(() => {
    const items = scanResult?.items ?? [];
    if (leftoverFilter === "all") return items;
    return items.filter((it) => leftoverCategoryOf(it) === leftoverFilter);
  }, [scanResult, leftoverFilter]);

  const selectedSummary = useMemo(() => {
    const items = scanResult?.items ?? [];
    const selectedItems = items.filter((it) => selectedLeftoverIds.has(it.id));
    const selectedDirPaths = selectedItems
      .filter((it) => it.kind === "Directory")
      .map((it) => normalizeFsForNesting(it.path))
      .filter(Boolean);

    let bytes = 0;
    for (const it of selectedItems) {
      if (it.size_bytes === null) continue;
      if (
        it.kind === "Directory" ||
        it.kind === "File" ||
        it.kind === "Shortcut" ||
        (it.kind === "StartupEntry" && it.hive === null)
      ) {
        const norm = normalizeFsForNesting(it.path);
        const nestedUnderSelectedDir = selectedDirPaths.some(
          (dir) => norm.length > dir.length && norm.startsWith(`${dir}\\`)
        );
        if (nestedUnderSelectedDir) continue;
      }
      bytes += it.size_bytes;
    }

    let visibleSelectedCount = 0;
    for (const it of visibleLeftovers) {
      if (selectedLeftoverIds.has(it.id)) {
        visibleSelectedCount++;
      }
    }
    const hiddenSelectedCount = Math.max(
      0,
      selectedItems.length - visibleSelectedCount
    );
    return {
      count: selectedItems.length,
      bytes,
      visibleSelectedCount,
      hiddenSelectedCount,
    };
  }, [scanResult, selectedLeftoverIds, visibleLeftovers]);

  const toggleLeftoverItem = useCallback((id: string) => {
    setSelectedLeftoverIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);

  const selectRecommendedLeftovers = useCallback(() => {
    if (!scanResult) return;
    setSelectedLeftoverIds(
      new Set(
        scanResult.items.filter((it) => it.default_selected).map((it) => it.id)
      )
    );
  }, [scanResult]);

  const clearSelectedLeftovers = useCallback(() => {
    setSelectedLeftoverIds(new Set());
  }, []);

  if (loading && apps === null) {
    return (
      <div className="flex h-full min-h-0 min-w-0 w-full items-center justify-center gap-2 text-[12px] text-zinc-400">
        <Loader2 className="h-4 w-4 animate-spin text-violet-400" />
        Enumerating installed desktop, Steam, and Windows apps…
      </div>
    );
  }

  const canRunNativeUninstall = Boolean(
    selectedApp &&
      (selectedApp.uninstall_string || selectedApp.source === "WindowsApp")
  );
  const restorePointDisabled = isNative && !isAdmin;

  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col gap-2.5 overflow-hidden">
      {/* 1. Header Strip */}
      <header className="mafius-header flex shrink-0 min-w-0 items-center justify-between gap-3">
        <div className="min-w-0">
          <h1 className="truncate">App Uninstaller</h1>
          <p className="mafius-desc mt-0.5 truncate">
            Native Win32, Steam &amp; Windows App removal with multi-tier leftover scanning, Recycle Bin safety, and .reg backups.
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          <Tooltip
            side="bottom"
            content="View and restore saved .reg registry backups created during leftover cleanup"
          >
            <Button
              disabled={modalOpen || anyModalBusy}
              onClick={() => {
                if (modalOpen || anyModalBusy) return;
                setBackupsOpen(true);
                void loadBackups(true);
              }}
            >
              <ArchiveRestore className="h-3.5 w-3.5 text-violet-400" />
              <span>
                Backups
                {backups.length > 0 ? ` (${backups.length})` : ""}
              </span>
            </Button>
          </Tooltip>
          <Tooltip
            side="bottom"
            content="Re-enumerate Win32, Steam, and AppX applications and refresh backups"
          >
            <Button
              disabled={loading || modalOpen || anyModalBusy}
              onClick={handleRescan}
            >
              <RefreshCw
                className={`h-3 w-3 ${loading ? "animate-spin" : ""}`}
              />
              Rescan
            </Button>
          </Tooltip>
        </div>
      </header>

      {/* 2. Compact Filter & Sort Toolbar */}
      <div className="flex shrink-0 min-w-0 items-center gap-2">
        <div className="relative flex min-w-0 flex-1 items-center">
          <Search className="pointer-events-none absolute left-2.5 h-3.5 w-3.5 text-zinc-500" />
          <input
            type="text"
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            placeholder="Search apps, publishers, or paths…"
            aria-label="Search installed apps"
            className="h-[32px] w-full min-w-0 rounded-lg border border-white/[0.08] bg-[#0b0c10] pl-8 pr-7 text-[12px] text-zinc-100 placeholder:text-zinc-500 outline-none transition-colors focus:border-violet-400/45"
          />
          {searchQuery && (
            <button
              type="button"
              onClick={() => setSearchQuery("")}
              aria-label="Clear search"
              className="absolute right-1.5 flex h-5 w-5 cursor-pointer items-center justify-center rounded text-zinc-400 hover:bg-white/[0.08] hover:text-zinc-100"
            >
              <X className="h-3 w-3" />
            </button>
          )}
        </div>

        <SegmentedControl
          ariaLabel="Filter applications by source"
          value={sourceFilter}
          onChange={setSourceFilter}
          options={[
            { value: "all", label: `All (${sourceCounts.all})` },
            { value: "desktop", label: `Desktop (${sourceCounts.desktop})` },
            { value: "steam", label: `Steam (${sourceCounts.steam})` },
            {
              value: "windows_app",
              label: `Windows Apps (${sourceCounts.windowsApp})`,
            },
          ]}
        />

        <SegmentedControl
          ariaLabel="Sort applications"
          value={sortBy}
          onChange={setSortBy}
          options={[
            { value: "name", label: "Name" },
            { value: "size", label: "Size" },
            { value: "date", label: "Date" },
          ]}
        />
      </div>

      {/* 3. Main 2-Column Split */}
      <div className="grid min-h-0 flex-1 grid-cols-12 gap-3 overflow-hidden">
        {/* Left (col-span-7): Unified App Inventory */}
        <Card className="col-span-7 flex min-h-0 flex-col overflow-hidden">
          <div className="flex shrink-0 items-center justify-between gap-2 border-b border-line px-3.5 py-2">
            <span className="text-[11.5px] font-medium text-zinc-300 tabular-nums">
              {filteredApps.length === sourceCounts.all
                ? `${filteredApps.length} installed ${
                    filteredApps.length === 1 ? "app" : "apps"
                  }`
                : `${filteredApps.length} of ${sourceCounts.all} apps`}
            </span>
            <span className="text-[11.5px] text-zinc-400 tabular-nums">
              {totalFilteredKb > 0
                ? `${formatSizeKb(totalFilteredKb)} estimated`
                : "Size unavailable"}
            </span>
          </div>

          <div className="mafius-inner-scroll min-h-0 flex-1 overflow-y-auto divide-y divide-white/[0.05]">
            {filteredApps.length === 0 ? (
              <div className="flex h-full items-center justify-center p-6 text-center text-[12px] text-zinc-500">
                No applications match your current search or source filter.
              </div>
            ) : (
              filteredApps.map((app) => {
                const active = selectedApp?.id === app.id;
                const subParts = [
                  app.publisher,
                  app.display_version ? `v${app.display_version}` : null,
                  app.install_date,
                ].filter(Boolean);

                return (
                  <button
                    key={app.id}
                    type="button"
                    disabled={modalOpen}
                    aria-pressed={active}
                    onClick={() => {
                      if (!modalOpen) setSelectedId(app.id);
                    }}
                    className={`flex w-full cursor-pointer items-center gap-2.5 px-3 py-2 text-left transition-colors ${
                      active
                        ? "bg-violet-500/15 text-white shadow-[inset_2px_0_0_0_rgba(167,139,250,0.9)]"
                        : "text-zinc-200 hover:bg-white/[0.04]"
                    }`}
                  >
                    <AppIcon
                      src={icons[app.id]}
                      source={app.source}
                      size="sm"
                    />
                    <div className="min-w-0 flex-1">
                      <div className="flex min-w-0 items-center gap-1.5">
                        <span className="truncate text-[12.5px] font-medium leading-tight">
                          {app.display_name}
                        </span>
                        {app.risk_warning && (
                          <Tooltip side="top" content={app.risk_warning}>
                            <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-amber-400" />
                          </Tooltip>
                        )}
                      </div>
                      <div className="mt-0.5 truncate text-[11px] leading-tight text-zinc-400">
                        {subParts.length > 0
                          ? subParts.join(" · ")
                          : app.source === "Steam" && app.steam_app_id !== null
                          ? `Steam AppID ${app.steam_app_id}`
                          : sourceLongLabel(app.source)}
                      </div>
                    </div>
                    <div className="flex shrink-0 items-center gap-3">
                      <span className="w-[66px] text-right text-[11.5px] tabular-nums text-zinc-300">
                        {formatSizeKb(app.estimated_size_kb)}
                      </span>
                      <span className="w-[46px] text-right text-[10.5px] text-zinc-500">
                        {sourceShortLabel(app.source)}
                      </span>
                    </div>
                  </button>
                );
              })
            )}
          </div>
        </Card>

        {/* Right (col-span-5): Selected App Inspector */}
        <Card className="col-span-5 flex min-h-0 flex-col overflow-hidden">
          {selectedApp ? (
            <>
              <div className="mafius-inner-scroll min-h-0 flex-1 overflow-y-auto">
                {/* Identity Header */}
                <div className="flex items-start gap-3 border-b border-white/[0.05] px-3.5 py-3">
                  <AppIcon
                    src={icons[selectedApp.id]}
                    source={selectedApp.source}
                    size="lg"
                  />
                  <div className="min-w-0 flex-1">
                    <h2 className="text-[13.5px] font-semibold leading-snug text-white break-words">
                      {selectedApp.display_name}
                    </h2>
                    {selectedApp.publisher && (
                      <div className="mt-0.5 truncate text-[11.5px] text-zinc-400">
                        {selectedApp.publisher}
                      </div>
                    )}
                    <div className="mt-1.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[11px] tabular-nums text-zinc-400">
                      {[
                        selectedApp.display_version
                          ? {
                              key: "ver",
                              text: `v${selectedApp.display_version}`,
                              bright: false,
                            }
                          : null,
                        selectedApp.install_date
                          ? {
                              key: "date",
                              text: selectedApp.install_date,
                              bright: false,
                            }
                          : null,
                        selectedApp.estimated_size_kb !== null &&
                        selectedApp.estimated_size_kb > 0
                          ? {
                              key: "size",
                              text: formatSizeKb(selectedApp.estimated_size_kb),
                              bright: true,
                            }
                          : null,
                        {
                          key: "src",
                          text: sourceLongLabel(selectedApp.source),
                          bright: true,
                        },
                      ]
                        .filter(
                          (
                            tok
                          ): tok is {
                            key: string;
                            text: string;
                            bright: boolean;
                          } => tok !== null
                        )
                        .map((tok, idx) => (
                          <span
                            key={tok.key}
                            className="inline-flex items-center gap-x-2"
                          >
                            {idx > 0 && (
                              <span className="text-zinc-500">·</span>
                            )}
                            <span className={tok.bright ? "text-zinc-300" : ""}>
                              {tok.text}
                            </span>
                          </span>
                        ))}
                    </div>
                  </div>
                </div>

                {/* Amber risk callout banner ONLY when risk_warning is present */}
                {selectedApp.risk_warning && (
                  <div className="mx-3.5 mt-3 flex items-start gap-2 rounded-lg border border-amber-500/30 bg-amber-500/[0.09] px-3 py-2 text-[11.5px] leading-snug text-amber-200">
                    <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-amber-400" />
                    <span>{selectedApp.risk_warning}</span>
                  </div>
                )}

                {/* Flat divide-y metadata rows */}
                <div className="divide-y divide-white/[0.05] px-3.5 py-1">
                  <MetadataRow
                    label="Install Path"
                    value={selectedApp.install_location}
                    fallback="Not reported"
                  />
                  <MetadataRow
                    label="Uninstall Command"
                    value={selectedApp.uninstall_string}
                    fallback="Not registered"
                  />
                  {selectedApp.steam_app_id !== null && (
                    <MetadataRow
                      label="Steam AppID"
                      value={String(selectedApp.steam_app_id)}
                    />
                  )}
                  {selectedApp.msi_product_code && (
                    <MetadataRow
                      label="MSI Code"
                      value={selectedApp.msi_product_code}
                    />
                  )}
                  {selectedApp.appx_package_full_name && (
                    <MetadataRow
                      label="Package Name"
                      value={selectedApp.appx_package_full_name}
                    />
                  )}
                </div>
              </div>

              {/* Bottom Controls Block */}
              <div className="flex shrink-0 flex-col gap-2.5 border-t border-white/[0.06] bg-raised/70 px-3.5 py-3">
                <div className="flex items-center justify-between gap-3">
                  <span className="text-[12px] font-medium text-zinc-200">
                    Create System Restore Point
                  </span>
                  <ToggleSwitch
                    checked={
                      restorePointDisabled ? false : createRestorePointFirst
                    }
                    onChange={setCreateRestorePointFirst}
                    ariaLabel="Create System Restore Point before uninstalling"
                    disabled={restorePointDisabled}
                    tooltip={
                      restorePointDisabled
                        ? "Administrator elevation is required to create a Windows System Restore Point."
                        : "Save a Windows System Restore Point before running the native uninstaller."
                    }
                  />
                </div>

                <div className="flex flex-col gap-1.5">
                  <span className="text-[11.5px] font-medium text-zinc-400">
                    Leftover Scan Depth
                  </span>
                  <SegmentedControl
                    fullWidth
                    ariaLabel="Leftover scan depth"
                    value={scanDepth}
                    onChange={setScanDepth}
                    options={[
                      {
                        value: "Safe",
                        label: "Safe",
                        tooltip:
                          "High-confidence install directory, exact AppData/ProgramData folders, shortcuts, and product registry keys.",
                      },
                      {
                        value: "Moderate",
                        label: "Moderate",
                        recommended: true,
                        tooltip:
                          "Adds startup entries, orphaned services, scheduled tasks, App Paths, and firewall rules.",
                      },
                      {
                        value: "Advanced",
                        label: "Advanced",
                        tooltip:
                          "Adds low-confidence Windows traces (AppCompat, MuiCache, AppSwitched, Prefetch, and class associations). Always unchecked by default.",
                      },
                    ]}
                  />
                </div>

                <div className="flex items-center gap-2 pt-0.5">
                  <Tooltip
                    side="top"
                    className="flex-1"
                    content={
                      canRunNativeUninstall
                        ? "Launch the app's native uninstaller, then review and clean leftovers"
                        : "This entry has no registered uninstall command. Use Scan Leftovers instead."
                    }
                  >
                    <Button
                      variant="primary"
                      disabled={!canRunNativeUninstall || modalOpen || anyModalBusy}
                      onClick={() => handleRequestUninstall(selectedApp)}
                      className="w-full justify-center"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                      Uninstall &amp; Scan
                    </Button>
                  </Tooltip>
                  <Tooltip
                    side="top"
                    className="flex-1"
                    content="Read-only leftover scan without running the native uninstaller"
                  >
                    <Button
                      disabled={modalOpen || anyModalBusy}
                      onClick={() =>
                        void runLeftoverScan(selectedApp, scanDepth, false)
                      }
                      className="w-full justify-center"
                    >
                      <Search className="h-3.5 w-3.5" />
                      Scan Leftovers
                    </Button>
                  </Tooltip>
                </div>
              </div>
            </>
          ) : (
            <div className="flex min-h-0 flex-1 items-center justify-center p-6 text-center text-[12px] text-zinc-500">
              Select an application from the inventory to inspect details or scan leftovers.
            </div>
          )}
        </Card>
      </div>

      {/* 4. In-App Uninstall & Leftover Review Modal */}
      {flow && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-label={
            flow.kind === "confirm_risk"
              ? "Confirm High-Risk Uninstall"
              : flow.kind === "native"
              ? "Native Uninstaller"
              : flow.kind === "review"
              ? "Leftover Review"
              : "Cleanup Report"
          }
          onClick={(e) => {
            if (e.target === e.currentTarget && !flowBusy) closeFlow();
          }}
        >
          <div
            className={`flex w-full flex-col overflow-hidden rounded-2xl border border-violet-500/30 bg-card shadow-[0_0_60px_rgba(147,51,234,0.18)] ${
              flow.kind === "review"
                ? "max-h-[86vh] max-w-4xl"
                : "max-h-[82vh] max-w-xl"
            }`}
          >
            {/* Modal Header */}
            <div className="flex shrink-0 items-center justify-between gap-3 border-b border-white/[0.07] bg-raised px-5 py-3.5">
              <div className="flex min-w-0 items-center gap-2.5">
                <AppIcon
                  src={icons[flow.app.id]}
                  source={flow.app.source}
                  size="sm"
                />
                <div className="min-w-0">
                  <h2 className="mafius-title truncate">
                    {flow.kind === "confirm_risk"
                      ? `Confirm Removal — ${flow.app.display_name}`
                      : flow.kind === "native"
                      ? `Uninstalling ${flow.app.display_name}`
                      : flow.kind === "review"
                      ? `Leftover Review — ${flow.app.display_name}`
                      : `Cleanup Complete — ${flow.app.display_name}`}
                  </h2>
                  <p className="text-[11px] text-zinc-400">
                    {flow.kind === "confirm_risk"
                      ? "Safety Warning · High-Risk Component"
                      : flow.kind === "native"
                      ? "Step 1 of 3 · Native Uninstaller"
                      : flow.kind === "review"
                      ? `Step 2 of 3 · ${scanResult?.depth ?? flow.depth} Scan`
                      : "Step 3 of 3 · Cleanup Report"}
                  </p>
                </div>
              </div>
              <button
                type="button"
                disabled={flowBusy}
                onClick={closeFlow}
                aria-label="Close modal"
                className="rounded-lg p-1 text-zinc-400 enabled:cursor-pointer enabled:hover:bg-white/10 enabled:hover:text-zinc-100 disabled:cursor-not-allowed disabled:opacity-40"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            {/* RISK CONFIRMATION GATE */}
            {flow.kind === "confirm_risk" && (
              <>
                <div className="flex flex-col gap-3.5 p-5 text-[12px] text-zinc-300">
                  <div className="flex items-start gap-2.5 rounded-lg border border-amber-500/35 bg-amber-500/[0.1] px-3.5 py-3 text-amber-200">
                    <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-amber-400" />
                    <div className="min-w-0 leading-relaxed">
                      {flow.app.risk_warning}
                    </div>
                  </div>
                  <p className="text-[11.5px] leading-relaxed text-zinc-400">
                    Only proceed if you intentionally plan to reinstall or replace{" "}
                    <span className="font-medium text-zinc-200">
                      {flow.app.display_name}
                    </span>
                    . Cancel to leave it untouched.
                  </p>
                </div>

                <div className="flex shrink-0 items-center justify-end gap-2 border-t border-white/[0.06] bg-raised px-5 py-3">
                  <Button variant="primary" autoFocus onClick={closeFlow}>
                    Cancel
                  </Button>
                  <Button onClick={() => void startUninstallFlow(flow.app)}>
                    <AlertTriangle className="h-3.5 w-3.5 text-amber-400" />
                    Proceed Anyway
                  </Button>
                </div>
              </>
            )}

            {/* STEP A: Native Uninstaller */}
            {flow.kind === "native" && (
              <>
                <div className="flex flex-col gap-3.5 p-5 text-[12px] text-zinc-300">
                  {/* Unified flat status container (zero nested-box stacking) */}
                  <div className="divide-y divide-white/[0.05] rounded-lg border border-white/[0.06] bg-raised">
                    {flow.requestedRestorePoint && (
                      <div className="flex items-start gap-2.5 px-3.5 py-2.5">
                        <ShieldCheck className="mt-0.5 h-4 w-4 shrink-0 text-emerald-400" />
                        <div className="min-w-0">
                          <div className="text-[12px] font-medium text-zinc-100">
                            System Restore Point
                          </div>
                          <p className="mt-0.5 text-[11.5px] text-zinc-400">
                            {launchingNative
                              ? "Creating restore point before invoking native uninstaller…"
                              : launchResult?.restore_point_message ??
                                "Restore point check completed."}
                          </p>
                        </div>
                      </div>
                    )}

                    <div className="flex items-start gap-2.5 px-3.5 py-3">
                      {launchingNative ? (
                        <Loader2 className="mt-0.5 h-4 w-4 shrink-0 animate-spin text-violet-400" />
                      ) : launchError ? (
                        <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-rose-400" />
                      ) : (
                        <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0 text-emerald-400" />
                      )}
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center justify-between gap-2">
                          <span className="text-[12px] font-medium text-zinc-100">
                            {launchingNative
                              ? "Running Native Uninstaller…"
                              : launchError
                              ? "Uninstaller Launch Error"
                              : launchResult?.waited_for_exit
                              ? "Native Uninstaller Finished"
                              : "Uninstaller Launched"}
                          </span>
                          {launchResult?.exit_code !== null &&
                            launchResult?.exit_code !== undefined && (
                              <span className="font-mono text-[11px] text-zinc-400">
                                Exit {launchResult.exit_code}
                              </span>
                            )}
                        </div>
                        <p
                          className={`mt-1 text-[11.5px] leading-relaxed ${
                            launchError ? "text-rose-300" : "text-zinc-400"
                          }`}
                        >
                          {launchingNative
                            ? "Follow the application's uninstall wizard if one appears. Mafius tracks the uninstaller and any detached helper processes until they finish."
                            : launchError ?? launchResult?.message}
                        </p>
                        {!launchError && (
                          <p className="mt-1.5 text-[11px] text-zinc-500">
                            Wait until the program&apos;s uninstall window finishes closing, then click Scan Leftovers.
                          </p>
                        )}
                      </div>
                    </div>
                  </div>

                  {/* Inline scan depth selector */}
                  <div className="flex items-center justify-between gap-3 pt-1">
                    <span className="text-[11.5px] font-medium text-zinc-300">
                      Next Scan Depth
                    </span>
                    <SegmentedControl
                      ariaLabel="Leftover scan depth"
                      value={scanDepth}
                      onChange={setScanDepth}
                      disabled={launchingNative}
                      options={[
                        { value: "Safe", label: "Safe" },
                        { value: "Moderate", label: "Moderate", recommended: true },
                        { value: "Advanced", label: "Advanced" },
                      ]}
                    />
                  </div>
                </div>

                <div className="flex shrink-0 items-center justify-end gap-2 border-t border-white/[0.06] bg-raised px-5 py-3">
                  <Button disabled={flowBusy} onClick={closeFlow}>
                    Cancel
                  </Button>
                  <Button
                    variant="primary"
                    disabled={flowBusy}
                    onClick={() => void runLeftoverScan(flow.app, scanDepth, true)}
                  >
                    <Search className="h-3.5 w-3.5" />
                    Scan Leftovers
                  </Button>
                </div>
              </>
            )}

            {/* STEP B: Leftover Review */}
            {flow.kind === "review" && (
              <>
                {scanningLeftovers ? (
                  <div className="flex min-h-[260px] flex-col items-center justify-center gap-2.5 p-8 text-[12px] text-zinc-400">
                    <Loader2 className="h-5 w-5 animate-spin text-violet-400" />
                    <span>
                      Scanning {flow.depth} leftover locations for{" "}
                      <span className="font-medium text-zinc-200">
                        {flow.app.display_name}
                      </span>
                      …
                    </span>
                  </div>
                ) : scanError ? (
                  <div className="flex flex-col gap-3 p-6 text-[12px]">
                    <div className="flex items-start gap-2.5 rounded-lg border border-rose-500/30 bg-rose-500/10 p-3.5 text-rose-200">
                      <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-rose-400" />
                      <span>{scanError}</span>
                    </div>
                    <div className="flex justify-end gap-2">
                      <Button disabled={flowBusy} onClick={closeFlow}>
                        Close
                      </Button>
                      <Button
                        variant="primary"
                        disabled={flowBusy}
                        onClick={() =>
                          void runLeftoverScan(
                            flow.app,
                            flow.depth,
                            flow.afterUninstall
                          )
                        }
                      >
                        Retry Scan
                      </Button>
                    </div>
                  </div>
                ) : scanResult ? (
                  <>
                    {/* Force-Scan Guardrail Banner when native uninstaller was skipped */}
                    {!flow.afterUninstall && (
                      <div className="flex shrink-0 items-start gap-2 border-b border-amber-500/25 bg-amber-500/[0.09] px-5 py-2.5 text-[11.5px] leading-snug text-amber-200">
                        <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-amber-400" />
                        <span>
                          Force Scan — the native uninstaller was not run. Deleting items for an app that is still installed can break it.
                        </span>
                      </div>
                    )}

                    {/* Summary + Category Filter Bar */}
                    <div className="flex shrink-0 flex-col gap-2.5 border-b border-white/[0.06] px-5 py-3">
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1 text-[12px] tabular-nums">
                          <span className="font-medium text-zinc-100">
                            {scanResult.items.length} leftover{" "}
                            {scanResult.items.length === 1 ? "item" : "items"}
                          </span>
                          <span className="text-zinc-600">·</span>
                          {scanResult.scan_truncated ? (
                            <Tooltip
                              side="bottom"
                              content="Scan safety limit reached — actual reclaimable size or item count may be higher."
                            >
                              <span className="font-medium text-violet-300 underline decoration-dotted decoration-violet-400/60 underline-offset-2">
                                {formatBytes(scanResult.total_size_bytes, true)}{" "}
                                reclaimable
                              </span>
                            </Tooltip>
                          ) : (
                            <span className="font-medium text-zinc-200">
                              {formatBytes(scanResult.total_size_bytes)}{" "}
                              reclaimable
                            </span>
                          )}
                          <span className="text-zinc-600">·</span>
                          <span className="text-[11px] text-zinc-500">
                            {scanResult.scan_duration_ms} ms
                          </span>
                        </div>

                        {scanResult.blocked_count > 0 && (
                          <Tooltip
                            side="bottom"
                            content="Protected Windows directories, shared vendor roots, and items owned by other installed apps were automatically excluded."
                          >
                            <span className="inline-flex items-center gap-1.5 text-[11px] text-emerald-300/90">
                              <ShieldCheck className="h-3.5 w-3.5 shrink-0 text-emerald-400" />
                              {scanResult.blocked_count} protected{" "}
                              {scanResult.blocked_count === 1 ? "item" : "items"}{" "}
                              shielded
                            </span>
                          </Tooltip>
                        )}
                      </div>

                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <SegmentedControl
                          ariaLabel="Filter leftover category"
                          value={leftoverFilter}
                          onChange={setLeftoverFilter}
                          disabled={flowBusy}
                          options={[
                            {
                              value: "all",
                              label: `All (${leftoverCounts.all})`,
                            },
                            {
                              value: "files",
                              label: `Files & Folders (${leftoverCounts.files})`,
                            },
                            {
                              value: "registry",
                              label: `Registry (${leftoverCounts.registry})`,
                            },
                            {
                              value: "services",
                              label: `Services & Tasks (${leftoverCounts.services})`,
                            },
                          ]}
                        />
                        <div className="flex items-center gap-1.5">
                          <Button
                            disabled={cleaningLeftovers}
                            onClick={selectRecommendedLeftovers}
                            className="!h-[26px] !px-2.5 !text-[11px]"
                          >
                            Recommended
                          </Button>
                          <Button
                            disabled={cleaningLeftovers}
                            onClick={clearSelectedLeftovers}
                            className="!h-[26px] !px-2.5 !text-[11px]"
                          >
                            None
                          </Button>
                        </div>
                      </div>
                    </div>

                    {/* Scrollable Leftover List */}
                    <div className="mafius-inner-scroll min-h-[160px] flex-1 overflow-y-auto divide-y divide-white/[0.05]">
                      {visibleLeftovers.length === 0 ? (
                        <div className="flex h-full min-h-[160px] items-center justify-center p-6 text-[12px] text-zinc-500">
                          {scanResult.items.length === 0
                            ? "No leftovers found for this application."
                            : "No leftovers in this category."}
                        </div>
                      ) : (
                        visibleLeftovers.map((item) => {
                          const checked = selectedLeftoverIds.has(item.id);
                          const displayPath = formatLeftoverDisplayPath(item);

                          return (
                            <label
                              key={item.id}
                              className={`flex cursor-pointer flex-col gap-1 px-5 py-2 transition-colors ${
                                checked
                                  ? "bg-violet-500/[0.06]"
                                  : "hover:bg-white/[0.03]"
                              }`}
                            >
                              <div className="flex min-w-0 items-center gap-2.5">
                                <input
                                  type="checkbox"
                                  checked={checked}
                                  disabled={cleaningLeftovers}
                                  onChange={() => toggleLeftoverItem(item.id)}
                                  aria-label={`Select ${displayPath}`}
                                  className="h-3.5 w-3.5 shrink-0 cursor-pointer accent-violet-500"
                                />
                                <LeftoverKindIcon kind={item.kind} />
                                <div className="min-w-0 flex-1">
                                  <Tooltip
                                    side="top"
                                    className="max-w-full"
                                    content={
                                      <span className="font-mono break-all">
                                        {displayPath}
                                      </span>
                                    }
                                  >
                                    <span className="block truncate font-mono text-[11px] leading-snug text-zinc-200">
                                      {displayPath}
                                    </span>
                                  </Tooltip>
                                </div>
                                <div className="flex shrink-0 items-center gap-2">
                                  {item.locked_by.length > 0 && (
                                    <Tooltip
                                      side="top"
                                      content={`Locked by: ${item.locked_by.join(
                                        ", "
                                      )}`}
                                    >
                                      <Badge tone="warn">
                                        <Lock className="h-2.5 w-2.5" />
                                        Locked
                                      </Badge>
                                    </Tooltip>
                                  )}
                                  <span className="w-[62px] text-right text-[11px] tabular-nums text-zinc-400">
                                    {item.size_bytes !== null
                                      ? formatBytes(item.size_bytes)
                                      : ""}
                                  </span>
                                  <span className="flex w-[62px] shrink-0 justify-end">
                                    <Tooltip side="top" content={item.reason}>
                                      <Badge
                                        tone={confidenceTone(item.confidence)}
                                      >
                                        {item.confidence}
                                      </Badge>
                                    </Tooltip>
                                  </span>
                                </div>
                              </div>
                              {item.risk_note && (
                                <div className="flex items-start gap-1.5 pl-6 text-[11px] leading-snug text-amber-300">
                                  <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0 text-amber-400" />
                                  <span>{item.risk_note}</span>
                                </div>
                              )}
                            </label>
                          );
                        })
                      )}
                    </div>

                    {/* Safety Options Bar */}
                    <div className="flex shrink-0 flex-wrap items-center justify-between gap-4 border-t border-white/[0.06] bg-raised px-5 py-2.5">
                      <div className="flex items-center gap-2">
                        <ToggleSwitch
                          checked={cleanupOptions.move_to_recycle_bin}
                          disabled={cleaningLeftovers}
                          ariaLabel="Move deleted files to Recycle Bin"
                          tooltip="Send files and folders to the Windows Recycle Bin instead of permanently deleting them."
                          onChange={(checked) =>
                            setCleanupOptions((prev) => ({
                              ...prev,
                              move_to_recycle_bin: checked,
                            }))
                          }
                        />
                        <span className="text-[11.5px] text-zinc-300">
                          Recycle Bin
                        </span>
                      </div>

                      <div className="flex items-center gap-2">
                        <ToggleSwitch
                          checked={cleanupOptions.create_registry_backup}
                          disabled={cleaningLeftovers}
                          ariaLabel="Create .reg registry backup before deleting"
                          tooltip="Export every selected registry key and value into a restorable UTF-16LE .reg backup before deleting."
                          onChange={(checked) =>
                            setCleanupOptions((prev) => ({
                              ...prev,
                              create_registry_backup: checked,
                            }))
                          }
                        />
                        <span className="text-[11.5px] text-zinc-300">
                          .reg Backup
                        </span>
                      </div>

                      <div className="flex items-center gap-2">
                        <ToggleSwitch
                          checked={cleanupOptions.schedule_reboot_for_locked}
                          disabled={cleaningLeftovers}
                          ariaLabel="Schedule locked files for deletion on reboot"
                          tooltip="Use MoveFileExW(MOVEFILE_DELAY_UNTIL_REBOOT) for files currently locked by a running process."
                          onChange={(checked) =>
                            setCleanupOptions((prev) => ({
                              ...prev,
                              schedule_reboot_for_locked: checked,
                            }))
                          }
                        />
                        <span className="text-[11.5px] text-zinc-300">
                          Reboot-Delete Locked
                        </span>
                      </div>
                    </div>

                    {/* Footer */}
                    <div className="flex shrink-0 items-center justify-between gap-3 border-t border-white/[0.06] bg-card px-5 py-3">
                      <div className="flex min-w-0 flex-wrap items-center gap-x-1.5 text-[12px] text-zinc-400 tabular-nums">
                        <span className="font-medium text-zinc-100">
                          {selectedSummary.count}
                        </span>
                        <span>
                          {leftoverFilter === "all"
                            ? "selected"
                            : "selected across all categories"}
                        </span>
                        {leftoverFilter !== "all" &&
                          selectedSummary.hiddenSelectedCount > 0 && (
                            <span className="text-[11px] text-amber-300/90">
                              ({selectedSummary.hiddenSelectedCount} in other{" "}
                              {selectedSummary.hiddenSelectedCount === 1
                                ? "category"
                                : "categories"}
                              )
                            </span>
                          )}
                        <span className="text-zinc-600">·</span>
                        <span className="font-medium text-zinc-200">
                          {formatBytes(
                            selectedSummary.bytes,
                            scanResult.scan_truncated &&
                              selectedSummary.bytes > 0
                          )}
                        </span>
                      </div>
                      <div className="flex shrink-0 items-center gap-2">
                        <Button disabled={flowBusy} onClick={closeFlow}>
                          Cancel
                        </Button>
                        <Button
                          variant="primary"
                          disabled={selectedSummary.count === 0 || flowBusy}
                          onClick={() => void handleCleanSelected()}
                        >
                          {cleaningLeftovers ? (
                            <Loader2 className="h-3.5 w-3.5 animate-spin" />
                          ) : (
                            <Trash2 className="h-3.5 w-3.5" />
                          )}
                          {cleaningLeftovers
                            ? "Cleaning…"
                            : `Clean Selected (${selectedSummary.count})`}
                        </Button>
                      </div>
                    </div>
                  </>
                ) : null}
              </>
            )}

            {/* STEP C: Cleanup Report */}
            {flow.kind === "report" && (
              <>
                <div className="mafius-inner-scroll flex min-h-0 flex-1 flex-col gap-3.5 overflow-y-auto p-5 text-[12px] text-zinc-300">
                  <div className="grid grid-cols-3 divide-x divide-white/[0.06] rounded-lg border border-white/[0.06] bg-raised">
                    <div className="px-3.5 py-2.5">
                      <div className="text-[10.5px] text-zinc-500">
                        Recycled
                      </div>
                      <div className="mt-0.5 text-[16px] font-semibold text-emerald-300 tabular-nums">
                        {flow.report.recycled_count}
                      </div>
                    </div>
                    <div className="px-3.5 py-2.5">
                      <div className="text-[10.5px] text-zinc-500">Deleted</div>
                      <div className="mt-0.5 text-[16px] font-semibold text-zinc-100 tabular-nums">
                        {flow.report.deleted_count}
                      </div>
                    </div>
                    <div className="px-3.5 py-2.5">
                      <div className="text-[10.5px] text-zinc-500">
                        Reclaimed
                      </div>
                      <div className="mt-0.5 text-[16px] font-semibold text-violet-300 tabular-nums">
                        {formatBytes(flow.report.reclaimed_bytes)}
                      </div>
                    </div>
                  </div>

                  {flow.report.backup_dir && (
                    <div className="flex flex-col gap-1 border-t border-white/[0.05] pt-3">
                      <span className="text-[11px] font-medium text-emerald-300">
                        Registry Backup Saved (.reg)
                      </span>
                      <Tooltip
                        side="top"
                        className="max-w-full"
                        content={
                          <span className="font-mono break-all">
                            {flow.report.backup_dir}
                          </span>
                        }
                      >
                        <span className="block truncate font-mono text-[10.5px] text-zinc-300">
                          {flow.report.backup_dir}
                        </span>
                      </Tooltip>
                    </div>
                  )}

                  {flow.report.scheduled_on_reboot.length > 0 && (
                    <div className="flex flex-col gap-1 border-t border-white/[0.05] pt-3">
                      <span className="text-[11px] font-medium text-amber-300">
                        Scheduled for Deletion on Reboot (
                        {flow.report.scheduled_on_reboot.length})
                      </span>
                      <div className="flex flex-col gap-0.5">
                        {flow.report.scheduled_on_reboot.map((p) => (
                          <span
                            key={p}
                            className="truncate font-mono text-[10.5px] text-zinc-400"
                          >
                            {p}
                          </span>
                        ))}
                      </div>
                    </div>
                  )}

                  {flow.report.blocked_paths.length > 0 && (
                    <div className="flex flex-col gap-1 border-t border-white/[0.05] pt-3">
                      <span className="text-[11px] font-medium text-zinc-300">
                        Blocked by Safety Guard (
                        {flow.report.blocked_paths.length})
                      </span>
                      <div className="flex flex-col gap-0.5">
                        {flow.report.blocked_paths.map((p) => (
                          <span
                            key={p}
                            className="truncate font-mono text-[10.5px] text-zinc-500"
                          >
                            {p}
                          </span>
                        ))}
                      </div>
                    </div>
                  )}

                  {flow.report.failed.length > 0 && (
                    <div className="flex flex-col gap-1 border-t border-white/[0.05] pt-3">
                      <span className="text-[11px] font-medium text-rose-300">
                        Failed Items ({flow.report.failed.length})
                      </span>
                      <div className="flex flex-col gap-1">
                        {flow.report.failed.map((f, idx) => (
                          <div
                            key={`${f.path}-${idx}`}
                            className="text-[10.5px] text-rose-200/90"
                          >
                            <div className="truncate font-mono">{f.path}</div>
                            <div className="text-rose-400/90">{f.error}</div>
                          </div>
                        ))}
                      </div>
                    </div>
                  )}
                </div>

                <div className="flex shrink-0 items-center justify-end border-t border-white/[0.06] bg-raised px-5 py-3">
                  <Button variant="primary" onClick={handleFinishReport}>
                    <Check className="h-3.5 w-3.5" />
                    Done
                  </Button>
                </div>
              </>
            )}
          </div>
        </div>
      )}

      {/* 5. Registry Backups Modal */}
      {backupsOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
          role="dialog"
          aria-modal="true"
          aria-label="Registry Backups"
          onClick={(e) => {
            if (e.target === e.currentTarget && restoringId === null) {
              setBackupsOpen(false);
              setConfirmRestoreId(null);
            }
          }}
        >
          <div className="flex max-h-[82vh] w-full max-w-2xl flex-col overflow-hidden rounded-2xl border border-violet-500/30 bg-card shadow-[0_0_60px_rgba(147,51,234,0.18)]">
            <div className="flex shrink-0 items-center justify-between gap-3 border-b border-white/[0.07] bg-raised px-5 py-3.5">
              <div className="flex items-center gap-2">
                <ArchiveRestore className="h-4 w-4 text-violet-400" />
                <div>
                  <h2 className="mafius-title">Registry Backups (.reg)</h2>
                  <p className="text-[11px] text-zinc-400">
                    UTF-16LE registry snapshots captured automatically before leftover cleanup.
                  </p>
                </div>
              </div>
              <button
                type="button"
                disabled={restoringId !== null}
                onClick={() => {
                  setBackupsOpen(false);
                  setConfirmRestoreId(null);
                }}
                aria-label="Close backups modal"
                className="rounded-lg p-1 text-zinc-400 enabled:cursor-pointer enabled:hover:bg-white/10 enabled:hover:text-zinc-100 disabled:cursor-not-allowed disabled:opacity-40"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="mafius-inner-scroll min-h-[160px] flex-1 overflow-y-auto divide-y divide-white/[0.05]">
              {backups.length === 0 ? (
                <div className="flex min-h-[180px] items-center justify-center p-6 text-center text-[12px] text-zinc-500">
                  No registry backups saved yet. Backups are created automatically when cleaning registry leftovers.
                </div>
              ) : (
                backups.map((b) => {
                  const isRestoring = restoringId === b.id;
                  const isConfirming = confirmRestoreId === b.id;
                  const adminBlocked = isNative && !isAdmin;
                  const fullPath = b.reg_file_path ?? b.backup_dir;

                  return (
                    <div
                      key={b.id}
                      className="flex items-center justify-between gap-3 px-5 py-3"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-2">
                          <span className="truncate text-[12.5px] font-medium text-zinc-100">
                            {b.app_name}
                          </span>
                          <span className="shrink-0 text-[11px] text-zinc-400 tabular-nums">
                            {b.registry_entry_count}{" "}
                            {b.registry_entry_count === 1 ? "entry" : "entries"}
                          </span>
                        </div>
                        <div className="mt-0.5 flex items-center gap-2 text-[11px] text-zinc-500 tabular-nums">
                          <span className="shrink-0">
                            {formatTimestampSafe(b.timestamp_utc)}
                          </span>
                          <span className="text-zinc-600">·</span>
                          <Tooltip
                            side="top"
                            className="min-w-0 max-w-full"
                            content={
                              <span className="font-mono break-all">
                                {fullPath}
                              </span>
                            }
                          >
                            <span className="block truncate font-mono text-[10.5px] text-zinc-400">
                              {fullPath}
                            </span>
                          </Tooltip>
                        </div>
                      </div>

                      <div className="flex shrink-0 items-center gap-1.5">
                        {isConfirming ? (
                          <>
                            <Button
                              disabled={restoringId !== null}
                              onClick={() => setConfirmRestoreId(null)}
                            >
                              Cancel
                            </Button>
                            <Button
                              variant="primary"
                              disabled={restoringId !== null}
                              onClick={() => void handleRestoreBackup(b)}
                            >
                              {isRestoring ? (
                                <Loader2 className="h-3.5 w-3.5 animate-spin" />
                              ) : (
                                <RotateCcw className="h-3.5 w-3.5" />
                              )}
                              {isRestoring ? "Restoring…" : "Confirm Restore"}
                            </Button>
                          </>
                        ) : (
                          <Tooltip
                            side="top"
                            content={
                              adminBlocked
                                ? "Administrator elevation is required to import .reg registry backups."
                                : "Import this .reg snapshot back into the Windows Registry"
                            }
                          >
                            <Button
                              disabled={adminBlocked || restoringId !== null}
                              onClick={() => setConfirmRestoreId(b.id)}
                            >
                              <RotateCcw className="h-3.5 w-3.5" />
                              Restore .reg
                            </Button>
                          </Tooltip>
                        )}
                      </div>
                    </div>
                  );
                })
              )}
            </div>

            <div className="flex shrink-0 items-center justify-between border-t border-white/[0.06] bg-raised px-5 py-3">
              <span className="text-[11px] text-zinc-500">
                {backups.length} saved{" "}
                {backups.length === 1 ? "backup" : "backups"}
              </span>
              <Button
                disabled={restoringId !== null}
                onClick={() => {
                  setBackupsOpen(false);
                  setConfirmRestoreId(null);
                }}
              >
                Close
              </Button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

function MetadataRow({
  label,
  value,
  fallback = "—",
}: {
  label: string;
  value: string | null;
  fallback?: string;
}) {
  return (
    <div className="flex flex-col gap-0.5 py-2">
      <span className="text-[10.5px] font-medium text-zinc-500">{label}</span>
      {value ? (
        <Tooltip
          side="top"
          className="max-w-full"
          content={<span className="font-mono break-all">{value}</span>}
        >
          <span className="block truncate font-mono text-[10.5px] text-zinc-300">
            {value}
          </span>
        </Tooltip>
      ) : (
        <span className="text-[11px] text-zinc-500">{fallback}</span>
      )}
    </div>
  );
}
