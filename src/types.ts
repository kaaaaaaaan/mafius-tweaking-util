export type RegHive = "HKLM" | "HKCU" | "HKCR" | "HKU";

export type RegValue =
  | { type: "dword"; value: number }
  | { type: "qword"; value: number }
  | { type: "string"; value: string }
  | { type: "binary"; value: number[] }
  | { type: "not_present" };

export type RevertOperation =
  | {
      kind: "registry_restore";
      hive: RegHive;
      path: string;
      name: string;
      previous: RegValue;
      created_keys?: string[];
    }
  | {
      kind: "power_cfg_set_ac";
      scheme_guid: string;
      subgroup_guid: string;
      setting_guid: string;
      previous_value: number | null;
    }
  | {
      kind: "power_cfg_active_scheme";
      previous_scheme_guid: string;
    }
  | {
      kind: "power_cfg_restore";
      scheme: string;
      subgroup: string;
      setting: string;
      previous_value: string | null;
    }
  | {
      kind: "service_start_mode_restore";
      name: string;
      previous_start_mode: string | null;
    }
  | {
      kind: "nic_param_restore";
      instance_id: string;
      param: string;
      previous_value: string | null;
    }
  | {
      kind: "scheduled_task_state";
      task_path: string;
      previous_enabled: boolean;
    }
  | {
      kind: "nv_drs_base_dword";
      setting_id: number;
      previous_value: number | null;
    }
  | {
      kind: "nv_drs_app_dword";
      exe_name: string;
      profile_name: string;
      setting_id: number;
      previous_value: number | null;
    }
  | {
      kind: "dns_config_restore";
      interface_index: number;
      interface_guid: string;
      adapter_name: string;
      previous_ipv4: string[];
      previous_ipv6: string[];
      previous_ipv4_dhcp: boolean;
      previous_ipv6_dhcp: boolean;
      previous_doh_template?: string | null;
    };

export interface SnapshotEntry {
  id: string;
  timestamp_utc: string;
  label: string;
  changes: RevertOperation[];
}

export interface RevertItemResult {
  target: string;
  status: string;
  expected: string;
  verified: string;
  ok: boolean;
  message: string | null;
}

export interface RevertReport {
  snapshot_id: string;
  snapshot_label: string;
  total: number;
  succeeded: number;
  failed: number;
  all_verified: boolean;
  results: RevertItemResult[];
}

export interface RestorePointResult {
  ok: boolean;
  description: string;
  message: string;
  throttled: boolean;
  system_protection_disabled: boolean;
}

export interface TweakDiffItem {
  tweak_label: string;
  hive: RegHive;
  path: string;
  value_name: string;
  target: string;
  current_display: string;
  proposed_display: string;
  requires_reboot: boolean;
}

export interface ApplyItemResult {
  tweak_label: string;
  target: string;
  status: string;
  expected: string;
  verified: string;
  ok: boolean;
  requires_reboot: boolean;
  message: string | null;
}

export interface PrioritySeparationDecoded {
  raw: number;
  masked_6bit: number;
  hex: string;
  binary_6bit: string;
  interval_bits: number;
  interval_label: string;
  quantum_bits: number;
  quantum_label: string;
  fg_separation_bits: number;
  fg_separation_label: string;
  preset_label: string;
}

export interface PrioritySeparationPreset {
  value: number;
  hex: string;
  title: string;
  summary: string;
  decoded: PrioritySeparationDecoded;
}

export interface GamingTweaksState {
  game_mode_raw: number | null;
  game_mode_enabled: boolean;

  dx_global_settings_raw: string | null;
  windowed_opt_raw_flag: string | null;
  windowed_opt_enabled: boolean;

  game_dvr_enabled_raw: number | null;
  app_capture_enabled_raw: number | null;
  allow_game_dvr_raw: number | null;
  game_dvr_off: boolean;

  network_throttling_raw: number | null;
  network_throttling_disabled: boolean;

  system_responsiveness_raw: number | null;
  system_responsiveness: number;

  win32_priority_separation_raw: number | null;
  win32_priority_separation: number;
  win32_priority_decoded: PrioritySeparationDecoded;

  hags_raw: number | null;
  hags_enabled: boolean;

  mouse_speed_raw: string | null;
  mouse_threshold1_raw: string | null;
  mouse_threshold2_raw: string | null;
  mouse_accel_off: boolean;

  sticky_keys_flags_raw: string | null;
  sticky_keys_hotkey_off: boolean;

  overlay_min_fps_raw: number | null;
  dwm_overlay_fix_enabled: boolean;

  presets: PrioritySeparationPreset[];
}

export interface GamingTweaksDesired {
  game_mode_enabled: boolean;
  windowed_opt_enabled: boolean;
  game_dvr_off: boolean;
  network_throttling_disabled: boolean;
  system_responsiveness: number;
  win32_priority_separation: number;
  hags_enabled: boolean;
  mouse_accel_off?: boolean | null;
  sticky_keys_hotkey_off?: boolean | null;
  dwm_overlay_fix_enabled?: boolean | null;
}

export interface ApplyGamingTweaksResult {
  snapshot_id: string | null;
  snapshot_label: string;
  results: ApplyItemResult[];
  all_verified: boolean;
  updated_state: GamingTweaksState;
  reboot_required: boolean;
}

export interface CpuInfo {
  name: string;
  physical_cores: number;
  logical_threads: number;
  topology_hint: string;
  topology_label: string;
  primary_gaming_cores?: number[];
}

export interface GpuInfo {
  name: string;
  driver_version: string;
  driver_short_version?: string | null;
  driver_date: string | null;
  pnp_device_id: string | null;
  pcie_current_speed?: number | null;
  pcie_max_speed?: number | null;
  pcie_current_width?: number | null;
  pcie_max_width?: number | null;
  pcie_width_warning?: boolean;
}

export interface MemoryInfo {
  total_gb: number;
  speed_mts: number | null;
  memory_type: string | null;
  stick_count: number;
  stick_size_gb: number | null;
  part_number: string | null;
  form_factor?: string | null;
  is_mobile_platform?: boolean;
  xmp_warning?: boolean;
}

export interface MotherboardInfo {
  manufacturer: string | null;
  product: string | null;
  bios_version: string | null;
  bios_date: string | null;
}

export interface DisplayInfo {
  name: string;
  width: number;
  height: number;
  refresh_hz: number;
  primary: boolean;
  max_refresh_hz?: number | null;
  refresh_trap?: boolean;
}

export interface TimerResolutionInfo {
  coarsest_100ns: number;
  finest_100ns: number;
  current_100ns: number;
  coarsest_ms: number;
  finest_ms: number;
  current_ms: number;
}

export interface QuickStatusSnapshot {
  power_plan_name: string;
  game_mode_enabled: boolean;
  game_dvr_off: boolean;
  hags_enabled: boolean;
  windowed_opt_enabled: boolean;
  priority_separation_hex: string;
  memory_integrity_on: boolean;
  gpu_irq_cpus: number[];
  mouse_device_name: string | null;
  mouse_controller_bus: string | null;
  mouse_irq_cpus: number[];
  keyboard_device_name: string | null;
  keyboard_controller_bus?: string | null;
  keyboard_irq_cpus?: number[];
  msi_total_count?: number;
  msi_enabled_count?: number;
  msi_needed_count?: number;
  msi_undeclared_count?: number;
  active_dns_label?: string | null;
  active_dns_servers?: string[];
  active_dns_doh?: boolean;
  active_dns_dhcp?: boolean;
  core0_free: boolean;
}

export interface NicInfo {
  name: string;
  pnp_device_id: string;
  interface_description: string | null;
  status: string | null;
  link_speed: string | null;
  driver_version?: string | null;
  interface_guid?: string | null;
}

export interface AntiCheatInfo {
  id: string;
  name: string;
  service_name: string;
  running: boolean;
  start_type: string | null;
  note: string;
}

export interface VbsHvciStatus {
  vbs_enabled_reg: boolean | null;
  hvci_enabled_reg: boolean | null;
  vbs_running_cim: boolean | null;
  hvci_running_cim: boolean | null;
  status_label: string;
  source: string;
}

export interface WindowsInfo {
  product_name: string;
  display_version: string;
  build_number: number;
  ubr: number | null;
  edition: string;
}

export interface SystemProfile {
  scan_timestamp_utc: string;
  is_admin: boolean;
  cpu: CpuInfo;
  gpus: GpuInfo[];
  memory: MemoryInfo;
  motherboard: MotherboardInfo;
  displays: DisplayInfo[];
  active_nics: NicInfo[];
  windows: WindowsInfo;
  anti_cheats: AntiCheatInfo[];
  vbs_hvci: VbsHvciStatus;
  timer_resolution?: TimerResolutionInfo | null;
  quick_status: QuickStatusSnapshot;
  scan_notes: string[];
}

export interface UsbPowerDevice {
  device_name: string;
  instance_id: string;
  reg_params_path: string;
  enhanced_pm_enabled: boolean | null;
  raw_value: number | null;
  service: string;
}

export interface PowerTweaksState {
  active_scheme_guid: string;
  active_scheme_name: string;
  mafius_plan_exists: boolean;
  mafius_plan_guid: string | null;
  is_using_mafius_plan: boolean;
  mafius_plan_is_legacy: boolean;
  mafius_plan_duplicates: number;

  min_processor_state: number;
  min_processor_state_raw: number | null;
  epp: number;
  epp_raw: number | null;
  core_parking_min_cores: number;
  core_parking_raw: number | null;
  idle_disable: number;
  idle_disable_raw: number | null;

  pcie_aspm: number;
  pcie_aspm_raw: number | null;
  usb_selective_suspend: number;
  usb_selective_suspend_raw: number | null;

  usb_devices: UsbPowerDevice[];
  usb_enhanced_pm_disabled_count: number;
  usb_enhanced_pm_all_off: boolean;

  topology_hint: string;
  core_parking_locked: boolean;
  core_parking_lock_reason: string | null;
}

export interface PowerTweaksDesired {
  ensure_mafius_plan: boolean;
  min_processor_state: number;
  epp: number;
  core_parking_min_cores: number;
  idle_disable: number;
  pcie_aspm: number;
  usb_selective_suspend: number;
  usb_enhanced_pm_off?: boolean | null;
}

export interface ApplyPowerTweaksResult {
  snapshot_id: string | null;
  snapshot_label: string;
  results: ApplyItemResult[];
  all_verified: boolean;
  updated_state: PowerTweaksState;
  reboot_required: boolean;
}

export type IrqCategory = "gpu" | "usb_xhci" | "nic" | "audio";

export type IrqAffinityMode = "default" | "specified";

export type PeripheralKind = "mouse" | "keyboard" | "audio" | "usb";

export interface AttachedUsbDevice {
  kind: PeripheralKind;
  name: string;
  vid_pid: string | null;
  mi_index?: number;
}

export interface IrqDevice {
  instance_id: string;
  hardware_id: string;
  instance_subkey: string;
  reg_base_path: string;
  display_name: string;
  category: IrqCategory;
  service: string;
  class_name: string;
  class_guid: string;
  msi_supported_raw: number | null;
  msi_enabled: boolean;
  /** Hardware MSI/MSI-X capability; absent in data that predates the field. */
  msi_supported?: boolean;
  device_policy_raw: number | null;
  affinity_mode: IrqAffinityMode;
  affinity_raw_bytes: number[] | null;
  affinity_mask: number | null;
  affinity_cpus: number[];
  attached_peripherals: AttachedUsbDevice[];
  controller_bus_type: string | null;
  pci_location: string | null;
  vid_pid: string | null;
}

export interface IrqState {
  logical_threads: number;
  physical_cores: number;
  smt_enabled: boolean;
  primary_gaming_cores?: number[];
  devices: IrqDevice[];
}

export interface IrqDeviceEdit {
  instance_id: string;
  msi_enabled: boolean;
  affinity_mode: IrqAffinityMode;
  affinity_cpus: number[];
}

export interface ApplyIrqTweaksResult {
  snapshot_id: string | null;
  snapshot_label: string;
  results: ApplyItemResult[];
  all_verified: boolean;
  updated_state: IrqState;
  reboot_required: boolean;
}

export type NicParamCategory =
  | "eee"
  | "power_saving"
  | "interrupt_moderation"
  | "flow_control"
  | "rss"
  | "rss_queues"
  | "buffers";

export interface NicParamOption {
  value: string;
  label: string;
}

export interface NicParamInfo {
  key: string;
  display_name: string;
  description: string;
  category: NicParamCategory;
  current_value: string;
  default_value: string | null;
  from_default: boolean;
  recommended_value: string | null;
  param_type: string;
  options: NicParamOption[];
  min: number | null;
  max: number | null;
  step: number | null;
  requires_nic_restart: boolean;
}

export interface PhysicalNicInfo {
  class_subkey: string;
  reg_path: string;
  name: string;
  driver_version: string;
  net_cfg_instance_id: string | null;
  component_id: string;
  link_up?: boolean | null;
  params: NicParamInfo[];
}

export interface NicParamEdit {
  class_subkey: string;
  param_key: string;
  value: string;
}

export interface ServiceInfo {
  name: string;
  display_name: string;
  description: string;
  reg_path: string;
  installed: boolean;
  start_mode_raw: number | null;
  enabled: boolean;
  recommended_disabled: boolean;
  optional: boolean;
  default_enabled_start: number;
}

export interface ScheduledTaskInfo {
  task_path: string;
  display_name: string;
  description: string;
  installed: boolean;
  enabled: boolean;
  recommended_disabled: boolean;
}

export interface ServiceEdit {
  name: string;
  enabled: boolean;
}

export interface TaskEdit {
  task_path: string;
  enabled: boolean;
}

export type StartupScope = "hkcu_run" | "hklm_run" | "hklm_run32";

export type StartupTag = "protected" | "bloat" | "peripheral_suite" | "normal";

export interface StartupEntry {
  id: string;
  name: string;
  command: string;
  scope: StartupScope;
  hive: RegHive;
  run_path: string;
  approval_path: string;
  enabled: boolean;
  approved_raw: number[] | null;
  protected: boolean;
  tag: StartupTag;
  tag_label: string | null;
  tag_reason: string | null;
}

export interface StartupEdit {
  scope: StartupScope;
  name: string;
  enabled: boolean;
}

export interface NetworkServicesState {
  nics: PhysicalNicInfo[];
  services: ServiceInfo[];
  tasks: ScheduledTaskInfo[];
  protected_services: string[];
  startup_entries: StartupEntry[];
}

export interface NetworkServicesDesired {
  nic_edits: NicParamEdit[];
  service_edits: ServiceEdit[];
  task_edits: TaskEdit[];
  startup_edits?: StartupEdit[];
}

export interface NetworkServicesPreview {
  diffs: TweakDiffItem[];
  has_nic_changes: boolean;
  modified_nic_count: number;
}

export interface ApplyNetworkServicesResult {
  snapshot_id: string | null;
  snapshot_label: string;
  results: ApplyItemResult[];
  all_verified: boolean;
  nic_restarted: boolean;
  nic_restart_message: string | null;
  modified_nic_guids: string[];
  updated_state: NetworkServicesState;
}

export interface GamePowerOverride {
  exe_name: string;
  profile_name: string;
  is_preset: boolean;
  current_max_perf: boolean;
  raw_value: number | null;
}

export interface NvTelemetryTaskInfo {
  task_path: string;
  display_name: string;
  installed: boolean;
  enabled: boolean;
}

export interface NvComponentEntry {
  id: string;
  name: string;
  category: "Driver" | "Service" | "Task" | "Package" | string;
  essential: boolean;
  locked: boolean;
  installed: boolean;
  enabled: boolean | null;
  target: string;
  detail: string;
}

export type GpuVendor = "nvidia" | "amd" | "intel" | "unknown";

export interface AmdGpuState {
  adapter_path: string;
  adapter_name: string;
  /** EnableUlps exists as a DWORD on this adapter (controls are hidden otherwise). */
  ulps_present: boolean;
  ulps_raw: number | null;
  ulps_enabled: boolean | null;
  /** The adapter has a UMD subkey. */
  umd_present: boolean;
  shader_cache_present: boolean;
  /** 0 = Off (30 00), 1 = AMD Optimized (31 00), 2 = Always On (32 00). */
  shader_cache_mode: number | null;
  shader_cache_hex: string | null;
}

export interface GpuSecurityState {
  gpu_vendor: GpuVendor;
  amd: AmdGpuState | null;
  nvapi_available: boolean;
  gpu_name: string | null;
  global_power_mode: number;
  global_power_mode_raw: number | null;
  shader_cache_enabled_raw: number | null;
  shader_cache_size: number;
  shader_cache_size_raw: number | null;
  game_overrides: GamePowerOverride[];
  nv_telemetry_service_installed: boolean;
  nv_telemetry_service_start_raw: number | null;
  nv_telemetry_service_enabled: boolean;
  nv_telemetry_tasks: NvTelemetryTaskInfo[];
  nv_telemetry_any_installed: boolean;
  nv_telemetry_all_disabled: boolean;
  nv_components?: NvComponentEntry[];
  vbs_enabled_reg: boolean | null;
  hvci_enabled_reg: boolean | null;
  vbs_running_cim: boolean | null;
  hvci_running_cim: boolean | null;
  vbs_hvci_enabled: boolean;
  vbs_hvci_status_label: string;
  vanguard_detected: boolean;
  vanguard_service_name: string | null;
  anti_cheat_names: string[];
  wu_exclude_drivers_raw: number | null;
  wu_exclude_drivers_enabled: boolean;
  windows_edition_name: string | null;
  windows_is_home: boolean;
}

export interface GamePowerEdit {
  exe_name: string;
  profile_name: string;
  enabled: boolean;
}

export interface GpuSecurityDesired {
  global_power_mode: number | null;
  shader_cache_size: number | null;
  game_overrides: GamePowerEdit[];
  nv_telemetry_disabled: boolean | null;
  vbs_hvci_enabled: boolean | null;
  amd_ulps_enabled: boolean | null;
  amd_shader_cache_mode: number | null;
  wu_exclude_drivers_enabled: boolean | null;
}

export interface ApplyGpuSecurityResult {
  snapshot_id: string | null;
  snapshot_label: string;
  results: ApplyItemResult[];
  all_verified: boolean;
  reboot_required: boolean;
  updated_state: GpuSecurityState;
}

export interface DnsPresetInfo {
  id: string;
  name: string;
  short_label: string;
  ipv4: string[];
  ipv6: string[];
  doh_template: string | null;
  description: string;
}

export interface AdapterDnsConfig {
  interface_index: number;
  interface_guid: string;
  adapter_name: string;
  ipv4_servers: string[];
  ipv6_servers: string[];
  ipv4_dhcp: boolean;
  ipv6_dhcp: boolean;
  doh_enabled: boolean;
  link_up?: boolean | null;
  active_preset_id: string | null;
}

export interface DnsState {
  adapters: AdapterDnsConfig[];
  presets: DnsPresetInfo[];
  doh_supported: boolean;
}

export interface DnsBenchmarkItem {
  id: string;
  name: string;
  server_ip: string;
  median_ms: number | null;
  min_ms: number | null;
  probes_ok: number;
  probes_sent: number;
  is_current_dns: boolean;
}

export interface DnsBenchmarkResult {
  domain: string;
  results: DnsBenchmarkItem[];
  fastest_id: string | null;
}

export interface ApplyDnsResult {
  snapshot_id: string | null;
  snapshot_label: string;
  results: ApplyItemResult[];
  all_verified: boolean;
  doh_warning: string | null;
  updated_state: DnsState;
}

export interface FlushDnsResult {
  ok: boolean;
  message: string;
}

export interface DiagnosticExportResult {
  file_path: string;
  file_name: string;
  byte_len: number;
  summary: string;
}

export type HealthStatus =
  | "ok"
  | "aging"
  | "outdated"
  | "warning"
  | "info"
  | "not_applicable"
  | "unknown";

export type CpuVendor = "amd" | "intel" | "unknown";

export interface GpuDriverAudit {
  detected: boolean;
  vendor: GpuVendor;
  adapter_name: string;
  driver_version_raw: string;
  driver_version: string;
  driver_date: string | null;
  driver_date_raw: string | null;
  age_days: number | null;
  status: HealthStatus;
  note: string;
  official_url: string | null;
  official_label: string | null;
}

export interface X3dGuard {
  is_x3d: boolean;
  dual_ccd: boolean;
  service_required: boolean;
  service_installed: boolean;
  service_running: boolean;
  status: HealthStatus;
  label: string;
  note: string;
}

export interface ChipsetAudit {
  cpu_vendor: CpuVendor;
  cpu_name: string;
  driver_label: string;
  driver_version: string | null;
  driver_date: string | null;
  age_days: number | null;
  installed: boolean;
  status: HealthStatus;
  note: string;
  official_url: string | null;
  official_label: string | null;
  x3d: X3dGuard;
}

export interface MicrocodeInfo {
  present: boolean;
  revision: number | null;
  revision_hex: string | null;
  previous_revision: number | null;
  previous_revision_hex: string | null;
  changed_since_previous: boolean;
}

export interface SupportLink {
  label: string;
  url: string;
  is_fallback: boolean;
}

export interface BiosAudit {
  manufacturer: string | null;
  product: string | null;
  bios_version: string | null;
  bios_date_raw: string | null;
  bios_date: string | null;
  age_days: number | null;
  status: HealthStatus;
  note: string;
  microcode: MicrocodeInfo;
  support: SupportLink | null;
}

export interface DriverRow {
  id: string;
  name: string;
  provider: string | null;
  version: string | null;
  date: string | null;
  age_days: number | null;
  status: HealthStatus;
  note: string;
}

export interface PeripheralBrandInfo {
  id: string;
  brand: string;
  tool: string;
  tool_kind: string;
  url: string;
  note: string;
}

export interface PeripheralRow {
  kind: PeripheralKind;
  name: string;
  vid_pid: string | null;
  bcd_device_raw: number | null;
  bcd_display: string | null;
  bcd_meaningful: boolean;
  bcd_note: string;
  brand: PeripheralBrandInfo | null;
}

export interface DriverStorePackage {
  dir_name: string;
  vendor: string;
  size_mb: number;
}

export interface DriverStoreBloat {
  scanned: boolean;
  package_count: number;
  total_bytes: number;
  total_mb: number;
  packages: DriverStorePackage[];
  exceeds_threshold: boolean;
  status: HealthStatus;
  note: string;
}

export interface DriversFirmwareState {
  scanned_at_utc: string;
  gpu: GpuDriverAudit;
  chipset: ChipsetAudit;
  bios: BiosAudit;
  network: DriverRow[];
  audio: DriverRow[];
  peripherals: PeripheralRow[];
  driver_store: DriverStoreBloat;
  attention_count: number;
}

export interface ShaderCacheDirInfo {
  label: string;
  rel_path: string;
  exists: boolean;
  file_count: number;
  total_bytes: number;
}

export interface ShaderCacheScan {
  local_app_data_found: boolean;
  dirs: ShaderCacheDirInfo[];
  total_files: number;
  total_bytes: number;
  total_mb: number;
}

export interface ShaderCacheCleanResult {
  deleted_files: number;
  skipped_files: number;
  freed_bytes: number;
  freed_mb: number;
  dirs: ShaderCacheDirInfo[];
  message: string;
}

export type NavTab =
  | "overview"
  | "gaming"
  | "power"
  | "irq"
  | "network"
  | "gpu"
  | "drivers"
  | "bios"
  | "repair"
  | "uninstaller"
  | "snapshots";

export interface PendingRebootAudit {
  reboot_pending: boolean;
  cbs_reboot_pending: boolean;
  cbs_packages_pending: boolean;
  wu_reboot_required: boolean;
  computer_rename_pending: boolean;
  pending_file_rename_count: number;
  markers: string[];
}

export interface SystemProtectionAudit {
  enabled: boolean;
  disabled_by_policy: boolean;
  rp_session_interval_raw: number | null;
  disable_sr_policy_raw: number | null;
  detail: string;
}

export interface BcdFlagState {
  name: string;
  raw_value: string;
  enabled: boolean | null;
  impact: string;
}

export interface BcdTimerAudit {
  read_ok: boolean;
  source: string;
  status: "stock" | "info" | "action" | string;
  headline: string;
  detail: string;
  useplatformclock: boolean | null;
  useplatformtick: boolean | null;
  disabledynamictick: boolean | null;
  tscsyncpolicy: string | null;
  flags: BcdFlagState[];
  removable_flags: string[];
}

export type CleanupTargetId = "wu_cache" | "temp_files" | "winsxs";

export interface CleanupTargetInfo {
  id: CleanupTargetId | string;
  label: string;
  description: string;
  total_bytes: number | null;
  file_count: number | null;
  scan_truncated?: boolean;
  can_clean: boolean;
  requires_confirm: boolean;
  confirm_note: string | null;
}

export interface RepairCleanupState {
  pending_reboot: PendingRebootAudit;
  system_protection: SystemProtectionAudit;
  bcd_timers: BcdTimerAudit;
  cleanup_targets: CleanupTargetInfo[];
  operation_running: boolean;
}

export interface RepairLogEvent {
  timestamp_utc: string;
  source: string;
  level: "info" | "ok" | "warn" | "error" | string;
  line: string;
}

export interface RepairActionResult {
  action: string;
  ok: boolean;
  exit_code: number | null;
  reboot_required: boolean;
  reclaimed_bytes: number;
  deleted_files: number;
  skipped_files: number;
  summary: string;
  log_lines: string[];
}

export type BiosCategory = "Performance" | "OnboardHardware" | "Security" | "Manual";
export type BiosVerdict = "Enable" | "Disable" | "DisableIfUnused" | "KeepOn" | "Optional";
export type BiosHealthStatus = "Optimal" | "Attention" | "Info" | "Manual";
export interface BiosSettingItem {
  id: string;
  name: string;
  category: BiosCategory;
  verdict: BiosVerdict;
  verdict_label: string;
  status: BiosHealthStatus;
  live_value: string;
  what_it_does: string;
  when_needed: string;
  bios_path: string;
  bios_search_hint?: string | null;
  is_live_verified: boolean;
}

export interface LiveTelemetrySample {
  cpu_usage_pct: number;
  gpu_usage_pct: number | null;
  gpu_temp_c: number | null;
  ram_used_gb: number;
  ram_total_gb: number;
  ram_usage_pct: number;
  gpu_source: "nvml" | "pdh" | "unavailable" | string;
}

export interface BiosAuditReport {
  motherboard_vendor:
    | "ASUS"
    | "MSI"
    | "Gigabyte"
    | "ASRock"
    | "NZXT"
    | "Biostar"
    | "EVGA"
    | "OEM"
    | "Generic";
  motherboard_model: string;
  bios_version: string;
  bios_search_hint?: string | null;
  cpu_vendor: "AMD" | "Intel" | "Other";
  is_uefi: boolean;
  is_laptop: boolean;
  bitlocker_active_on_os: boolean | null;
  live_items: BiosSettingItem[];
  manual_items: BiosSettingItem[];
}

export type AppSource = "Win32Machine" | "Win32User" | "Steam" | "WindowsApp";

export interface InstalledApp {
  id: string;
  display_name: string;
  publisher: string | null;
  display_version: string | null;
  install_date: string | null;
  estimated_size_kb: number | null;
  install_location: string | null;
  uninstall_string: string | null;
  quiet_uninstall_string: string | null;
  display_icon: string | null;
  source: AppSource;
  registry_hive: RegHive | null;
  registry_key_path: string | null;
  msi_product_code: string | null;
  steam_app_id: number | null;
  appx_package_full_name: string | null;
  risk_warning: string | null;
}

export type ScanDepth = "Safe" | "Moderate" | "Advanced";

export type LeftoverKind =
  | "File"
  | "Directory"
  | "RegistryKey"
  | "RegistryValue"
  | "Shortcut"
  | "Service"
  | "ScheduledTask"
  | "StartupEntry";

export type Confidence = "High" | "Medium" | "Low";

export interface LeftoverItem {
  id: string;
  kind: LeftoverKind;
  hive: RegHive | null;
  path: string;
  value_name: string | null;
  size_bytes: number | null;
  file_count: number | null;
  confidence: Confidence;
  reason: string;
  default_selected: boolean;
  locked_by: string[];
  risk_note: string | null;
}

export interface LeftoverScanResult {
  app_id: string;
  app_name: string;
  depth: ScanDepth;
  scan_duration_ms: number;
  items: LeftoverItem[];
  total_size_bytes: number;
  blocked_count: number;
  scan_truncated: boolean;
}

export interface CleanupOptions {
  move_to_recycle_bin: boolean;
  schedule_reboot_for_locked: boolean;
  create_registry_backup: boolean;
}

export interface CleanupFailure {
  path: string;
  error: string;
}

export interface CleanupReport {
  backup_dir: string | null;
  deleted_count: number;
  recycled_count: number;
  scheduled_on_reboot: string[];
  failed: CleanupFailure[];
  reclaimed_bytes: number;
  blocked_paths: string[];
}

export interface UninstallerBackupSummary {
  id: string;
  app_name: string;
  timestamp_utc: string;
  backup_dir: string;
  reg_file_path: string | null;
  registry_entry_count: number;
}

export interface UninstallLaunchResult {
  restore_point_message: string | null;
  mode: string;
  launched: boolean;
  waited_for_exit: boolean;
  exit_code: number | null;
  message: string;
}
