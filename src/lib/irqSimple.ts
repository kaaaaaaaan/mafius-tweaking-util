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
 * Picks one thread on each of physical cores 1, 2 and 3 for the GPU, mouse xHCI and
 * keyboard xHCI. Core 0 (and its SMT sibling) stays free. Only GPU and USB xHCI
 * devices are ever returned.
 *
 * Relies on Windows numbering: SMT siblings are adjacent, the first CCD comes first,
 * and on SMT hybrid Intel CPUs the P-cores come first.
 */
export function planGamingPins(
  state: IrqState,
  topologyHint: string | undefined
): PinPlan {
  const logical = state.logical_threads;
  const physical = state.physical_cores;
  if (!topologyHint) {
    return { ok: false, reason: "Still detecting your CPU layout." };
  }
  if (logical > 64) {
    return {
      ok: false,
      reason: "CPUs with more than 64 threads need manual pinning in Advanced.",
    };
  }

  // With Hyper-Threading only on P-cores, P-core count = threads - cores.
  let usableCores = physical;
  if (topologyHint === "hybrid_p_e") usableCores = logical - physical;
  if (topologyHint === "likely_dual_ccd_x3d") usableCores = Math.floor(physical / 2);
  if (usableCores < 4) {
    return {
      ok: false,
      reason:
        "Can't safely identify four performance cores on this CPU. Use Advanced to pin manually.",
    };
  }

  const step = logical > physical ? 2 : 1;
  const roles = interruptRoles(state.devices);
  const pins = new Map<string, number>();
  const notes: string[] = [];

  for (const d of roles.gpu) pins.set(d.instance_id, step);
  for (const d of roles.mouse) pins.set(d.instance_id, 2 * step);
  for (const d of roles.keyboard) {
    if (!pins.has(d.instance_id)) pins.set(d.instance_id, 3 * step);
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
