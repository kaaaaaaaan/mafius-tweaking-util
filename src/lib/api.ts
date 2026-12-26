import type {
  ApplyDnsResult,
  ApplyGamingTweaksResult,
  ApplyGpuSecurityResult,
  ApplyIrqTweaksResult,
  ApplyItemResult,
  ApplyNetworkServicesResult,
  ApplyPowerTweaksResult,
  BiosAuditReport,
  CleanupOptions,
  CleanupReport,
  DiagnosticExportResult,
  DnsBenchmarkResult,
  DnsPresetInfo,
  DnsState,
  DriversFirmwareState,
  FlushDnsResult,
  GamingTweaksDesired,
  GamingTweaksState,
  GpuSecurityDesired,
  GpuSecurityState,
  GpuVendor,
  InstalledApp,
  IrqDevice,
  IrqDeviceEdit,
  IrqState,
  LeftoverItem,
  LeftoverScanResult,
  LiveTelemetrySample,
  NetworkServicesDesired,
  NetworkServicesPreview,
  NetworkServicesState,
  PhysicalNicInfo,
  PowerTweaksDesired,
  PowerTweaksState,
  PrioritySeparationDecoded,
  PrioritySeparationPreset,
  RegValue,
  RepairActionResult,
  RepairCleanupState,
  RepairLogEvent,
  RestorePointResult,
  RevertOperation,
  RevertReport,
  ScanDepth,
  ScheduledTaskInfo,
  ServiceInfo,
  ShaderCacheCleanResult,
  ShaderCacheDirInfo,
  ShaderCacheScan,
  SnapshotEntry,
  StartupEntry,
  SystemProfile,
  TweakDiffItem,
  UninstallerBackupSummary,
  UninstallLaunchResult,
  UsbPowerDevice,
} from "../types";

export function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)
  );
}

// Lightweight module-level tab state cache for instant (0 ms) tab switches.
interface ModuleStateCache {
  gaming: GamingTweaksState | null;
  power: PowerTweaksState | null;
  irq: IrqState | null;
  network: NetworkServicesState | null;
  dns: DnsState | null;
  gpu: GpuSecurityState | null;
  drivers: DriversFirmwareState | null;
  bios: BiosAuditReport | null;
  repair: RepairCleanupState | null;
  shaderCache: ShaderCacheScan | null;
  installedApps: InstalledApp[] | null;
  appIcons: Record<string, string>;
  uninstallerBackups: UninstallerBackupSummary[] | null;
  gpuExtras: Array<[string, string]>;
  gpuExtrasKey: string;
}

const moduleCache: ModuleStateCache = {
  gaming: null,
  power: null,
  irq: null,
  network: null,
  dns: null,
  gpu: null,
  drivers: null,
  bios: null,
  repair: null,
  shaderCache: null,
  installedApps: null,
  appIcons: {},
  uninstallerBackups: null,
  gpuExtras: [],
  gpuExtrasKey: "",
};

function extrasCacheKey(extras: Array<[string, string]>): string {
  return extras
    .map(([exe, prof]) => `${exe.trim().toLowerCase()}:${prof.trim()}`)
    .sort()
    .join("|");
}

export function getCachedGamingTweaksState(): GamingTweaksState | null {
  return moduleCache.gaming;
}

export function getCachedPowerTweaksState(): PowerTweaksState | null {
  return moduleCache.power;
}

export function getCachedIrqState(): IrqState | null {
  return moduleCache.irq;
}

export function getCachedNetworkServicesState(): NetworkServicesState | null {
  return moduleCache.network;
}

export function getCachedDnsState(): DnsState | null {
  return moduleCache.dns;
}

export function getCachedGpuSecurityState(): GpuSecurityState | null {
  return moduleCache.gpu;
}

export function getCachedGpuSecurityExtras(): Array<[string, string]> {
  return moduleCache.gpuExtras;
}

export function getCachedDriversFirmwareState(): DriversFirmwareState | null {
  return moduleCache.drivers;
}

export function getCachedBiosAudit(): BiosAuditReport | null {
  return moduleCache.bios;
}

export function getCachedRepairCleanupState(): RepairCleanupState | null {
  return moduleCache.repair;
}

export function getCachedShaderCacheScan(): ShaderCacheScan | null {
  return moduleCache.shaderCache;
}

export function getCachedInstalledApps(): InstalledApp[] | null {
  return moduleCache.installedApps;
}

export function getCachedAppIcons(): Record<string, string> {
  return moduleCache.appIcons;
}

export function getCachedUninstallerBackups(): UninstallerBackupSummary[] | null {
  return moduleCache.uninstallerBackups;
}

let cacheGeneration = 0;
const inFlightRequests = new Map<string, Promise<unknown>>();

function dedupeCachedRequest<T>(
  key: string,
  forceRefresh: boolean,
  readCache: () => T | null,
  writeCache: (value: T) => void,
  fetcher: () => Promise<T>
): Promise<T> {
  if (!forceRefresh) {
    const cached = readCache();
    if (cached !== null) {
      return Promise.resolve(cached);
    }
  }

  const flightKey = forceRefresh ? `${key}:force` : key;
  const existing = inFlightRequests.get(flightKey) as Promise<T> | undefined;
  if (existing) {
    return existing;
  }
  // If a non-forced request arrives while a forced refresh is already in flight, share it.
  if (!forceRefresh) {
    const existingForced = inFlightRequests.get(`${key}:force`) as
      | Promise<T>
      | undefined;
    if (existingForced) {
      return existingForced;
    }
  }

  const reqGen = cacheGeneration;
  const promise = fetcher()
    .then((result) => {
      if (reqGen === cacheGeneration) {
        writeCache(result);
      }
      return result;
    })
    .finally(() => {
      if (inFlightRequests.get(flightKey) === promise) {
        inFlightRequests.delete(flightKey);
      }
    });

  inFlightRequests.set(flightKey, promise);
  return promise;
}

export function clearModuleStateCache(): void {
  cacheGeneration += 1;
  inFlightRequests.clear();
  moduleCache.gaming = null;
  moduleCache.power = null;
  moduleCache.irq = null;
  moduleCache.network = null;
  moduleCache.dns = null;
  moduleCache.gpu = null;
  moduleCache.drivers = null;
  moduleCache.bios = null;
  moduleCache.repair = null;
  moduleCache.shaderCache = null;
  moduleCache.installedApps = null;
  moduleCache.uninstallerBackups = null;
  moduleCache.gpuExtrasKey = "";
}

const MOCK_PROFILE: SystemProfile = {
  scan_timestamp_utc: new Date().toISOString(),
  is_admin: false,
  cpu: {
    name: "AMD Ryzen 7 9800X3D 8-Core Processor",
    physical_cores: 8,
    logical_threads: 16,
    topology_hint: "single_ccd_or_uniform",
    topology_label: "Single-CCD / Uniform Core Topology",
    primary_gaming_cores: [2, 4, 6, 8, 10, 12, 14],
  },
  gpus: [
    {
      name: "NVIDIA GeForce RTX 4080 SUPER",
      driver_version: "32.0.16.1692",
      driver_short_version: "616.92",
      driver_date: "2025-12-03",
      pnp_device_id: "PCI\\VEN_10DE&DEV_2702&SUBSYS_89341043",
      pcie_current_speed: 4,
      pcie_max_speed: 4,
      pcie_current_width: 16,
      pcie_max_width: 16,
      pcie_width_warning: false,
    },
  ],
  memory: {
    total_gb: 32,
    speed_mts: 6000,
    memory_type: "DDR5",
    stick_count: 2,
    stick_size_gb: 16,
    part_number: "KF560C30-16",
    form_factor: "DIMM",
    is_mobile_platform: false,
    xmp_warning: false,
  },
  motherboard: {
    manufacturer: "ASUSTeK COMPUTER INC.",
    product: "PRIME B850-PLUS WIFI",
    bios_version: "1402",
    bios_date: "08/14/2025",
  },
  displays: [
    {
      name: "ASUS PG27AQDP",
      width: 2560,
      height: 1440,
      refresh_hz: 360,
      primary: true,
      max_refresh_hz: 360,
      refresh_trap: false,
    },
  ],
  active_nics: [
    {
      name: "Ethernet",
      interface_description: "Realtek PCIe 2.5GbE Family Controller",
      pnp_device_id: "PCI\\VEN_10EC&DEV_8125&SUBSYS_87D71043",
      status: "Up",
      link_speed: "2.5 Gbps",
      driver_version: "10.68.815.2023",
      interface_guid: "{11111111-2222-3333-4444-555555555555}",
    },
  ],
  windows: {
    product_name: "Windows 11 Pro",
    display_version: "25H2",
    build_number: 26200,
    ubr: 4946,
    edition: "Professional",
  },
  anti_cheats: [
    {
      id: "vanguard",
      name: "Riot Vanguard",
      service_name: "vgk",
      running: true,
      start_type: "System",
      note: "Kernel anti-cheat enforces HVCI / driver integrity locks on Windows 11. Do not disable VBS/HVCI or unload vgk.",
    },
    {
      id: "vanguard",
      name: "Riot Vanguard",
      service_name: "vgc",
      running: false,
      start_type: "Manual",
      note: "User-mode Vanguard service. Keep startup policy untouched to avoid Vanguard error codes.",
    },
  ],
  vbs_hvci: {
    vbs_enabled_reg: true,
    hvci_enabled_reg: true,
    vbs_running_cim: true,
    hvci_running_cim: true,
    status_label: "VBS + HVCI ACTIVE",
    source: "preview-mock",
  },
  timer_resolution: {
    coarsest_100ns: 156250,
    finest_100ns: 5000,
    current_100ns: 10000,
    coarsest_ms: 15.625,
    finest_ms: 0.5,
    current_ms: 1.0,
  },
  quick_status: {
    power_plan_name: "Mafius Performance",
    game_mode_enabled: true,
    game_dvr_off: true,
    hags_enabled: true,
    windowed_opt_enabled: true,
    priority_separation_hex: "0x26",
    memory_integrity_on: true,
    gpu_irq_cpus: [12],
    mouse_device_name: "Wireless mouse 8k dongle-L",
    mouse_controller_bus: "CPU DIRECT",
    mouse_irq_cpus: [14],
    keyboard_device_name: "Wooting 60HE (ARM)",
    keyboard_controller_bus: "CPU DIRECT",
    keyboard_irq_cpus: [10],
    msi_total_count: 5,
    msi_enabled_count: 5,
    msi_needed_count: 0,
    msi_undeclared_count: 0,
    active_dns_label: "Cloudflare",
    active_dns_servers: ["1.1.1.1", "1.0.0.1"],
    active_dns_doh: true,
    active_dns_dhcp: false,
    core0_free: true,
  },
  scan_notes: [
    "Browser preview mode active — displaying representative mock hardware profile.",
  ],
};

function decodePrioritySepLocal(raw: number): PrioritySeparationDecoded {
  const masked = raw & 0x3f;
  const interval_bits = (masked >> 4) & 0b11;
  const quantum_bits = (masked >> 2) & 0b11;
  const fg_separation_bits = masked & 0b11;

  const interval_label =
    interval_bits === 0b01
      ? "Long"
      : interval_bits === 0b10
      ? "Short"
      : "SKU Default";
  const quantum_label =
    quantum_bits === 0b01
      ? "Variable"
      : quantum_bits === 0b10
      ? "Fixed"
      : "SKU Default";
  const fg_separation_label =
    fg_separation_bits === 0
      ? "No Boost (1:1)"
      : fg_separation_bits === 1
      ? "Moderate (2:1)"
      : "Max FG Sep (3:1)";

  const presetMap: Record<number, string> = {
    0x02: "Windows Default",
    0x26: "Programs (Short/Var/Max)",
    0x28: "Low-Variance (Short/Fixed/None)",
    0x2a: "X3D Competitive (Short/Fixed/Max)",
    0x16: "Long/Variable/Max",
    0x18: "Background Services (Long/Fixed/None)",
  };

  return {
    raw,
    masked_6bit: masked,
    hex: `0x${raw.toString(16).toUpperCase().padStart(2, "0")}`,
    binary_6bit: masked.toString(2).padStart(6, "0"),
    interval_bits,
    interval_label,
    quantum_bits,
    quantum_label,
    fg_separation_bits,
    fg_separation_label,
    preset_label: presetMap[masked] ?? "Custom Bitmask",
  };
}

function buildMockPresets(): PrioritySeparationPreset[] {
  const defs: Array<[number, string, string]> = [
    [0x02, "Windows Default", "SKU Short/Variable, Max FG Separation"],
    [0x26, "Programs", "Explicit Short / Variable / Max FG Sep"],
    [0x28, "Low-Variance", "Short / Fixed / No FG Sep (competitive)"],
    [0x2a, "X3D Competitive", "Short / Fixed / Max FG Sep (popular X3D)"],
    [0x16, "Long Variable", "Long / Variable / Max FG Sep"],
    [0x18, "Background Services", "Long / Fixed / No FG Sep"],
  ];
  return defs.map(([value, title, summary]) => {
    const decoded = decodePrioritySepLocal(value);
    return {
      value,
      hex: decoded.hex,
      title,
      summary,
      decoded,
    };
  });
}

function setDxFlagLocal(existing: string, key: string, value: string): string {
  const target = key.trim().toLowerCase();
  const parts: string[] = [];
  let replaced = false;
  for (const seg of existing.split(";")) {
    const trimmed = seg.trim();
    if (!trimmed) continue;
    const eq = trimmed.indexOf("=");
    if (eq > 0 && trimmed.slice(0, eq).trim().toLowerCase() === target) {
      if (!replaced) {
        parts.push(`${trimmed.slice(0, eq).trim()}=${value.trim()}`);
        replaced = true;
      }
      continue;
    }
    parts.push(trimmed);
  }
  if (!replaced) parts.push(`${key.trim()}=${value.trim()}`);
  return `${parts.join(";")};`;
}

function parseDxFlagLocal(existing: string, key: string): string | null {
  const target = key.trim().toLowerCase();
  for (const seg of existing.split(";")) {
    const trimmed = seg.trim();
    if (!trimmed) continue;
    const eq = trimmed.indexOf("=");
    if (eq > 0 && trimmed.slice(0, eq).trim().toLowerCase() === target) {
      return trimmed.slice(eq + 1).trim();
    }
  }
  return null;
}

function normalizeRespLocal(raw: number): number {
  if (raw <= 10) return 10;
  if (raw >= 90) return 90;
  return Math.min(90, Math.max(10, Math.floor((raw + 5) / 10) * 10));
}

const SKF_STICKYKEYSON = 0x00000001;
const SKF_HOTKEYACTIVE = 0x00000004;
const STICKY_KEYS_DEFAULT_FLAGS = 510;

function parseStickyKeysFlagsLocal(raw: string | null): number {
  if (raw === null) return STICKY_KEYS_DEFAULT_FLAGS;
  const trimmed = raw.trim();
  if (!/^\d+$/.test(trimmed)) return STICKY_KEYS_DEFAULT_FLAGS;
  const n = Number(trimmed);
  return Number.isSafeInteger(n) && n >= 0 ? n : STICKY_KEYS_DEFAULT_FLAGS;
}

function computeStickyKeysFlagsLocal(existing: number, hotkeyOff: boolean): number {
  return hotkeyOff
    ? (existing & ~(SKF_HOTKEYACTIVE | SKF_STICKYKEYSON)) >>> 0
    : (existing | SKF_HOTKEYACTIVE) >>> 0;
}

let mockGamingStore = {
  gameMode: 1 as number | null,
  dxGlobal: "AutoHDREnable=1;SwapEffectUpgradeEnable=0;" as string | null,
  gameDvrEnabled: 1 as number | null,
  appCaptureEnabled: 1 as number | null,
  allowGameDvr: null as number | null,
  networkThrottling: 10 as number | null,
  systemResponsiveness: 20 as number | null,
  win32PrioritySep: 0x02 as number | null,
  hags: 1 as number | null,
  mouseSpeed: "1" as string | null,
  mouseThreshold1: "6" as string | null,
  mouseThreshold2: "10" as string | null,
  stickyKeysFlags: "510" as string | null,
  overlayMinFps: null as number | null,
};

function readMockGamingState(): GamingTweaksState {
  const dxRaw = mockGamingStore.dxGlobal;
  const swapFlag = dxRaw ? parseDxFlagLocal(dxRaw, "SwapEffectUpgradeEnable") : null;
  const prio = mockGamingStore.win32PrioritySep ?? 0x02;
  const resp = normalizeRespLocal(mockGamingStore.systemResponsiveness ?? 20);
  const skFlags = parseStickyKeysFlagsLocal(mockGamingStore.stickyKeysFlags);
  return {
    game_mode_raw: mockGamingStore.gameMode,
    game_mode_enabled: (mockGamingStore.gameMode ?? 1) !== 0,
    dx_global_settings_raw: dxRaw,
    windowed_opt_raw_flag: swapFlag,
    windowed_opt_enabled: swapFlag === "1",
    game_dvr_enabled_raw: mockGamingStore.gameDvrEnabled,
    app_capture_enabled_raw: mockGamingStore.appCaptureEnabled,
    allow_game_dvr_raw: mockGamingStore.allowGameDvr,
    game_dvr_off:
      mockGamingStore.gameDvrEnabled === 0 &&
      mockGamingStore.appCaptureEnabled === 0 &&
      mockGamingStore.allowGameDvr === 0,
    network_throttling_raw: mockGamingStore.networkThrottling,
    network_throttling_disabled: mockGamingStore.networkThrottling === 0xffffffff,
    system_responsiveness_raw: mockGamingStore.systemResponsiveness,
    system_responsiveness: resp,
    win32_priority_separation_raw: mockGamingStore.win32PrioritySep,
    win32_priority_separation: prio,
    win32_priority_decoded: decodePrioritySepLocal(prio),
    hags_raw: mockGamingStore.hags,
    hags_enabled: (mockGamingStore.hags ?? 2) === 2,
    mouse_speed_raw: mockGamingStore.mouseSpeed,
    mouse_threshold1_raw: mockGamingStore.mouseThreshold1,
    mouse_threshold2_raw: mockGamingStore.mouseThreshold2,
    mouse_accel_off:
      mockGamingStore.mouseSpeed?.trim() === "0" &&
      mockGamingStore.mouseThreshold1?.trim() === "0" &&
      mockGamingStore.mouseThreshold2?.trim() === "0",
    sticky_keys_flags_raw: mockGamingStore.stickyKeysFlags,
    sticky_keys_hotkey_off: (skFlags & SKF_HOTKEYACTIVE) === 0,
    overlay_min_fps_raw: mockGamingStore.overlayMinFps,
    dwm_overlay_fix_enabled: mockGamingStore.overlayMinFps === 0,
    presets: buildMockPresets(),
  };
}

function fmtDword(v: number | null): string {
  if (v === null) return "<NOT_PRESENT>";
  const u = v >>> 0;
  return `DWORD(0x${u.toString(16).padStart(8, "0")} / ${u})`;
}

function computeMockDiffs(desired: GamingTweaksDesired): TweakDiffItem[] {
  const diffs: TweakDiffItem[] = [];
  const pushDword = (
    tweak_label: string,
    hive: "HKLM" | "HKCU",
    path: string,
    value_name: string,
    cur: number | null,
    next: number | null,
    requires_reboot = false
  ) => {
    if (cur !== next) {
      diffs.push({
        tweak_label,
        hive,
        path,
        value_name,
        target: `${hive}\\${path}::${value_name}`,
        current_display: fmtDword(cur),
        proposed_display: fmtDword(next),
        requires_reboot,
      });
    }
  };

  pushDword(
    "Windows Game Mode",
    "HKCU",
    "Software\\Microsoft\\GameBar",
    "AutoGameModeEnabled",
    mockGamingStore.gameMode,
    desired.game_mode_enabled ? 1 : 0
  );

  const curDx = mockGamingStore.dxGlobal;
  const nextDx = setDxFlagLocal(
    curDx ?? "",
    "SwapEffectUpgradeEnable",
    desired.windowed_opt_enabled ? "1" : "0"
  );
  if (curDx !== nextDx) {
    diffs.push({
      tweak_label: "Windowed Optimizations",
      hive: "HKCU",
      path: "Software\\Microsoft\\DirectX\\UserGpuPreferences",
      value_name: "DirectXUserGlobalSettings",
      target:
        "HKCU\\Software\\Microsoft\\DirectX\\UserGpuPreferences::DirectXUserGlobalSettings",
      current_display: curDx === null ? "<NOT_PRESENT>" : `REG_SZ("${curDx}")`,
      proposed_display: `REG_SZ("${nextDx}")`,
      requires_reboot: false,
    });
  }

  pushDword(
    "Game DVR (ConfigStore)",
    "HKCU",
    "System\\GameConfigStore",
    "GameDVR_Enabled",
    mockGamingStore.gameDvrEnabled,
    desired.game_dvr_off ? 0 : 1
  );
  pushDword(
    "Game DVR (AppCapture)",
    "HKCU",
    "Software\\Microsoft\\Windows\\CurrentVersion\\GameDVR",
    "AppCaptureEnabled",
    mockGamingStore.appCaptureEnabled,
    desired.game_dvr_off ? 0 : 1
  );
  pushDword(
    "Game DVR Policy Lock",
    "HKLM",
    "SOFTWARE\\Policies\\Microsoft\\Windows\\GameDVR",
    "AllowGameDVR",
    mockGamingStore.allowGameDvr,
    desired.game_dvr_off ? 0 : null
  );

  pushDword(
    "MMCSS Network Throttling",
    "HKLM",
    "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Multimedia\\SystemProfile",
    "NetworkThrottlingIndex",
    mockGamingStore.networkThrottling,
    desired.network_throttling_disabled ? 0xffffffff : 10
  );
  pushDword(
    "MMCSS SystemResponsiveness",
    "HKLM",
    "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Multimedia\\SystemProfile",
    "SystemResponsiveness",
    mockGamingStore.systemResponsiveness,
    normalizeRespLocal(desired.system_responsiveness)
  );
  pushDword(
    "Win32PrioritySeparation",
    "HKLM",
    "SYSTEM\\CurrentControlSet\\Control\\PriorityControl",
    "Win32PrioritySeparation",
    mockGamingStore.win32PrioritySep,
    desired.win32_priority_separation & 0x3f
  );
  pushDword(
    "HAGS (GPU Scheduling)",
    "HKLM",
    "SYSTEM\\CurrentControlSet\\Control\\GraphicsDrivers",
    "HwSchMode",
    mockGamingStore.hags,
    desired.hags_enabled ? 2 : 1,
    true
  );

  if (desired.mouse_accel_off !== null && desired.mouse_accel_off !== undefined) {
    const pushStr = (
      tweak_label: string,
      value_name: string,
      cur: string | null,
      next: string
    ) => {
      if (cur !== next) {
        diffs.push({
          tweak_label,
          hive: "HKCU",
          path: "Control Panel\\Mouse",
          value_name,
          target: `HKCU\\Control Panel\\Mouse::${value_name}`,
          current_display: cur === null ? "<NOT_PRESENT>" : `REG_SZ("${cur}")`,
          proposed_display: `REG_SZ("${next}")`,
          requires_reboot: false,
        });
      }
    };
    pushStr(
      "Mouse Acceleration (Speed)",
      "MouseSpeed",
      mockGamingStore.mouseSpeed,
      desired.mouse_accel_off ? "0" : "1"
    );
    pushStr(
      "Mouse Acceleration (Threshold1)",
      "MouseThreshold1",
      mockGamingStore.mouseThreshold1,
      desired.mouse_accel_off ? "0" : "6"
    );
    pushStr(
      "Mouse Acceleration (Threshold2)",
      "MouseThreshold2",
      mockGamingStore.mouseThreshold2,
      desired.mouse_accel_off ? "0" : "10"
    );
  }

  if (
    desired.sticky_keys_hotkey_off !== null &&
    desired.sticky_keys_hotkey_off !== undefined
  ) {
    const existingSk = parseStickyKeysFlagsLocal(mockGamingStore.stickyKeysFlags);
    const nextSk = String(
      computeStickyKeysFlagsLocal(existingSk, desired.sticky_keys_hotkey_off)
    );
    if (mockGamingStore.stickyKeysFlags !== nextSk) {
      diffs.push({
        tweak_label: "Sticky Keys 5x Shift Hotkey",
        hive: "HKCU",
        path: "Control Panel\\Accessibility\\StickyKeys",
        value_name: "Flags",
        target: "HKCU\\Control Panel\\Accessibility\\StickyKeys::Flags",
        current_display:
          mockGamingStore.stickyKeysFlags === null
            ? "<NOT_PRESENT>"
            : `REG_SZ("${mockGamingStore.stickyKeysFlags}")`,
        proposed_display: `REG_SZ("${nextSk}")`,
        requires_reboot: false,
      });
    }
  }

  if (
    desired.dwm_overlay_fix_enabled !== null &&
    desired.dwm_overlay_fix_enabled !== undefined
  ) {
    if (desired.dwm_overlay_fix_enabled) {
      pushDword(
        "DWM OverlayMinFPS Fix",
        "HKLM",
        "SOFTWARE\\Microsoft\\Windows\\Dwm",
        "OverlayMinFPS",
        mockGamingStore.overlayMinFps,
        0,
        true
      );
    } else if (mockGamingStore.overlayMinFps !== null) {
      pushDword(
        "DWM OverlayMinFPS Fix",
        "HKLM",
        "SOFTWARE\\Microsoft\\Windows\\Dwm",
        "OverlayMinFPS",
        mockGamingStore.overlayMinFps,
        null,
        true
      );
    }
  }

  return diffs;
}

let mockSnapshots: SnapshotEntry[] = [
  {
    id: "snap-preview-0001",
    timestamp_utc: new Date(Date.now() - 1000 * 60 * 14).toISOString(),
    label: "Preview Baseline Sample (No Live Changes)",
    changes: [
      {
        kind: "registry_restore",
        hive: "HKLM",
        path: "SOFTWARE\\MafiusTweakingUtil\\Preview",
        name: "Win32PrioritySeparation",
        previous: { type: "dword", value: 2 },
      },
      {
        kind: "registry_restore",
        hive: "HKCU",
        path: "SOFTWARE\\MafiusTweakingUtil\\Preview",
        name: "GameDVR_Enabled",
        previous: { type: "not_present" },
      },
    ],
  },
];

let mockSnapCounter = 2;

export async function scanSystemProfile(): Promise<SystemProfile> {
  const key = "scan_system_profile";
  const existing = inFlightRequests.get(key) as
    | Promise<SystemProfile>
    | undefined;
  if (existing) {
    return existing;
  }
  const promise = (async () => {
    if (isTauriRuntime()) {
      const { invoke } = await import("@tauri-apps/api/core");
      return invoke<SystemProfile>("scan_system_profile");
    }
    await new Promise((r) => setTimeout(r, 150));
    return {
      ...MOCK_PROFILE,
      scan_timestamp_utc: new Date().toISOString(),
    };
  })().finally(() => {
    if (inFlightRequests.get(key) === promise) {
      inFlightRequests.delete(key);
    }
  });
  inFlightRequests.set(key, promise);
  return promise;
}

export async function getGamingTweaksState(
  forceRefresh = false
): Promise<GamingTweaksState> {
  return dedupeCachedRequest(
    "gaming",
    forceRefresh,
    () => moduleCache.gaming,
    (state) => {
      moduleCache.gaming = state;
    },
    async () => {
      if (isTauriRuntime()) {
        const { invoke } = await import("@tauri-apps/api/core");
        return invoke<GamingTweaksState>("get_gaming_tweaks_state");
      }
      await new Promise((r) => setTimeout(r, 80));
      return readMockGamingState();
    }
  );
}

export async function previewGamingTweaks(
  desired: GamingTweaksDesired
): Promise<TweakDiffItem[]> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<TweakDiffItem[]>("preview_gaming_tweaks", { desired });
  }
  await new Promise((r) => setTimeout(r, 80));
  return computeMockDiffs(desired);
}

export async function applyGamingTweaks(
  desired: GamingTweaksDesired,
  label: string
): Promise<ApplyGamingTweaksResult> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    const res = await invoke<ApplyGamingTweaksResult>("apply_gaming_tweaks", {
      desired,
      label,
    });
    moduleCache.gaming = res.updated_state;
    return res;
  }
  await new Promise((r) => setTimeout(r, 180));
  const diffs = computeMockDiffs(desired);
  if (diffs.length === 0) {
    return {
      snapshot_id: null,
      snapshot_label: label,
      results: [],
      all_verified: true,
      updated_state: readMockGamingState(),
      reboot_required: false,
    };
  }

  const prevSnapshotChanges: RevertOperation[] = diffs.map((d) => {
    let previous: RegValue = { type: "not_present" };
    switch (d.value_name) {
      case "AutoGameModeEnabled":
        previous =
          mockGamingStore.gameMode !== null
            ? { type: "dword", value: mockGamingStore.gameMode }
            : { type: "not_present" };
        break;
      case "DirectXUserGlobalSettings":
        previous =
          mockGamingStore.dxGlobal !== null
            ? { type: "string", value: mockGamingStore.dxGlobal }
            : { type: "not_present" };
        break;
      case "GameDVR_Enabled":
        previous =
          mockGamingStore.gameDvrEnabled !== null
            ? { type: "dword", value: mockGamingStore.gameDvrEnabled }
            : { type: "not_present" };
        break;
      case "AppCaptureEnabled":
        previous =
          mockGamingStore.appCaptureEnabled !== null
            ? { type: "dword", value: mockGamingStore.appCaptureEnabled }
            : { type: "not_present" };
        break;
      case "AllowGameDVR":
        previous =
          mockGamingStore.allowGameDvr !== null
            ? { type: "dword", value: mockGamingStore.allowGameDvr }
            : { type: "not_present" };
        break;
      case "NetworkThrottlingIndex":
        previous =
          mockGamingStore.networkThrottling !== null
            ? { type: "dword", value: mockGamingStore.networkThrottling }
            : { type: "not_present" };
        break;
      case "SystemResponsiveness":
        previous =
          mockGamingStore.systemResponsiveness !== null
            ? { type: "dword", value: mockGamingStore.systemResponsiveness }
            : { type: "not_present" };
        break;
      case "Win32PrioritySeparation":
        previous =
          mockGamingStore.win32PrioritySep !== null
            ? { type: "dword", value: mockGamingStore.win32PrioritySep }
            : { type: "not_present" };
        break;
      case "HwSchMode":
        previous =
          mockGamingStore.hags !== null
            ? { type: "dword", value: mockGamingStore.hags }
            : { type: "not_present" };
        break;
      case "MouseSpeed":
        previous =
          mockGamingStore.mouseSpeed !== null
            ? { type: "string", value: mockGamingStore.mouseSpeed }
            : { type: "not_present" };
        break;
      case "MouseThreshold1":
        previous =
          mockGamingStore.mouseThreshold1 !== null
            ? { type: "string", value: mockGamingStore.mouseThreshold1 }
            : { type: "not_present" };
        break;
      case "MouseThreshold2":
        previous =
          mockGamingStore.mouseThreshold2 !== null
            ? { type: "string", value: mockGamingStore.mouseThreshold2 }
            : { type: "not_present" };
        break;
      case "Flags":
        previous =
          mockGamingStore.stickyKeysFlags !== null
            ? { type: "string", value: mockGamingStore.stickyKeysFlags }
            : { type: "not_present" };
        break;
      case "OverlayMinFPS":
        previous =
          mockGamingStore.overlayMinFps !== null
            ? { type: "dword", value: mockGamingStore.overlayMinFps }
            : { type: "not_present" };
        break;
    }
    return {
      kind: "registry_restore",
      hive: d.hive,
      path: d.path,
      name: d.value_name,
      previous,
    };
  });

  const snapId = `snap-preview-${String(mockSnapCounter++).padStart(4, "0")}`;
  mockSnapshots = [
    {
      id: snapId,
      timestamp_utc: new Date().toISOString(),
      label: label || "Gaming & Scheduler Tweaks",
      changes: prevSnapshotChanges,
    },
    ...mockSnapshots,
  ];

  mockGamingStore = {
    gameMode: desired.game_mode_enabled ? 1 : 0,
    dxGlobal: setDxFlagLocal(
      mockGamingStore.dxGlobal ?? "",
      "SwapEffectUpgradeEnable",
      desired.windowed_opt_enabled ? "1" : "0"
    ),
    gameDvrEnabled: desired.game_dvr_off ? 0 : 1,
    appCaptureEnabled: desired.game_dvr_off ? 0 : 1,
    allowGameDvr: desired.game_dvr_off ? 0 : null,
    networkThrottling: desired.network_throttling_disabled ? 0xffffffff : 10,
    systemResponsiveness: normalizeRespLocal(desired.system_responsiveness),
    win32PrioritySep: desired.win32_priority_separation & 0x3f,
    hags: desired.hags_enabled ? 2 : 1,
    mouseSpeed:
      desired.mouse_accel_off === true
        ? "0"
        : desired.mouse_accel_off === false
        ? "1"
        : mockGamingStore.mouseSpeed,
    mouseThreshold1:
      desired.mouse_accel_off === true
        ? "0"
        : desired.mouse_accel_off === false
        ? "6"
        : mockGamingStore.mouseThreshold1,
    mouseThreshold2:
      desired.mouse_accel_off === true
        ? "0"
        : desired.mouse_accel_off === false
        ? "10"
        : mockGamingStore.mouseThreshold2,
    stickyKeysFlags:
      desired.sticky_keys_hotkey_off !== null &&
      desired.sticky_keys_hotkey_off !== undefined
        ? String(
            computeStickyKeysFlagsLocal(
              parseStickyKeysFlagsLocal(mockGamingStore.stickyKeysFlags),
              desired.sticky_keys_hotkey_off
            )
          )
        : mockGamingStore.stickyKeysFlags,
    overlayMinFps:
      desired.dwm_overlay_fix_enabled === true
        ? 0
        : desired.dwm_overlay_fix_enabled === false
        ? null
        : mockGamingStore.overlayMinFps,
  };

  const results: ApplyItemResult[] = diffs.map((d) => ({
    tweak_label: d.tweak_label,
    target: d.target,
    status: d.proposed_display === "<NOT_PRESENT>" ? "deleted_verified" : "applied_verified",
    expected: d.proposed_display,
    verified: d.proposed_display,
    ok: true,
    requires_reboot: d.requires_reboot,
    message: null,
  }));

  const updatedGamingState = readMockGamingState();
  moduleCache.gaming = updatedGamingState;
  return {
    snapshot_id: snapId,
    snapshot_label: label || "Gaming & Scheduler Tweaks",
    results,
    all_verified: true,
    updated_state: updatedGamingState,
    reboot_required: diffs.some((d) => d.requires_reboot),
  };
}

// --- Slice #3: Power Plan, CPU Idle Guardrails, PCIe ASPM & USB Power Mgmt ---

const MOCK_BALANCED_GUID = "381b4222-f694-41f0-9685-ff5bb260df2e";
const MOCK_MAFIUS_GUID = "a1b2c3d4-0000-4000-8000-000000000001";

const mockUsbDevices: UsbPowerDevice[] = [
  {
    device_name: "USB Root Hub (USB 3.0)",
    instance_id: "USB\\ROOT_HUB30\\4&1A2B3C4D&0&0",
    reg_params_path:
      "SYSTEM\\CurrentControlSet\\Enum\\USB\\ROOT_HUB30\\4&1A2B3C4D&0&0\\Device Parameters",
    enhanced_pm_enabled: true,
    raw_value: 1,
    service: "USBHUB3",
  },
  {
    device_name: "AMD USB 3.10 eXtensible Host Controller",
    instance_id: "USB\\ROOT_HUB30\\5&2C3D4E5F&0&0",
    reg_params_path:
      "SYSTEM\\CurrentControlSet\\Enum\\USB\\ROOT_HUB30\\5&2C3D4E5F&0&0\\Device Parameters",
    enhanced_pm_enabled: true,
    raw_value: 1,
    service: "USBXHCI",
  },
  {
    device_name: "Logitech LIGHTSPEED Receiver",
    instance_id: "USB\\VID_046D&PID_C547\\6&11223344&0&2",
    reg_params_path:
      "SYSTEM\\CurrentControlSet\\Enum\\USB\\VID_046D&PID_C547\\6&11223344&0&2\\Device Parameters",
    enhanced_pm_enabled: null,
    raw_value: null,
    service: "HidUsb",
  },
  {
    device_name: "Wooting 60HE+ Keyboard",
    instance_id: "USB\\VID_31E3&PID_1312\\7&55667788&0&1",
    reg_params_path:
      "SYSTEM\\CurrentControlSet\\Enum\\USB\\VID_31E3&PID_1312\\7&55667788&0&1\\Device Parameters",
    enhanced_pm_enabled: true,
    raw_value: 1,
    service: "HidUsb",
  },
  {
    device_name: "Generic SuperSpeed USB Hub",
    instance_id: "USB\\VID_0BDA&PID_0411\\5&99AABBCC&0&4",
    reg_params_path:
      "SYSTEM\\CurrentControlSet\\Enum\\USB\\VID_0BDA&PID_0411\\5&99AABBCC&0&4\\Device Parameters",
    enhanced_pm_enabled: false,
    raw_value: 0,
    service: "USBHUB3",
  },
];

const mockPowerStore = {
  activeSchemeGuid: MOCK_BALANCED_GUID,
  activeSchemeName: "Balanced",
  mafiusPlanExists: false,
  mafiusPlanGuid: null as string | null,
  mafiusPlanIsLegacy: false,
  mafiusPlanDuplicates: 0,
  minState: 5,
  epp: 50,
  coreParking: 5,
  idleDisable: 0,
  aspm: 1,
  usbSuspend: 1,
};

function readMockPowerState(): PowerTweaksState {
  const topo = MOCK_PROFILE.cpu.topology_hint;
  const locked = topo === "likely_dual_ccd_x3d" || topo === "hybrid_p_e";
  const disabledCount = mockUsbDevices.filter((d) => d.raw_value === 0).length;
  return {
    active_scheme_guid: mockPowerStore.activeSchemeGuid,
    active_scheme_name: mockPowerStore.activeSchemeName,
    mafius_plan_exists: mockPowerStore.mafiusPlanExists,
    mafius_plan_guid: mockPowerStore.mafiusPlanGuid,
    is_using_mafius_plan:
      mockPowerStore.mafiusPlanGuid !== null &&
      mockPowerStore.activeSchemeGuid === mockPowerStore.mafiusPlanGuid,
    mafius_plan_is_legacy: mockPowerStore.mafiusPlanIsLegacy,
    mafius_plan_duplicates: mockPowerStore.mafiusPlanDuplicates,
    min_processor_state: mockPowerStore.minState,
    min_processor_state_raw: mockPowerStore.minState,
    epp: mockPowerStore.epp,
    epp_raw: mockPowerStore.epp,
    core_parking_min_cores: mockPowerStore.coreParking,
    core_parking_raw: mockPowerStore.coreParking,
    idle_disable: mockPowerStore.idleDisable,
    idle_disable_raw: mockPowerStore.idleDisable,
    pcie_aspm: mockPowerStore.aspm,
    pcie_aspm_raw: mockPowerStore.aspm,
    usb_selective_suspend: mockPowerStore.usbSuspend,
    usb_selective_suspend_raw: mockPowerStore.usbSuspend,
    usb_devices: mockUsbDevices.map((d) => ({ ...d })),
    usb_enhanced_pm_disabled_count: disabledCount,
    usb_enhanced_pm_all_off:
      mockUsbDevices.length > 0 && disabledCount === mockUsbDevices.length,
    topology_hint: topo,
    core_parking_locked: locked,
    core_parking_lock_reason: locked
      ? "Locked for asymmetric CPU topology (Dual-CCD X3D / Hybrid P+E)."
      : null,
  };
}

function computeMockPowerDiffs(desired: PowerTweaksDesired): TweakDiffItem[] {
  const diffs: TweakDiffItem[] = [];
  const normMin = desired.min_processor_state >= 100 ? 100 : 5;
  const normEpp = desired.epp === 0 ? 0 : 50;
  const normCp = desired.core_parking_min_cores >= 100 ? 100 : 5;
  const normIdle = desired.idle_disable !== 0 ? 1 : 0;
  const normAspm = desired.pcie_aspm === 0 ? 0 : desired.pcie_aspm === 1 ? 1 : 2;
  const normUsbSusp = desired.usb_selective_suspend === 0 ? 0 : 1;

  if (desired.ensure_mafius_plan) {
    if (!mockPowerStore.mafiusPlanExists) {
      diffs.push({
        tweak_label: "Create & Activate Power Plan",
        hive: "HKLM",
        path: "SYSTEM\\CurrentControlSet\\Control\\Power\\User\\PowerSchemes",
        value_name: "ActivePowerScheme",
        target: "POWERCFG_CREATE::MafiusPerformance",
        current_display: `${mockPowerStore.activeSchemeName} (${mockPowerStore.activeSchemeGuid})`,
        proposed_display: `Mafius Performance (cloned from ${mockPowerStore.activeSchemeName})`,
        requires_reboot: false,
      });
    } else if (
      mockPowerStore.activeSchemeGuid !== mockPowerStore.mafiusPlanGuid
    ) {
      diffs.push({
        tweak_label: "Switch Active Power Plan",
        hive: "HKLM",
        path: "SYSTEM\\CurrentControlSet\\Control\\Power\\User\\PowerSchemes",
        value_name: "ActivePowerScheme",
        target: `POWERCFG_ACTIVE::${mockPowerStore.mafiusPlanGuid}`,
        current_display: `${mockPowerStore.activeSchemeName} (${mockPowerStore.activeSchemeGuid})`,
        proposed_display: `Mafius Performance (${mockPowerStore.mafiusPlanGuid})`,
        requires_reboot: false,
      });
    }
  }

  const pushAc = (
    label: string,
    sub: string,
    setting: string,
    valueName: string,
    cur: number,
    next: number,
    fmt: (v: number) => string
  ) => {
    if (cur !== next) {
      diffs.push({
        tweak_label: label,
        hive: "HKLM",
        path: `SYSTEM\\CurrentControlSet\\Control\\Power\\User\\PowerSchemes\\<scheme>\\${sub}\\${setting}`,
        value_name: valueName,
        target: `POWERCFG_AC::${sub}\\${setting}`,
        current_display: fmt(cur),
        proposed_display: fmt(next),
        requires_reboot: false,
      });
    }
  };

  pushAc(
    "Min Processor State",
    "54533251-82be-4824-96c1-47b60b740d00",
    "893dee8e-2bef-41e0-89c6-b55d0929964c",
    "PROCTHROTTLEMIN",
    mockPowerStore.minState,
    normMin,
    (v) => `${v}%`
  );
  pushAc(
    "Energy Perf Preference",
    "54533251-82be-4824-96c1-47b60b740d00",
    "36687f9e-e3a5-4dbf-b1dc-15eb381c6863",
    "PERFEPP",
    mockPowerStore.epp,
    normEpp,
    (v) => (v === 0 ? "0 (Max Performance)" : `${v} (Balanced)`)
  );
  pushAc(
    "Core Parking (Min Cores)",
    "54533251-82be-4824-96c1-47b60b740d00",
    "0cc5b647-c1df-4637-891a-dec35c318583",
    "CPMINCORES",
    mockPowerStore.coreParking,
    normCp,
    (v) => (v >= 100 ? "100% (Core Parking OFF)" : `${v}% (Default)`)
  );
  pushAc(
    "CPU C-States (IDLEDISABLE)",
    "54533251-82be-4824-96c1-47b60b740d00",
    "5d76a2ca-e8c0-402f-a133-2158492d58ad",
    "IDLEDISABLE",
    mockPowerStore.idleDisable,
    normIdle,
    (v) => (v === 0 ? "0 (C-States Enabled)" : "1 (C-States Disabled)")
  );
  pushAc(
    "PCIe Link State (ASPM)",
    "501a4d13-42af-4429-9fd1-a8218c268e20",
    "ee12f906-d277-404b-b6da-e5fa1a576df5",
    "ASPM",
    mockPowerStore.aspm,
    normAspm,
    (v) =>
      v === 0
        ? "0 (Off)"
        : v === 1
        ? "1 (Moderate Savings)"
        : "2 (Max Savings)"
  );
  pushAc(
    "USB Selective Suspend",
    "2a737441-1930-4402-8d77-b2bebba308a3",
    "48e6b7a6-50f5-4782-a5d4-53bb8f07e226",
    "USBSELECTIVESUSPEND",
    mockPowerStore.usbSuspend,
    normUsbSusp,
    (v) => (v === 0 ? "0 (Disabled)" : "1 (Enabled)")
  );

  for (const dev of mockUsbDevices) {
    if (desired.usb_enhanced_pm_off && dev.raw_value !== 0) {
      diffs.push({
        tweak_label: `USB PM: ${dev.device_name}`,
        hive: "HKLM",
        path: dev.reg_params_path,
        value_name: "EnhancedPowerManagementEnabled",
        target: `HKLM\\${dev.reg_params_path}::EnhancedPowerManagementEnabled`,
        current_display: fmtDword(dev.raw_value),
        proposed_display: fmtDword(0),
        requires_reboot: true,
      });
    } else if (desired.usb_enhanced_pm_off === false && dev.raw_value === 0) {
      diffs.push({
        tweak_label: `USB PM: ${dev.device_name}`,
        hive: "HKLM",
        path: dev.reg_params_path,
        value_name: "EnhancedPowerManagementEnabled",
        target: `HKLM\\${dev.reg_params_path}::EnhancedPowerManagementEnabled`,
        current_display: fmtDword(0),
        proposed_display: fmtDword(1),
        requires_reboot: true,
      });
    }
  }

  return diffs;
}

export async function getPowerTweaksState(
  forceRefresh = false
): Promise<PowerTweaksState> {
  return dedupeCachedRequest(
    "power",
    forceRefresh,
    () => moduleCache.power,
    (state) => {
      moduleCache.power = state;
    },
    async () => {
      if (isTauriRuntime()) {
        const { invoke } = await import("@tauri-apps/api/core");
        return invoke<PowerTweaksState>("get_power_tweaks_state");
      }
      await new Promise((r) => setTimeout(r, 80));
      return readMockPowerState();
    }
  );
}

export async function previewPowerTweaks(
  desired: PowerTweaksDesired
): Promise<TweakDiffItem[]> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<TweakDiffItem[]>("preview_power_tweaks", { desired });
  }
  await new Promise((r) => setTimeout(r, 80));
  return computeMockPowerDiffs(desired);
}

export async function applyPowerTweaks(
  desired: PowerTweaksDesired,
  label: string
): Promise<ApplyPowerTweaksResult> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    const res = await invoke<ApplyPowerTweaksResult>("apply_power_tweaks", {
      desired,
      label,
    });
    moduleCache.power = res.updated_state;
    return res;
  }
  await new Promise((r) => setTimeout(r, 180));
  const diffs = computeMockPowerDiffs(desired);
  if (diffs.length === 0) {
    return {
      snapshot_id: null,
      snapshot_label: label,
      results: [],
      all_verified: true,
      updated_state: readMockPowerState(),
      reboot_required: false,
    };
  }

  const prevOps: RevertOperation[] = [];
  if (
    desired.ensure_mafius_plan &&
    mockPowerStore.activeSchemeGuid !== mockPowerStore.mafiusPlanGuid
  ) {
    prevOps.push({
      kind: "power_cfg_active_scheme",
      previous_scheme_guid: mockPowerStore.activeSchemeGuid,
    });
  }
  const targetGuid = desired.ensure_mafius_plan
    ? MOCK_MAFIUS_GUID
    : mockPowerStore.activeSchemeGuid;
  const pushPrevAc = (
    sub: string,
    setting: string,
    prev: number,
    next: number
  ) => {
    if (prev !== next) {
      prevOps.push({
        kind: "power_cfg_set_ac",
        scheme_guid: targetGuid,
        subgroup_guid: sub,
        setting_guid: setting,
        previous_value: prev,
      });
    }
  };
  const normMin = desired.min_processor_state >= 100 ? 100 : 5;
  const normEpp = desired.epp === 0 ? 0 : 50;
  const normCp = desired.core_parking_min_cores >= 100 ? 100 : 5;
  const normIdle = desired.idle_disable !== 0 ? 1 : 0;
  const normAspm = desired.pcie_aspm === 0 ? 0 : desired.pcie_aspm === 1 ? 1 : 2;
  const normUsbSusp = desired.usb_selective_suspend === 0 ? 0 : 1;

  pushPrevAc("54533251-82be-4824-96c1-47b60b740d00", "893dee8e-2bef-41e0-89c6-b55d0929964c", mockPowerStore.minState, normMin);
  pushPrevAc("54533251-82be-4824-96c1-47b60b740d00", "36687f9e-e3a5-4dbf-b1dc-15eb381c6863", mockPowerStore.epp, normEpp);
  pushPrevAc("54533251-82be-4824-96c1-47b60b740d00", "0cc5b647-c1df-4637-891a-dec35c318583", mockPowerStore.coreParking, normCp);
  pushPrevAc("54533251-82be-4824-96c1-47b60b740d00", "5d76a2ca-e8c0-402f-a133-2158492d58ad", mockPowerStore.idleDisable, normIdle);
  pushPrevAc("501a4d13-42af-4429-9fd1-a8218c268e20", "ee12f906-d277-404b-b6da-e5fa1a576df5", mockPowerStore.aspm, normAspm);
  pushPrevAc("2a737441-1930-4402-8d77-b2bebba308a3", "48e6b7a6-50f5-4782-a5d4-53bb8f07e226", mockPowerStore.usbSuspend, normUsbSusp);

  for (const dev of mockUsbDevices) {
    if (desired.usb_enhanced_pm_off && dev.raw_value !== 0) {
      prevOps.push({
        kind: "registry_restore",
        hive: "HKLM",
        path: dev.reg_params_path,
        name: "EnhancedPowerManagementEnabled",
        previous:
          dev.raw_value !== null
            ? { type: "dword", value: dev.raw_value }
            : { type: "not_present" },
      });
      dev.raw_value = 0;
      dev.enhanced_pm_enabled = false;
    } else if (desired.usb_enhanced_pm_off === false && dev.raw_value === 0) {
      prevOps.push({
        kind: "registry_restore",
        hive: "HKLM",
        path: dev.reg_params_path,
        name: "EnhancedPowerManagementEnabled",
        previous: { type: "dword", value: 0 },
      });
      dev.raw_value = 1;
      dev.enhanced_pm_enabled = true;
    }
  }

  if (desired.ensure_mafius_plan) {
    mockPowerStore.mafiusPlanExists = true;
    mockPowerStore.mafiusPlanGuid = MOCK_MAFIUS_GUID;
    mockPowerStore.mafiusPlanIsLegacy = false;
    mockPowerStore.mafiusPlanDuplicates = 0;
    mockPowerStore.activeSchemeGuid = MOCK_MAFIUS_GUID;
    mockPowerStore.activeSchemeName = "Mafius Performance";
  }
  mockPowerStore.minState = normMin;
  mockPowerStore.epp = normEpp;
  mockPowerStore.coreParking = normCp;
  mockPowerStore.idleDisable = normIdle;
  mockPowerStore.aspm = normAspm;
  mockPowerStore.usbSuspend = normUsbSusp;

  const snapId = `snap-preview-${String(mockSnapCounter++).padStart(4, "0")}`;
  mockSnapshots = [
    {
      id: snapId,
      timestamp_utc: new Date().toISOString(),
      label: label || "Power & USB/PCIe Tweaks",
      changes: prevOps,
    },
    ...mockSnapshots,
  ];

  const results: ApplyItemResult[] = diffs.map((d) => ({
    tweak_label: d.tweak_label,
    target: d.target,
    status: "applied_verified",
    expected: d.proposed_display,
    verified: d.proposed_display,
    ok: true,
    requires_reboot: d.requires_reboot,
    message: null,
  }));

  const updatedPowerState = readMockPowerState();
  moduleCache.power = updatedPowerState;
  return {
    snapshot_id: snapId,
    snapshot_label: label || "Power & USB/PCIe Tweaks",
    results,
    all_verified: true,
    updated_state: updatedPowerState,
    reboot_required: diffs.some((d) => d.requires_reboot),
  };
}

// --- Slice #4: IRQ, MSI Mode & Interrupt Affinity Mapper ---

const MSI_SUBKEY_REL =
  "Device Parameters\\Interrupt Management\\MessageSignaledInterruptProperties";
const AFF_SUBKEY_REL = "Device Parameters\\Interrupt Management\\Affinity Policy";

const mockIrqDevices: IrqDevice[] = [
  {
    instance_id: "PCI\\VEN_10DE&DEV_2702&SUBSYS_89341043&REV_A1\\4&21F8B9C1&0&0009",
    hardware_id: "VEN_10DE&DEV_2702&SUBSYS_89341043&REV_A1",
    instance_subkey: "4&21F8B9C1&0&0009",
    reg_base_path:
      "SYSTEM\\CurrentControlSet\\Enum\\PCI\\VEN_10DE&DEV_2702&SUBSYS_89341043&REV_A1\\4&21F8B9C1&0&0009",
    display_name: "NVIDIA GeForce RTX 4080 SUPER",
    category: "gpu",
    service: "nvlddmkm",
    class_name: "Display",
    class_guid: "{4d36e968-e325-11ce-bfc1-08002be10318}",
    msi_supported_raw: 0,
    msi_enabled: false,
    device_policy_raw: null,
    affinity_mode: "default",
    affinity_raw_bytes: null,
    affinity_mask: null,
    affinity_cpus: [],
    attached_peripherals: [],
    controller_bus_type: null,
    pci_location: "1:0:0",
    vid_pid: "10DE:2702",
  },
  {
    instance_id: "PCI\\VEN_1022&DEV_15B6&SUBSYS_88771043&REV_00\\4&16A0B821&0&0341",
    hardware_id: "VEN_1022&DEV_15B6&SUBSYS_88771043&REV_00",
    instance_subkey: "4&16A0B821&0&0341",
    reg_base_path:
      "SYSTEM\\CurrentControlSet\\Enum\\PCI\\VEN_1022&DEV_15B6&SUBSYS_88771043&REV_00\\4&16A0B821&0&0341",
    display_name: "AMD USB 3.10 eXtensible Host Controller",
    category: "usb_xhci",
    service: "USBXHCI",
    class_name: "USB",
    class_guid: "{36fc9e60-c465-11cf-8056-444553540000}",
    msi_supported_raw: 1,
    msi_enabled: true,
    device_policy_raw: 4,
    affinity_mode: "specified",
    affinity_raw_bytes: [0x40],
    affinity_mask: 0x40,
    affinity_cpus: [6],
    attached_peripherals: [
      { kind: "mouse", name: "Wireless mouse 8k dongle-L", vid_pid: "373B:10A6" },
      { kind: "keyboard", name: "Wooting 60HE (ARM)", vid_pid: "31E3:1312" },
    ],
    controller_bus_type: "CPU DIRECT",
    pci_location: "10:0:3",
    vid_pid: "1022:15B6",
  },
  {
    instance_id: "PCI\\VEN_1022&DEV_43F7&SUBSYS_11421B21&REV_01\\6&30C12E4F&0&00600011",
    hardware_id: "VEN_1022&DEV_43F7&SUBSYS_11421B21&REV_01",
    instance_subkey: "6&30C12E4F&0&00600011",
    reg_base_path:
      "SYSTEM\\CurrentControlSet\\Enum\\PCI\\VEN_1022&DEV_43F7&SUBSYS_11421B21&REV_01\\6&30C12E4F&0&00600011",
    display_name: "ASMedia USB 3.20 eXtensible Host Controller",
    category: "usb_xhci",
    service: "USBXHCI",
    class_name: "USB",
    class_guid: "{36fc9e60-c465-11cf-8056-444553540000}",
    msi_supported_raw: 0,
    msi_enabled: false,
    device_policy_raw: 4,
    affinity_mode: "specified",
    affinity_raw_bytes: [0x80],
    affinity_mask: 0x80,
    affinity_cpus: [7],
    attached_peripherals: [
      { kind: "audio", name: "PRO X", vid_pid: "046D:0AAA" },
    ],
    controller_bus_type: "CHIPSET",
    pci_location: "6:0:0",
    vid_pid: "1022:43F7",
  },
  {
    instance_id: "PCI\\VEN_8086&DEV_125C&SUBSYS_88671043&REV_04\\6&1D2E3F4A&0&00480011",
    hardware_id: "VEN_8086&DEV_125C&SUBSYS_88671043&REV_04",
    instance_subkey: "6&1D2E3F4A&0&00480011",
    reg_base_path:
      "SYSTEM\\CurrentControlSet\\Enum\\PCI\\VEN_8086&DEV_125C&SUBSYS_88671043&REV_04\\6&1D2E3F4A&0&00480011",
    display_name: "Intel(R) Ethernet Controller I226-V",
    category: "nic",
    service: "e2fexpress",
    class_name: "Net",
    class_guid: "{4d36e972-e325-11ce-bfc1-08002be10318}",
    msi_supported_raw: 1,
    msi_enabled: true,
    device_policy_raw: null,
    affinity_mode: "default",
    affinity_raw_bytes: null,
    affinity_mask: null,
    affinity_cpus: [],
    attached_peripherals: [],
    controller_bus_type: null,
    pci_location: "7:0:0",
    vid_pid: "8086:125C",
  },
  {
    instance_id: "PCI\\VEN_1022&DEV_15E3&SUBSYS_88771043&REV_00\\4&16A0B821&0&0641",
    hardware_id: "VEN_1022&DEV_15E3&SUBSYS_88771043&REV_00",
    instance_subkey: "4&16A0B821&0&0641",
    reg_base_path:
      "SYSTEM\\CurrentControlSet\\Enum\\PCI\\VEN_1022&DEV_15E3&SUBSYS_88771043&REV_00\\4&16A0B821&0&0641",
    display_name: "High Definition Audio Controller",
    category: "audio",
    service: "HDAudBus",
    class_name: "System",
    class_guid: "{4d36e97d-e325-11ce-bfc1-08002be10318}",
    msi_supported_raw: null,
    msi_enabled: false,
    device_policy_raw: null,
    affinity_mode: "default",
    affinity_raw_bytes: null,
    affinity_mask: null,
    affinity_cpus: [],
    attached_peripherals: [],
    controller_bus_type: null,
    pci_location: "10:0:6",
    vid_pid: "1022:15E3",
  },
];

function encodeKaffinityLeLocal(mask: bigint): number[] {
  const bytes: number[] = [];
  let v = mask;
  for (let i = 0; i < 8; i++) {
    bytes.push(Number(v & 0xffn));
    v >>= 8n;
  }
  while (bytes.length > 1 && bytes[bytes.length - 1] === 0) {
    bytes.pop();
  }
  return bytes;
}

function cpusToMaskBigInt(cpus: number[], logicalThreads: number): bigint {
  if (cpus.length === 0) {
    throw new Error("Select at least one logical CPU thread (empty mask is rejected).");
  }
  const max = Math.min(logicalThreads, 64);
  let mask = 0n;
  for (const cpu of cpus) {
    if (cpu < 0 || cpu >= max) {
      throw new Error(`CPU ${cpu} exceeds supported logical thread range (0..${max - 1}).`);
    }
    mask |= 1n << BigInt(cpu);
  }
  return mask;
}

function fmtBytesHex(bytes: number[]): string {
  return bytes.map((b) => b.toString(16).toUpperCase().padStart(2, "0")).join(" ");
}

function readMockIrqState(): IrqState {
  return {
    logical_threads: 16,
    physical_cores: 8,
    smt_enabled: true,
    primary_gaming_cores: [2, 4, 6, 8, 10, 12, 14],
    devices: mockIrqDevices.map((d) => ({
      ...d,
      affinity_raw_bytes: d.affinity_raw_bytes ? [...d.affinity_raw_bytes] : null,
      affinity_cpus: [...d.affinity_cpus],
      attached_peripherals: d.attached_peripherals.map((p) => ({ ...p })),
    })),
  };
}

function computeMockIrqDiffs(edits: IrqDeviceEdit[]): TweakDiffItem[] {
  const diffs: TweakDiffItem[] = [];
  for (const edit of edits) {
    const dev = mockIrqDevices.find(
      (d) => d.instance_id.toUpperCase() === edit.instance_id.toUpperCase()
    );
    if (!dev) {
      throw new Error(`Safety blocklist rejected device: ${edit.instance_id}`);
    }
    const msiPath = `${dev.reg_base_path}\\${MSI_SUBKEY_REL}`;
    const affPath = `${dev.reg_base_path}\\${AFF_SUBKEY_REL}`;
    const nextMsiRaw = edit.msi_enabled ? 1 : 0;

    if (dev.msi_supported_raw !== nextMsiRaw) {
      diffs.push({
        tweak_label: `${dev.display_name} — MSI Mode`,
        hive: "HKLM",
        path: msiPath,
        value_name: "MSISupported",
        target: `HKLM\\${msiPath}::MSISupported`,
        current_display:
          dev.msi_supported_raw === null
            ? "<NOT_PRESENT> — Legacy IRQ"
            : dev.msi_supported_raw === 1
            ? "REG_DWORD(1) — MSI ON"
            : "REG_DWORD(0) — Legacy IRQ",
        proposed_display: edit.msi_enabled
          ? "REG_DWORD(1) — MSI ON"
          : "REG_DWORD(0) — Legacy IRQ",
        requires_reboot: true,
      });
    }

    if (edit.affinity_mode === "specified") {
      const mask = cpusToMaskBigInt(edit.affinity_cpus, 16);
      const encoded = encodeKaffinityLeLocal(mask);
      const sorted = [...new Set(edit.affinity_cpus)].sort((a, b) => a - b);

      if (dev.device_policy_raw !== 4) {
        diffs.push({
          tweak_label: `${dev.display_name} — Affinity Policy`,
          hive: "HKLM",
          path: affPath,
          value_name: "DevicePolicy",
          target: `HKLM\\${affPath}::DevicePolicy`,
          current_display:
            dev.device_policy_raw === null
              ? "<NOT_PRESENT> — Windows Default"
              : `REG_DWORD(${dev.device_policy_raw})`,
          proposed_display: "REG_DWORD(4) — Specified Processors",
          requires_reboot: true,
        });
      }
      const sameBytes =
        dev.affinity_raw_bytes !== null &&
        dev.affinity_raw_bytes.length === encoded.length &&
        dev.affinity_raw_bytes.every((b, idx) => b === encoded[idx]);
      if (!sameBytes) {
        diffs.push({
          tweak_label: `${dev.display_name} — Core Affinity Mask`,
          hive: "HKLM",
          path: affPath,
          value_name: "AssignmentSetOverride",
          target: `HKLM\\${affPath}::AssignmentSetOverride`,
          current_display:
            dev.affinity_raw_bytes === null
              ? "<NOT_PRESENT> — Windows Default"
              : `REG_BINARY([${fmtBytesHex(dev.affinity_raw_bytes)}]) — 0x${(
                  dev.affinity_mask ?? 0
                )
                  .toString(16)
                  .toUpperCase()} (CPU ${dev.affinity_cpus.join(", ")})`,
          proposed_display: `REG_BINARY([${fmtBytesHex(encoded)}]) — 0x${mask
            .toString(16)
            .toUpperCase()} (CPU ${sorted.join(", ")})`,
          requires_reboot: true,
        });
      }
    } else {
      if (dev.device_policy_raw !== null) {
        diffs.push({
          tweak_label: `${dev.display_name} — Affinity Policy`,
          hive: "HKLM",
          path: affPath,
          value_name: "DevicePolicy",
          target: `HKLM\\${affPath}::DevicePolicy`,
          current_display:
            dev.device_policy_raw === 4
              ? "REG_DWORD(4) — Specified Processors"
              : `REG_DWORD(${dev.device_policy_raw})`,
          proposed_display: "DELETE (Windows Default)",
          requires_reboot: true,
        });
      }
      if (dev.affinity_raw_bytes !== null) {
        diffs.push({
          tweak_label: `${dev.display_name} — Core Affinity Mask`,
          hive: "HKLM",
          path: affPath,
          value_name: "AssignmentSetOverride",
          target: `HKLM\\${affPath}::AssignmentSetOverride`,
          current_display: `REG_BINARY([${fmtBytesHex(dev.affinity_raw_bytes)}]) — 0x${(
            dev.affinity_mask ?? 0
          )
            .toString(16)
            .toUpperCase()} (CPU ${dev.affinity_cpus.join(", ")})`,
          proposed_display: "DELETE (Windows Default)",
          requires_reboot: true,
        });
      }
    }
  }
  return diffs;
}

export async function getIrqState(forceRefresh = false): Promise<IrqState> {
  return dedupeCachedRequest(
    "irq",
    forceRefresh,
    () => moduleCache.irq,
    (state) => {
      moduleCache.irq = state;
    },
    async () => {
      if (isTauriRuntime()) {
        const { invoke } = await import("@tauri-apps/api/core");
        return invoke<IrqState>("get_irq_state");
      }
      await new Promise((r) => setTimeout(r, 80));
      return readMockIrqState();
    }
  );
}

export async function previewIrqTweaks(
  edits: IrqDeviceEdit[]
): Promise<TweakDiffItem[]> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<TweakDiffItem[]>("preview_irq_tweaks", { edits });
  }
  await new Promise((r) => setTimeout(r, 80));
  return computeMockIrqDiffs(edits);
}

export async function applyIrqTweaks(
  edits: IrqDeviceEdit[],
  label: string
): Promise<ApplyIrqTweaksResult> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    const res = await invoke<ApplyIrqTweaksResult>("apply_irq_tweaks", { edits, label });
    moduleCache.irq = res.updated_state;
    return res;
  }
  await new Promise((r) => setTimeout(r, 180));
  const diffs = computeMockIrqDiffs(edits);
  if (diffs.length === 0) {
    return {
      snapshot_id: null,
      snapshot_label: label,
      results: [],
      all_verified: true,
      updated_state: readMockIrqState(),
      reboot_required: false,
    };
  }

  const prevOps: RevertOperation[] = [];
  for (const edit of edits) {
    const dev = mockIrqDevices.find(
      (d) => d.instance_id.toUpperCase() === edit.instance_id.toUpperCase()
    );
    if (!dev) continue;
    const msiPath = `${dev.reg_base_path}\\${MSI_SUBKEY_REL}`;
    const affPath = `${dev.reg_base_path}\\${AFF_SUBKEY_REL}`;
    const nextMsiRaw = edit.msi_enabled ? 1 : 0;

    if (dev.msi_supported_raw !== nextMsiRaw) {
      prevOps.push({
        kind: "registry_restore",
        hive: "HKLM",
        path: msiPath,
        name: "MSISupported",
        previous:
          dev.msi_supported_raw !== null
            ? { type: "dword", value: dev.msi_supported_raw }
            : { type: "not_present" },
      });
      dev.msi_supported_raw = nextMsiRaw;
      dev.msi_enabled = edit.msi_enabled;
    }

    if (edit.affinity_mode === "specified") {
      const mask = cpusToMaskBigInt(edit.affinity_cpus, 16);
      const encoded = encodeKaffinityLeLocal(mask);
      const sorted = [...new Set(edit.affinity_cpus)].sort((a, b) => a - b);
      if (dev.device_policy_raw !== 4) {
        prevOps.push({
          kind: "registry_restore",
          hive: "HKLM",
          path: affPath,
          name: "DevicePolicy",
          previous:
            dev.device_policy_raw !== null
              ? { type: "dword", value: dev.device_policy_raw }
              : { type: "not_present" },
        });
        dev.device_policy_raw = 4;
      }
      const sameBytes =
        dev.affinity_raw_bytes !== null &&
        dev.affinity_raw_bytes.length === encoded.length &&
        dev.affinity_raw_bytes.every((b, idx) => b === encoded[idx]);
      if (!sameBytes) {
        prevOps.push({
          kind: "registry_restore",
          hive: "HKLM",
          path: affPath,
          name: "AssignmentSetOverride",
          previous:
            dev.affinity_raw_bytes !== null
              ? { type: "binary", value: [...dev.affinity_raw_bytes] }
              : { type: "not_present" },
        });
        dev.affinity_raw_bytes = encoded;
        dev.affinity_mask = Number(mask);
        dev.affinity_cpus = sorted;
      }
      dev.affinity_mode = "specified";
    } else {
      if (dev.device_policy_raw !== null) {
        prevOps.push({
          kind: "registry_restore",
          hive: "HKLM",
          path: affPath,
          name: "DevicePolicy",
          previous: { type: "dword", value: dev.device_policy_raw },
        });
        dev.device_policy_raw = null;
      }
      if (dev.affinity_raw_bytes !== null) {
        prevOps.push({
          kind: "registry_restore",
          hive: "HKLM",
          path: affPath,
          name: "AssignmentSetOverride",
          previous: { type: "binary", value: [...dev.affinity_raw_bytes] },
        });
        dev.affinity_raw_bytes = null;
        dev.affinity_mask = null;
        dev.affinity_cpus = [];
      }
      dev.affinity_mode = "default";
    }
  }

  const snapId = `snap-preview-${String(mockSnapCounter++).padStart(4, "0")}`;
  mockSnapshots = [
    {
      id: snapId,
      timestamp_utc: new Date().toISOString(),
      label: label || "IRQ, MSI & Affinity",
      changes: prevOps,
    },
    ...mockSnapshots,
  ];

  const results: ApplyItemResult[] = diffs.map((d) => ({
    tweak_label: d.tweak_label,
    target: d.target,
    status: d.proposed_display.startsWith("DELETE")
      ? "deleted_verified"
      : "applied_verified",
    expected: d.proposed_display,
    verified: d.proposed_display,
    ok: true,
    requires_reboot: true,
    message: null,
  }));

  const updatedIrqState = readMockIrqState();
  moduleCache.irq = updatedIrqState;
  return {
    snapshot_id: snapId,
    snapshot_label: label || "IRQ, MSI & Affinity",
    results,
    all_verified: true,
    updated_state: updatedIrqState,
    reboot_required: true,
  };
}

export async function listSnapshots(): Promise<SnapshotEntry[]> {
  const key = "list_snapshots";
  const existing = inFlightRequests.get(key) as
    | Promise<SnapshotEntry[]>
    | undefined;
  if (existing) {
    return existing;
  }
  const promise = (async () => {
    if (isTauriRuntime()) {
      const { invoke } = await import("@tauri-apps/api/core");
      return invoke<SnapshotEntry[]>("list_snapshots");
    }
    return [...mockSnapshots];
  })().finally(() => {
    if (inFlightRequests.get(key) === promise) {
      inFlightRequests.delete(key);
    }
  });
  inFlightRequests.set(key, promise);
  return promise;
}

export async function revertSnapshot(snapshotId: string): Promise<RevertReport> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    const report = await invoke<RevertReport>("revert_snapshot", { snapshotId });
    clearModuleStateCache();
    return report;
  }
  clearModuleStateCache();
  const snap = mockSnapshots.find((s) => s.id === snapshotId);
  if (!snap) {
    throw new Error(`Snapshot not found: ${snapshotId}`);
  }
  const results = [...snap.changes].reverse().map((c) => {
    if (c.kind === "registry_restore") {
      // Restore mock gaming state if key matches.
      if (c.name === "AutoGameModeEnabled") {
        mockGamingStore.gameMode = c.previous.type === "dword" ? c.previous.value : null;
      } else if (c.name === "DirectXUserGlobalSettings") {
        mockGamingStore.dxGlobal = c.previous.type === "string" ? c.previous.value : null;
      } else if (c.name === "GameDVR_Enabled") {
        mockGamingStore.gameDvrEnabled = c.previous.type === "dword" ? c.previous.value : null;
      } else if (c.name === "AppCaptureEnabled") {
        mockGamingStore.appCaptureEnabled = c.previous.type === "dword" ? c.previous.value : null;
      } else if (c.name === "AllowGameDVR") {
        mockGamingStore.allowGameDvr = c.previous.type === "dword" ? c.previous.value : null;
      } else if (c.name === "NetworkThrottlingIndex") {
        mockGamingStore.networkThrottling = c.previous.type === "dword" ? c.previous.value : null;
      } else if (c.name === "SystemResponsiveness") {
        mockGamingStore.systemResponsiveness = c.previous.type === "dword" ? c.previous.value : null;
      } else if (c.name === "Win32PrioritySeparation") {
        mockGamingStore.win32PrioritySep = c.previous.type === "dword" ? c.previous.value : null;
      } else if (c.name === "HwSchMode") {
        mockGamingStore.hags = c.previous.type === "dword" ? c.previous.value : null;
      } else if (c.name === "MouseSpeed") {
        mockGamingStore.mouseSpeed = c.previous.type === "string" ? c.previous.value : null;
      } else if (c.name === "MouseThreshold1") {
        mockGamingStore.mouseThreshold1 = c.previous.type === "string" ? c.previous.value : null;
      } else if (c.name === "MouseThreshold2") {
        mockGamingStore.mouseThreshold2 = c.previous.type === "string" ? c.previous.value : null;
      } else if (
        c.name === "Flags" &&
        c.path.toLowerCase().includes("stickykeys")
      ) {
        mockGamingStore.stickyKeysFlags = c.previous.type === "string" ? c.previous.value : null;
      } else if (c.name === "OverlayMinFPS") {
        mockGamingStore.overlayMinFps = c.previous.type === "dword" ? c.previous.value : null;
      } else if (c.name === "ExcludeWUDriversInQualityUpdate") {
        mockGpuSecStore.wuExcludeDrivers = c.previous.type === "dword" ? c.previous.value : null;
      } else if (c.path.toLowerCase().includes("startupapproved\\run")) {
        const is32 = c.path.toLowerCase().endsWith("run32");
        const scope = is32
          ? "hklm_run32"
          : c.hive === "HKCU"
          ? "hkcu_run"
          : "hklm_run";
        const entry = mockStartupEntries.find(
          (e) => e.scope === scope && e.name.toLowerCase() === c.name.toLowerCase()
        );
        if (entry) {
          if (c.previous.type === "binary") {
            entry.approved_raw = [...c.previous.value];
            entry.enabled = (c.previous.value[0] ?? 0) % 2 === 0;
          } else {
            entry.approved_raw = null;
            entry.enabled = true;
          }
        }
      } else if (
        c.name === "EnableVirtualizationBasedSecurity" &&
        c.path.toLowerCase().endsWith("deviceguard")
      ) {
        mockGpuSecStore.vbsReg = c.previous.type === "dword" ? c.previous.value : null;
      } else if (
        c.name === "Enabled" &&
        c.path.toLowerCase().includes("hypervisorenforcedcodeintegrity")
      ) {
        mockGpuSecStore.hvciReg = c.previous.type === "dword" ? c.previous.value : null;
      } else if (
        c.name === "Start" &&
        c.path.toLowerCase().endsWith("nvtelemetrycontainer")
      ) {
        mockGpuSecStore.nvTelStart = c.previous.type === "dword" ? c.previous.value : null;
      } else if (
        c.name === "Start" &&
        c.path.toLowerCase().endsWith("\\fvsvc")
      ) {
        mockGpuSecStore.fvSvcStart = c.previous.type === "dword" ? c.previous.value : null;
      } else if (
        c.name === "MSISupported" ||
        c.name === "DevicePolicy" ||
        c.name === "AssignmentSetOverride"
      ) {
        const dev = mockIrqDevices.find((d) =>
          c.path.toUpperCase().startsWith(d.reg_base_path.toUpperCase())
        );
        if (dev) {
          if (c.name === "MSISupported") {
            dev.msi_supported_raw = c.previous.type === "dword" ? c.previous.value : null;
            dev.msi_enabled = dev.msi_supported_raw === 1;
          } else if (c.name === "DevicePolicy") {
            dev.device_policy_raw = c.previous.type === "dword" ? c.previous.value : null;
            dev.affinity_mode = dev.device_policy_raw === 4 ? "specified" : "default";
          } else if (c.name === "AssignmentSetOverride") {
            if (c.previous.type === "binary") {
              const bytes = [...c.previous.value];
              let mask = 0n;
              for (let i = 0; i < bytes.length && i < 8; i++) {
                mask |= BigInt(bytes[i]) << BigInt(i * 8);
              }
              const cpus: number[] = [];
              for (let b = 0; b < 64; b++) {
                if ((mask >> BigInt(b)) & 1n) cpus.push(b);
              }
              dev.affinity_raw_bytes = bytes;
              dev.affinity_mask = Number(mask);
              dev.affinity_cpus = cpus;
            } else {
              dev.affinity_raw_bytes = null;
              dev.affinity_mask = null;
              dev.affinity_cpus = [];
            }
          }
        }
      }

      const val = formatRegValue(c.previous);
      return {
        target: `${c.hive}\\${c.path}::${c.name}`,
        status:
          c.previous.type === "not_present"
            ? "deleted_verified"
            : "restored_verified",
        expected: val,
        verified: val,
        ok: true,
        message: "Simulated preview verification",
      };
    }
    if (c.kind === "dns_config_restore") {
      const adapter = mockDnsAdapters.find(
        (a) => a.interface_index === c.interface_index
      );
      if (adapter) {
        adapter.ipv4_dhcp = c.previous_ipv4_dhcp;
        adapter.ipv6_dhcp = c.previous_ipv6_dhcp;
        adapter.ipv4_servers = c.previous_ipv4_dhcp
          ? ["192.168.1.1"]
          : [...c.previous_ipv4];
        adapter.ipv6_servers = c.previous_ipv6_dhcp ? [] : [...c.previous_ipv6];
        adapter.doh_enabled = !c.previous_ipv4_dhcp && Boolean(c.previous_doh_template);
      }
      const label = c.previous_ipv4_dhcp
        ? "DHCP (Automatic)"
        : c.previous_ipv4.join(", ");
      return {
        target: `DNS::ifIndex=${c.interface_index} (${c.adapter_name})`,
        status: "restored_verified",
        expected: label,
        verified: label,
        ok: true,
        message: "Simulated preview DNS rollback verification",
      };
    }
    if (c.kind === "nv_drs_base_dword") {
      if (c.setting_id === 0x1057eb71) {
        mockGpuSecStore.globalPowerRaw = c.previous_value;
      } else if (c.setting_id === 0x00198fff) {
        mockGpuSecStore.shaderCacheEnableRaw = c.previous_value;
      } else if (c.setting_id === 0x00ac8497) {
        mockGpuSecStore.shaderCacheSizeRaw = c.previous_value;
      }
      const hexId = `0x${(c.setting_id >>> 0).toString(16).toUpperCase().padStart(8, "0")}`;
      const label =
        c.previous_value !== null ? `DWORD(${c.previous_value})` : "<NOT_SET>";
      return {
        target: `NVDRS_BASE::${hexId}`,
        status: c.previous_value === null ? "deleted_verified" : "restored_verified",
        expected: label,
        verified: label,
        ok: true,
        message: "Simulated preview verification",
      };
    }
    if (c.kind === "nv_drs_app_dword") {
      const k = c.exe_name.toLowerCase();
      if (c.previous_value === null) {
        delete mockGpuSecStore.appOverrides[k];
      } else {
        mockGpuSecStore.appOverrides[k] = {
          profile_name: c.profile_name,
          value: c.previous_value,
        };
      }
      const hexId = `0x${(c.setting_id >>> 0).toString(16).toUpperCase().padStart(8, "0")}`;
      const label =
        c.previous_value !== null ? `DWORD(${c.previous_value})` : "<INHERITED>";
      return {
        target: `NVDRS_APP::${c.exe_name}::${hexId}`,
        status: c.previous_value === null ? "deleted_verified" : "restored_verified",
        expected: label,
        verified: label,
        ok: true,
        message: "Simulated preview verification",
      };
    }
    if (c.kind === "power_cfg_set_ac") {
      if (c.previous_value !== null) {
        if (c.setting_guid === "893dee8e-2bef-41e0-89c6-b55d0929964c") mockPowerStore.minState = c.previous_value;
        else if (c.setting_guid === "36687f9e-e3a5-4dbf-b1dc-15eb381c6863") mockPowerStore.epp = c.previous_value;
        else if (c.setting_guid === "0cc5b647-c1df-4637-891a-dec35c318583") mockPowerStore.coreParking = c.previous_value;
        else if (c.setting_guid === "5d76a2ca-e8c0-402f-a133-2158492d58ad") mockPowerStore.idleDisable = c.previous_value;
        else if (c.setting_guid === "ee12f906-d277-404b-b6da-e5fa1a576df5") mockPowerStore.aspm = c.previous_value;
        else if (c.setting_guid === "48e6b7a6-50f5-4782-a5d4-53bb8f07e226") mockPowerStore.usbSuspend = c.previous_value;
      }
      const label = c.previous_value !== null ? `AC=${c.previous_value}` : "<INHERITED>";
      return {
        target: `POWERCFG_AC::${c.scheme_guid}\\${c.subgroup_guid}\\${c.setting_guid}`,
        status: "restored_verified",
        expected: label,
        verified: label,
        ok: true,
        message: "Simulated preview verification",
      };
    }
    if (c.kind === "power_cfg_active_scheme") {
      mockPowerStore.activeSchemeGuid = c.previous_scheme_guid;
      mockPowerStore.activeSchemeName =
        c.previous_scheme_guid === mockPowerStore.mafiusPlanGuid
          ? "Mafius Performance"
          : "Balanced";
      return {
        target: `POWERCFG_ACTIVE::${c.previous_scheme_guid}`,
        status: "restored_verified",
        expected: c.previous_scheme_guid,
        verified: c.previous_scheme_guid,
        ok: true,
        message: "Simulated preview verification",
      };
    }
    if (c.kind === "scheduled_task_state") {
      const task = mockTasks.find((t) => t.task_path === c.task_path);
      if (task) task.enabled = c.previous_enabled;
      const lbl = c.previous_enabled ? "ENABLED" : "DISABLED";
      return {
        target: `TASK::${c.task_path}`,
        status: "restored_verified",
        expected: lbl,
        verified: lbl,
        ok: true,
        message: "Simulated preview verification",
      };
    }
    return {
      target: c.kind,
      status: "deferred_slice",
      expected: "Deferred handler",
      verified: "<NOT_EXECUTED>",
      ok: false,
      message: "Preview mode",
    };
  });
  return {
    snapshot_id: snap.id,
    snapshot_label: snap.label,
    total: results.length,
    succeeded: results.filter((r) => r.ok).length,
    failed: results.filter((r) => !r.ok).length,
    all_verified: results.every((r) => r.ok),
    results,
  };
}

// --- Slice #5: Dynamic NIC PHY/Interrupt Tuning & Safe Service/Task Pruning ---

const MOCK_PROTECTED_SERVICES = [
  "vgk", "vgc", "faceit", "faceitservice", "easyanticheat", "easyanticheat_eos",
  "beservice", "bedaisy", "rpcss", "dcomlaunch", "plugplay", "power",
  "audiosrv", "audioendpointbuilder", "dhcp", "dnscache", "nlasvc", "nsi",
  "netman", "bfe", "mpssvc", "windefend", "securityhealthservice", "eventlog",
  "cryptsvc", "wuauserv", "bits", "hidserv", "gameinputsvc", "nvdisplay.containerlocalsystem",
];

const mockNics: PhysicalNicInfo[] = [
  {
    class_subkey: "0001",
    reg_path: "SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e972-e325-11ce-bfc1-08002be10318}\\0001",
    name: "Realtek Gaming 2.5GbE Family Controller",
    driver_version: "10.68.815.2023",
    net_cfg_instance_id: "{11111111-2222-3333-4444-555555555555}",
    component_id: "PCI\\VEN_10EC&DEV_8125&SUBSYS_87D71043",
    params: [
      {
        key: "*EEE",
        display_name: "Energy-Efficient Ethernet (802.3az)",
        description: "Prevents the NIC PHY from entering low-power sleep between packets, eliminating wake-up latency spikes.",
        category: "eee",
        current_value: "1",
        default_value: "1",
        from_default: false,
        recommended_value: "0",
        param_type: "enum",
        options: [
          { value: "0", label: "Disabled" },
          { value: "1", label: "Enabled" },
        ],
        min: null,
        max: null,
        step: null,
        requires_nic_restart: true,
      },
      {
        key: "EnableGreenEthernet",
        display_name: "Green Ethernet",
        description: "Stops cable-length/idle power scaling that can introduce micro-stalls on Realtek NICs.",
        category: "power_saving",
        current_value: "1",
        default_value: "1",
        from_default: false,
        recommended_value: "0",
        param_type: "enum",
        options: [
          { value: "0", label: "Disabled" },
          { value: "1", label: "Enabled" },
        ],
        min: null,
        max: null,
        step: null,
        requires_nic_restart: true,
      },
      {
        key: "PowerSavingMode",
        display_name: "Power Saving Mode",
        description: "Keeps the adapter PHY fully powered for consistent packet arrival timing.",
        category: "power_saving",
        current_value: "1",
        default_value: "1",
        from_default: true,
        recommended_value: "0",
        param_type: "enum",
        options: [
          { value: "0", label: "Disabled" },
          { value: "1", label: "Enabled" },
        ],
        min: null,
        max: null,
        step: null,
        requires_nic_restart: true,
      },
      {
        key: "GigaLite",
        display_name: "Gigabit Lite",
        description: "Prevents automatic link down-shifting from full speed during light traffic.",
        category: "power_saving",
        current_value: "1",
        default_value: "1",
        from_default: false,
        recommended_value: "0",
        param_type: "enum",
        options: [
          { value: "0", label: "Disabled" },
          { value: "1", label: "Enabled" },
        ],
        min: null,
        max: null,
        step: null,
        requires_nic_restart: true,
      },
      {
        key: "*InterruptModeration",
        display_name: "Interrupt Moderation",
        description: "Disables packet coalescing so incoming frames trigger immediate CPU processing for lowest ping jitter.",
        category: "interrupt_moderation",
        current_value: "1",
        default_value: "1",
        from_default: false,
        recommended_value: "0",
        param_type: "enum",
        options: [
          { value: "0", label: "Disabled" },
          { value: "1", label: "Enabled" },
        ],
        min: null,
        max: null,
        step: null,
        requires_nic_restart: true,
      },
      {
        key: "*FlowControl",
        display_name: "Flow Control",
        description: "Disables Ethernet pause frames that can briefly stall packet delivery under congestion.",
        category: "flow_control",
        current_value: "3",
        default_value: "3",
        from_default: false,
        recommended_value: "0",
        param_type: "enum",
        options: [
          { value: "0", label: "Disabled" },
          { value: "1", label: "Tx Enabled" },
          { value: "2", label: "Rx Enabled" },
          { value: "3", label: "Rx & Tx" },
        ],
        min: null,
        max: null,
        step: null,
        requires_nic_restart: true,
      },
      {
        key: "*RSS",
        display_name: "Receive Side Scaling (RSS)",
        description: "Distributes incoming network interrupts across multiple CPU cores instead of piling onto one core.",
        category: "rss",
        current_value: "0",
        default_value: "1",
        from_default: false,
        recommended_value: "1",
        param_type: "enum",
        options: [
          { value: "0", label: "Disabled" },
          { value: "1", label: "Enabled" },
        ],
        min: null,
        max: null,
        step: null,
        requires_nic_restart: true,
      },
      {
        key: "*NumRssQueues",
        display_name: "RSS Queue Count",
        description: "Number of hardware receive queues exposed by the driver. Neutral by default — tune per CPU/NIC.",
        category: "rss_queues",
        current_value: "4",
        default_value: "4",
        from_default: false,
        recommended_value: null,
        param_type: "enum",
        options: [
          { value: "1", label: "1 Queue" },
          { value: "2", label: "2 Queues" },
          { value: "4", label: "4 Queues" },
        ],
        min: null,
        max: null,
        step: null,
        requires_nic_restart: true,
      },
      {
        key: "*ReceiveBuffers",
        display_name: "Receive Buffers",
        description: "Driver ring buffer depth for incoming packets. Neutral by default.",
        category: "buffers",
        current_value: "512",
        default_value: "512",
        from_default: false,
        recommended_value: null,
        param_type: "range",
        options: [
          { value: "32", label: "32 (Low)" },
          { value: "512", label: "512 (Default)" },
          { value: "1024", label: "1024" },
          { value: "2048", label: "2048 (High)" },
        ],
        min: 32,
        max: 2048,
        step: 32,
        requires_nic_restart: true,
      },
    ],
  },
];

const mockServices: ServiceInfo[] = [
  {
    name: "DiagTrack",
    display_name: "Connected User Experiences & Telemetry",
    description: "Stops background Windows diagnostic telemetry uploads and disk/network chatter.",
    reg_path: "SYSTEM\\CurrentControlSet\\Services\\DiagTrack",
    installed: true,
    start_mode_raw: 2,
    enabled: true,
    recommended_disabled: true,
    optional: false,
    default_enabled_start: 2,
  },
  {
    name: "dmwappushservice",
    display_name: "WAP Push Telemetry Helper",
    description: "Routes diagnostic telemetry push messages alongside DiagTrack.",
    reg_path: "SYSTEM\\CurrentControlSet\\Services\\dmwappushservice",
    installed: true,
    start_mode_raw: 3,
    enabled: true,
    recommended_disabled: true,
    optional: false,
    default_enabled_start: 3,
  },
  {
    name: "WerSvc",
    display_name: "Windows Error Reporting",
    description: "Stops crash dump packaging and background upload spikes.",
    reg_path: "SYSTEM\\CurrentControlSet\\Services\\WerSvc",
    installed: true,
    start_mode_raw: 3,
    enabled: true,
    recommended_disabled: true,
    optional: false,
    default_enabled_start: 3,
  },
  {
    name: "MapsBroker",
    display_name: "Downloaded Maps Manager",
    description: "Background offline maps updater not needed on gaming PCs.",
    reg_path: "SYSTEM\\CurrentControlSet\\Services\\MapsBroker",
    installed: true,
    start_mode_raw: 2,
    enabled: true,
    recommended_disabled: true,
    optional: false,
    default_enabled_start: 2,
  },
  {
    name: "SysMain",
    display_name: "SysMain (Superfetch)",
    description: "Prefetches apps into RAM. Disabling trims background I/O spikes on fast NVMe SSDs.",
    reg_path: "SYSTEM\\CurrentControlSet\\Services\\SysMain",
    installed: true,
    start_mode_raw: 2,
    enabled: true,
    recommended_disabled: true,
    optional: false,
    default_enabled_start: 2,
  },
  {
    name: "WSearch",
    display_name: "Windows Search Indexer",
    description: "Indexes files for fast search. Optional: disabling slows File Explorer and Start menu search.",
    reg_path: "SYSTEM\\CurrentControlSet\\Services\\WSearch",
    installed: true,
    start_mode_raw: 2,
    enabled: true,
    recommended_disabled: false,
    optional: true,
    default_enabled_start: 2,
  },
];

const mockTasks: ScheduledTaskInfo[] = [
  {
    task_path: "\\Microsoft\\Windows\\Application Experience\\Microsoft Compatibility Appraiser",
    display_name: "Compatibility Appraiser",
    description: "Stops mid-game CompatTelRunner CPU and disk scanning spikes.",
    installed: true,
    enabled: true,
    recommended_disabled: true,
  },
  {
    task_path: "\\Microsoft\\Windows\\Application Experience\\ProgramDataUpdater",
    display_name: "Program Data Updater",
    description: "Stops background compatibility telemetry updates.",
    installed: true,
    enabled: true,
    recommended_disabled: true,
  },
  {
    task_path: "\\Microsoft\\Windows\\Customer Experience Improvement Program\\Consolidator",
    display_name: "CEIP Consolidator",
    description: "Stops periodic Windows usage telemetry aggregation.",
    installed: true,
    enabled: true,
    recommended_disabled: true,
  },
  {
    task_path: "\\Microsoft\\Windows\\Customer Experience Improvement Program\\UsbCeip",
    display_name: "USB CEIP Telemetry",
    description: "Stops scheduled USB device telemetry collection runs.",
    installed: true,
    enabled: true,
    recommended_disabled: true,
  },
  {
    task_path: "\\Microsoft\\Windows\\Windows Error Reporting\\QueueReporting",
    display_name: "WER Queue Reporting",
    description: "Stops scheduled Windows error report queue uploads.",
    installed: true,
    enabled: true,
    recommended_disabled: true,
  },
];

const mockStartupEntries: StartupEntry[] = [
  {
    id: "hkcu_run::Overwolf",
    name: "Overwolf",
    command: '"C:\\Program Files (x86)\\Overwolf\\OverwolfLauncher.exe" -launchapp',
    scope: "hkcu_run",
    hive: "HKCU",
    run_path: "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run",
    approval_path: "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run",
    enabled: true,
    approved_raw: null,
    protected: false,
    tag: "bloat",
    tag_label: "Overlay",
    tag_reason: "Overwolf injects in-game overlays and runs Electron background apps known to increase frame-time hitching.",
  },
  {
    id: "hklm_run32::iCUE",
    name: "iCUE",
    command: '"C:\\Program Files\\Corsair\\Corsair iCUE5 Software\\iCUE Launcher.exe"',
    scope: "hklm_run32",
    hive: "HKLM",
    run_path: "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run",
    approval_path: "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run32",
    enabled: true,
    approved_raw: [0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    protected: false,
    tag: "bloat",
    tag_label: "RGB / Suite",
    tag_reason: "Corsair iCUE polls USB HID/SMBus sensors and RGB devices in the background, adding measurable frame-time variance.",
  },
  {
    id: "hklm_run::LGHUB",
    name: "LGHUB",
    command: '"C:\\Program Files\\LGHUB\\system_tray\\lghub_system_tray.exe"',
    scope: "hklm_run",
    hive: "HKLM",
    run_path: "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run",
    approval_path: "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run",
    enabled: true,
    approved_raw: [0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    protected: false,
    tag: "peripheral_suite",
    tag_label: "Peripheral Suite",
    tag_reason: "Optional: Logitech G HUB can add background polling/overlay overhead, but keep it enabled if you rely on headset EQ or mouse DPI/macro profiles.",
  },
  {
    id: "hkcu_run::Discord",
    name: "Discord",
    command: '"C:\\Users\\user\\AppData\\Local\\Discord\\Update.exe" --processStart Discord.exe',
    scope: "hkcu_run",
    hive: "HKCU",
    run_path: "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run",
    approval_path: "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run",
    enabled: true,
    approved_raw: null,
    protected: false,
    tag: "normal",
    tag_label: null,
    tag_reason: null,
  },
  {
    id: "hklm_run::Riot Vanguard",
    name: "Riot Vanguard",
    command: '"C:\\Program Files\\Riot Vanguard\\vgtray.exe"',
    scope: "hklm_run",
    hive: "HKLM",
    run_path: "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run",
    approval_path: "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run",
    enabled: true,
    approved_raw: [0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    protected: true,
    tag: "protected",
    tag_label: "Protected",
    tag_reason: "Riot Vanguard tray monitor (anti-cheat)",
  },
  {
    id: "hklm_run::SecurityHealth",
    name: "SecurityHealth",
    command: "%windir%\\system32\\SecurityHealthSystray.exe",
    scope: "hklm_run",
    hive: "HKLM",
    run_path: "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run",
    approval_path: "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run",
    enabled: true,
    approved_raw: [0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    protected: true,
    tag: "protected",
    tag_label: "Protected",
    tag_reason: "Windows Security health tray",
  },
];

function cloneMockNetworkServicesState(): NetworkServicesState {
  return {
    nics: mockNics.map((n) => ({
      ...n,
      params: n.params.map((p) => ({
        ...p,
        options: p.options.map((o) => ({ ...o })),
      })),
    })),
    services: mockServices.map((s) => ({ ...s })),
    tasks: mockTasks.map((t) => ({ ...t })),
    protected_services: [...MOCK_PROTECTED_SERVICES],
    startup_entries: mockStartupEntries.map((e) => ({
      ...e,
      approved_raw: e.approved_raw ? [...e.approved_raw] : null,
    })),
  };
}

function fmtStartMode(raw: number | null): string {
  switch (raw) {
    case 0: return "Boot (0)";
    case 1: return "System (1)";
    case 2: return "Automatic (2)";
    case 3: return "Manual (3)";
    case 4: return "Disabled (4)";
    default: return "Custom";
  }
}

function computeMockNetworkServicesPreview(
  desired: NetworkServicesDesired
): NetworkServicesPreview {
  const diffs: TweakDiffItem[] = [];
  const modifiedNics = new Set<string>();

  for (const edit of desired.nic_edits) {
    const nic = mockNics.find((n) => n.class_subkey === edit.class_subkey);
    const param = nic?.params.find(
      (p) => p.key.toLowerCase() === edit.param_key.toLowerCase()
    );
    if (!nic || !param || param.current_value === edit.value) continue;
    modifiedNics.add(nic.class_subkey);
    const curOpt = param.options.find((o) => o.value === param.current_value);
    const nextOpt = param.options.find((o) => o.value === edit.value);
    diffs.push({
      tweak_label: `NIC: ${param.display_name}`,
      hive: "HKLM",
      path: nic.reg_path,
      value_name: param.key,
      target: `HKLM\\${nic.reg_path}::${param.key}`,
      current_display: `"${param.current_value}" (${curOpt?.label ?? param.current_value})${param.from_default ? " [default]" : ""}`,
      proposed_display: `REG_SZ("${edit.value}" (${nextOpt?.label ?? edit.value}))`,
      requires_reboot: false,
    });
  }

  for (const edit of desired.service_edits) {
    const lower = edit.name.toLowerCase();
    if (MOCK_PROTECTED_SERVICES.includes(lower)) {
      throw new Error(`Refused: '${edit.name}' is on the protected allowlist.`);
    }
    const svc = mockServices.find((s) => s.name.toLowerCase() === lower);
    if (!svc || !svc.installed || svc.enabled === edit.enabled) continue;
    const targetStart = edit.enabled ? svc.default_enabled_start : 4;
    diffs.push({
      tweak_label: `Service: ${svc.display_name}`,
      hive: "HKLM",
      path: svc.reg_path,
      value_name: "Start",
      target: `HKLM\\${svc.reg_path}::Start`,
      current_display: fmtStartMode(svc.start_mode_raw),
      proposed_display: fmtStartMode(targetStart),
      requires_reboot: false,
    });
  }

  for (const edit of desired.task_edits) {
    const task = mockTasks.find(
      (t) => t.task_path.toLowerCase() === edit.task_path.toLowerCase()
    );
    if (!task || !task.installed || task.enabled === edit.enabled) continue;
    diffs.push({
      tweak_label: `Task: ${task.display_name}`,
      hive: "HKLM",
      path: task.task_path,
      value_name: "State",
      target: `TASK::${task.task_path}`,
      current_display: task.enabled ? "ENABLED" : "DISABLED",
      proposed_display: edit.enabled ? "ENABLED" : "DISABLED",
      requires_reboot: false,
    });
  }

  for (const edit of desired.startup_edits ?? []) {
    const entry = mockStartupEntries.find(
      (e) => e.scope === edit.scope && e.name.toLowerCase() === edit.name.toLowerCase()
    );
    if (!entry) continue;
    if (entry.protected) {
      throw new Error(`Refused: '${entry.name}' is hard-protected and cannot be toggled.`);
    }
    if (entry.enabled === edit.enabled) continue;
    const nextBytes = edit.enabled
      ? "02 00 00 00 00 00 00 00 00 00 00 00"
      : "03 00 00 00 00 00 00 00 00 00 00 00";
    diffs.push({
      tweak_label: `Startup: ${entry.name}`,
      hive: entry.hive,
      path: entry.approval_path,
      value_name: entry.name,
      target: `${entry.hive}\\${entry.approval_path}::${entry.name}`,
      current_display: entry.approved_raw
        ? `${entry.enabled ? "ENABLED" : "DISABLED"} [${entry.approved_raw.map((b) => b.toString(16).toUpperCase().padStart(2, "0")).join(" ")}]`
        : "ENABLED (absent)",
      proposed_display: `${edit.enabled ? "ENABLED" : "DISABLED"} [${nextBytes}]`,
      requires_reboot: false,
    });
  }

  return {
    diffs,
    has_nic_changes: modifiedNics.size > 0,
    modified_nic_count: modifiedNics.size,
  };
}

export async function getNetworkServicesState(
  forceRefresh = false
): Promise<NetworkServicesState> {
  return dedupeCachedRequest(
    "network",
    forceRefresh,
    () => moduleCache.network,
    (state) => {
      moduleCache.network = state;
    },
    async () => {
      if (isTauriRuntime()) {
        const { invoke } = await import("@tauri-apps/api/core");
        return invoke<NetworkServicesState>("get_network_services_state");
      }
      await new Promise((r) => setTimeout(r, 90));
      return cloneMockNetworkServicesState();
    }
  );
}

export async function previewNetworkServices(
  desired: NetworkServicesDesired
): Promise<NetworkServicesPreview> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<NetworkServicesPreview>("preview_network_services", { desired });
  }
  await new Promise((r) => setTimeout(r, 70));
  return computeMockNetworkServicesPreview(desired);
}

export async function applyNetworkServices(
  desired: NetworkServicesDesired,
  restartNic: boolean,
  label: string
): Promise<ApplyNetworkServicesResult> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    const res = await invoke<ApplyNetworkServicesResult>("apply_network_services", {
      desired,
      restartNic,
      label,
    });
    moduleCache.network = res.updated_state;
    if (res.nic_restarted) {
      moduleCache.dns = null;
    }
    return res;
  }
  await new Promise((r) => setTimeout(r, 180));
  const preview = computeMockNetworkServicesPreview(desired);
  if (preview.diffs.length === 0) {
    return {
      snapshot_id: null,
      snapshot_label: label,
      results: [],
      all_verified: true,
      nic_restarted: false,
      nic_restart_message: null,
      modified_nic_guids: [],
      updated_state: cloneMockNetworkServicesState(),
    };
  }

  const changes: RevertOperation[] = [];
  const results: ApplyItemResult[] = [];
  const modifiedGuids: string[] = [];

  for (const edit of desired.nic_edits) {
    const nic = mockNics.find((n) => n.class_subkey === edit.class_subkey);
    const param = nic?.params.find(
      (p) => p.key.toLowerCase() === edit.param_key.toLowerCase()
    );
    if (!nic || !param || param.current_value === edit.value) continue;
    changes.push({
      kind: "registry_restore",
      hive: "HKLM",
      path: nic.reg_path,
      name: param.key,
      previous: param.from_default
        ? { type: "not_present" }
        : { type: "string", value: param.current_value },
    });
    param.current_value = edit.value;
    param.from_default = false;
    if (nic.net_cfg_instance_id && !modifiedGuids.includes(nic.net_cfg_instance_id)) {
      modifiedGuids.push(nic.net_cfg_instance_id);
    }
    results.push({
      tweak_label: `NIC: ${param.display_name}`,
      target: `HKLM\\${nic.reg_path}::${param.key}`,
      status: "applied_verified",
      expected: `REG_SZ("${edit.value}")`,
      verified: `REG_SZ("${edit.value}")`,
      ok: true,
      requires_reboot: false,
      message: null,
    });
  }

  for (const edit of desired.service_edits) {
    const svc = mockServices.find((s) => s.name.toLowerCase() === edit.name.toLowerCase());
    if (!svc || !svc.installed || svc.enabled === edit.enabled) continue;
    const prev = svc.start_mode_raw ?? svc.default_enabled_start;
    const targetStart = edit.enabled ? svc.default_enabled_start : 4;
    changes.push({
      kind: "registry_restore",
      hive: "HKLM",
      path: svc.reg_path,
      name: "Start",
      previous: { type: "dword", value: prev },
    });
    svc.start_mode_raw = targetStart;
    svc.enabled = edit.enabled;
    results.push({
      tweak_label: `Service: ${svc.display_name}`,
      target: `HKLM\\${svc.reg_path}::Start`,
      status: "applied_verified",
      expected: fmtStartMode(targetStart),
      verified: fmtStartMode(targetStart),
      ok: true,
      requires_reboot: false,
      message: null,
    });
  }

  for (const edit of desired.task_edits) {
    const task = mockTasks.find((t) => t.task_path.toLowerCase() === edit.task_path.toLowerCase());
    if (!task || !task.installed || task.enabled === edit.enabled) continue;
    changes.push({
      kind: "scheduled_task_state",
      task_path: task.task_path,
      previous_enabled: task.enabled,
    });
    task.enabled = edit.enabled;
    results.push({
      tweak_label: `Task: ${task.display_name}`,
      target: `TASK::${task.task_path}`,
      status: "applied_verified",
      expected: edit.enabled ? "ENABLED" : "DISABLED",
      verified: edit.enabled ? "ENABLED" : "DISABLED",
      ok: true,
      requires_reboot: false,
      message: null,
    });
  }

  for (const edit of desired.startup_edits ?? []) {
    const entry = mockStartupEntries.find(
      (e) => e.scope === edit.scope && e.name.toLowerCase() === edit.name.toLowerCase()
    );
    if (!entry || entry.protected || entry.enabled === edit.enabled) continue;
    changes.push({
      kind: "registry_restore",
      hive: entry.hive,
      path: entry.approval_path,
      name: entry.name,
      previous: entry.approved_raw
        ? { type: "binary", value: [...entry.approved_raw] }
        : { type: "not_present" },
    });
    const nextBytes = edit.enabled
      ? [0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
      : [0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    entry.approved_raw = nextBytes;
    entry.enabled = edit.enabled;
    results.push({
      tweak_label: `Startup: ${entry.name}`,
      target: `${entry.hive}\\${entry.approval_path}::${entry.name}`,
      status: "applied_verified",
      expected: edit.enabled ? "BINARY([02 00 ...])" : "BINARY([03 00 ...])",
      verified: edit.enabled ? "BINARY([02 00 ...])" : "BINARY([03 00 ...])",
      ok: true,
      requires_reboot: false,
      message: null,
    });
  }

  const snapId = `snap-preview-${String(mockSnapCounter++).padStart(4, "0")}`;
  mockSnapshots = [
    {
      id: snapId,
      timestamp_utc: new Date().toISOString(),
      label: label || "Network & Services Tweaks",
      changes,
    },
    ...mockSnapshots,
  ];

  const restarted = restartNic && modifiedGuids.length > 0;
  return {
    snapshot_id: snapId,
    snapshot_label: label || "Network & Services Tweaks",
    results,
    all_verified: true,
    nic_restarted: restarted,
    nic_restart_message: restarted
      ? `Preview mode: simulated restart of ${modifiedGuids.length} modified NIC(s).`
      : null,
    modified_nic_guids: modifiedGuids,
    updated_state: (() => {
      const s = cloneMockNetworkServicesState();
      moduleCache.network = s;
      return s;
    })(),
  };
}

// --- Slice #6: NVIDIA DRS, Telemetry Cleanup & VBS/HVCI ---

const MOCK_GAME_PRESETS: Array<[string, string]> = [
  ["VALORANT-Win64-Shipping.exe", "VALORANT"],
  ["cs2.exe", "Counter-Strike 2"],
  ["project8.exe", "Deadlock"],
  ["League of Legends.exe", "League of Legends"],
];

const mockGpuSecStore: {
  gpuVendor: GpuVendor;
  amdAdapterPath: string;
  amdAdapterName: string;
  amdUlpsPresent: boolean;
  amdUlpsRaw: number | null;
  amdUmdPresent: boolean;
  amdShaderCachePresent: boolean;
  amdShaderCacheMode: number | null;
  nvapiAvailable: boolean;
  globalPowerRaw: number | null;
  shaderCacheEnableRaw: number | null;
  shaderCacheSizeRaw: number | null;
  appOverrides: Record<string, { profile_name: string; value: number }>;
  nvTelStart: number | null;
  fvSvcStart: number | null;
  nvTelTasks: Array<{ task_path: string; display_name: string; enabled: boolean }>;
  vbsReg: number | null;
  hvciReg: number | null;
  vbsRunning: boolean;
  hvciRunning: boolean;
  wuExcludeDrivers: number | null;
} = {
  gpuVendor: "nvidia",
  amdAdapterPath:
    "SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}\\0000",
  amdAdapterName: "AMD Radeon RX 7900 XTX",
  amdUlpsPresent: true,
  amdUlpsRaw: 1,
  amdUmdPresent: true,
  amdShaderCachePresent: true,
  amdShaderCacheMode: 1,
  nvapiAvailable: true,
  globalPowerRaw: 0,
  shaderCacheEnableRaw: 1,
  shaderCacheSizeRaw: 0,
  appOverrides: {},
  nvTelStart: 2,
  fvSvcStart: 3,
  nvTelTasks: [
    {
      task_path: "\\NvTmRep_CrashReport1_{PREVIEW}",
      display_name: "NvTmRep_CrashReport1_{PREVIEW}",
      enabled: true,
    },
    {
      task_path: "\\NvNodeLauncher_{PREVIEW}",
      display_name: "NvNodeLauncher_{PREVIEW}",
      enabled: true,
    },
  ],
  vbsReg: 1,
  hvciReg: 1,
  vbsRunning: true,
  hvciRunning: true,
  wuExcludeDrivers: null,
};

function fmtAmdShaderCache(mode: number): string {
  if (mode === 0) return "Off [30 00]";
  if (mode === 1) return "AMD Optimized [31 00]";
  if (mode === 2) return "Always On [32 00]";
  return `Custom (${mode})`;
}

function readMockGpuSecurityState(
  extraExes: Array<[string, string]> = []
): GpuSecurityState {
  const globalPowerRaw = mockGpuSecStore.globalPowerRaw;
  const globalPowerMode =
    globalPowerRaw === 0 || globalPowerRaw === 1 || globalPowerRaw === 5
      ? globalPowerRaw
      : 5;
  const cacheSizeRaw = mockGpuSecStore.shaderCacheSizeRaw;
  const cacheSize =
    cacheSizeRaw === 10240 || cacheSizeRaw === 0xffffffff ? cacheSizeRaw : 0;

  const gameOverrides = MOCK_GAME_PRESETS.map(([exe, prof]) => {
    const entry = mockGpuSecStore.appOverrides[exe.toLowerCase()];
    return {
      exe_name: exe,
      profile_name: prof,
      is_preset: true,
      current_max_perf: entry?.value === 1,
      raw_value: entry?.value ?? null,
    };
  });
  for (const [exe, prof] of extraExes) {
    if (gameOverrides.some((g) => g.exe_name.toLowerCase() === exe.toLowerCase())) {
      continue;
    }
    const entry = mockGpuSecStore.appOverrides[exe.toLowerCase()];
    gameOverrides.push({
      exe_name: exe,
      profile_name: prof,
      is_preset: false,
      current_max_perf: entry?.value === 1,
      raw_value: entry?.value ?? null,
    });
  }

  const nvTelInstalled = mockGpuSecStore.nvTelStart !== null;
  const nvTelEnabled = nvTelInstalled && mockGpuSecStore.nvTelStart !== 4;
  const fvInstalled = mockGpuSecStore.fvSvcStart !== null;
  const fvEnabled = fvInstalled && mockGpuSecStore.fvSvcStart !== 4;
  const nvTasks = mockGpuSecStore.nvTelTasks.map((t) => ({
    task_path: t.task_path,
    display_name: t.display_name,
    installed: true,
    enabled: t.enabled,
  }));
  const anyTelInstalled = nvTelInstalled || fvInstalled || nvTasks.length > 0;
  const allTelDisabled =
    (!nvTelInstalled || !nvTelEnabled) &&
    (!fvInstalled || !fvEnabled) &&
    nvTasks.every((t) => !t.enabled);

  const nvComponents = mockGpuSecStore.gpuVendor === "nvidia" ? [
    {
      id: "nv_display_driver",
      name: "NVIDIA Graphics Driver",
      category: "Driver",
      essential: true,
      locked: true,
      installed: true,
      enabled: true,
      target: "HKLM\\SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}\\0000",
      detail: "GeForce 616.92 (WDDM 32.0.16.1692)",
    },
    {
      id: "nv_display_container",
      name: "NVIDIA Display Container LS",
      category: "Service",
      essential: true,
      locked: true,
      installed: true,
      enabled: true,
      target: "HKLM\\SYSTEM\\CurrentControlSet\\Services\\NvDisplay.ContainerLocalSystem",
      detail: "Automatic (2) · Protected display service",
    },
    {
      id: "nv_physx",
      name: "NVIDIA PhysX System Software",
      category: "Package",
      essential: true,
      locked: true,
      installed: true,
      enabled: true,
      target: "Uninstall Registry",
      detail: "v9.23.1019 · Required by many DirectX games",
    },
    ...(nvTelInstalled
      ? [
          {
            id: "nv_telemetry_container",
            name: "NVIDIA Telemetry Container",
            category: "Service",
            essential: false,
            locked: false,
            installed: true,
            enabled: nvTelEnabled,
            target: "HKLM\\SYSTEM\\CurrentControlSet\\Services\\NvTelemetryContainer",
            detail: nvTelEnabled
              ? `Automatic (${mockGpuSecStore.nvTelStart}) · Controlled by toggle`
              : "Disabled (4) · Controlled by toggle",
          },
        ]
      : []),
    ...(fvInstalled
      ? [
          {
            id: "nv_frameview_svc",
            name: "NVIDIA FrameView SDK Service",
            category: "Service",
            essential: false,
            locked: false,
            installed: true,
            enabled: fvEnabled,
            target: "HKLM\\SYSTEM\\CurrentControlSet\\Services\\FvSvc",
            detail: fvEnabled
              ? `Manual (${mockGpuSecStore.fvSvcStart}) · Controlled by toggle`
              : "Disabled (4) · Controlled by toggle",
          },
        ]
      : []),
    ...nvTasks.map((t, i) => ({
      id: `nv_task_${i}`,
      name: t.display_name,
      category: "Task",
      essential: false,
      locked: false,
      installed: true,
      enabled: t.enabled,
      target: `TASK::${t.task_path}`,
      detail: t.enabled
        ? "Enabled · Scheduled telemetry/updater task"
        : "Disabled · Scheduled telemetry/updater task",
    })),
    {
      id: "nv_pkg_nvidia_app",
      name: "NVIDIA App",
      category: "Package",
      essential: false,
      locked: false,
      installed: true,
      enabled: null,
      target: "HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{NVIDIA_APP}",
      detail: "v11.0.2.312 · Optional Package · Uninstall in Windows Apps",
    },
  ] : [];

  const vbsEff = (mockGpuSecStore.vbsReg !== null ? mockGpuSecStore.vbsReg !== 0 : mockGpuSecStore.vbsRunning);
  const hvciEff = (mockGpuSecStore.hvciReg !== null ? mockGpuSecStore.hvciReg !== 0 : mockGpuSecStore.hvciRunning);

  return {
    gpu_vendor: mockGpuSecStore.gpuVendor,
    amd:
      mockGpuSecStore.gpuVendor === "amd"
        ? {
            adapter_path: mockGpuSecStore.amdAdapterPath,
            adapter_name: mockGpuSecStore.amdAdapterName,
            ulps_present: mockGpuSecStore.amdUlpsPresent,
            ulps_raw: mockGpuSecStore.amdUlpsPresent ? mockGpuSecStore.amdUlpsRaw : null,
            ulps_enabled:
              mockGpuSecStore.amdUlpsPresent && mockGpuSecStore.amdUlpsRaw !== null
                ? mockGpuSecStore.amdUlpsRaw !== 0
                : null,
            umd_present: mockGpuSecStore.amdUmdPresent,
            shader_cache_present:
              mockGpuSecStore.amdUmdPresent && mockGpuSecStore.amdShaderCachePresent,
            shader_cache_mode: mockGpuSecStore.amdUmdPresent
              ? mockGpuSecStore.amdShaderCacheMode
              : null,
            shader_cache_hex:
              mockGpuSecStore.amdUmdPresent && mockGpuSecStore.amdShaderCacheMode !== null
                ? `3${mockGpuSecStore.amdShaderCacheMode} 00`
                : null,
          }
        : null,
    nvapi_available: mockGpuSecStore.nvapiAvailable,
    gpu_name: MOCK_PROFILE.gpus[0]?.name ?? null,
    global_power_mode: globalPowerMode,
    global_power_mode_raw: globalPowerRaw,
    shader_cache_enabled_raw: mockGpuSecStore.shaderCacheEnableRaw,
    shader_cache_size: cacheSize,
    shader_cache_size_raw: cacheSizeRaw,
    game_overrides: gameOverrides,
    nv_telemetry_service_installed: nvTelInstalled,
    nv_telemetry_service_start_raw: mockGpuSecStore.nvTelStart,
    nv_telemetry_service_enabled: nvTelEnabled,
    nv_telemetry_tasks: nvTasks,
    nv_telemetry_any_installed: anyTelInstalled,
    nv_telemetry_all_disabled: allTelDisabled,
    nv_components: nvComponents,
    vbs_enabled_reg: mockGpuSecStore.vbsReg !== null ? mockGpuSecStore.vbsReg !== 0 : null,
    hvci_enabled_reg: mockGpuSecStore.hvciReg !== null ? mockGpuSecStore.hvciReg !== 0 : null,
    vbs_running_cim: mockGpuSecStore.vbsRunning,
    hvci_running_cim: mockGpuSecStore.hvciRunning,
    vbs_hvci_enabled: vbsEff || hvciEff,
    vbs_hvci_status_label:
      vbsEff && hvciEff
        ? "VBS + HVCI ACTIVE"
        : vbsEff
        ? "VBS ACTIVE / HVCI OFF"
        : hvciEff
        ? "HVCI ACTIVE"
        : "VBS + HVCI OFF",
    vanguard_detected: MOCK_PROFILE.anti_cheats.some((a) => a.id === "vanguard"),
    vanguard_service_name: "vgk",
    anti_cheat_names: MOCK_PROFILE.anti_cheats.map((a) => a.name),
    wu_exclude_drivers_raw: mockGpuSecStore.wuExcludeDrivers,
    wu_exclude_drivers_enabled: mockGpuSecStore.wuExcludeDrivers === 1,
    windows_edition_name: MOCK_PROFILE.windows.product_name,
    windows_is_home: MOCK_PROFILE.windows.edition.toLowerCase().startsWith("core"),
  };
}

function fmtNvPower(v: number): string {
  if (v === 5) return "Normal (5)";
  if (v === 0) return "Adaptive (0)";
  if (v === 1) return "Prefer Max Performance (1)";
  return `Custom (${v})`;
}

function fmtShaderCache(v: number): string {
  if (v === 10240) return "10 GB (10240 MB)";
  if (v === 0xffffffff) return "Unlimited (0xFFFFFFFF)";
  return "Driver Default (0)";
}

function computeMockGpuSecurityDiffs(desired: GpuSecurityDesired): TweakDiffItem[] {
  const diffs: TweakDiffItem[] = [];
  if (mockGpuSecStore.nvapiAvailable) {
    if (
      desired.global_power_mode !== null &&
      mockGpuSecStore.globalPowerRaw !== desired.global_power_mode
    ) {
      diffs.push({
        tweak_label: "NVIDIA Global Power Management",
        hive: "HKLM",
        path: "NVAPI DRS :: Base Profile",
        value_name: "0x1057EB71",
        target: "NVDRS_BASE::0x1057EB71",
        current_display:
          mockGpuSecStore.globalPowerRaw !== null
            ? fmtNvPower(mockGpuSecStore.globalPowerRaw)
            : "<DRIVER_DEFAULT>",
        proposed_display: fmtNvPower(desired.global_power_mode),
        requires_reboot: false,
      });
    }
    if (desired.shader_cache_size !== null) {
      if (
        desired.shader_cache_size !== 0 &&
        mockGpuSecStore.shaderCacheEnableRaw !== 1
      ) {
        diffs.push({
          tweak_label: "NVIDIA Shader Cache Enable",
          hive: "HKLM",
          path: "NVAPI DRS :: Base Profile",
          value_name: "0x00198FFF",
          target: "NVDRS_BASE::0x00198FFF",
          current_display:
            mockGpuSecStore.shaderCacheEnableRaw !== null
              ? `DWORD(${mockGpuSecStore.shaderCacheEnableRaw})`
              : "<DRIVER_DEFAULT>",
          proposed_display: "Enabled (1)",
          requires_reboot: false,
        });
      }
      if (mockGpuSecStore.shaderCacheSizeRaw !== desired.shader_cache_size) {
        diffs.push({
          tweak_label: "NVIDIA Shader Disk Cache Size",
          hive: "HKLM",
          path: "NVAPI DRS :: Base Profile",
          value_name: "0x00AC8497",
          target: "NVDRS_BASE::0x00AC8497",
          current_display:
            mockGpuSecStore.shaderCacheSizeRaw !== null
              ? fmtShaderCache(mockGpuSecStore.shaderCacheSizeRaw)
              : "<DRIVER_DEFAULT>",
          proposed_display: fmtShaderCache(desired.shader_cache_size),
          requires_reboot: false,
        });
      }
    }
    for (const g of desired.game_overrides) {
      const k = g.exe_name.toLowerCase();
      const prev = mockGpuSecStore.appOverrides[k]?.value ?? null;
      const next = g.enabled ? 1 : null;
      if (prev !== next) {
        diffs.push({
          tweak_label: `Per-Game Power: ${g.exe_name}`,
          hive: "HKLM",
          path: `NVAPI DRS :: App Profile (${g.exe_name})`,
          value_name: "0x1057EB71",
          target: `NVDRS_APP::${g.exe_name}::0x1057EB71`,
          current_display: prev !== null ? fmtNvPower(prev) : "Inherit Global",
          proposed_display: g.enabled
            ? "Prefer Max Performance (1)"
            : "Inherit Global (<DELETE OVERRIDE>)",
          requires_reboot: false,
        });
      }
    }
  }
  if (desired.nv_telemetry_disabled !== null) {
    if (mockGpuSecStore.nvTelStart !== null) {
      const curDisabled = mockGpuSecStore.nvTelStart === 4;
      if (curDisabled !== desired.nv_telemetry_disabled) {
        diffs.push({
          tweak_label: "NVIDIA Telemetry Service",
          hive: "HKLM",
          path: "SYSTEM\\CurrentControlSet\\Services\\NvTelemetryContainer",
          value_name: "Start",
          target: "HKLM\\SYSTEM\\CurrentControlSet\\Services\\NvTelemetryContainer::Start",
          current_display: `DWORD(${mockGpuSecStore.nvTelStart})`,
          proposed_display: desired.nv_telemetry_disabled ? "Disabled (4)" : "Automatic (2)",
          requires_reboot: false,
        });
      }
    }
    if (mockGpuSecStore.fvSvcStart !== null) {
      const curDisabled = mockGpuSecStore.fvSvcStart === 4;
      if (curDisabled !== desired.nv_telemetry_disabled) {
        diffs.push({
          tweak_label: "NVIDIA FrameView SDK Service",
          hive: "HKLM",
          path: "SYSTEM\\CurrentControlSet\\Services\\FvSvc",
          value_name: "Start",
          target: "HKLM\\SYSTEM\\CurrentControlSet\\Services\\FvSvc::Start",
          current_display: `DWORD(${mockGpuSecStore.fvSvcStart})`,
          proposed_display: desired.nv_telemetry_disabled ? "Disabled (4)" : "Manual (3)",
          requires_reboot: false,
        });
      }
    }
    for (const t of mockGpuSecStore.nvTelTasks) {
      const targetEnabled = !desired.nv_telemetry_disabled;
      if (t.enabled !== targetEnabled) {
        diffs.push({
          tweak_label: `NVIDIA Task: ${t.display_name}`,
          hive: "HKLM",
          path: t.task_path,
          value_name: "State",
          target: `TASK::${t.task_path}`,
          current_display: t.enabled ? "ENABLED" : "DISABLED",
          proposed_display: targetEnabled ? "ENABLED" : "DISABLED",
          requires_reboot: false,
        });
      }
    }
  }
  if (desired.vbs_hvci_enabled !== null) {
    const targetDw = desired.vbs_hvci_enabled ? 1 : 0;
    if (mockGpuSecStore.vbsReg !== targetDw) {
      diffs.push({
        tweak_label: "VBS (Virtualization-Based Security)",
        hive: "HKLM",
        path: "SYSTEM\\CurrentControlSet\\Control\\DeviceGuard",
        value_name: "EnableVirtualizationBasedSecurity",
        target:
          "HKLM\\SYSTEM\\CurrentControlSet\\Control\\DeviceGuard::EnableVirtualizationBasedSecurity",
        current_display: fmtDword(mockGpuSecStore.vbsReg),
        proposed_display: `${fmtDword(targetDw)} [${desired.vbs_hvci_enabled ? "ON" : "OFF"}]`,
        requires_reboot: true,
      });
    }
    if (mockGpuSecStore.hvciReg !== targetDw) {
      diffs.push({
        tweak_label: "HVCI (Memory Integrity)",
        hive: "HKLM",
        path: "SYSTEM\\CurrentControlSet\\Control\\DeviceGuard\\Scenarios\\HypervisorEnforcedCodeIntegrity",
        value_name: "Enabled",
        target:
          "HKLM\\SYSTEM\\CurrentControlSet\\Control\\DeviceGuard\\Scenarios\\HypervisorEnforcedCodeIntegrity::Enabled",
        current_display: fmtDword(mockGpuSecStore.hvciReg),
        proposed_display: `${fmtDword(targetDw)} [${desired.vbs_hvci_enabled ? "ON" : "OFF"}]`,
        requires_reboot: true,
      });
    }
  }
  if (desired.wu_exclude_drivers_enabled !== null) {
    if (desired.wu_exclude_drivers_enabled && mockGpuSecStore.wuExcludeDrivers !== 1) {
      diffs.push({
        tweak_label: "Exclude WU Driver Updates",
        hive: "HKLM",
        path: "SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsUpdate",
        value_name: "ExcludeWUDriversInQualityUpdate",
        target:
          "HKLM\\SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsUpdate::ExcludeWUDriversInQualityUpdate",
        current_display: fmtDword(mockGpuSecStore.wuExcludeDrivers),
        proposed_display: "DWORD(0x00000001 / 1) [EXCLUDED]",
        requires_reboot: false,
      });
    } else if (
      !desired.wu_exclude_drivers_enabled &&
      mockGpuSecStore.wuExcludeDrivers !== null &&
      mockGpuSecStore.wuExcludeDrivers !== 0
    ) {
      diffs.push({
        tweak_label: "Exclude WU Driver Updates",
        hive: "HKLM",
        path: "SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsUpdate",
        value_name: "ExcludeWUDriversInQualityUpdate",
        target:
          "HKLM\\SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsUpdate::ExcludeWUDriversInQualityUpdate",
        current_display: fmtDword(mockGpuSecStore.wuExcludeDrivers),
        proposed_display: "<NOT_PRESENT> [WINDOWS DEFAULT]",
        requires_reboot: false,
      });
    }
  }
  if (mockGpuSecStore.gpuVendor === "amd") {
    if (desired.amd_ulps_enabled !== null && mockGpuSecStore.amdUlpsPresent) {
      const targetDw = desired.amd_ulps_enabled ? 1 : 0;
      if (mockGpuSecStore.amdUlpsRaw !== targetDw) {
        diffs.push({
          tweak_label: "AMD ULPS (Ultra Low Power State)",
          hive: "HKLM",
          path: mockGpuSecStore.amdAdapterPath,
          value_name: "EnableUlps",
          target: `HKLM\\${mockGpuSecStore.amdAdapterPath}::EnableUlps`,
          current_display: fmtDword(mockGpuSecStore.amdUlpsRaw),
          proposed_display: `${fmtDword(targetDw)} [${desired.amd_ulps_enabled ? "ENABLED" : "DISABLED"}]`,
          requires_reboot: true,
        });
      }
    }
    if (desired.amd_shader_cache_mode !== null && mockGpuSecStore.amdUmdPresent) {
      if (mockGpuSecStore.amdShaderCacheMode !== desired.amd_shader_cache_mode) {
        const umdPath = `${mockGpuSecStore.amdAdapterPath}\\UMD`;
        diffs.push({
          tweak_label: "AMD Shader Cache",
          hive: "HKLM",
          path: umdPath,
          value_name: "ShaderCache",
          target: `HKLM\\${umdPath}::ShaderCache`,
          current_display:
            mockGpuSecStore.amdShaderCacheMode !== null
              ? fmtAmdShaderCache(mockGpuSecStore.amdShaderCacheMode)
              : "<NOT_SET>",
          proposed_display: fmtAmdShaderCache(desired.amd_shader_cache_mode),
          requires_reboot: false,
        });
      }
    }
  }
  return diffs;
}

export async function getGpuSecurityState(
  extraExes: Array<[string, string]> = [],
  forceRefresh = false
): Promise<GpuSecurityState> {
  const key = extrasCacheKey(extraExes);
  return dedupeCachedRequest(
    `gpu:${key}`,
    forceRefresh,
    () => (moduleCache.gpu && moduleCache.gpuExtrasKey === key ? moduleCache.gpu : null),
    (state) => {
      moduleCache.gpu = state;
      moduleCache.gpuExtras = extraExes;
      moduleCache.gpuExtrasKey = key;
    },
    async () => {
      if (isTauriRuntime()) {
        const { invoke } = await import("@tauri-apps/api/core");
        return invoke<GpuSecurityState>("get_gpu_security_state", { extraExes });
      }
      await new Promise((r) => setTimeout(r, 80));
      return readMockGpuSecurityState(extraExes);
    }
  );
}

export async function previewGpuSecurity(
  desired: GpuSecurityDesired
): Promise<TweakDiffItem[]> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<TweakDiffItem[]>("preview_gpu_security", { desired });
  }
  await new Promise((r) => setTimeout(r, 60));
  return computeMockGpuSecurityDiffs(desired);
}

export async function applyGpuSecurity(
  desired: GpuSecurityDesired,
  acknowledgeVanguardHvciRisk: boolean,
  label: string,
  extraExes: Array<[string, string]> = []
): Promise<ApplyGpuSecurityResult> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    const res = await invoke<ApplyGpuSecurityResult>("apply_gpu_security", {
      desired,
      acknowledgeVanguardHvciRisk,
      label,
      extraExes,
    });
    moduleCache.gpu = res.updated_state;
    moduleCache.gpuExtras = extraExes;
    moduleCache.gpuExtrasKey = extrasCacheKey(extraExes);
    return res;
  }
  await new Promise((r) => setTimeout(r, 160));
  const vanguardDetected = MOCK_PROFILE.anti_cheats.some(
    (a) => a.id === "vanguard"
  );
  if (
    vanguardDetected &&
    desired.vbs_hvci_enabled === false &&
    !acknowledgeVanguardHvciRisk
  ) {
    throw new Error(
      "Riot Vanguard is detected and may require HVCI (Memory Integrity) ON (VAN:RESTRICTION). Explicitly acknowledge the Vanguard HVCI risk before disabling VBS/HVCI."
    );
  }
  const diffs = computeMockGpuSecurityDiffs(desired);
  if (diffs.length === 0) {
    return {
      snapshot_id: null,
      snapshot_label: label,
      results: [],
      all_verified: true,
      reboot_required: false,
      updated_state: readMockGpuSecurityState(extraExes),
    };
  }
  const changes: RevertOperation[] = [];
  if (mockGpuSecStore.nvapiAvailable) {
    if (
      desired.global_power_mode !== null &&
      mockGpuSecStore.globalPowerRaw !== desired.global_power_mode
    ) {
      changes.push({
        kind: "nv_drs_base_dword",
        setting_id: 0x1057eb71,
        previous_value: mockGpuSecStore.globalPowerRaw,
      });
      mockGpuSecStore.globalPowerRaw = desired.global_power_mode;
    }
    if (desired.shader_cache_size !== null) {
      if (
        desired.shader_cache_size !== 0 &&
        mockGpuSecStore.shaderCacheEnableRaw !== 1
      ) {
        changes.push({
          kind: "nv_drs_base_dword",
          setting_id: 0x00198fff,
          previous_value: mockGpuSecStore.shaderCacheEnableRaw,
        });
        mockGpuSecStore.shaderCacheEnableRaw = 1;
      }
      if (mockGpuSecStore.shaderCacheSizeRaw !== desired.shader_cache_size) {
        changes.push({
          kind: "nv_drs_base_dword",
          setting_id: 0x00ac8497,
          previous_value: mockGpuSecStore.shaderCacheSizeRaw,
        });
        mockGpuSecStore.shaderCacheSizeRaw = desired.shader_cache_size;
      }
    }
    for (const g of desired.game_overrides) {
      const k = g.exe_name.toLowerCase();
      const prev = mockGpuSecStore.appOverrides[k]?.value ?? null;
      const next = g.enabled ? 1 : null;
      if (prev !== next) {
        changes.push({
          kind: "nv_drs_app_dword",
          exe_name: g.exe_name,
          profile_name: g.profile_name,
          setting_id: 0x1057eb71,
          previous_value: prev,
        });
        if (g.enabled) {
          mockGpuSecStore.appOverrides[k] = { profile_name: g.profile_name, value: 1 };
        } else {
          delete mockGpuSecStore.appOverrides[k];
        }
      }
    }
  }
  if (desired.nv_telemetry_disabled !== null) {
    if (
      mockGpuSecStore.nvTelStart !== null &&
      (mockGpuSecStore.nvTelStart === 4) !== desired.nv_telemetry_disabled
    ) {
      changes.push({
        kind: "registry_restore",
        hive: "HKLM",
        path: "SYSTEM\\CurrentControlSet\\Services\\NvTelemetryContainer",
        name: "Start",
        previous: { type: "dword", value: mockGpuSecStore.nvTelStart },
      });
      mockGpuSecStore.nvTelStart = desired.nv_telemetry_disabled ? 4 : 2;
    }
    if (
      mockGpuSecStore.fvSvcStart !== null &&
      (mockGpuSecStore.fvSvcStart === 4) !== desired.nv_telemetry_disabled
    ) {
      changes.push({
        kind: "registry_restore",
        hive: "HKLM",
        path: "SYSTEM\\CurrentControlSet\\Services\\FvSvc",
        name: "Start",
        previous: { type: "dword", value: mockGpuSecStore.fvSvcStart },
      });
      mockGpuSecStore.fvSvcStart = desired.nv_telemetry_disabled ? 4 : 3;
    }
    for (const t of mockGpuSecStore.nvTelTasks) {
      const targetEnabled = !desired.nv_telemetry_disabled;
      if (t.enabled !== targetEnabled) {
        changes.push({
          kind: "scheduled_task_state",
          task_path: t.task_path,
          previous_enabled: t.enabled,
        });
        t.enabled = targetEnabled;
      }
    }
  }
  if (desired.vbs_hvci_enabled !== null) {
    const targetDw = desired.vbs_hvci_enabled ? 1 : 0;
    if (mockGpuSecStore.vbsReg !== targetDw) {
      changes.push({
        kind: "registry_restore",
        hive: "HKLM",
        path: "SYSTEM\\CurrentControlSet\\Control\\DeviceGuard",
        name: "EnableVirtualizationBasedSecurity",
        previous:
          mockGpuSecStore.vbsReg !== null
            ? { type: "dword", value: mockGpuSecStore.vbsReg }
            : { type: "not_present" },
      });
      mockGpuSecStore.vbsReg = targetDw;
    }
    if (mockGpuSecStore.hvciReg !== targetDw) {
      changes.push({
        kind: "registry_restore",
        hive: "HKLM",
        path: "SYSTEM\\CurrentControlSet\\Control\\DeviceGuard\\Scenarios\\HypervisorEnforcedCodeIntegrity",
        name: "Enabled",
        previous:
          mockGpuSecStore.hvciReg !== null
            ? { type: "dword", value: mockGpuSecStore.hvciReg }
            : { type: "not_present" },
      });
      mockGpuSecStore.hvciReg = targetDw;
    }
  }

  if (desired.wu_exclude_drivers_enabled !== null) {
    if (desired.wu_exclude_drivers_enabled && mockGpuSecStore.wuExcludeDrivers !== 1) {
      changes.push({
        kind: "registry_restore",
        hive: "HKLM",
        path: "SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsUpdate",
        name: "ExcludeWUDriversInQualityUpdate",
        previous:
          mockGpuSecStore.wuExcludeDrivers !== null
            ? { type: "dword", value: mockGpuSecStore.wuExcludeDrivers }
            : { type: "not_present" },
      });
      mockGpuSecStore.wuExcludeDrivers = 1;
    } else if (
      !desired.wu_exclude_drivers_enabled &&
      mockGpuSecStore.wuExcludeDrivers !== null &&
      mockGpuSecStore.wuExcludeDrivers !== 0
    ) {
      changes.push({
        kind: "registry_restore",
        hive: "HKLM",
        path: "SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsUpdate",
        name: "ExcludeWUDriversInQualityUpdate",
        previous: { type: "dword", value: mockGpuSecStore.wuExcludeDrivers },
      });
      mockGpuSecStore.wuExcludeDrivers = null;
    }
  }

  if (mockGpuSecStore.gpuVendor === "amd") {
    if (desired.amd_ulps_enabled !== null && mockGpuSecStore.amdUlpsPresent) {
      const targetDw = desired.amd_ulps_enabled ? 1 : 0;
      if (mockGpuSecStore.amdUlpsRaw !== targetDw) {
        changes.push({
          kind: "registry_restore",
          hive: "HKLM",
          path: mockGpuSecStore.amdAdapterPath,
          name: "EnableUlps",
          previous:
            mockGpuSecStore.amdUlpsRaw !== null
              ? { type: "dword", value: mockGpuSecStore.amdUlpsRaw }
              : { type: "not_present" },
        });
        mockGpuSecStore.amdUlpsRaw = targetDw;
      }
    }
    if (desired.amd_shader_cache_mode !== null && mockGpuSecStore.amdUmdPresent) {
      if (mockGpuSecStore.amdShaderCacheMode !== desired.amd_shader_cache_mode) {
        const umdPath = `${mockGpuSecStore.amdAdapterPath}\\UMD`;
        changes.push({
          kind: "registry_restore",
          hive: "HKLM",
          path: umdPath,
          name: "ShaderCache",
          previous:
            mockGpuSecStore.amdShaderCacheMode !== null
              ? { type: "binary", value: [0x30 + mockGpuSecStore.amdShaderCacheMode, 0x00] }
              : { type: "not_present" },
        });
        mockGpuSecStore.amdShaderCacheMode = desired.amd_shader_cache_mode;
        mockGpuSecStore.amdShaderCachePresent = true;
      }
    }
  }

  const snapId = `snap-preview-${String(mockSnapCounter++).padStart(4, "0")}`;
  mockSnapshots = [
    {
      id: snapId,
      timestamp_utc: new Date().toISOString(),
      label: label || "GPU & Security Tweaks",
      changes,
    },
    ...mockSnapshots,
  ];
  const results: ApplyItemResult[] = diffs.map((d) => ({
    tweak_label: d.tweak_label,
    target: d.target,
    status: "applied_verified",
    expected: d.proposed_display,
    verified: d.proposed_display,
    ok: true,
    requires_reboot: d.requires_reboot,
    message: null,
  }));
  const updatedGpuState = readMockGpuSecurityState(extraExes);
  moduleCache.gpu = updatedGpuState;
  moduleCache.gpuExtras = extraExes;
  moduleCache.gpuExtrasKey = extrasCacheKey(extraExes);
  return {
    snapshot_id: snapId,
    snapshot_label: label || "GPU & Security Tweaks",
    results,
    all_verified: true,
    reboot_required: diffs.some((d) => d.requires_reboot),
    updated_state: updatedGpuState,
  };
}

const MOCK_DNS_PRESETS: DnsPresetInfo[] = [
  {
    id: "dhcp",
    name: "Automatic (DHCP / ISP)",
    short_label: "Auto / DHCP",
    ipv4: [],
    ipv6: [],
    doh_template: null,
    description: "Resets IPv4 & IPv6 DNS to router / ISP DHCP defaults.",
  },
  {
    id: "cloudflare",
    name: "Cloudflare (1.1.1.1)",
    short_label: "Cloudflare",
    ipv4: ["1.1.1.1", "1.0.0.1"],
    ipv6: ["2606:4700:4700::1111", "2606:4700:4700::1001"],
    doh_template: "https://cloudflare-dns.com/dns-query",
    description: "Fast global anycast resolver focused on lowest lookup latency.",
  },
  {
    id: "cloudflare_security",
    name: "Cloudflare Security (1.1.1.2)",
    short_label: "Cloudflare Sec",
    ipv4: ["1.1.1.2", "1.0.0.2"],
    ipv6: ["2606:4700:4700::1112", "2606:4700:4700::1002"],
    doh_template: "https://security.cloudflare-dns.com/dns-query",
    description: "Cloudflare anycast DNS with automatic malware domain blocking.",
  },
  {
    id: "google",
    name: "Google (8.8.8.8)",
    short_label: "Google",
    ipv4: ["8.8.8.8", "8.8.4.4"],
    ipv6: ["2001:4860:4860::8888", "2001:4860:4860::8844"],
    doh_template: "https://dns.google/dns-query",
    description: "Google Public DNS with broad EDNS Client Subnet CDN routing.",
  },
  {
    id: "quad9",
    name: "Quad9 (9.9.9.9)",
    short_label: "Quad9",
    ipv4: ["9.9.9.9", "149.112.112.112"],
    ipv6: ["2620:fe::fe", "2620:fe::9"],
    doh_template: "https://dns.quad9.net/dns-query",
    description: "Privacy-first non-profit resolver with threat-intelligence filtering.",
  },
];

const mockDnsAdapters = [
  {
    interface_index: 12,
    interface_guid: "{11111111-2222-3333-4444-555555555555}",
    adapter_name: "Realtek PCIe 2.5GbE Family Controller",
    ipv4_servers: ["192.168.1.1"],
    ipv6_servers: [] as string[],
    ipv4_dhcp: true,
    ipv6_dhcp: true,
    doh_enabled: false,
    link_up: true,
  },
];

function matchMockDnsPreset(a: (typeof mockDnsAdapters)[number]): string | null {
  if (a.ipv4_dhcp && a.ipv6_dhcp) return "dhcp";
  const match = MOCK_DNS_PRESETS.find(
    (p) => p.id !== "dhcp" && p.ipv4[0] === a.ipv4_servers[0]
  );
  return match?.id ?? null;
}

function readMockDnsState(): DnsState {
  return {
    adapters: mockDnsAdapters.map((a) => ({
      ...a,
      ipv4_servers: [...a.ipv4_servers],
      ipv6_servers: [...a.ipv6_servers],
      active_preset_id: matchMockDnsPreset(a),
    })),
    presets: MOCK_DNS_PRESETS,
    doh_supported: true,
  };
}

export async function getDnsState(forceRefresh = false): Promise<DnsState> {
  return dedupeCachedRequest(
    "dns",
    forceRefresh,
    () => moduleCache.dns,
    (state) => {
      moduleCache.dns = state;
    },
    async () => {
      if (isTauriRuntime()) {
        const { invoke } = await import("@tauri-apps/api/core");
        return invoke<DnsState>("get_dns_state");
      }
      await new Promise((r) => setTimeout(r, 60));
      return readMockDnsState();
    }
  );
}

export async function benchmarkDnsResolvers(
  currentIpv4Dns: string | null
): Promise<DnsBenchmarkResult> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<DnsBenchmarkResult>("benchmark_dns_resolvers", {
      currentIpv4Dns,
    });
  }
  await new Promise((r) => setTimeout(r, 280));
  const items = [
    {
      id: "cloudflare",
      name: "Cloudflare (1.1.1.1)",
      server_ip: "1.1.1.1",
      median_ms: 8.4,
      min_ms: 7.9,
      probes_ok: 3,
      probes_sent: 3,
      is_current_dns: currentIpv4Dns === "1.1.1.1",
    },
    {
      id: "cloudflare_security",
      name: "Cloudflare Security (1.1.1.2)",
      server_ip: "1.1.1.2",
      median_ms: 9.2,
      min_ms: 8.7,
      probes_ok: 3,
      probes_sent: 3,
      is_current_dns: currentIpv4Dns === "1.1.1.2",
    },
    {
      id: "google",
      name: "Google (8.8.8.8)",
      server_ip: "8.8.8.8",
      median_ms: 11.8,
      min_ms: 11.1,
      probes_ok: 3,
      probes_sent: 3,
      is_current_dns: currentIpv4Dns === "8.8.8.8",
    },
    {
      id: "quad9",
      name: "Quad9 (9.9.9.9)",
      server_ip: "9.9.9.9",
      median_ms: 14.5,
      min_ms: 13.8,
      probes_ok: 3,
      probes_sent: 3,
      is_current_dns: currentIpv4Dns === "9.9.9.9",
    },
  ];
  if (
    currentIpv4Dns &&
    !items.some((i) => i.server_ip === currentIpv4Dns)
  ) {
    items.push({
      id: "current",
      name: `Current DNS (${currentIpv4Dns})`,
      server_ip: currentIpv4Dns,
      median_ms: 18.6,
      min_ms: 17.9,
      probes_ok: 3,
      probes_sent: 3,
      is_current_dns: true,
    });
  }
  return {
    domain: "example.com",
    results: items,
    fastest_id: "cloudflare",
  };
}

export async function applyDnsPreset(
  interfaceIndex: number,
  presetId: string,
  enableDoh: boolean,
  label: string
): Promise<ApplyDnsResult> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    const res = await invoke<ApplyDnsResult>("apply_dns_preset", {
      interfaceIndex,
      presetId,
      enableDoh,
      label,
    });
    moduleCache.dns = res.updated_state;
    return res;
  }
  await new Promise((r) => setTimeout(r, 150));
  const preset = MOCK_DNS_PRESETS.find((p) => p.id === presetId);
  if (!preset) {
    throw new Error(`Unknown DNS preset: ${presetId}`);
  }
  const adapter =
    mockDnsAdapters.find((a) => a.interface_index === interfaceIndex) ??
    mockDnsAdapters[0];
  const prevPreset = MOCK_DNS_PRESETS.find(
    (p) => p.id !== "dhcp" && p.ipv4[0] === adapter.ipv4_servers[0]
  );
  const snapId = `snap-preview-${String(mockSnapCounter++).padStart(4, "0")}`;
  mockSnapshots = [
    {
      id: snapId,
      timestamp_utc: new Date().toISOString(),
      label: label || `DNS: ${preset.name}`,
      changes: [
        {
          kind: "dns_config_restore",
          interface_index: adapter.interface_index,
          interface_guid: adapter.interface_guid,
          adapter_name: adapter.adapter_name,
          previous_ipv4: adapter.ipv4_dhcp ? [] : [...adapter.ipv4_servers],
          previous_ipv6: adapter.ipv6_dhcp ? [] : [...adapter.ipv6_servers],
          previous_ipv4_dhcp: adapter.ipv4_dhcp,
          previous_ipv6_dhcp: adapter.ipv6_dhcp,
          previous_doh_template:
            adapter.doh_enabled && prevPreset ? prevPreset.doh_template : null,
        },
      ],
    },
    ...mockSnapshots,
  ];
  const isDhcp = preset.id === "dhcp";
  adapter.ipv4_dhcp = isDhcp;
  adapter.ipv6_dhcp = isDhcp;
  adapter.ipv4_servers = isDhcp ? ["192.168.1.1"] : [...preset.ipv4];
  adapter.ipv6_servers = isDhcp ? [] : [...preset.ipv6];
  adapter.doh_enabled = !isDhcp && enableDoh && Boolean(preset.doh_template);

  const updated = readMockDnsState();
  moduleCache.dns = updated;
  return {
    snapshot_id: snapId,
    snapshot_label: label || `DNS: ${preset.name}`,
    results: [
      {
        tweak_label: `DNS Preset: ${preset.name}`,
        target: `DNS::ifIndex=${adapter.interface_index} (${adapter.adapter_name})`,
        status: "applied_verified",
        expected: isDhcp ? "DHCP (Automatic)" : preset.ipv4.join(", "),
        verified: isDhcp ? "DHCP (Automatic)" : preset.ipv4.join(", "),
        ok: true,
        requires_reboot: false,
        message: null,
      },
    ],
    all_verified: true,
    doh_warning: null,
    updated_state: updated,
  };
}

export async function flushDnsCache(): Promise<FlushDnsResult> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<FlushDnsResult>("flush_dns_cache");
  }
  await new Promise((r) => setTimeout(r, 80));
  return {
    ok: true,
    message: "Windows DNS resolver cache flushed (preview).",
  };
}

export async function exportDiagnosticReport(): Promise<DiagnosticExportResult> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<DiagnosticExportResult>("export_diagnostic_report");
  }
  await new Promise((r) => setTimeout(r, 140));
  const stamp = new Date()
    .toISOString()
    .replace(/[-:]/g, "")
    .replace("T", "-")
    .slice(0, 15);
  const fileName = `mafius-diag-${stamp}.json`;
  return {
    file_path: `C:\\Users\\<USER>\\Desktop\\${fileName}`,
    file_name: fileName,
    byte_len: 4280,
    summary:
      "Mafius Diag | AMD Ryzen 7 9800X3D | NVIDIA GeForce RTX 4080 SUPER [PCIe x16/x16] | 32 GB DDR5 @ 6000 MT/s | Windows 11 Pro 25H2 (26200) | 0 bottleneck warning(s)",
  };
}

// --- Run 3: Drivers & Firmware Critical-Stack Health + Universal Shader Cache Cleaner ---

let mockShaderCacheDirs: ShaderCacheDirInfo[] = [
  {
    label: "DirectX shader cache",
    rel_path: "D3DSCache",
    exists: true,
    file_count: 84,
    total_bytes: 142 * 1048576,
  },
  {
    label: "NVIDIA DXCache",
    rel_path: "NVIDIA\\DXCache",
    exists: true,
    file_count: 196,
    total_bytes: 892 * 1048576,
  },
  {
    label: "NVIDIA GLCache",
    rel_path: "NVIDIA\\GLCache",
    exists: true,
    file_count: 28,
    total_bytes: 94 * 1048576,
  },
  {
    label: "NVIDIA NV_Cache",
    rel_path: "NVIDIA Corporation\\NV_Cache",
    exists: false,
    file_count: 0,
    total_bytes: 0,
  },
  {
    label: "AMD DxCache",
    rel_path: "AMD\\DxCache",
    exists: false,
    file_count: 0,
    total_bytes: 0,
  },
  {
    label: "AMD DxcCache",
    rel_path: "AMD\\DxcCache",
    exists: false,
    file_count: 0,
    total_bytes: 0,
  },
  {
    label: "AMD GLCache",
    rel_path: "AMD\\GLCache",
    exists: false,
    file_count: 0,
    total_bytes: 0,
  },
  {
    label: "Intel ShaderCache",
    rel_path: "Intel\\ShaderCache",
    exists: false,
    file_count: 0,
    total_bytes: 0,
  },
];

function buildMockDriversFirmwareState(): DriversFirmwareState {
  return {
    scanned_at_utc: new Date().toISOString(),
    gpu: {
      detected: true,
      vendor: "nvidia",
      adapter_name: "NVIDIA GeForce RTX 4080 SUPER",
      driver_version_raw: "32.0.16.1692",
      driver_version: "616.92",
      driver_date: "2025-12-03",
      driver_date_raw: "12-03-2025",
      age_days: 386,
      status: "outdated",
      note: "Driver is 386 days old (> 365) — update recommended.",
      official_url: "https://www.nvidia.com/en-us/drivers/",
      official_label: "NVIDIA drivers",
    },
    chipset: {
      cpu_vendor: "amd",
      cpu_name: "AMD Ryzen 7 9800X3D 8-Core Processor",
      driver_label: "AMD Chipset Software",
      driver_version: "7.06.02.123",
      driver_date: "2025-10-02",
      age_days: null,
      installed: true,
      status: "ok",
      note: "AMD Chipset Software is installed (date shown is the install date).",
      official_url: "https://www.amd.com/en/support/download/drivers.html",
      official_label: "AMD chipset drivers",
      x3d: {
        is_x3d: true,
        dual_ccd: false,
        service_required: false,
        service_installed: false,
        service_running: false,
        status: "ok",
        label: "Single-CCD · Not required",
        note: "Single-CCD X3D (all cores share the V-Cache) — no cache-affinity driver required.",
      },
    },
    bios: {
      manufacturer: "ASUSTeK COMPUTER INC.",
      product: "PRIME B850-PLUS WIFI",
      bios_version: "1402",
      bios_date_raw: "08/14/2025",
      bios_date: "2025-08-14",
      age_days: 497,
      status: "ok",
      note: "BIOS is 497 days old — within the 18-month window.",
      microcode: {
        present: true,
        revision: 0x0a601206,
        revision_hex: "0x0A601206",
        previous_revision: 0x0a601205,
        previous_revision_hex: "0x0A601205",
        changed_since_previous: true,
      },
      support: {
        label: "ASUS BIOS search",
        url: "https://www.google.com/search?q=PRIME%20B850-PLUS%20WIFI%20BIOS%20update%20support%20site%3Aasus.com",
        is_fallback: true,
      },
    },
    network: [
      {
        id: "0000",
        name: "Realtek Gaming 2.5GbE Family Controller",
        provider: "Realtek",
        version: "10.68.815.2023",
        date: "2023-08-15",
        age_days: 1227,
        status: "outdated",
        note: "Driver is 1227 days old (> 730) — check the adapter vendor for an update.",
      },
    ],
    audio: [
      {
        id: "0001",
        name: "Realtek High Definition Audio",
        provider: "Realtek Semiconductor Corp.",
        version: "6.0.9718.1",
        date: "2025-06-10",
        age_days: 562,
        status: "ok",
        note: "Driver is 562 days old.",
      },
    ],
    peripherals: [
      {
        kind: "mouse",
        name: "Logitech G Pro X Superlight 2",
        vid_pid: "046D:C54D",
        bcd_device_raw: 0x0100,
        bcd_display: "1.00",
        bcd_meaningful: false,
        bcd_note:
          "Reports placeholder bcdDevice 0x0100 — this vendor keeps the true firmware version inside its configurator.",
        brand: {
          id: "logitech",
          brand: "Logitech G",
          tool: "Logitech G HUB",
          tool_kind: "Desktop software",
          url: "https://support.logi.com/hc/articles/360025298133",
          note: "Firmware updates are delivered through Logitech G HUB.",
        },
      },
      {
        kind: "keyboard",
        name: "Wooting 60HE (ARM)",
        vid_pid: "31E3:1310",
        bcd_device_raw: 0x0214,
        bcd_display: "2.14",
        bcd_meaningful: true,
        bcd_note:
          "USB bcdDevice 0x0214 from the device descriptor (hardware/firmware revision). Some vendors still report the full firmware version only in their configurator.",
        brand: {
          id: "wooting",
          brand: "Wooting",
          tool: "Wootility Web",
          tool_kind: "Web configurator",
          url: "https://wootility.io/",
          note: "Firmware updates are delivered inside Wootility.",
        },
      },
    ],
    driver_store: {
      scanned: true,
      package_count: 3,
      total_bytes: 2340 * 1048576,
      total_mb: 2340,
      packages: [
        { dir_name: "nv_dispi.inf_amd64_f8a1e2c3d4b5", vendor: "NVIDIA", size_mb: 820 },
        { dir_name: "nv_dispi.inf_amd64_9d4b2a1c7e6f", vendor: "NVIDIA", size_mb: 790 },
        { dir_name: "nv_dispig.inf_amd64_3c8a1f0e2d5b", vendor: "NVIDIA", size_mb: 730 },
      ],
      exceeds_threshold: true,
      status: "aging",
      note: "3 stacked GPU driver packages (2340 MB) — old versions can be removed safely with DDU or DriverStoreExplorer.",
    },
    attention_count: 3,
  };
}

function buildMockShaderCacheScan(): ShaderCacheScan {
  let totalFiles = 0;
  let totalBytes = 0;
  for (const d of mockShaderCacheDirs) {
    totalFiles += d.file_count;
    totalBytes += d.total_bytes;
  }
  return {
    local_app_data_found: true,
    dirs: mockShaderCacheDirs.map((d) => ({ ...d })),
    total_files: totalFiles,
    total_bytes: totalBytes,
    total_mb: Math.round((totalBytes / 1_048_576) * 10) / 10,
  };
}

let mockTelemetryTick = 0;

let telemetryInFlight: Promise<LiveTelemetrySample> | null = null;

export async function getLiveTelemetry(): Promise<LiveTelemetrySample> {
  if (telemetryInFlight) {
    return telemetryInFlight;
  }
  telemetryInFlight = (async () => {
    if (isTauriRuntime()) {
      const { invoke } = await import("@tauri-apps/api/core");
      return invoke<LiveTelemetrySample>("get_live_telemetry");
    }
    mockTelemetryTick += 1;
    const t = mockTelemetryTick;
    const cpu = Math.max(
      4,
      Math.min(96, 22 + Math.sin(t * 0.65) * 9 + Math.cos(t * 1.3) * 4)
    );
    const gpu = Math.max(
      2,
      Math.min(98, 18 + Math.sin(t * 0.45 + 1.1) * 8 + Math.cos(t * 0.95) * 3)
    );
    const gpuTemp = Math.round(42 + Math.sin(t * 0.25) * 3);
    const ramTotal = 32;
    const ramUsed = Number(
      Math.max(8, Math.min(ramTotal - 2, 14.2 + Math.sin(t * 0.2) * 0.6)).toFixed(1)
    );
    const ramPct = Number(((ramUsed / ramTotal) * 100).toFixed(1));
    return {
      cpu_usage_pct: Number(cpu.toFixed(1)),
      gpu_usage_pct: Number(gpu.toFixed(1)),
      gpu_temp_c: gpuTemp,
      ram_used_gb: ramUsed,
      ram_total_gb: ramTotal,
      ram_usage_pct: ramPct,
      gpu_source: "nvml",
    };
  })().finally(() => {
    telemetryInFlight = null;
  });
  return telemetryInFlight;
}

export async function getBiosAudit(
  forceRefresh = false
): Promise<BiosAuditReport> {
  return dedupeCachedRequest(
    "bios",
    forceRefresh,
    () => moduleCache.bios,
    (report) => {
      moduleCache.bios = report;
    },
    async () => {
      if (!isTauriRuntime()) {
        return (await import("./biosPreview.json")).default as BiosAuditReport;
      }
      const { invoke } = await import("@tauri-apps/api/core");
      return invoke<BiosAuditReport>("get_bios_audit", {
        forceRescan: forceRefresh,
      });
    }
  );
}

export async function getBitlockerStatus(): Promise<boolean | null> {
  if (!isTauriRuntime()) {
    return false;
  }
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<boolean | null>("get_bitlocker_status");
}

export async function rebootToUefi(): Promise<void> {
  if (!isTauriRuntime()) throw new Error("Firmware restart is unavailable in browser preview.");
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke<void>("reboot_to_uefi");
}

export async function getDriversFirmwareState(
  forceRefresh = false
): Promise<DriversFirmwareState> {
  return dedupeCachedRequest(
    "drivers",
    forceRefresh,
    () => moduleCache.drivers,
    (state) => {
      moduleCache.drivers = state;
    },
    async () => {
      if (isTauriRuntime()) {
        const { invoke } = await import("@tauri-apps/api/core");
        return invoke<DriversFirmwareState>("get_drivers_firmware_state");
      }
      await new Promise((r) => setTimeout(r, 90));
      return buildMockDriversFirmwareState();
    }
  );
}

export async function openExternalUrl(url: string): Promise<void> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke<void>("open_external_url", { url });
    return;
  }
  if (!url.trim().toLowerCase().startsWith("https://")) {
    throw new Error("Only https:// URLs are allowed.");
  }
}

export async function scanShaderCaches(
  forceRefresh = false
): Promise<ShaderCacheScan> {
  return dedupeCachedRequest(
    "shader_cache",
    forceRefresh,
    () => moduleCache.shaderCache,
    (scan) => {
      moduleCache.shaderCache = scan;
    },
    async () => {
      if (isTauriRuntime()) {
        const { invoke } = await import("@tauri-apps/api/core");
        return invoke<ShaderCacheScan>("scan_shader_caches");
      }
      await new Promise((r) => setTimeout(r, 70));
      return buildMockShaderCacheScan();
    }
  );
}

export async function cleanShaderCaches(): Promise<ShaderCacheCleanResult> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    const res = await invoke<ShaderCacheCleanResult>("clean_shader_caches");
    moduleCache.shaderCache = null;
    return res;
  }
  await new Promise((r) => setTimeout(r, 140));
  let deletedFiles = 0;
  let freedBytes = 0;
  const skippedFiles = mockShaderCacheDirs.some((d) => d.file_count > 0) ? 2 : 0;
  const dirs: ShaderCacheDirInfo[] = mockShaderCacheDirs.map((d) => {
    const keepLocked = d.rel_path === "NVIDIA\\DXCache" && d.file_count > 2;
    const delCount = keepLocked ? d.file_count - 2 : d.file_count;
    const delBytes = keepLocked ? Math.max(0, d.total_bytes - 2 * 1048576) : d.total_bytes;
    deletedFiles += delCount;
    freedBytes += delBytes;
    d.file_count = keepLocked ? 2 : 0;
    d.total_bytes = keepLocked ? 2 * 1048576 : 0;
    return {
      ...d,
      file_count: delCount,
      total_bytes: delBytes,
    };
  });
  moduleCache.shaderCache = null;
  const freedMb = Math.round((freedBytes / 1_048_576) * 10) / 10;
  return {
    deleted_files: deletedFiles,
    skipped_files: skippedFiles,
    freed_bytes: freedBytes,
    freed_mb: freedMb,
    dirs,
    message: `Freed ${freedMb.toFixed(1)} MB · skipped ${skippedFiles} locked file(s).`,
  };
}

export async function createRestorePoint(
  description: string
): Promise<RestorePointResult> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<RestorePointResult>("create_restore_point", { description });
  }
  await new Promise((r) => setTimeout(r, 250));
  return {
    ok: false,
    description,
    message:
      "Preview mode: run inside the Tauri desktop app as Administrator to invoke Checkpoint-Computer.",
    throttled: false,
    system_protection_disabled: false,
  };
}

export async function getSnapshotDir(): Promise<string> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<string>("get_snapshot_dir");
  }
  return "%APPDATA%\\MafiusTweakingUtil\\snapshots\\ (preview)";
}

// --- Repair & Cleanup (Module #10) ---

const mockRepairState: RepairCleanupState = {
  pending_reboot: {
    reboot_pending: false,
    cbs_reboot_pending: false,
    cbs_packages_pending: false,
    wu_reboot_required: false,
    computer_rename_pending: false,
    pending_file_rename_count: 3,
    markers: [],
  },
  system_protection: {
    enabled: true,
    disabled_by_policy: false,
    rp_session_interval_raw: 1,
    disable_sr_policy_raw: null,
    detail: "System Restore is active (RPSessionInterval=1). Restore Points are available.",
  },
  bcd_timers: {
    read_ok: true,
    source: "bcdedit",
    status: "info",
    headline: "Non-Default",
    detail:
      "disabledynamictick keeps idle timer ticks firing, raising idle power and potentially reducing deep C-state boost clocks on modern invariant-TSC CPUs with no universal FPS gain.",
    useplatformclock: null,
    useplatformtick: null,
    disabledynamictick: true,
    tscsyncpolicy: null,
    flags: [
      {
        name: "disabledynamictick",
        raw_value: "Yes",
        enabled: true,
        impact:
          "Keeps idle timer ticks firing, raising idle power and potentially reducing deep C-state boost clocks on modern invariant-TSC CPUs with no universal FPS gain.",
      },
    ],
    removable_flags: ["disabledynamictick"],
  },
  cleanup_targets: [
    {
      id: "wu_cache",
      label: "Windows Update Cache",
      description: "SoftwareDistribution\\Download & Delivery Optimization cache.",
      total_bytes: 642 * 1048576,
      file_count: 148,
      scan_truncated: false,
      can_clean: true,
      requires_confirm: false,
      confirm_note: null,
    },
    {
      id: "temp_files",
      label: "System & User Temp",
      description: "%TEMP% and C:\\Windows\\Temp (locked files skipped).",
      total_bytes: 318 * 1048576,
      file_count: 412,
      scan_truncated: false,
      can_clean: true,
      requires_confirm: false,
      confirm_note: null,
    },
    {
      id: "winsxs",
      label: "WinSxS Component Store",
      description: "Runs DISM /StartComponentCleanup to clear old update backups.",
      total_bytes: null,
      file_count: null,
      scan_truncated: false,
      can_clean: true,
      requires_confirm: true,
      confirm_note:
        "Installed Windows updates become permanent and can no longer be uninstalled.",
    },
  ],
  operation_running: false,
};

function cloneMockRepairState(): RepairCleanupState {
  return {
    pending_reboot: {
      ...mockRepairState.pending_reboot,
      markers: [...mockRepairState.pending_reboot.markers],
    },
    system_protection: { ...mockRepairState.system_protection },
    bcd_timers: {
      ...mockRepairState.bcd_timers,
      flags: mockRepairState.bcd_timers.flags.map((f) => ({ ...f })),
      removable_flags: [...mockRepairState.bcd_timers.removable_flags],
    },
    cleanup_targets: mockRepairState.cleanup_targets.map((t) => ({ ...t })),
    operation_running: mockRepairState.operation_running,
  };
}

function emitPreviewRepairLine(
  onProgress: ((ev: RepairLogEvent) => void) | undefined,
  source: string,
  level: RepairLogEvent["level"],
  line: string
): void {
  onProgress?.({
    timestamp_utc: new Date().toISOString().slice(11, 19),
    source,
    level,
    line,
  });
}

export async function getRepairCleanupState(
  forceRefresh = false
): Promise<RepairCleanupState> {
  return dedupeCachedRequest(
    "repair",
    forceRefresh,
    () => moduleCache.repair,
    (state) => {
      moduleCache.repair = state;
    },
    async () => {
      if (isTauriRuntime()) {
        const { invoke } = await import("@tauri-apps/api/core");
        return invoke<RepairCleanupState>("get_repair_cleanup_state");
      }
      await new Promise((r) => setTimeout(r, 80));
      return cloneMockRepairState();
    }
  );
}

export async function resetBcdTimers(
  flags: string[],
  onProgress?: (ev: RepairLogEvent) => void
): Promise<RepairActionResult> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    const res = await invoke<RepairActionResult>("reset_bcd_timers", { flags });
    moduleCache.repair = null;
    return res;
  }
  const lines: string[] = [];
  for (const flag of flags) {
    const line = `> bcdedit.exe /deletevalue {current} ${flag}`;
    lines.push(`[BCD] ${line}`);
    emitPreviewRepairLine(onProgress, "BCD", "info", line);
    await new Promise((r) => setTimeout(r, 120));
    const okLine = `The operation completed successfully. (preview)`;
    lines.push(`[BCD] ${okLine}`);
    emitPreviewRepairLine(onProgress, "BCD", "ok", okLine);
  }
  mockRepairState.bcd_timers = {
    read_ok: true,
    source: "bcdedit",
    status: "stock",
    headline: "Stock",
    detail:
      "No forced HPET, legacy RTC, or dynamic-tick overrides are active. Windows is using its stock invariant-TSC timer configuration.",
    useplatformclock: null,
    useplatformtick: null,
    disabledynamictick: null,
    tscsyncpolicy: null,
    flags: [],
    removable_flags: [],
  };
  moduleCache.repair = null;
  return {
    action: "reset_bcd_timers",
    ok: true,
    exit_code: 0,
    reboot_required: true,
    reclaimed_bytes: 0,
    deleted_files: 0,
    skipped_files: 0,
    summary: `Removed ${flags.length} BCD override(s). Reboot required to take effect.`,
    log_lines: lines,
  };
}

export async function runSystemIntegrityRepair(
  mode: "dism_sfc" | "sfc_only",
  onProgress?: (ev: RepairLogEvent) => void
): Promise<RepairActionResult> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    const res = await invoke<RepairActionResult>("run_system_integrity_repair", {
      mode,
    });
    moduleCache.repair = null;
    return res;
  }
  const steps: Array<[string, RepairLogEvent["level"], string]> =
    mode === "dism_sfc"
      ? [
          ["DISM", "info", "Step 1/2: DISM.exe /Online /Cleanup-Image /RestoreHealth (preview)"],
          ["DISM", "info", "[==========================100.0%==========================]"],
          ["DISM", "ok", "The restore operation completed successfully."],
          ["SFC", "info", "Step 2/2: sfc.exe /scannow (preview)"],
          ["SFC", "info", "Verification 100% complete."],
          ["SFC", "ok", "Windows Resource Protection did not find any integrity violations."],
        ]
      : [
          ["SFC", "info", "> sfc.exe /scannow (preview)"],
          ["SFC", "info", "Verification 100% complete."],
          ["SFC", "ok", "Windows Resource Protection did not find any integrity violations."],
        ];
  const lines: string[] = [];
  for (const [src, lvl, msg] of steps) {
    lines.push(`[${src}] ${msg}`);
    emitPreviewRepairLine(onProgress, src, lvl, msg);
    await new Promise((r) => setTimeout(r, 110));
  }
  moduleCache.repair = null;
  return {
    action: mode,
    ok: true,
    exit_code: 0,
    reboot_required: false,
    reclaimed_bytes: 0,
    deleted_files: 0,
    skipped_files: 0,
    summary:
      mode === "dism_sfc"
        ? "DISM /RestoreHealth and SFC /scannow completed cleanly. (preview)"
        : "SFC /scannow completed cleanly. (preview)",
    log_lines: lines,
  };
}

export async function runNetworkStackReset(
  onProgress?: (ev: RepairLogEvent) => void
): Promise<RepairActionResult> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    const res = await invoke<RepairActionResult>("run_network_stack_reset");
    moduleCache.repair = null;
    return res;
  }
  const steps: Array<[string, RepairLogEvent["level"], string]> = [
    ["NETSH", "info", "> netsh.exe winsock reset (preview)"],
    ["NETSH", "ok", "Successfully reset the Winsock Catalog."],
    ["NETSH", "info", "> netsh.exe int ip reset (preview)"],
    ["NETSH", "ok", "Resetting Interface, OK! Restart the computer to complete this action."],
  ];
  const lines: string[] = [];
  for (const [src, lvl, msg] of steps) {
    lines.push(`[${src}] ${msg}`);
    emitPreviewRepairLine(onProgress, src, lvl, msg);
    await new Promise((r) => setTimeout(r, 120));
  }
  moduleCache.repair = null;
  return {
    action: "network_stack_reset",
    ok: true,
    exit_code: 0,
    reboot_required: true,
    reclaimed_bytes: 0,
    deleted_files: 0,
    skipped_files: 0,
    summary: "Winsock & TCP/IP reset complete. Restart Windows to finalize recovery. (preview)",
    log_lines: lines,
  };
}

export async function cleanRepairTarget(
  targetId: "wu_cache" | "temp_files" | "winsxs",
  onProgress?: (ev: RepairLogEvent) => void
): Promise<RepairActionResult> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    const res = await invoke<RepairActionResult>("clean_repair_target", {
      targetId,
    });
    moduleCache.repair = null;
    return res;
  }
  const lines: string[] = [];
  if (targetId === "wu_cache") {
    emitPreviewRepairLine(onProgress, "SCM", "info", "Stopped wuauserv, bits, cryptsvc (preview).");
    lines.push("[SCM] Stopped wuauserv, bits, cryptsvc (preview).");
    await new Promise((r) => setTimeout(r, 180));
    const entry = mockRepairState.cleanup_targets.find((t) => t.id === "wu_cache");
    const freed = entry?.total_bytes ?? 0;
    const files = entry?.file_count ?? 0;
    if (entry) {
      entry.total_bytes = 0;
      entry.file_count = 0;
    }
    const summary = `Reclaimed ${(freed / 1_048_576).toFixed(1)} MB (${files} file(s) deleted, 0 skipped).`;
    emitPreviewRepairLine(onProgress, "SCM", "ok", "Restarted wuauserv, bits, cryptsvc.");
    emitPreviewRepairLine(onProgress, "WU", "ok", summary);
    lines.push(`[WU] ${summary}`);
    moduleCache.repair = null;
    return {
      action: "wu_cache",
      ok: true,
      exit_code: 0,
      reboot_required: false,
      reclaimed_bytes: freed,
      deleted_files: files,
      skipped_files: 0,
      summary,
      log_lines: lines,
    };
  }
  if (targetId === "temp_files") {
    await new Promise((r) => setTimeout(r, 140));
    const entry = mockRepairState.cleanup_targets.find((t) => t.id === "temp_files");
    const freed = Math.max(0, (entry?.total_bytes ?? 0) - 4 * 1048576);
    const files = Math.max(0, (entry?.file_count ?? 0) - 6);
    if (entry) {
      entry.total_bytes = 4 * 1048576;
      entry.file_count = 6;
    }
    const summary = `Reclaimed ${(freed / 1_048_576).toFixed(1)} MB (${files} file(s) deleted, 6 locked/skipped).`;
    emitPreviewRepairLine(onProgress, "TEMP", "ok", summary);
    lines.push(`[TEMP] ${summary}`);
    moduleCache.repair = null;
    return {
      action: "temp_files",
      ok: true,
      exit_code: 0,
      reboot_required: false,
      reclaimed_bytes: freed,
      deleted_files: files,
      skipped_files: 6,
      summary,
      log_lines: lines,
    };
  }
  emitPreviewRepairLine(
    onProgress,
    "DISM",
    "info",
    "> DISM.exe /Online /Cleanup-Image /StartComponentCleanup (preview)"
  );
  await new Promise((r) => setTimeout(r, 200));
  const summary = "WinSxS component store cleanup completed cleanly. (preview)";
  emitPreviewRepairLine(onProgress, "DISM", "ok", summary);
  lines.push(`[DISM] ${summary}`);
  moduleCache.repair = null;
  return {
    action: "winsxs",
    ok: true,
    exit_code: 0,
    reboot_required: false,
    reclaimed_bytes: 0,
    deleted_files: 0,
    skipped_files: 0,
    summary,
    log_lines: lines,
  };
}

export function formatRegValue(v: RegValue): string {
  switch (v.type) {
    case "dword": {
      const u = v.value >>> 0;
      return `DWORD(0x${u.toString(16).padStart(8, "0")} / ${u})`;
    }
    case "qword":
      return `QWORD(${v.value})`;
    case "string":
      return `REG_SZ("${v.value}")`;
    case "binary":
      return `BINARY(${v.value.length} bytes)`;
    case "not_present":
      return "<NOT_PRESENT>";
  }
}

// ---------------------------------------------------------------------------
// App Uninstaller API & Browser-Preview Mocks
// ---------------------------------------------------------------------------

function makeMockSvgIcon(bg: string, fg: string, glyph: string): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32"><rect width="32" height="32" rx="7" fill="${bg}"/><text x="16" y="21" text-anchor="middle" font-family="Inter,Segoe UI,sans-serif" font-size="13" font-weight="700" fill="${fg}">${glyph}</text></svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

let mockInstalledApps: InstalledApp[] = [
  {
    id: "win32_machine:capframex",
    display_name: "CapFrameX Capture and Analysis Tool",
    publisher: "CXWorld",
    display_version: "1.7.4",
    install_date: "2025-11-18",
    estimated_size_kb: 142800,
    install_location: "C:\\Program Files (x86)\\CapFrameX",
    uninstall_string: "MsiExec.exe /X{4B8F2C10-91A4-4D3E-8E21-7C9B0F5A1234}",
    quiet_uninstall_string:
      "MsiExec.exe /X{4B8F2C10-91A4-4D3E-8E21-7C9B0F5A1234} /qn",
    display_icon: "C:\\Program Files (x86)\\CapFrameX\\CapFrameX.exe,0",
    source: "Win32Machine",
    registry_hive: "HKLM",
    registry_key_path:
      "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{4B8F2C10-91A4-4D3E-8E21-7C9B0F5A1234}",
    msi_product_code: "{4B8F2C10-91A4-4D3E-8E21-7C9B0F5A1234}",
    steam_app_id: null,
    appx_package_full_name: null,
    risk_warning: null,
  },
  {
    id: "win32_user:discord",
    display_name: "Discord",
    publisher: "Discord Inc.",
    display_version: "1.0.9175",
    install_date: "2025-12-02",
    estimated_size_kb: 386400,
    install_location: "C:\\Users\\Mafius\\AppData\\Local\\Discord",
    uninstall_string:
      "\"C:\\Users\\Mafius\\AppData\\Local\\Discord\\Update.exe\" --uninstall",
    quiet_uninstall_string:
      "\"C:\\Users\\Mafius\\AppData\\Local\\Discord\\Update.exe\" --uninstall -s",
    display_icon: "C:\\Users\\Mafius\\AppData\\Local\\Discord\\app.ico",
    source: "Win32User",
    registry_hive: "HKCU",
    registry_key_path:
      "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Discord",
    msi_product_code: null,
    steam_app_id: null,
    appx_package_full_name: null,
    risk_warning: null,
  },
  {
    id: "steam:993090",
    display_name: "Lossless Scaling",
    publisher: "THS",
    display_version: "3.1.0",
    install_date: "2025-10-29",
    estimated_size_kb: 68400,
    install_location:
      "C:\\Program Files (x86)\\Steam\\steamapps\\common\\Lossless Scaling",
    uninstall_string: "steam://uninstall/993090",
    quiet_uninstall_string: null,
    display_icon:
      "C:\\Program Files (x86)\\Steam\\steamapps\\common\\Lossless Scaling\\LosslessScaling.exe,0",
    source: "Steam",
    registry_hive: "HKLM",
    registry_key_path:
      "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Steam App 993090",
    msi_product_code: null,
    steam_app_id: 993090,
    appx_package_full_name: null,
    risk_warning: null,
  },
  {
    id: "steam:730",
    display_name: "Counter-Strike 2",
    publisher: "Valve",
    display_version: "1.40.5",
    install_date: "2025-11-24",
    estimated_size_kb: 44620800,
    install_location:
      "D:\\SteamLibrary\\steamapps\\common\\Counter-Strike Global Offensive",
    uninstall_string: "steam://uninstall/730",
    quiet_uninstall_string: null,
    display_icon:
      "D:\\SteamLibrary\\steamapps\\common\\Counter-Strike Global Offensive\\game\\bin\\win64\\cs2.exe,0",
    source: "Steam",
    registry_hive: "HKLM",
    registry_key_path:
      "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Steam App 730",
    msi_product_code: null,
    steam_app_id: 730,
    appx_package_full_name: null,
    risk_warning: null,
  },
  {
    id: "win32_machine:obs-studio",
    display_name: "OBS Studio",
    publisher: "OBS Project",
    display_version: "31.0.1",
    install_date: "2025-09-15",
    estimated_size_kb: 412500,
    install_location: "C:\\Program Files\\obs-studio",
    uninstall_string: "\"C:\\Program Files\\obs-studio\\uninstall.exe\"",
    quiet_uninstall_string:
      "\"C:\\Program Files\\obs-studio\\uninstall.exe\" /S",
    display_icon: "C:\\Program Files\\obs-studio\\bin\\64bit\\obs64.exe,0",
    source: "Win32Machine",
    registry_hive: "HKLM",
    registry_key_path:
      "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\OBS Studio",
    msi_product_code: null,
    steam_app_id: null,
    appx_package_full_name: null,
    risk_warning: null,
  },
  {
    id: "win32_machine:riot-vanguard",
    display_name: "Riot Vanguard",
    publisher: "Riot Games, Inc.",
    display_version: "1.17.2.410",
    install_date: "2025-12-08",
    estimated_size_kb: 198400,
    install_location: "C:\\Program Files\\Riot Vanguard",
    uninstall_string:
      "\"C:\\Program Files\\Riot Vanguard\\installer.exe\" --uninstall",
    quiet_uninstall_string: null,
    display_icon: "C:\\Program Files\\Riot Vanguard\\vgtray.exe,0",
    source: "Win32Machine",
    registry_hive: "HKLM",
    registry_key_path:
      "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Riot Vanguard",
    msi_product_code: null,
    steam_app_id: null,
    appx_package_full_name: null,
    risk_warning:
      "Kernel anti-cheat driver (Riot Vanguard). Removing it prevents VALORANT and other Riot games from launching until reinstalled and rebooted.",
  },
  {
    id: "win32_machine:nvidia-graphics-driver",
    display_name: "NVIDIA Graphics Driver 572.42",
    publisher: "NVIDIA Corporation",
    display_version: "572.42",
    install_date: "2025-12-03",
    estimated_size_kb: 1843200,
    install_location:
      "C:\\Program Files\\NVIDIA Corporation\\Installer2\\Display.Driver.{A8F19E22}",
    uninstall_string:
      "\"C:\\Windows\\SysWOW64\\RunDll32.EXE\" \"C:\\Program Files\\NVIDIA Corporation\\Installer2\\InstallerCore\\NVI2.DLL\",UninstallPackage Display.Driver",
    quiet_uninstall_string: null,
    display_icon:
      "C:\\Program Files\\NVIDIA Corporation\\Installer2\\Display.Driver.{A8F19E22}\\NVI2.DLL,0",
    source: "Win32Machine",
    registry_hive: "HKLM",
    registry_key_path:
      "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{B2FE1952-0186-46C3-BAEC-A80AA35AC5B8}_Display.Driver",
    msi_product_code: null,
    steam_app_id: null,
    appx_package_full_name: null,
    risk_warning:
      "Core hardware driver package (GPU, chipset, audio, or network). Removing it can cause loss of display, audio, or network connectivity.",
  },
  {
    id: "win32_machine:vc-redist-2022-x64",
    display_name: "Microsoft Visual C++ 2015-2022 Redistributable (x64) - 14.42.34433",
    publisher: "Microsoft Corporation",
    display_version: "14.42.34433.0",
    install_date: "2025-08-21",
    estimated_size_kb: 24800,
    install_location: null,
    uninstall_string:
      "\"C:\\ProgramData\\Package Cache\\{929f0832-3e21-4c22-9f44-2c18c0e40120}\\VC_redist.x64.exe\" /uninstall",
    quiet_uninstall_string:
      "\"C:\\ProgramData\\Package Cache\\{929f0832-3e21-4c22-9f44-2c18c0e40120}\\VC_redist.x64.exe\" /uninstall /quiet",
    display_icon: null,
    source: "Win32Machine",
    registry_hive: "HKLM",
    registry_key_path:
      "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{929f0832-3e21-4c22-9f44-2c18c0e40120}",
    msi_product_code: "{929F0832-3E21-4C22-9F44-2C18C0E40120}",
    steam_app_id: null,
    appx_package_full_name: null,
    risk_warning:
      "Shared Visual C++ runtime library. Removing it can break games and desktop apps that depend on this exact runtime version.",
  },
  {
    id: "windows_app:spotifyab.spotifymusic_1.2.52.442.0_x64__zpdnekdrzrea0",
    display_name: "Spotify Music",
    publisher: "Spotify AB",
    display_version: "1.2.52.442",
    install_date: "2025-11-30",
    estimated_size_kb: 274500,
    install_location:
      "C:\\Program Files\\WindowsApps\\SpotifyAB.SpotifyMusic_1.2.52.442.0_x64__zpdnekdrzrea0",
    uninstall_string:
      "appx:SpotifyAB.SpotifyMusic_1.2.52.442.0_x64__zpdnekdrzrea0",
    quiet_uninstall_string: null,
    display_icon: null,
    source: "WindowsApp",
    registry_hive: "HKCU",
    registry_key_path:
      "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages\\SpotifyAB.SpotifyMusic_1.2.52.442.0_x64__zpdnekdrzrea0",
    msi_product_code: null,
    steam_app_id: null,
    appx_package_full_name:
      "SpotifyAB.SpotifyMusic_1.2.52.442.0_x64__zpdnekdrzrea0",
    risk_warning: null,
  },
  {
    id: "windows_app:microsoft.windowsterminal_1.21.3231.0_x64__8wekyb3d8bbwe",
    display_name: "Windows Terminal",
    publisher: "Microsoft Corporation",
    display_version: "1.21.3231.0",
    install_date: null,
    estimated_size_kb: null,
    install_location:
      "C:\\Program Files\\WindowsApps\\Microsoft.WindowsTerminal_1.21.3231.0_x64__8wekyb3d8bbwe",
    uninstall_string:
      "appx:Microsoft.WindowsTerminal_1.21.3231.0_x64__8wekyb3d8bbwe",
    quiet_uninstall_string: null,
    display_icon: null,
    source: "WindowsApp",
    registry_hive: "HKCU",
    registry_key_path:
      "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages\\Microsoft.WindowsTerminal_1.21.3231.0_x64__8wekyb3d8bbwe",
    msi_product_code: null,
    steam_app_id: null,
    appx_package_full_name:
      "Microsoft.WindowsTerminal_1.21.3231.0_x64__8wekyb3d8bbwe",
    risk_warning: null,
  },
  {
    id: "win32_machine:7-zip",
    display_name: "7-Zip 24.09 (x64)",
    publisher: "Igor Pavlov",
    display_version: "24.09",
    install_date: "2025-07-04",
    estimated_size_kb: 5920,
    install_location: "C:\\Program Files\\7-Zip",
    uninstall_string: "\"C:\\Program Files\\7-Zip\\Uninstall.exe\"",
    quiet_uninstall_string: "\"C:\\Program Files\\7-Zip\\Uninstall.exe\" /S",
    display_icon: "C:\\Program Files\\7-Zip\\7zFM.exe,0",
    source: "Win32Machine",
    registry_hive: "HKLM",
    registry_key_path:
      "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\7-Zip",
    msi_product_code: null,
    steam_app_id: null,
    appx_package_full_name: null,
    risk_warning: null,
  },
];

const MOCK_ICON_MAP: Record<string, string> = {
  "win32_machine:capframex": makeMockSvgIcon("#2e1065", "#c4b5fd", "CX"),
  "win32_user:discord": makeMockSvgIcon("#312e81", "#c7d2fe", "D"),
  "steam:993090": makeMockSvgIcon("#0c4a6e", "#7dd3fc", "LS"),
  "steam:730": makeMockSvgIcon("#78350f", "#fcd34d", "CS"),
  "win32_machine:obs-studio": makeMockSvgIcon("#18181b", "#e4e4e7", "OB"),
  "win32_machine:riot-vanguard": makeMockSvgIcon("#450a0a", "#fca5a5", "VG"),
  "win32_machine:nvidia-graphics-driver": makeMockSvgIcon("#14532d", "#86efac", "NV"),
  "windows_app:spotifyab.spotifymusic_1.2.52.442.0_x64__zpdnekdrzrea0": makeMockSvgIcon(
    "#064e3b",
    "#6ee7b7",
    "SP"
  ),
  "windows_app:microsoft.windowsterminal_1.21.3231.0_x64__8wekyb3d8bbwe": makeMockSvgIcon(
    "#1e293b",
    "#cbd5e1",
    ">_"
  ),
};

let mockUninstallerBackups: UninstallerBackupSummary[] = [
  {
    id: "20251201-194210-obs-studio",
    app_name: "OBS Studio",
    timestamp_utc: "2025-12-01T19:42:10Z",
    backup_dir:
      "C:\\Users\\Mafius\\AppData\\Roaming\\MafiusTweakingUtil\\uninstaller-backups\\20251201-194210-obs-studio",
    reg_file_path:
      "C:\\Users\\Mafius\\AppData\\Roaming\\MafiusTweakingUtil\\uninstaller-backups\\20251201-194210-obs-studio\\registry-backup.reg",
    registry_entry_count: 14,
  },
  {
    id: "20251126-140833-discord",
    app_name: "Discord",
    timestamp_utc: "2025-11-26T14:08:33Z",
    backup_dir:
      "C:\\Users\\Mafius\\AppData\\Roaming\\MafiusTweakingUtil\\uninstaller-backups\\20251126-140833-discord",
    reg_file_path:
      "C:\\Users\\Mafius\\AppData\\Roaming\\MafiusTweakingUtil\\uninstaller-backups\\20251126-140833-discord\\registry-backup.reg",
    registry_entry_count: 8,
  },
];

function buildMockLeftovers(
  app: InstalledApp,
  depth: ScanDepth
): LeftoverScanResult {
  const shortName = app.display_name.split(" ")[0] || "App";
  const slug = shortName.replace(/[^A-Za-z0-9]/g, "") || "App";
  if (app.source === "WindowsApp") {
    const pfn = app.appx_package_full_name ?? "";
    const pkgName = pfn.split("_")[0] || slug;
    const pubId = pfn.includes("__") ? pfn.split("__").pop() : "8wekyb3d8bbwe";
    const family = `${pkgName}_${pubId}`;
    const pkgItem: LeftoverItem = {
      id: `appx-pkgdata-${slug}`,
      kind: "Directory",
      hive: null,
      path: `C:\\Users\\Mafius\\AppData\\Local\\Packages\\${family}`,
      value_name: null,
      size_bytes: 12_582_912,
      file_count: 64,
      confidence: "High",
      reason: "Windows App user data folder (%LOCALAPPDATA%\\Packages)",
      default_selected: true,
      locked_by: [],
      risk_note: null,
    };
    return {
      app_id: app.id,
      app_name: app.display_name,
      depth,
      scan_duration_ms: 42,
      items: [pkgItem],
      total_size_bytes: pkgItem.size_bytes ?? 0,
      blocked_count: 1,
      scan_truncated: false,
    };
  }

  const installDir =
    app.install_location ?? `C:\\Program Files\\${slug}`;

  const safeItems: LeftoverItem[] = [
    {
      id: `dir-install-${slug}`,
      kind: "Directory",
      hive: null,
      path: installDir,
      value_name: null,
      size_bytes: 28_450_816,
      file_count: 142,
      confidence: "High",
      reason: "Residual files remaining in original InstallLocation directory.",
      default_selected: true,
      locked_by: [],
      risk_note: null,
    },
    {
      id: `dir-local-${slug}`,
      kind: "Directory",
      hive: null,
      path: `C:\\Users\\Mafius\\AppData\\Local\\${slug}`,
      value_name: null,
      size_bytes: 19_204_096,
      file_count: 87,
      confidence: "High",
      reason: "Exact app folder match in %LOCALAPPDATA%.",
      default_selected: true,
      locked_by: [],
      risk_note: null,
    },
    {
      id: `lnk-desktop-${slug}`,
      kind: "Shortcut",
      hive: null,
      path: `C:\\Users\\Mafius\\Desktop\\${shortName}.lnk`,
      value_name: null,
      size_bytes: 2_148,
      file_count: 1,
      confidence: "High",
      reason: "Desktop shortcut target resolves into InstallLocation.",
      default_selected: true,
      locked_by: [],
      risk_note: null,
    },
    {
      id: `reg-hkcu-${slug}`,
      kind: "RegistryKey",
      hive: "HKCU",
      path: `Software\\${slug}`,
      value_name: null,
      size_bytes: null,
      file_count: null,
      confidence: "High",
      reason: "Exact app product key in HKCU\\Software.",
      default_selected: true,
      locked_by: [],
      risk_note: null,
    },
  ];

  const moderateItems: LeftoverItem[] = [
    {
      id: `dir-roaming-locked-${slug}`,
      kind: "Directory",
      hive: null,
      path: `C:\\Users\\Mafius\\AppData\\Roaming\\${slug}\\OverlayCache`,
      value_name: null,
      size_bytes: 6_488_064,
      file_count: 29,
      confidence: "Medium",
      reason: "App roaming cache directory matching publisher and app name.",
      default_selected: true,
      locked_by: [`${slug}.Overlay.exe (PID 6842)`],
      risk_note: null,
    },
    {
      id: `dir-documents-${slug}`,
      kind: "Directory",
      hive: null,
      path: `C:\\Users\\Mafius\\Documents\\${slug}`,
      value_name: null,
      size_bytes: 14_920_192,
      file_count: 34,
      confidence: "Medium",
      reason: "Exact app name folder inside user Documents directory.",
      default_selected: false,
      locked_by: [],
      risk_note:
        "Located in Documents — may contain saved captures, profiles, or user configs. Unchecked by default.",
    },
    {
      id: `startup-run-${slug}`,
      kind: "StartupEntry",
      hive: "HKCU",
      path: "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
      value_name: `${slug}Tray`,
      size_bytes: null,
      file_count: null,
      confidence: "High",
      reason: "HKCU Run entry points directly to InstallLocation executable.",
      default_selected: true,
      locked_by: [],
      risk_note: null,
    },
    {
      id: `svc-helper-${slug}`,
      kind: "Service",
      hive: null,
      path: `${slug}SensorSvc`,
      value_name: null,
      size_bytes: null,
      file_count: null,
      confidence: "Medium",
      reason: "Service ImagePath references InstallLocation.",
      default_selected: true,
      locked_by: [],
      risk_note: null,
    },
    {
      id: `task-updater-${slug}`,
      kind: "ScheduledTask",
      hive: null,
      path: `C:\\Windows\\System32\\Tasks\\${slug}AutoUpdate`,
      value_name: null,
      size_bytes: null,
      file_count: null,
      confidence: "Medium",
      reason: "Scheduled task <Command> references InstallLocation.",
      default_selected: true,
      locked_by: [],
      risk_note: null,
    },
    {
      id: `reg-fw-${slug}`,
      kind: "RegistryValue",
      hive: "HKLM",
      path: "SYSTEM\\CurrentControlSet\\Services\\SharedAccess\\Parameters\\FirewallPolicy\\FirewallRules",
      value_name: `{88A1F3C0-42D1-4D2B-B4E9-${slug.toUpperCase().slice(0, 6).padEnd(6, "0")}000001}`,
      size_bytes: null,
      file_count: null,
      confidence: "Low",
      reason: "Firewall rule references app location or executable.",
      default_selected: false,
      locked_by: [],
      risk_note: null,
    },
  ];

  const advancedItems: LeftoverItem[] = [
    {
      id: `file-prefetch-${slug}`,
      kind: "File",
      hive: null,
      path: `C:\\Windows\\Prefetch\\${slug.toUpperCase()}.EXE-4A91F2C0.pf`,
      value_name: null,
      size_bytes: 94_208,
      file_count: 1,
      confidence: "Low",
      reason: "Prefetch trace matches app executable stem.",
      default_selected: false,
      locked_by: [],
      risk_note: null,
    },
    {
      id: `reg-appswitched-${slug}`,
      kind: "RegistryValue",
      hive: "HKCU",
      path: "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FeatureUsage\\AppSwitched",
      value_name: `${installDir}\\${slug}.exe`,
      size_bytes: null,
      file_count: null,
      confidence: "Low",
      reason: "Windows Explorer AppSwitched trace matches app.",
      default_selected: false,
      locked_by: [],
      risk_note: null,
    },
  ];

  const items =
    depth === "Safe"
      ? safeItems
      : depth === "Moderate"
      ? [...safeItems, ...moderateItems]
      : [...safeItems, ...moderateItems, ...advancedItems];

  const totalSize = items.reduce((acc, it) => acc + (it.size_bytes ?? 0), 0);

  return {
    app_id: app.id,
    app_name: app.display_name,
    depth,
    scan_duration_ms: depth === "Safe" ? 118 : depth === "Moderate" ? 286 : 514,
    items,
    total_size_bytes: totalSize,
    blocked_count: 2,
    scan_truncated: depth !== "Safe",
  };
}

export async function listInstalledApps(
  forceRefresh = false
): Promise<InstalledApp[]> {
  return dedupeCachedRequest(
    "list_installed_apps",
    forceRefresh,
    () => moduleCache.installedApps,
    (val) => {
      moduleCache.installedApps = val;
    },
    async () => {
      if (isTauriRuntime()) {
        const { invoke } = await import("@tauri-apps/api/core");
        return invoke<InstalledApp[]>("list_installed_apps");
      }
      await new Promise((r) => setTimeout(r, 140));
      return mockInstalledApps.map((a) => ({ ...a }));
    }
  );
}

export async function getAppIcons(
  requests: Array<[string, string | null, string | null]>
): Promise<Record<string, string>> {
  const out: Record<string, string> = {};
  const missing: Array<[string, string | null, string | null]> = [];
  for (const req of requests) {
    const [id] = req;
    if (id in moduleCache.appIcons) {
      if (moduleCache.appIcons[id]) {
        out[id] = moduleCache.appIcons[id];
      }
    } else {
      missing.push(req);
    }
  }
  if (missing.length === 0) {
    return out;
  }

  let fetched: Record<string, string> = {};
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    fetched = await invoke<Record<string, string>>("get_app_icons", {
      requests: missing,
    });
  } else {
    await new Promise((r) => setTimeout(r, 60));
    for (const [id] of missing) {
      if (MOCK_ICON_MAP[id]) {
        fetched[id] = MOCK_ICON_MAP[id];
      }
    }
  }

  for (const [id, url] of Object.entries(fetched)) {
    if (url) {
      moduleCache.appIcons[id] = url;
      out[id] = url;
    }
  }
  return out;
}

export async function runNativeUninstaller(
  app: InstalledApp,
  createRestorePointFirst: boolean,
  useQuiet = false
): Promise<UninstallLaunchResult> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<UninstallLaunchResult>("run_native_uninstaller", {
      app,
      createRestorePointFirst,
      useQuiet,
    });
  }
  await new Promise((r) => setTimeout(r, 320));
  const rpMsg = createRestorePointFirst
    ? `Created System Restore Point before uninstalling ${app.display_name} (preview).`
    : null;
  if (app.source === "Steam") {
    return {
      restore_point_message: rpMsg,
      mode: "steam",
      launched: true,
      waited_for_exit: false,
      exit_code: null,
      message:
        "Steam uninstall dialog opened. Complete it in Steam, then click Scan Leftovers.",
    };
  }
  if (app.source === "WindowsApp") {
    return {
      restore_point_message: rpMsg,
      mode: "appx",
      launched: true,
      waited_for_exit: true,
      exit_code: 0,
      message: `Removed Windows app package '${app.appx_package_full_name ?? app.display_name}'. Click Scan Leftovers to check remnants.`,
    };
  }
  return {
    restore_point_message: rpMsg,
    mode: app.msi_product_code ? "msi" : "exe",
    launched: true,
    waited_for_exit: true,
    exit_code: 0,
    message: app.msi_product_code
      ? "MSI uninstaller finished successfully. Click Scan Leftovers to review remnants."
      : "Uninstaller process exited cleanly. If it opened a helper wizard, finish it first, then click Scan Leftovers.",
  };
}

export async function scanAppLeftovers(
  app: InstalledApp,
  depth: ScanDepth,
  allApps: InstalledApp[]
): Promise<LeftoverScanResult> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<LeftoverScanResult>("scan_app_leftovers", {
      app,
      depth,
      allApps,
    });
  }
  await new Promise((r) => setTimeout(r, 240));
  return buildMockLeftovers(app, depth);
}

export async function cleanAppLeftovers(
  app: InstalledApp,
  selectedItems: LeftoverItem[],
  allApps: InstalledApp[],
  options: CleanupOptions
): Promise<CleanupReport> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    const report = await invoke<CleanupReport>("clean_app_leftovers", {
      app,
      selectedItems,
      allApps,
      options,
    });
    moduleCache.installedApps = null;
    moduleCache.uninstallerBackups = null;
    return report;
  }

  await new Promise((r) => setTimeout(r, 280));
  let recycledCount = 0;
  let deletedCount = 0;
  let reclaimedBytes = 0;
  const scheduledOnReboot: string[] = [];
  let regCount = 0;

  for (const item of selectedItems) {
    if (
      item.kind === "RegistryKey" ||
      item.kind === "RegistryValue" ||
      (item.kind === "StartupEntry" && item.hive !== null)
    ) {
      regCount += 1;
      deletedCount += 1;
    } else if (item.kind === "Service" || item.kind === "ScheduledTask") {
      deletedCount += 1;
    } else if (item.locked_by.length > 0 && options.schedule_reboot_for_locked) {
      scheduledOnReboot.push(item.path);
    } else if (options.move_to_recycle_bin) {
      recycledCount += 1;
      reclaimedBytes += item.size_bytes ?? 0;
    } else {
      deletedCount += 1;
      reclaimedBytes += item.size_bytes ?? 0;
    }
  }

  let backupDir: string | null = null;
  if (options.create_registry_backup && regCount > 0) {
    const stamp = new Date()
      .toISOString()
      .replace(/[-:]/g, "")
      .replace("T", "-")
      .slice(0, 15);
    const slug = app.display_name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-|-$/g, "")
      .slice(0, 32) || "app";
    const id = `${stamp}-${slug}`;
    backupDir = `C:\\Users\\Mafius\\AppData\\Roaming\\MafiusTweakingUtil\\uninstaller-backups\\${id}`;
    mockUninstallerBackups = [
      {
        id,
        app_name: app.display_name,
        timestamp_utc: new Date().toISOString(),
        backup_dir: backupDir,
        reg_file_path: `${backupDir}\\registry-backup.reg`,
        registry_entry_count: regCount,
      },
      ...mockUninstallerBackups,
    ];
  }

  moduleCache.installedApps = null;
  moduleCache.uninstallerBackups = null;

  return {
    backup_dir: backupDir,
    deleted_count: deletedCount,
    recycled_count: recycledCount,
    scheduled_on_reboot: scheduledOnReboot,
    failed: [],
    reclaimed_bytes: reclaimedBytes,
    blocked_paths: [],
  };
}

export async function listUninstallerBackups(
  forceRefresh = false
): Promise<UninstallerBackupSummary[]> {
  return dedupeCachedRequest(
    "list_uninstaller_backups",
    forceRefresh,
    () => moduleCache.uninstallerBackups,
    (val) => {
      moduleCache.uninstallerBackups = val;
    },
    async () => {
      if (isTauriRuntime()) {
        const { invoke } = await import("@tauri-apps/api/core");
        return invoke<UninstallerBackupSummary[]>("list_uninstaller_backups");
      }
      await new Promise((r) => setTimeout(r, 90));
      return mockUninstallerBackups.map((b) => ({ ...b }));
    }
  );
}

export async function restoreUninstallerRegistryBackup(
  backupId: string
): Promise<string> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<string>("restore_uninstaller_registry_backup", { backupId });
  }
  await new Promise((r) => setTimeout(r, 180));
  return `Restored registry backup '${backupId}' (preview).`;
}
