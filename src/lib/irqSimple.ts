import type { IrqDevice, IrqState, PeripheralKind } from "../types";

export function hasPeripheral(dev: IrqDevice, kind: PeripheralKind): boolean {
  return dev.attached_peripherals.some((p) => p.kind === kind);
}

export function interruptRoles(devices: IrqDevice[]) {
  const usb = devices.filter((d) => d.category === "usb_xhci");
  return {
    gpu: devices.filter((d) => d.category === "gpu"),
    mouse: usb.filter((d) => hasPeripheral(d, "mouse")),
    keyboard: usb.filter((d) => hasPeripheral(d, "keyboard")),
    nic: devices.filter((d) => d.category === "nic"),
  };
}

export type PinPlan =
  | { ok: false; reason: string }
  | { ok: true; pins: Map<string, number>; notes: string[] };

/**
 * Deterministic fallback mirroring Rust `fallback_primary_gaming_cores` when
 * `primary_gaming_cores` is absent/empty in legacy snapshots or browser mocks.
 */
export function fallbackPrimaryGamingCores(
  physicalCores: number,
  logicalThreads: number,
  topologyHint: string | undefined
): number[] {
  const logical = Math.min(logicalThreads, 64);
  if (logical <= 1 || physicalCores <= 0) return [];

  // Derive SMT from unclamped logicalThreads so >64-thread CPUs keep step=2 and skip CPU 1.
  const smt = logicalThreads > physicalCores;
  const step = smt ? 2 : 1;
  let usableCores = physicalCores;
  if (topologyHint === "likely_dual_ccd_x3d") {
    usableCores = Math.floor(physicalCores / 2);
  } else if (topologyHint === "hybrid_p_e" && smt) {
    usableCores = Math.max(0, logicalThreads - physicalCores);
  } else if (topologyHint === "hybrid_p_e") {
    // Without SMT or Win32 EfficiencyClass data we cannot distinguish P-cores from E-cores safely.
    return [];
  }
  if (usableCores <= 1) return [];

  const out: number[] = [];
  for (let i = 1; i < usableCores; i++) {
    const t = i * step;
    if (t > 0 && t < logical) out.push(t);
  }
  return out;
}

/**
 * Deterministically assigns gaming interrupts from the **END (tail)** of
 * `primary_gaming_cores` downward, matching Rust `plan_gaming_pins` identically:
 * - Mouse USB xHCI (or shared Mouse+KB xHCI): `cores[len - 1]`
 * - GPU: `cores[len - 2]` (or `cores[0]` when `len == 1`)
 * - Keyboard USB xHCI (only on a distinct `instance_id` from Mouse): `cores[len - 3]`
 *   (or `cores[0]` when `len <= 2`)
 */
export function planGamingPins(
  state: IrqState,
  topologyHint: string | undefined,
  profilePrimaryCores?: number[]
): PinPlan {
  const sourceCores =
    state.primary_gaming_cores && state.primary_gaming_cores.length > 0
      ? state.primary_gaming_cores
      : profilePrimaryCores && profilePrimaryCores.length > 0
      ? profilePrimaryCores
      : fallbackPrimaryGamingCores(
          state.physical_cores,
          state.logical_threads,
          topologyHint
        );

  const cores = Array.from(
    new Set(sourceCores.filter((c) => c > 0 && c < 64))
  ).sort((a, b) => a - b);

  if (cores.length === 0) {
    return {
      ok: false,
      reason:
        "No eligible non-zero primary gaming cores detected. Use Advanced to pin manually.",
    };
  }

  const len = cores.length;
  const mouseCpu = cores[len - 1];
  const gpuCpu = len >= 2 ? cores[len - 2] : cores[0];
  const kbCpu = len >= 3 ? cores[len - 3] : cores[0];

  const roles = interruptRoles(state.devices);
  const pins = new Map<string, number>();
  const notes: string[] = [];

  for (const d of roles.mouse) pins.set(d.instance_id, mouseCpu);
  for (const d of roles.gpu) pins.set(d.instance_id, gpuCpu);
  for (const d of roles.keyboard) {
    if (!pins.has(d.instance_id)) pins.set(d.instance_id, kbCpu);
  }

  if (roles.mouse.length === 0) notes.push("No USB mouse detected.");
  if (roles.keyboard.some((d) => hasPeripheral(d, "mouse"))) {
    notes.push(
      "Mouse and keyboard share a USB controller, so they share a thread. Another USB port may separate them."
    );
  }
  if (pins.size === 0) {
    return { ok: false, reason: "No GPU or input USB controller detected." };
  }
  return { ok: true, pins, notes };
}
