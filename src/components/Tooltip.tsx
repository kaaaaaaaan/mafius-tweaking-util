import React, { useState, useRef, useEffect } from "react";

interface TooltipProps {
  content: React.ReactNode;
  children: React.ReactNode;
  side?: "top" | "bottom" | "left" | "right";
  className?: string;
}

export function Tooltip({
  content,
  children,
  side = "top",
  className = "",
}: TooltipProps) {
  const [open, setOpen] = useState(false);
  const [coords, setCoords] = useState<{ top: number; left: number }>({
    top: 0,
    left: 0,
  });
  const triggerRef = useRef<HTMLSpanElement>(null);
  const tipRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open || !triggerRef.current) return;
    const rect = triggerRef.current.getBoundingClientRect();
    const tipRect = tipRef.current?.getBoundingClientRect();
    const tw = tipRect?.width ?? 220;
    const th = tipRect?.height ?? 36;
    const gap = 8;

    let top = rect.top - th - gap;
    let left = rect.left + rect.width / 2 - tw / 2;

    if (side === "bottom") {
      top = rect.bottom + gap;
    } else if (side === "left") {
      top = rect.top + rect.height / 2 - th / 2;
      left = rect.left - tw - gap;
    } else if (side === "right") {
      top = rect.top + rect.height / 2 - th / 2;
      left = rect.right + gap;
    }

    const pad = 8;
    if (left < pad) left = pad;
    if (left + tw > window.innerWidth - pad) {
      left = window.innerWidth - tw - pad;
    }
    if (top < pad) {
      top = rect.bottom + gap;
    }
    if (top + th > window.innerHeight - pad) {
      top = Math.max(pad, rect.top - th - gap);
    }

    setCoords({ top, left });
  }, [open, side]);

  return (
    <span
      ref={triggerRef}
      className={`inline-flex items-center ${className}`}
      onMouseEnter={() => setOpen(true)}
      onMouseLeave={() => setOpen(false)}
      onFocus={() => setOpen(true)}
      onBlur={() => setOpen(false)}
    >
      {children}
      {open && (
        <div
          ref={tipRef}
          role="tooltip"
          style={{ top: coords.top, left: coords.left }}
          className="fixed z-50 max-w-xs rounded-lg border border-purple-500/35 bg-[#0e0c1a]/95 px-2.5 py-1.5 text-[11px] leading-snug text-zinc-200 shadow-2xl shadow-black/80 backdrop-blur-md pointer-events-none"
        >
          {content}
        </div>
      )}
    </span>
  );
}
