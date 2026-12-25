import { Clock, Layers, ShieldCheck } from "lucide-react";

interface SlicePlaceholderViewProps {
  sliceLabel: string;
  title: string;
  description: string;
  plannedItems: string[];
}

export function SlicePlaceholderView({
  sliceLabel,
  title,
  description,
  plannedItems,
}: SlicePlaceholderViewProps) {
  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col items-center justify-center p-6">
      <div className="w-full max-w-2xl rounded-xl border border-white/[0.08] bg-[#0c0b14]/90 p-6 shadow-[0_0_50px_rgba(147,51,234,0.08)]">
        <div className="flex items-center justify-between gap-3 border-b border-white/[0.06] pb-3.5">
          <div className="flex min-w-0 items-center gap-2.5">
            <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-purple-500/35 bg-purple-500/12 text-purple-400">
              <Layers className="h-4.5 w-4.5" />
            </div>
            <div className="min-w-0">
              <h1 className="truncate text-[15px] font-semibold text-zinc-100">
                {title}
              </h1>
              <p className="truncate text-[11px] text-zinc-400">{description}</p>
            </div>
          </div>
          <span className="inline-flex shrink-0 items-center gap-1 rounded-md border border-purple-500/30 bg-purple-500/10 px-2.5 py-1 font-sans tabular-nums text-[10px] font-semibold uppercase tracking-wider text-purple-300">
            <Clock className="h-3 w-3" />
            {sliceLabel}
          </span>
        </div>

        <div className="mt-4">
          <div className="text-[10px] font-semibold uppercase tracking-wider text-zinc-500">
            Planned Transactional Modules
          </div>
          <div className="mt-2 grid grid-cols-2 gap-2.5">
            {plannedItems.map((item) => (
              <div
                key={item}
                className="flex items-center gap-2 rounded-lg border border-white/[0.06] bg-[#07060d] px-3 py-2 text-[12px] text-zinc-300"
              >
                <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-purple-500/60" />
                <span className="truncate">{item}</span>
              </div>
            ))}
          </div>
        </div>

        <div className="mt-5 flex items-center gap-2 rounded-lg border border-emerald-500/25 bg-emerald-500/[0.06] px-3 py-2 text-[11px] text-emerald-300">
          <ShieldCheck className="h-4 w-4 shrink-0" />
          <span>
            Every upcoming module routes through the Mafius Tweaking Util Snapshot &amp; Read-After-Write engine.
          </span>
        </div>
      </div>
    </div>
  );
}
