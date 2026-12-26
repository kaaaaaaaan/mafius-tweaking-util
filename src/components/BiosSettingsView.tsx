import { Badge, StatusCheck, Button, Card, SegmentedControl, formatStatus } from "./ui";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Activity, BookOpen, Power, RefreshCw, ShieldAlert } from "lucide-react";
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
function AuditResult({ item }: { item: BiosSettingItem }) {
  if (item.category === "Manual") {
    if (item.verdict === "KeepOn") return <Badge tone="ok">Keep On</Badge>;
    if (item.verdict === "Disable") return <Badge tone="danger">Disable</Badge>;
    return <Badge tone="neutral">Optional</Badge>;
  }
  return (
    <span className="flex w-[46px] shrink-0 justify-center">
      {item.status === "Optimal" ? <StatusCheck tooltip="Optimal in Windows" className="h-[22px]" />
        : item.status === "Attention" ? <Badge tone="warn">Action</Badge>
        : <Badge tone="neutral">Info</Badge>}
    </span>
  );
}

function Inspector({ item, searchHint }: { item: BiosSettingItem; searchHint?: string }) {
  const target = item.id === "link" ? "Max Link" : formatStatus(item.verdict_label.toLowerCase()).replace("Csm", "CSM");
  return (
    <Card as="article" className="mafius-inner-scroll min-h-0 flex-1 space-y-2 overflow-y-auto p-3 mafius-desc leading-4">
      <div>
        <div className="mb-1 text-[10px] font-semibold uppercase tracking-widest text-violet-300">Selected setting details</div>
        <h2 className="mafius-title">{item.name}</h2>
      </div>
      <div className="flex items-start gap-2">
        <AuditResult item={item} />
        <p className="leading-[22px]">
          <span className="font-sans tabular-nums text-zinc-200">{item.live_value}</span>
          {item.category !== "Manual" && <span className="block leading-4 text-zinc-400">Target: {target}</span>}
        </p>
      </div>
      <div><h3 className="mafius-title mb-1">What it does</h3>{item.what_it_does}</div>
      <div><h3 className="mafius-title mb-1">What you need it for · When to keep on</h3>{item.when_needed}</div>
      <div>
        <h3 className="mafius-title mb-1">Where in your BIOS</h3>
        <code className="block rounded-md border border-white/[0.05] bg-raised px-2 py-1.5 text-[11px] text-violet-200">{item.bios_path}</code>
        <p className="mt-1 text-[10.5px] text-zinc-500">
          {searchHint && <><span className="font-medium text-violet-300/90">{searchHint}</span> · </>}
          Menu names vary by board and firmware version.
        </p>
      </div>
    </Card>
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
    <dialog ref={ref} aria-labelledby="restart-heading"
      onCancel={e => { e.preventDefault(); if (!pending) close(); }}
      onClick={e => { if (e.target === e.currentTarget && !pending) close(); }}
      className="mafius-card m-auto w-[420px] space-y-4 p-5 text-[13px] text-zinc-300 backdrop:bg-black/75">
      <h2 id="restart-heading" className="flex items-center gap-2 text-base font-semibold text-white"><Power size={17} className="text-violet-400" /> Reboot to BIOS?</h2>
      <p>Save your work and close all apps. Windows will restart immediately into UEFI settings.</p>
      {!checkingBitlocker && liveProtection !== false && (
        <div className="flex gap-2 rounded-md border border-amber-400/20 bg-amber-400/10 p-3 text-amber-200">
          <ShieldAlert className="shrink-0" size={16} />
          <p>{liveProtection ? "BitLocker protects C:." : "BitLocker status on C: is unknown."} Have your recovery key handy before changing TPM, Secure Boot or boot mode.</p>
        </div>
      )}
      {error && <p role="alert" className="text-rose-300">{error}</p>}
      <div className="flex justify-end gap-2">
        <Button disabled={pending} onClick={close}>Cancel</Button>
        <Button variant="primary"  disabled={pending || checkingBitlocker} onClick={restart}>{pending ? "Restarting…" : "Restart now"}</Button>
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
  const mountedRef = useRef(true);
  const reqSeqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const loadAudit = useCallback(
    async (forceRefresh: boolean) => {
      const seq = ++reqSeqRef.current;
      setBusy(true);
      setError("");
      try {
        const data = await getBiosAudit(forceRefresh);
        if (!mountedRef.current || seq !== reqSeqRef.current) return;
        onReportChange?.(data);
        setReport(data);
        setFilter("All");
        select("");
        setScanSeq((n) => n + 1);
      } catch (e) {
        if (!mountedRef.current || seq !== reqSeqRef.current) return;
        setError(String(e));
      } finally {
        if (mountedRef.current && seq === reqSeqRef.current) {
          setBusy(false);
        }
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
  const partial = live.some(row => !row.is_live_verified);
  const allOptimal = live.length > 0 && live.every(row => row.status === "Optimal");
  const rows = live.filter(row => filter === "All" || row.category === filter);
  const item = [...rows, ...(report?.manual_items ?? [])].find(row => row.id === selected)
    ?? rows.find(row => row.status === "Attention") ?? rows[0];

  function rowButton(row: BiosSettingItem) {
    const active = row.id === item?.id;
    const manual = row.category === "Manual";
    return (
      <button key={row.id} aria-pressed={active} onClick={() => select(row.id)}
        className={`flex w-full cursor-pointer items-center gap-2.5 rounded-md border text-left transition-colors ${manual ? "px-2 py-1" : "px-3 py-[11.5px]"} ${active ? "border-violet-400/35 bg-violet-500/15 text-white" : "border-transparent text-zinc-200 hover:bg-white/5"}`}>
        {manual && <span className="size-1.5 shrink-0 rounded-full bg-slate-500"><span className="sr-only">{row.status}</span></span>}
        <span className="min-w-0 flex-1">
          <span className={`block font-medium ${manual ? "text-[11.5px] leading-4" : "text-[12.5px]"}`}>{row.name}</span>
          {!manual && <span className="block font-sans tabular-nums text-[12px] text-zinc-400">{row.live_value}</span>}
        </span>
        <AuditResult item={row} />
      </button>
    );
  }

  return (
    <section className="flex min-h-0 flex-1 flex-col gap-3">
      <header className="mafius-header flex shrink-0 items-center gap-2">
        <div className="min-w-0 flex-1">
          <h1 className="truncate">BIOS Readiness &amp; Gaming Audit</h1>
          <p className="mafius-desc mt-0.5 truncate">{report ? `${report.motherboard_model} · BIOS ${report.bios_version} · ${report.is_uefi ? "UEFI Native" : "Legacy / CSM"}` : busy ? "Checking firmware and devices…" : "Scan unavailable"}</p>
        </div>
        {report && (
          <Badge tone={count ? "warn" : partial ? "neutral" : "ok"}>
            {count ? count + " Attention" : partial ? "Partial Scan" : allOptimal ? "All Optimal" : "All Checked"}
          </Badge>
        )}
        <Button disabled={busy} onClick={() => void loadAudit(true)}><RefreshCw size={13} className={busy ? "animate-spin" : ""} /> Rescan</Button>
        <Tooltip side="bottom" content={report?.is_uefi ? "Review the restart warning before proceeding." : "Requires a verified UEFI boot. Legacy / CSM is unsupported."}>
          <Button disabled={!report?.is_uefi || busy || !!error} onClick={() => setConfirm(true)}><Power size={13} /> Reboot to BIOS</Button>
        </Tooltip>
      </header>
      {error && <p role="alert" className="text-sm text-rose-300">{error}</p>}
      {report && (
        <div className="grid min-h-0 flex-1 grid-cols-12 grid-rows-1 gap-3">
          <Card as="article" className="col-span-7 flex min-h-0 flex-col overflow-hidden">
            <div className="border-b border-line p-3">
              <h2 className="mafius-title mb-2.5 flex items-center gap-2"><Activity size={15} className="text-violet-400" /> Live Verified in Windows</h2>
              <SegmentedControl fullWidth ariaLabel="BIOS category" value={filter}
                onChange={id => { setFilter(id); select(""); }}
                options={filters.map(([id, label]) => ({ value: id, label: label + " (" + live.filter(r => id === "All" || r.category === id).length + ")" }))} />
            </div>
            <div key={filter + scanSeq} className="mafius-inner-scroll mafius-list-fade [--fade-start:82%] min-h-0 flex-1 overflow-y-auto p-1.5 pb-3">
              {rows.length > 0 ? rows.map(rowButton) : (
                <div className="p-6 text-center text-[12px] text-zinc-500">No items match this filter.</div>
              )}
            </div>
          </Card>
          <div className="col-span-5 flex min-h-0 flex-col gap-3">
            {item ? (
              <Inspector key={item.id} item={item}
                searchHint={item.bios_search_hint ?? report.bios_search_hint ?? (report.motherboard_vendor === "ASUS" ? "BIOS Search: F9" : undefined)} />
            ) : (
              <Card as="article" className="flex min-h-0 flex-1 items-center justify-center p-6 text-center text-[12px] text-zinc-500">
                Select a firmware item or switch category to inspect details.
              </Card>
            )}
            <Card as="article" className="shrink-0 p-3">
              <h2 className="mafius-title flex items-center gap-2"><BookOpen size={15} className="text-violet-400" /> Manual BIOS Checklist — {report.cpu_vendor}</h2>
              <p className="mafius-desc mb-1 mt-1">Unavailable without Ring 0 access · Check in firmware</p>
              {report.manual_items.map(rowButton)}
            </Card>
          </div>
        </div>
      )}
      {confirm && report && <ConfirmRestart protection={report.bitlocker_active_on_os} close={() => setConfirm(false)} />}
    </section>
  );
}
