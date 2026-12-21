import { Check } from "lucide-react";
import { Tooltip } from "./Tooltip";

export interface RecSegmentOption<T extends string | number | boolean> {
  value: T;
  label: string;
  recommended?: boolean;
  warning?: boolean;
  disabled?: boolean;
  tooltip?: string;
}

interface RecSegmentedControlProps<T extends string | number | boolean> {
  value: T;
  options: RecSegmentOption<T>[];
  onChange: (next: T) => void;
  ariaLabel: string;
  disabled?: boolean;
  fullWidth?: boolean;
}

/**
 * Clean, symmetric segmented toggle:
 * - Zero stars or "Rec" text inside button labels.
 * - Recommended option displays a subtle centered bottom bar ONLY when NOT selected.
 */
export function RecSegmentedControl<T extends string | number | boolean>({
  value,
  options,
  onChange,
  ariaLabel,
  disabled = false,
  fullWidth = false,
}: RecSegmentedControlProps<T>) {
  return (
    <div
      role="group"
      aria-label={ariaLabel}
      className={`${
        fullWidth ? "grid w-full gap-1" : "inline-flex shrink-0 items-center"
      } rounded-lg border border-white/[0.08] bg-[#07060d] p-0.5 ${
        disabled ? "opacity-55" : ""
      }`}
      style={
        fullWidth
          ? { gridTemplateColumns: `repeat(${options.length}, minmax(0, 1fr))` }
          : undefined
      }
    >
      {options.map((opt) => {
        const active = value === opt.value;
        const optDisabled = disabled || opt.disabled;
        const showRecCue = Boolean(opt.recommended && !active && !optDisabled);

        const btn = (
          <button
            key={String(opt.value)}
            type="button"
            disabled={optDisabled}
            aria-pressed={active}
            onClick={() => !optDisabled && onChange(opt.value)}
            className={`relative inline-flex ${
              fullWidth ? "w-full justify-center" : ""
            } items-center justify-center whitespace-nowrap rounded-md px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider transition-all duration-150 ${
              optDisabled ? "cursor-not-allowed" : "cursor-pointer"
            } ${
              active
                ? opt.warning
                  ? "border border-amber-400/70 bg-gradient-to-b from-amber-600/80 to-amber-700/80 text-white shadow-[0_0_12px_rgba(245,158,11,0.35)]"
                  : "border border-purple-400/70 bg-gradient-to-b from-purple-600/85 to-violet-700/85 text-white shadow-[0_0_12px_rgba(147,51,234,0.38)]"
                : "border border-transparent text-zinc-400 hover:bg-white/[0.04] hover:text-zinc-200 disabled:hover:bg-transparent disabled:hover:text-zinc-400"
            }`}
          >
            <span>{opt.label}</span>
            {showRecCue && (
              <span
                aria-hidden="true"
                className="pointer-events-none absolute bottom-[2px] left-1/2 h-[2px] w-6 -translate-x-1/2 rounded-full bg-purple-400/80 shadow-[0_0_6px_rgba(192,132,252,0.55)]"
              />
            )}
          </button>
        );

        return opt.tooltip ? (
          <Tooltip
            key={String(opt.value)}
            side="top"
            className={fullWidth ? "flex w-full" : undefined}
            content={opt.tooltip}
          >
            {btn}
          </Tooltip>
        ) : (
          btn
        );
      })}
    </div>
  );
}

interface StatusRecBadgeProps {
  /** Whether the live OS value currently matches the recommended setting. */
  isOptimal: boolean;
  /** Short live label shown when NOT optimal (e.g., "ON", "OFF", "20%", "LEGACY"). */
  liveLabel?: string;
  /** Short recommended label shown when NOT optimal (e.g., "OFF", "10%", "10 GB", "MSI ON"). */
  recLabel?: string;
  /** True when the live OS key was missing/unset. */
  notSet?: boolean;
  /** Optional tone override for non-optimal live badge (defaults to muted zinc). */
  warnWhenSuboptimal?: boolean;
}

/**
 * Clean, high-legibility card header status badge:
 * - Optimal match -> single emerald `OPTIMAL` pill with crisp check icon.
 * - Differs from recommended -> `LIVE: <val>` + violet `REC: <rec>` pill.
 */
export function StatusRecBadge({
  isOptimal,
  liveLabel,
  recLabel,
  notSet = false,
  warnWhenSuboptimal = false,
}: StatusRecBadgeProps) {
  if (isOptimal) {
    return (
      <span className="inline-flex shrink-0 items-center gap-1 rounded-md border border-emerald-500/40 bg-emerald-500/12 px-1.5 py-0.5 text-[11px] font-semibold leading-none tracking-wide text-emerald-300">
        <Check className="h-3 w-3 shrink-0 stroke-[2.5]" />
        <span>OPTIMAL</span>
      </span>
    );
  }

  return (
    <span className="inline-flex shrink-0 items-center gap-1">
      {liveLabel !== undefined && (
        <span
          className={`inline-flex shrink-0 items-center rounded-md border px-1.5 py-0.5 text-[11px] font-semibold leading-none tracking-wide tabular-nums ${
            notSet
              ? "border-white/[0.08] bg-white/[0.03] text-zinc-400"
              : warnWhenSuboptimal
              ? "border-amber-500/35 bg-amber-500/10 text-amber-300"
              : "border-white/[0.09] bg-zinc-900/90 text-zinc-300"
          }`}
        >
          {notSet ? "NOT SET" : `LIVE: ${liveLabel}`}
        </span>
      )}
      {recLabel && (
        <span className="inline-flex shrink-0 items-center rounded-md border border-purple-500/45 bg-purple-500/15 px-1.5 py-0.5 text-[11px] font-semibold leading-none tracking-wide text-purple-200 tabular-nums">
          REC: {recLabel}
        </span>
      )}
    </span>
  );
}
