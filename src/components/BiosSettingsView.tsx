import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Activity, BookOpen, CircuitBoard, Power, RefreshCw, ShieldAlert } from "lucide-react";
import type { BiosAuditReport, BiosCategory, BiosSettingItem } from "../types";
import {
  getBiosAudit,
  getBitlockerStatus,
  getCachedBiosAudit,
  rebootToUefi,
} from "../lib/api";
import { Tooltip } from "./Tooltip";

const filters = [
  ["All", "All"], ["Performance", "Performance"],
  ["OnboardHardware", "Onboard HW"], ["Security", "Security"],
] as const;
const dots = { Optimal: "bg-emerald-400", Attention: "bg-amber-400", Info: "bg-slate-400", Manual: "bg-purple-400" };
const colors = {
  Enable: "bg-emerald-400/10 text-emerald-300",
  Disable: "bg-orange-400/10 text-orange-300",
  DisableIfUnused: "bg-amber-400/10 text-amber-300",
  KeepOn: "bg-sky-400/10 text-sky-300",
  Optional: "bg-zinc-400/10 text-zinc-300",
};

function Badge({ item, full = false }: { item: BiosSettingItem; full?: boolean }) {
  return (
    <span className={`inline-block shrink-0 rounded px-2 py-1 text-[10px] font-semibold leading-3 tracking-wide ${colors[item.verdict]}`}>
      {!full && item.verdict === "KeepOn" ? "KEEP ON" : item.verdict_label}
    </span>
  );
}

function Inspector({ item }: { item: BiosSettingItem }) {
  return (
    <article className="mafius-card mafius-inner-scroll min-h-0 flex-1 space-y-3 overflow-y-auto p-4 text-[12px] leading-[17px] text-zinc-300">
      <div>
        <div className="mb-1 text-[10px] font-semibold uppercase tracking-widest text-purple-300">Selected setting details</div>
        <h2 className="text-[15px] font-semibold leading-5 text-white">{item.name}</h2>
      </div>
      <div>
        <h3 className="mafius-title">Recommendation &amp; Live State</h3>
        <div className="mt-1.5 flex flex-wrap items-center gap-2">
          <Badge item={item} full />
          <span className="tabular-nums">{item.live_value}</span>
        </div>
      </div>
      <div><h3 className="mafius-title mb-1">What it does</h3>{item.what_it_does}</div>
      <div><h3 className="mafius-title mb-1">What you need it for · When to keep on</h3>{item.when_needed}</div>
      <div>
        <h3 className="mafius-title mb-1">Where in your BIOS</h3>
        <code className="block rounded-md border border-purple-400/15 bg-purple-500/5 px-2 py-1.5 text-[11px] text-purple-200">{item.bios_path}</code>
        <p className="mt-1 text-[10.5px] text-zinc-500">
          {item.bios_search_hint ? <><span className="font-medium text-purple-300/90">{item.bios_search_hint}</span> · </> : null}
          Menu names vary by board and firmware version.
        </p>
      </div>
    </article>
  );
}

function ConfirmRestart({ protection, close }: { protection: boolean | null; close: () => void }) {
  const ref = useRef<HTMLDialogElement>(null);
  const [pending, setPending] = useState(false);
  const [checkingBitlocker, setCheckingBitlocker] = useState(protection === null);
  const [liveProtection, setLiveProtection] = useState<boolean | null>(protection);
  const [error, setError] = useState("");
  useEffect(() => {
    const modal = ref.current!;
    modal.showModal();
    return () => modal.close();
  }, []);
  useEffect(() => {
    if (protection !== null) return;
    let active = true;
    setCheckingBitlocker(true);
    getBitlockerStatus()
      .then((status) => {
        if (active) setLiveProtection(status);
      })
      .catch(() => {
        if (active) setLiveProtection(null);
      })
      .finally(() => {
        if (active) setCheckingBitlocker(false);
      });
    return () => {
      active = false;
    };
  }, [protection]);
  async function restart() {
    setPending(true);
    try {
      await rebootToUefi();
      close();
    } catch (e) {
      setError(String(e));
      setPending(false);
    }
  }
  return (
    <dialog ref={ref} aria-labelledby="restart-heading" onCancel={e => { e.preventDefault(); if (!pending) close(); }}
      className="mafius-card m-auto w-[420px] space-y-4 p-5 text-[13px] text-zinc-300 backdrop:bg-black/75">
      <h2 id="restart-heading" className="flex items-center gap-2 text-base font-semibold text-white"><Power size={17} className="text-purple-400" /> Reboot to BIOS?</h2>
      <p>Save your work and close all apps. Windows will restart immediately into UEFI settings.</p>
      {!checkingBitlocker && liveProtection !== false && (
        <div className="flex gap-2 rounded-md border border-amber-400/20 bg-amber-400/10 p-3 text-amber-200">
          <ShieldAlert className="shrink-0" size={16} />
          <p>{liveProtection ? "BitLocker protects C:." : "BitLocker status on C: is unknown."} Have your recovery key handy before changing TPM, Secure Boot or boot mode.</p>
        </div>
      )}
      {error && <p role="alert" className="text-rose-300">{error}</p>}
      <div className="flex justify-end gap-2">
        <button className="mafius-btn" disabled={pending} onClick={close}>Cancel</button>
        <button className="mafius-btn mafius-btn-primary" disabled={pending || checkingBitlocker} onClick={restart}>{pending ? "Restarting…" : "Restart now"}</button>
      </div>
    </dialog>
  );
}

interface BiosSettingsViewProps {
  cachedReport?: BiosAuditReport | null;
  onReportChange?: (report: BiosAuditReport) => void;
}

export function BiosSettingsView({
  cachedReport = null,
  onReportChange,
}: BiosSettingsViewProps) {
  const initialCached = useMemo(
    () => cachedReport ?? getCachedBiosAudit(),
    [cachedReport]
  );
  const [report, setReport] = useState<BiosAuditReport | null>(() => initialCached);
  const [filter, setFilter] = useState<BiosCategory | "All">("All");
  const [selected, select] = useState("");
  const [scanSeq, setScanSeq] = useState(0);
  const [busy, setBusy] = useState(() => !initialCached);
  const [error, setError] = useState("");
  const [confirm, setConfirm] = useState(false);

  const loadAudit = useCallback(
    async (forceRefresh: boolean) => {
      setBusy(true);
      setError("");
      try {
        const data = await getBiosAudit(forceRefresh);
        setReport(data);
        onReportChange?.(data);
        setFilter("All");
        select("");
        setScanSeq((n) => n + 1);
      } catch (e) {
        setError(String(e));
      } finally {
        setBusy(false);
      }
    },
    [onReportChange]
  );

  useEffect(() => {
    if (!initialCached) {
      void loadAudit(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const live = report?.live_items ?? [];
  const count = live.filter(row => row.status === "Attention").length;
  const rows = live.filter(row => filter === "All" || row.category === filter);
  const item = [...rows, ...(report?.manual_items ?? [])].find(row => row.id === selected)
    ?? rows.find(row => row.status === "Attention") ?? rows[0];

  function rowButton(row: BiosSettingItem) {
    const active = row.id === item?.id;
    const manual = row.category === "Manual";
    return (
      <button key={row.id} aria-pressed={active} onClick={() => select(row.id)}
        className={`flex w-full cursor-pointer items-center gap-2.5 rounded-md border text-left transition-colors ${manual ? "px-2 py-1" : "px-3 py-2.5"} ${active ? "border-purple-400/35 bg-purple-500/15 text-white" : "border-transparent text-zinc-200 hover:bg-white/5"}`}>
        <span className={`relative size-1.5 shrink-0 rounded-full ${dots[row.status]}`}><span className="sr-only">{row.status}</span></span>
        <span className="min-w-0 flex-1">
          <span className={`block font-medium ${manual ? "text-[11.5px] leading-4" : "text-[12.5px]"}`}>{row.name}</span>
          {!manual && <span className="block text-[11.5px] tabular-nums text-zinc-400">{row.live_value}</span>}
        </span>
        <Badge item={row} />
      </button>
    );
  }

  return (
    <section className="flex min-h-0 flex-1 flex-col gap-3">
      <header className="mafius-header flex shrink-0 items-center gap-2 pb-3">
        <span className="mafius-icon-well"><CircuitBoard size={18} /></span>
        <div className="min-w-0 flex-1">
          <h1 className="text-[17px] font-semibold tracking-tight">BIOS Readiness &amp; Gaming Audit</h1>
          <p className="mafius-desc truncate">{report ? `${report.motherboard_model} · BIOS ${report.bios_version} · ${report.is_uefi ? "UEFI Native" : "Legacy / CSM"}` : busy ? "Checking firmware and devices…" : "Scan unavailable"}</p>
        </div>
        {report && <span className={`mr-1 rounded-full px-2.5 py-1 text-[11px] font-medium ${count ? "bg-amber-400/10 text-amber-300" : "bg-emerald-400/10 text-emerald-300"}`}>{count ? `${count} attention` : live.some(r => !r.is_live_verified) ? "Partial scan" : "All checked"}</span>}
        <button className="mafius-btn" disabled={busy} onClick={() => void loadAudit(true)}><RefreshCw size={13} className={busy ? "animate-spin" : ""} /> Rescan</button>
        <Tooltip side="bottom" content={report?.is_uefi ? "Review the restart warning before proceeding." : "Requires a verified UEFI boot. Legacy / CSM is unsupported."}>
          <button className="mafius-btn mafius-btn-primary" disabled={!report?.is_uefi || busy || !!error} onClick={() => setConfirm(true)}><Power size={13} /> Reboot to BIOS</button>
        </Tooltip>
      </header>
      {error && <p role="alert" className="text-sm text-rose-300">{error}</p>}
      {report && item && (
        <div className="grid min-h-0 flex-1 grid-cols-12 grid-rows-1 gap-3">
          <article className="mafius-card col-span-7 flex min-h-0 flex-col overflow-hidden">
            <div className="border-b border-line p-3">
              <h2 className="mafius-title mb-2.5 flex items-center gap-2"><Activity size={15} className="text-purple-400" /> Live Verified in Windows</h2>
              <div className="flex rounded-lg bg-black/25 p-1">
                {filters.map(([id, label]) => (
                  <button key={id} aria-pressed={filter === id} onClick={() => { setFilter(id); select(""); }}
                    className={`flex-auto cursor-pointer rounded-md py-1.5 text-[11.5px] font-medium ${filter === id ? "mafius-seg-active" : "text-zinc-400 hover:text-white"}`}>
                    {label} ({live.filter(r => id === "All" || r.category === id).length})
                  </button>
                ))}
              </div>
            </div>
            <div key={filter + scanSeq} className="mafius-inner-scroll min-h-0 overflow-y-auto p-1.5">{rows.map(rowButton)}</div>
          </article>
          <div className="col-span-5 flex min-h-0 flex-col gap-3">
            <Inspector key={item.id} item={item} />
            <article className="mafius-card shrink-0 p-3">
              <h2 className="mafius-title flex items-center gap-2"><BookOpen size={15} className="text-purple-400" /> Manual BIOS Checklist — {report.cpu_vendor}</h2>
              <p className="mafius-desc mb-1 mt-1">Unavailable without Ring 0 access · Check in firmware</p>
              {report.manual_items.map(rowButton)}
            </article>
          </div>
        </div>
      )}
      {confirm && report && <ConfirmRestart protection={report.bitlocker_active_on_os} close={() => setConfirm(false)} />}
    </section>
  );
}
