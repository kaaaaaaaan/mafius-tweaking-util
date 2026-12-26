import { Check } from "lucide-react";
import { useEffect, type ComponentPropsWithoutRef, type ReactNode } from "react";
import { Tooltip } from "./Tooltip";

/** Closes a custom overlay modal when Escape is pressed while idle (`!disabled`). */
export function useModalDismiss(open: boolean, disabled: boolean, onClose: () => void) {
  useEffect(() => {
    if (!open || disabled) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, disabled, onClose]);
}

const tones = {
  ok: "bg-emerald-500/[0.08] border-emerald-500/20 text-emerald-300/95",
  warn: "bg-amber-500/[0.10] border-amber-500/28 text-amber-300",
  accent: "bg-violet-500/[0.12] border-violet-400/30 text-violet-300",
  neutral: "bg-white/[0.04] border-white/[0.10] text-zinc-300",
  danger: "bg-rose-500/[0.10] border-rose-500/25 text-rose-300",
};

export function formatStatus(status: string) {
  return status.replaceAll("_", " ").replace(/\b[a-z]/g, c => c.toUpperCase());
}

export function Badge({ tone, children }: { tone: keyof typeof tones; children: ReactNode }) {
  return (
    <span className={`h-[22px] inline-flex items-center gap-1 px-2 rounded-md border font-sans font-medium text-[11px] tracking-[0.01em] leading-none whitespace-nowrap ${tones[tone]}`}>
      {children}
    </span>
  );
}

export function StatusCheck({ tooltip, className = "" }: { tooltip?: string; className?: string }) {
  const description = tooltip ?? "Matches recommended value";
  return (
    <Tooltip content={description} className="shrink-0">
      <span role="img" aria-label={description} className={`inline-flex items-center justify-center ${className}`}>
        <Check aria-hidden="true" className="w-[15px] h-[15px] text-emerald-400/90 shrink-0" strokeWidth={2.35} />
      </span>
    </Tooltip>
  );
}

type CardProps =
  | ({ as?: "div" | "section" | "article" } & ComponentPropsWithoutRef<"div">)
  | ({ as: "button" } & ComponentPropsWithoutRef<"button">);

export function Card({ className = "", ...props }: CardProps) {
  const classes = `mafius-card ${className}`;
  if (props.as === "button") {
    const { as: Tag, ...rest } = props;
    return <Tag className={classes} {...rest} />;
  }
  const { as: Tag = "div", ...rest } = props;
  return <Tag className={classes} {...rest} />;
}

const variants = {
  primary: "bg-violet-600 enabled:hover:bg-violet-500 text-white border-transparent shadow-hairline",
  secondary: "bg-[#16171f] enabled:hover:bg-[#1d1f29] border-white/[0.10] text-zinc-100 shadow-hairline aria-pressed:border-violet-400/30 aria-pressed:bg-violet-500/10 aria-pressed:text-violet-300",
  ghost: "border-transparent text-zinc-400 enabled:hover:bg-white/[0.06] enabled:hover:text-white",
};

export function Button({ variant = "secondary", className = "", ...props }:
  ComponentPropsWithoutRef<"button"> & { variant?: keyof typeof variants }) {
  return <button type="button" className={`mafius-btn ${variants[variant]} ${className}`} {...props} />;
}

interface SwitchProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  ariaLabel: string;
  disabled?: boolean;
  tooltip?: string;
}

export function ToggleSwitch({ checked, onChange, ariaLabel, disabled, tooltip }: SwitchProps) {
  const control = (
    <button type="button" role="switch" aria-checked={checked} aria-label={ariaLabel}
      disabled={disabled} onClick={() => onChange(!checked)}
      className={`inline-flex w-[38px] h-[21px] shrink-0 cursor-pointer items-center rounded-full border p-[2px] transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-violet-400 disabled:cursor-not-allowed disabled:opacity-50 ${checked
        ? "bg-violet-500/90 border-violet-400/40 shadow-[inset_0_1px_4px_rgba(255,255,255,0.22)]"
        : "bg-white/[0.08] border-white/[0.10]"}`}>
      <span className={`size-[15px] rounded-full shadow-sm transition-transform duration-150 ease-[cubic-bezier(0.22,1,0.36,1)] ${checked ? "translate-x-[17px] bg-white" : "bg-zinc-400"}`} />
    </button>
  );
  return tooltip ? <Tooltip content={tooltip}>{control}</Tooltip> : control;
}

interface Option<T> {
  value: T;
  label: ReactNode;
  recommended?: boolean;
  disabled?: boolean;
  tooltip?: string;
}

interface ChoiceProps<T> {
  value: T;
  options: Option<T>[];
  onChange: (next: T) => void;
  ariaLabel: string;
  disabled?: boolean;
  fullWidth?: boolean;
}

// Driver options can encode the same ON/OFF pair with different registry values.
export function SettingControl<T extends string | number | boolean>(props: ChoiceProps<T>) {
  const { value, options, onChange, ariaLabel, disabled } = props;
  const on = options.find(o => typeof o.label === "string" && /^(on|enabled)$/i.test(o.label));
  const off = options.find(o => typeof o.label === "string" && /^(off|disabled)$/i.test(o.label));
  if (options.length === 2 && on && off && (value === on.value || value === off.value)) {
    const next = value === on.value ? off : on;
    return <ToggleSwitch checked={value === on.value} ariaLabel={ariaLabel}
      disabled={disabled || next.disabled} tooltip={next.tooltip}
      onChange={checked => onChange(checked ? on.value : off.value)} />;
  }
  return <SegmentedControl {...props} />;
}

export function SegmentedControl<T extends string | number | boolean>({
  value, options, onChange, ariaLabel, disabled, fullWidth,
}: ChoiceProps<T>) {
  return (
    <div role="group" aria-label={ariaLabel}
      className={`inline-flex max-w-full shrink-0 flex-wrap items-center gap-0.5 bg-[#08080b] border border-white/[0.07] p-[3px] rounded-lg ${fullWidth ? "w-full" : "self-start"}`}>
      {options.map(opt => {
        const active = value === opt.value;
        const key = String(opt.value);
        const button = (
          <button key={key} type="button" aria-pressed={active} disabled={disabled || opt.disabled}
            onClick={() => onChange(opt.value)}
            className={`relative inline-flex h-6 cursor-pointer items-center justify-center gap-1 whitespace-nowrap rounded-md border px-2 font-sans font-medium text-[11.5px] tracking-[-0.005em] transition-colors focus-visible:outline-violet-400 disabled:cursor-not-allowed disabled:opacity-50 ${fullWidth ? "flex-auto" : ""} ${active
              ? "bg-[#1d1e26] text-white border-white/[0.12] shadow-sm"
              : "border-transparent text-zinc-400 hover:bg-white/[0.04] hover:text-zinc-200"}`}>
            {opt.label}
            {opt.recommended && !active && <span aria-hidden className="absolute right-1 top-1 size-1 rounded-full bg-violet-400" />}
          </button>
        );
        return opt.tooltip ? <Tooltip key={key} className={fullWidth ? "flex-auto" : undefined} content={opt.tooltip}>{button}</Tooltip> : button;
      })}
    </div>
  );
}

export function formatBusPillLabel(busType: string | null) {
  if (busType === "CPU DIRECT") return "CPU Direct";
  if (busType === "CHIPSET") return "Chipset";
  return busType;
}

export function DiffValue({ value }: { value: string }) {
  return /^(?:0x[\da-f]+|(?:\d{1,3}\.){3}\d{1,3}|[\w.-]+\.exe)$/i.test(value)
    ? <code>{value}</code>
    : <>{value}</>;
}
