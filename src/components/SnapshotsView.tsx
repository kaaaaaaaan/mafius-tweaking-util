import { useState } from "react";
import {
  History,
  RotateCcw,
  CheckCircle2,
  XCircle,
  RefreshCw,
  FolderOpen,
  FileJson,
} from "lucide-react";
import type { RevertReport, SnapshotEntry } from "../types";
import { formatRegValue } from "../lib/api";
import { Tooltip } from "./Tooltip";

interface SnapshotsViewProps {
  snapshots: SnapshotEntry[];
  snapshotDir: string;
  loading: boolean;
  revertingId: string | null;
  lastReport: RevertReport | null;
  onRefresh: () => void;
  onRevert: (id: string) => void;
}

export function SnapshotsView({
  snapshots,
  snapshotDir,
  loading,
  revertingId,
  lastReport,
  onRefresh,
  onRevert,
}: SnapshotsViewProps) {
  const [selectedId, setSelectedId] = useState<string | null>(
    snapshots[0]?.id ?? null
  );

  const selected =
    snapshots.find((s) => s.id === selectedId) ?? snapshots[0] ?? null;

  return (
    <div className="flex h-full min-h-0 min-w-0 w-full flex-col gap-3 overflow-hidden">
      {/* Header */}
      <div className="flex shrink-0 min-w-0 items-center justify-between gap-3 border-b border-white/[0.06] pb-2.5">
        <div className="min-w-0">
          <h1 className="truncate text-[15px] font-semibold tracking-wide text-zinc-100">
            Transactional Snapshots &amp; Rollback
          </h1>
          <p className="mt-0.5 truncate text-[11px] text-zinc-400">
            Immutable JSON snapshots with LIFO revert and read-after-write verification.
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          <Tooltip side="bottom" content={snapshotDir}>
            <span className="inline-flex items-center gap-1.5 rounded-lg border border-white/[0.08] bg-[#0c0b14] px-2.5 py-1.5 font-mono-tech text-[11px] text-zinc-400">
              <FolderOpen className="h-3.5 w-3.5 shrink-0 text-purple-400/70" />
              <span className="max-w-[180px] truncate">{snapshotDir}</span>
            </span>
          </Tooltip>
          <Tooltip
            side="bottom"
            content="Reload persisted snapshot JSON files from disk"
          >
            <button
              type="button"
              onClick={onRefresh}
              disabled={loading}
              className="inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-white/[0.09] bg-[#0c0b14] px-2.5 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-zinc-200 transition hover:border-purple-500/40 hover:bg-purple-500/10 disabled:opacity-50"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`}
              />
              Refresh
            </button>
          </Tooltip>
        </div>
      </div>

      {/* Main split pane */}
      <div className="grid min-h-0 min-w-0 flex-1 grid-cols-12 gap-3 overflow-hidden">
        {/* Left: Snapshot list */}
        <div className="col-span-5 flex min-h-0 min-w-0 flex-col overflow-hidden rounded-xl border border-white/[0.08] bg-[#0c0b14]/90">
          <div className="flex shrink-0 items-center justify-between border-b border-white/[0.06] px-3.5 py-2.5">
            <div className="flex items-center gap-2">
              <History className="h-4 w-4 text-purple-400" />
              <span className="text-[11px] font-semibold uppercase tracking-wider text-zinc-200">
                Snapshot History
              </span>
            </div>
            <span className="font-mono-tech text-[11px] text-zinc-400 tabular-nums">
              {snapshots.length}
            </span>
          </div>

          <div className="lf-inner-scroll flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto p-2.5">
            {snapshots.length === 0 ? (
              <div className="flex flex-1 flex-col items-center justify-center gap-2 rounded-lg border border-dashed border-white/[0.08] px-4 text-center">
                <FileJson className="h-7 w-7 text-zinc-600" />
                <div className="text-[12px] font-medium text-zinc-300">
                  No snapshots captured yet
                </div>
                <p className="text-[11px] leading-relaxed text-zinc-500">
                  Snapshots are automatically created before any tweak is applied in Gaming &amp; Scheduler.
                </p>
              </div>
            ) : (
              snapshots.map((snap) => {
                const isActive = selected?.id === snap.id;
                return (
                  <button
                    key={snap.id}
                    type="button"
                    onClick={() => setSelectedId(snap.id)}
                    className={`flex min-w-0 flex-col gap-1 rounded-lg border px-3 py-2.5 text-left transition ${
                      isActive
                        ? "border-purple-500/55 bg-purple-500/12 shadow-[0_0_16px_rgba(147,51,234,0.12)]"
                        : "border-white/[0.06] bg-[#07060d] hover:border-purple-500/30"
                    }`}
                  >
                    <div className="flex min-w-0 items-center justify-between gap-2">
                      <span className="truncate text-[12px] font-medium text-zinc-100">
                        {snap.label || snap.id}
                      </span>
                      <span className="shrink-0 rounded-md border border-white/[0.08] bg-[#0c0b14] px-1.5 py-0.5 font-mono-tech text-[10px] text-purple-300 tabular-nums">
                        {snap.changes.length} op
                        {snap.changes.length === 1 ? "" : "s"}
                      </span>
                    </div>
                    <div className="flex min-w-0 items-center justify-between gap-2 font-mono-tech text-[10px] text-zinc-500">
                      <span className="truncate">{snap.id}</span>
                      <span className="shrink-0 tabular-nums">
                        {new Date(snap.timestamp_utc).toLocaleString([], {
                          month: "short",
                          day: "2-digit",
                          hour: "2-digit",
                          minute: "2-digit",
                        })}
                      </span>
                    </div>
                  </button>
                );
              })
            )}
          </div>
        </div>

        {/* Right: Inspector + Revert report */}
        <div className="col-span-7 flex min-h-0 min-w-0 flex-col gap-3 overflow-hidden">
          <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden rounded-xl border border-white/[0.08] bg-[#0c0b14]/90">
            <div className="flex shrink-0 min-w-0 items-center justify-between gap-2 border-b border-white/[0.06] px-3.5 py-2.5">
              <div className="min-w-0">
                <div className="truncate text-[12px] font-semibold text-zinc-100">
                  {selected ? selected.label : "Snapshot Inspector"}
                </div>
                {selected && (
                  <div className="truncate font-mono-tech text-[10px] text-zinc-500">
                    {selected.id} &bull;{" "}
                    {new Date(selected.timestamp_utc).toISOString()}
                  </div>
                )}
              </div>
              {selected && (
                <Tooltip
                  side="left"
                  content="Executes inverse operations in LIFO order and verifies every restored value"
                >
                  <button
                    type="button"
                    onClick={() => onRevert(selected.id)}
                    disabled={revertingId !== null}
                    className="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-amber-500/45 bg-amber-500/12 px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-amber-200 transition hover:bg-amber-500/22 disabled:opacity-50"
                  >
                    <RotateCcw
                      className={`h-3.5 w-3.5 ${
                        revertingId === selected.id ? "animate-spin" : ""
                      }`}
                    />
                    {revertingId === selected.id ? "Reverting..." : "Revert Snapshot"}
                  </button>
                </Tooltip>
              )}
            </div>

            <div className="lf-inner-scroll flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto p-3">
              {selected ? (
                selected.changes.map((op, i) => (
                  <div
                    key={i}
                    className="flex min-w-0 flex-col gap-1 rounded-lg border border-white/[0.06] bg-[#07060d] px-3 py-2"
                  >
                    {op.kind === "registry_restore" ? (
                      <>
                        <div className="flex min-w-0 items-center justify-between gap-2">
                          <span className="truncate font-mono-tech text-[11px] text-zinc-200">
                            {op.hive}\{op.path}::{op.name}
                          </span>
                          <span className="shrink-0 rounded-md border border-purple-500/35 bg-purple-500/12 px-1.5 py-0.5 font-mono-tech text-[9px] uppercase text-purple-300">
                            {op.previous.type === "not_present"
                              ? "DELETE ON REVERT"
                              : "RESTORE REG"}
                          </span>
                        </div>
                        <div className="truncate font-mono-tech text-[10px] text-zinc-400">
                          Prior: {formatRegValue(op.previous)}
                        </div>
                      </>
                    ) : op.kind === "nv_drs_base_dword" ? (
                      <>
                        <div className="flex min-w-0 items-center justify-between gap-2">
                          <span className="truncate font-mono-tech text-[11px] text-zinc-200">
                            NVDRS_BASE::0x{(op.setting_id >>> 0).toString(16).toUpperCase().padStart(8, "0")}
                          </span>
                          <span className="shrink-0 rounded-md border border-purple-500/35 bg-purple-500/12 px-1.5 py-0.5 font-mono-tech text-[9px] uppercase text-purple-300">
                            {op.previous_value === null ? "DELETE ON REVERT" : "RESTORE NVDRS"}
                          </span>
                        </div>
                        <div className="truncate font-mono-tech text-[10px] text-zinc-400">
                          Prior: {op.previous_value === null ? "<NOT_SET>" : `DWORD(${op.previous_value})`}
                        </div>
                      </>
                    ) : op.kind === "nv_drs_app_dword" ? (
                      <>
                        <div className="flex min-w-0 items-center justify-between gap-2">
                          <span className="truncate font-mono-tech text-[11px] text-zinc-200">
                            NVDRS_APP::{op.exe_name}::0x{(op.setting_id >>> 0).toString(16).toUpperCase().padStart(8, "0")}
                          </span>
                          <span className="shrink-0 rounded-md border border-purple-500/35 bg-purple-500/12 px-1.5 py-0.5 font-mono-tech text-[9px] uppercase text-purple-300">
                            {op.previous_value === null ? "DELETE ON REVERT" : "RESTORE NVDRS"}
                          </span>
                        </div>
                        <div className="truncate font-mono-tech text-[10px] text-zinc-400">
                          Profile: {op.profile_name} · Prior:{" "}
                          {op.previous_value === null ? "<INHERITED>" : `DWORD(${op.previous_value})`}
                        </div>
                      </>
                    ) : op.kind === "scheduled_task_state" ? (
                      <>
                        <div className="flex min-w-0 items-center justify-between gap-2">
                          <span className="truncate font-mono-tech text-[11px] text-zinc-200">
                            TASK::{op.task_path}
                          </span>
                          <span className="shrink-0 rounded-md border border-purple-500/35 bg-purple-500/12 px-1.5 py-0.5 font-mono-tech text-[9px] uppercase text-purple-300">
                            RESTORE TASK
                          </span>
                        </div>
                        <div className="truncate font-mono-tech text-[10px] text-zinc-400">
                          Prior: {op.previous_enabled ? "ENABLED" : "DISABLED"}
                        </div>
                      </>
                    ) : op.kind === "power_cfg_set_ac" ? (
                      <>
                        <div className="flex min-w-0 items-center justify-between gap-2">
                          <span className="truncate font-mono-tech text-[11px] text-zinc-200">
                            POWERCFG_AC::{op.setting_guid}
                          </span>
                          <span className="shrink-0 rounded-md border border-purple-500/35 bg-purple-500/12 px-1.5 py-0.5 font-mono-tech text-[9px] uppercase text-purple-300">
                            RESTORE POWER
                          </span>
                        </div>
                        <div className="truncate font-mono-tech text-[10px] text-zinc-400">
                          Prior: {op.previous_value !== null ? `AC=${op.previous_value}` : "<INHERITED>"}
                        </div>
                      </>
                    ) : op.kind === "power_cfg_active_scheme" ? (
                      <>
                        <div className="flex min-w-0 items-center justify-between gap-2">
                          <span className="truncate font-mono-tech text-[11px] text-zinc-200">
                            POWERCFG_ACTIVE::{op.previous_scheme_guid}
                          </span>
                          <span className="shrink-0 rounded-md border border-purple-500/35 bg-purple-500/12 px-1.5 py-0.5 font-mono-tech text-[9px] uppercase text-purple-300">
                            RESTORE SCHEME
                          </span>
                        </div>
                      </>
                    ) : (
                      <div className="flex items-center justify-between gap-2">
                        <span className="font-mono-tech text-[11px] text-zinc-300">
                          {op.kind}
                        </span>
                        <span className="rounded-md border border-white/[0.08] px-1.5 py-0.5 text-[9px] uppercase text-zinc-400">
                          Legacy Op
                        </span>
                      </div>
                    )}
                  </div>
                ))
              ) : (
                <div className="flex flex-1 items-center justify-center text-[12px] text-zinc-500">
                  Select a snapshot on the left to inspect its inverse operations.
                </div>
              )}
            </div>
          </div>

          {/* Read-after-write verification report */}
          <div className="flex h-[168px] shrink-0 min-w-0 flex-col overflow-hidden rounded-xl border border-white/[0.08] bg-[#0c0b14]/90">
            <div className="flex shrink-0 items-center justify-between border-b border-white/[0.06] px-3.5 py-2">
              <span className="text-[11px] font-semibold uppercase tracking-wider text-zinc-200">
                Last Revert Verification Report
              </span>
              {lastReport && (
                <span
                  className={`inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[10px] font-semibold uppercase ${
                    lastReport.all_verified
                      ? "border-emerald-500/40 bg-emerald-500/10 text-emerald-300"
                      : "border-rose-500/40 bg-rose-500/10 text-rose-300"
                  }`}
                >
                  {lastReport.all_verified ? (
                    <CheckCircle2 className="h-3 w-3" />
                  ) : (
                    <XCircle className="h-3 w-3" />
                  )}
                  {lastReport.succeeded}/{lastReport.total} Verified
                </span>
              )}
            </div>
            <div className="lf-inner-scroll flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto p-2.5">
              {!lastReport ? (
                <div className="flex flex-1 items-center justify-center text-[11px] text-zinc-500">
                  No revert executed in this session.
                </div>
              ) : (
                lastReport.results.map((r, idx) => (
                  <div
                    key={idx}
                    className="flex min-w-0 items-center justify-between gap-2 rounded-lg border border-white/[0.06] bg-[#07060d] px-2.5 py-1.5 text-[11px]"
                  >
                    <div className="flex min-w-0 items-center gap-2">
                      {r.ok ? (
                        <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-emerald-400" />
                      ) : (
                        <XCircle className="h-3.5 w-3.5 shrink-0 text-rose-400" />
                      )}
                      <span className="truncate font-mono-tech text-zinc-200">
                        {r.target}
                      </span>
                    </div>
                    <span className="shrink-0 font-mono-tech text-[10px] text-zinc-400">
                      {r.status}
                    </span>
                  </div>
                ))
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
