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
 * - Recommended option displays a small corner dot ONLY when NOT selected.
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
        fullWidth ? "grid w-full gap-0.5" : "inline-flex shrink-0 items-center"
      } rounded-lg border border-line bg-black/40 p-0.5 shadow-[inset_0_1px_2px_rgba(0,0,0,0.5)] ${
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
            className={`relative inline-flex h-6 ${
              fullWidth ? "w-full justify-center" : ""
            } items-center justify-center whitespace-nowrap rounded-md border px-2.5 text-[10.5px] font-semibold uppercase tracking-wide transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-purple-500 ${
              optDisabled ? "cursor-not-allowed" : "cursor-pointer"
            } ${
              active
                ? opt.warning
                  ? "mafius-seg-warning"
                  : "mafius-seg-active"
                : "border-transparent text-zinc-400 hover:bg-white/[0.04] hover:text-zinc-200 disabled:hover:bg-transparent disabled:hover:text-zinc-400"
            }`}
          >
            <span>{opt.label}</span>
            {showRecCue && (
              <span
                aria-hidden="true"
                className="pointer-events-none absolute right-1 top-1 h-1 w-1 rounded-full bg-purple-400"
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

/** Compact icon-only emerald badge for a setting that already matches the recommendation. */
export function OptimalBadge() {
  return (
    <span
      role="img"
      aria-label="Optimal"
      className="inline-flex h-[18px] w-[18px] shrink-0 items-center justify-center rounded-full border border-emerald-400/40 bg-emerald-500/15 text-emerald-300 shadow-[0_0_8px_rgba(52,211,153,0.3)]"
    >
      <Check className="h-3 w-3" strokeWidth={2.5} />
    </span>
  );
}

/**
 * Clean, high-legibility card header status badge:
 * - Optimal match -> compact emerald check badge.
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
    return <OptimalBadge />;
  }

  return (
    <span className="inline-flex shrink-0 items-center gap-1">
      {liveLabel !== undefined && (
        <span
          className={`inline-flex h-[18px] shrink-0 items-center rounded-[5px] px-1.5 text-[10.5px] font-medium leading-none tabular-nums ${
            notSet
              ? "bg-white/[0.03] text-zinc-500"
              : warnWhenSuboptimal
              ? "bg-amber-400/10 text-amber-300"
              : "bg-white/[0.04] text-zinc-400"
          }`}
        >
          {notSet ? "NOT SET" : `LIVE: ${liveLabel}`}
        </span>
      )}
      {recLabel && (
        <span className="inline-flex h-[18px] shrink-0 items-center rounded-[5px] px-1.5 text-[10.5px] font-medium leading-none bg-purple-500/15 text-purple-200 tabular-nums">
          REC: {recLabel}
        </span>
      )}
    </span>
  );
}
