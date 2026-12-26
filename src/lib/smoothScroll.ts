/**
 * Unified high-refresh smooth mouse-wheel scrolling controller for
 * `.mafius-inner-scroll` containers inside WebView2.
 *
 * Uses frame-rate-independent exponential decay (`1 - Math.exp(-16 * dt)`)
 * so discrete mouse-wheel ticks feel equally crisp at 60 Hz, 144 Hz, 240 Hz,
 * and 360 Hz, while passing through zoom, horizontal scroll, precision
 * trackpads, reduced-motion preferences, and manual scrollbar/keyboard actions
 * natively without fighting or rubber-banding.
 */

interface ScrollAnimState {
  current: number;
  target: number;
  lastWritten: number;
}

const DECAY_RATE = 16;
const MAX_DT_SEC = 0.05;
const LINE_HEIGHT_PX = 36;
const PAGE_MULTIPLIER = 0.85;
const SNAP_EPSILON_PX = 0.5;
const EXTERNAL_DELTA_TOLERANCE_PX = 1.5;
const TRACKPAD_PIXEL_THRESHOLD = 40;

function prefersReducedMotion(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

function isPrecisionTrackpadWheel(e: WheelEvent): boolean {
  return (
    e.deltaMode === 0 &&
    (Math.abs(e.deltaY) < TRACKPAD_PIXEL_THRESHOLD ||
      !Number.isInteger(e.deltaY))
  );
}

function normalizeDeltaY(e: WheelEvent, el: HTMLElement): number {
  if (e.deltaMode === 1) {
    return e.deltaY * LINE_HEIGHT_PX;
  }
  if (e.deltaMode === 2) {
    return e.deltaY * el.clientHeight * PAGE_MULTIPLIER;
  }
  return e.deltaY;
}

function findScrollableContainer(
  startTarget: EventTarget | null,
  deltaY: number,
  active: Map<HTMLElement, ScrollAnimState>
): HTMLElement | null {
  let startEl: Element | null = null;
  if (startTarget instanceof Element) {
    startEl = startTarget;
  } else if (startTarget instanceof Node) {
    startEl = startTarget.parentElement;
  }

  let cur: Element | null = startEl
    ? startEl.closest(".mafius-inner-scroll")
    : null;

  while (cur) {
    if (cur instanceof HTMLElement) {
      const maxScroll = cur.scrollHeight - cur.clientHeight;
      if (maxScroll > SNAP_EPSILON_PX) {
        const style = window.getComputedStyle(cur);
        const overflowY = style.overflowY;
        if (overflowY === "auto" || overflowY === "scroll") {
          const existing = active.get(cur);
          const pos = existing ? existing.target : cur.scrollTop;
          const canScrollDown =
            deltaY > 0 &&
            (cur.scrollTop < maxScroll - SNAP_EPSILON_PX ||
              pos < maxScroll - SNAP_EPSILON_PX);
          const canScrollUp =
            deltaY < 0 &&
            (cur.scrollTop > SNAP_EPSILON_PX || pos > SNAP_EPSILON_PX);
          if (canScrollDown || canScrollUp) {
            return cur;
          }
        }
      }
    }
    cur = cur.parentElement
      ? cur.parentElement.closest(".mafius-inner-scroll")
      : null;
  }

  return null;
}

export function attachSmoothScroll(): () => void {
  const active = new Map<HTMLElement, ScrollAnimState>();
  let rafId: number | null = null;
  let lastTimestamp = 0;

  const cancelAll = () => {
    active.clear();
    if (rafId !== null) {
      window.cancelAnimationFrame(rafId);
      rafId = null;
    }
    lastTimestamp = 0;
  };

  const tick = (now: number) => {
    rafId = null;

    if (active.size === 0 || prefersReducedMotion()) {
      cancelAll();
      return;
    }

    const rawDt =
      lastTimestamp === 0 ? 1 / 60 : Math.max(0, (now - lastTimestamp) / 1000);
    const dt = Math.min(rawDt, MAX_DT_SEC);
    lastTimestamp = now;

    const factor = 1 - Math.exp(-DECAY_RATE * dt);

    for (const [el, state] of active) {
      if (!el.isConnected) {
        active.delete(el);
        continue;
      }

      // Immediately cancel if user dragged the scrollbar thumb or code reset scrollTop.
      if (Math.abs(el.scrollTop - state.lastWritten) > EXTERNAL_DELTA_TOLERANCE_PX) {
        active.delete(el);
        continue;
      }

      const maxScroll = Math.max(0, el.scrollHeight - el.clientHeight);
      state.target = Math.max(0, Math.min(maxScroll, state.target));

      const diff = state.target - state.current;
      if (Math.abs(diff) < SNAP_EPSILON_PX) {
        el.scrollTop = state.target;
        active.delete(el);
        continue;
      }

      state.current += diff * factor;
      el.scrollTop = state.current;
      state.lastWritten = el.scrollTop;
    }

    if (active.size > 0) {
      rafId = window.requestAnimationFrame(tick);
    } else {
      lastTimestamp = 0;
    }
  };

  const onWheel = (e: WheelEvent) => {
    if (
      e.defaultPrevented ||
      e.ctrlKey ||
      e.deltaY === 0 ||
      Math.abs(e.deltaX) > Math.abs(e.deltaY) ||
      isPrecisionTrackpadWheel(e) ||
      prefersReducedMotion()
    ) {
      return;
    }

    const container = findScrollableContainer(e.target, e.deltaY, active);
    if (!container) {
      return;
    }

    const deltaPx = normalizeDeltaY(e, container);
    if (deltaPx === 0) {
      return;
    }

    e.preventDefault();

    const maxScroll = Math.max(0, container.scrollHeight - container.clientHeight);
    let state = active.get(container);
    if (
      !state ||
      Math.abs(container.scrollTop - state.lastWritten) > EXTERNAL_DELTA_TOLERANCE_PX
    ) {
      state = {
        current: container.scrollTop,
        target: container.scrollTop,
        lastWritten: container.scrollTop,
      };
      active.set(container, state);
    }

    state.target = Math.max(0, Math.min(maxScroll, state.target + deltaPx));

    if (rafId === null) {
      lastTimestamp = 0;
      rafId = window.requestAnimationFrame(tick);
    }
  };

  const onInterrupt = () => {
    if (active.size > 0 || rafId !== null) {
      cancelAll();
    }
  };

  document.addEventListener("wheel", onWheel, { passive: false });
  document.addEventListener("pointerdown", onInterrupt, {
    capture: true,
    passive: true,
  });
  document.addEventListener("keydown", onInterrupt, {
    capture: true,
    passive: true,
  });
  window.addEventListener("blur", onInterrupt);

  return () => {
    cancelAll();
    document.removeEventListener("wheel", onWheel);
    document.removeEventListener("pointerdown", onInterrupt, { capture: true });
    document.removeEventListener("keydown", onInterrupt, { capture: true });
    window.removeEventListener("blur", onInterrupt);
  };
}
