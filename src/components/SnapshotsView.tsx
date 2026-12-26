import { formatStatus, Badge, Button, Card } from "./ui";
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

function formatSnapshotTime(raw: string): string {
  const dt = new Date(raw);
  return Number.isNaN(dt.getTime()) ? raw || "Unknown time" : dt.toISOString();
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
      <div className="mafius-header flex shrink-0 min-w-0 items-center justify-between gap-3">
        <div className="min-w-0">
          <h1 className="truncate">
            Transactional Snapshots &amp; Rollback
          </h1>
          <p className="mafius-desc mt-0.5">
            Immutable JSON snapshots with LIFO revert and read-after-write verification.
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          <Tooltip side="bottom" content={<span className="break-all font-mono">{snapshotDir}</span>}>
            <span tabIndex={0} className="inline-flex h-7 items-center gap-1.5 rounded-md border border-line bg-card px-2 font-mono text-[10.5px] text-zinc-400">
              <FolderOpen className="h-3.5 w-3.5 shrink-0 text-violet-400/70" />
              <span className="max-w-[240px] truncate">
                {snapshotDir.replace(/^.*?\\AppData\\Roaming\\/i, "%APPDATA%\\")}
              </span>
            </span>
          </Tooltip>
          <Tooltip
            side="bottom"
            content="Reload persisted snapshot JSON files from disk"
          >
            <Button
              onClick={onRefresh}
              disabled={loading}
              className="shrink-0"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`}
              />
              Refresh
            </Button>
          </Tooltip>
        </div>
      </div>

      {/* Main split pane */}
      <div className="grid min-h-0 min-w-0 flex-1 grid-cols-12 gap-3 overflow-hidden">
        {/* Left: Snapshot list */}
        <div className="col-span-5 flex min-h-0 min-w-0 flex-col gap-2 overflow-hidden">
          <div className="flex shrink-0 items-center justify-between px-0.5">
            <div className="flex items-center gap-1.5">
              <span className="mafius-icon-well">
                <History className="h-3.5 w-3.5 text-violet-300" />
              </span>
              <span className="mafius-title">
                Snapshot History
              </span>
            </div>
            <span className="font-sans text-[10px] text-zinc-500 tabular-nums">
              {snapshots.length}
            </span>
          </div>

          <div className="mafius-inner-scroll flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto pr-0.5">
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
                  <Card as="button"
                    key={snap.id}
                    type="button"
                    onClick={() => setSelectedId(snap.id)}
                    className={`flex min-w-0 shrink-0 cursor-pointer flex-col gap-1 px-3 py-2 text-left ${
                      isActive
                        ? "border-violet-500/70 shadow-[0_0_14px_rgba(147,51,234,0.22)]"
                        : ""
                    }`}
                  >
                    <div className="flex min-w-0 items-center justify-between gap-2">
                      <span className="mafius-title min-w-0 break-words">
                        {snap.label || snap.id}
                      </span>
                      <span className="shrink-0 font-sans text-[10px] text-zinc-500 tabular-nums">
                        {snap.changes.length} op
                        {snap.changes.length === 1 ? "" : "s"}
                      </span>
                    </div>
                    <div className="flex min-w-0 items-center justify-between gap-2 font-sans tabular-nums text-[10px] text-zinc-500">
                      <span className="min-w-0 break-all"><code>{snap.id}</code></span>
                      <span className="shrink-0 tabular-nums">
                        {new Date(snap.timestamp_utc).toLocaleString([], {
                          month: "short",
                          day: "2-digit",
                          hour: "2-digit",
                          minute: "2-digit",
                        })}
                      </span>
                    </div>
                  </Card>
                );
              })
            )}
          </div>
        </div>

        {/* Right: Inspector + Revert report */}
        <div className="col-span-7 flex min-h-0 min-w-0 flex-col gap-3 overflow-hidden">
          <Card className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden">
            <div className="flex shrink-0 min-w-0 items-center justify-between gap-2 border-b border-white/[0.06] px-3 py-2">
              <div className="min-w-0">
                <div className="mafius-title break-words">
                  {selected ? selected.label : "Snapshot Inspector"}
                </div>
                {selected && (
                  <div className="break-all font-sans tabular-nums text-[10px] text-zinc-500">
                    <code>{selected.id}</code> &bull;{" "}
                    {formatSnapshotTime(selected.timestamp_utc)}
                  </div>
                )}
              </div>
              {selected && (
                <Tooltip
                  side="left"
                  content="Executes inverse operations in LIFO order and verifies every restored value"
                >
                  <Button
                    onClick={() => onRevert(selected.id)}
                    disabled={revertingId !== null}
                    className="shrink-0"
                  >
                    <RotateCcw
                      className={`h-3.5 w-3.5 ${
                        revertingId === selected.id ? "animate-spin" : ""
                      }`}
                    />
                    {revertingId === selected.id ? "Reverting..." : "Revert snapshot"}
                  </Button>
                </Tooltip>
              )}
            </div>

            <div className="mafius-inner-scroll flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto p-2.5">
              {selected ? (
                selected.changes.map((op, i) => (
                  <div
                    key={i}
                    className="flex min-w-0 shrink-0 flex-col gap-1 rounded-md bg-raised px-2.5 py-1.5"
                  >
                    {op.kind === "registry_restore" ? (
                      <>
                        <div className="flex min-w-0 items-center justify-between gap-2">
                          <span className="min-w-0 break-all font-mono text-[11px] text-zinc-200">
                            {op.hive}\{op.path}::{op.name}
                          </span>
                          <Badge tone="accent">
                            {op.previous.type === "not_present"
                              ? "Delete On Revert"
                              : "Restore Reg"}
                          </Badge>
                        </div>
                        <div className="break-all font-sans tabular-nums text-[10px] text-zinc-400">
                          Prior: {formatRegValue(op.previous)}
                        </div>
                      </>
                    ) : op.kind === "nv_drs_base_dword" ? (
                      <>
                        <div className="flex min-w-0 items-center justify-between gap-2">
                          <span className="min-w-0 break-all font-mono text-[11px] text-zinc-200">
                            NVDRS_BASE::0x{(op.setting_id >>> 0).toString(16).toUpperCase().padStart(8, "0")}
                          </span>
                          <Badge tone="accent">
                            {op.previous_value === null ? "Delete On Revert" : "Restore NVDRS"}
                          </Badge>
                        </div>
                        <div className="break-all font-sans tabular-nums text-[10px] text-zinc-400">
                          Prior: {op.previous_value === null ? "<NOT_SET>" : `DWORD(${op.previous_value})`}
                        </div>
                      </>
                    ) : op.kind === "nv_drs_app_dword" ? (
                      <>
                        <div className="flex min-w-0 items-center justify-between gap-2">
                          <span className="min-w-0 break-all font-mono text-[11px] text-zinc-200">
                            NVDRS_APP::{op.exe_name}::0x{(op.setting_id >>> 0).toString(16).toUpperCase().padStart(8, "0")}
                          </span>
                          <Badge tone="accent">
                            {op.previous_value === null ? "Delete On Revert" : "Restore NVDRS"}
                          </Badge>
                        </div>
                        <div className="break-all font-sans tabular-nums text-[10px] text-zinc-400">
                          Profile: {op.profile_name} · Prior:{" "}
                          {op.previous_value === null ? "<INHERITED>" : `DWORD(${op.previous_value})`}
                        </div>
                      </>
                    ) : op.kind === "scheduled_task_state" ? (
                      <>
                        <div className="flex min-w-0 items-center justify-between gap-2">
                          <span className="min-w-0 break-all font-mono text-[11px] text-zinc-200">
                            TASK::{op.task_path}
                          </span>
                          <Badge tone="accent">
                            Restore Task
                          </Badge>
                        </div>
                        <div className="break-all font-sans tabular-nums text-[10px] text-zinc-400">
                          Prior: {op.previous_enabled ? "Enabled" : "Disabled"}
                        </div>
                      </>
                    ) : op.kind === "power_cfg_set_ac" ? (
                      <>
                        <div className="flex min-w-0 items-center justify-between gap-2">
                          <span className="min-w-0 break-all font-mono text-[11px] text-zinc-200">
                            POWERCFG_AC::{op.setting_guid}
                          </span>
                          <Badge tone="accent">
                            Restore Power
                          </Badge>
                        </div>
                        <div className="break-all font-sans tabular-nums text-[10px] text-zinc-400">
                          Prior: {op.previous_value !== null ? `AC=${op.previous_value}` : "<INHERITED>"}
                        </div>
                      </>
                    ) : op.kind === "power_cfg_active_scheme" ? (
                      <>
                        <div className="flex min-w-0 items-center justify-between gap-2">
                          <span className="min-w-0 break-all font-mono text-[11px] text-zinc-200">
                            POWERCFG_ACTIVE::{op.previous_scheme_guid}
                          </span>
                          <Badge tone="accent">
                            Restore Scheme
                          </Badge>
                        </div>
                      </>
                    ) : op.kind === "dns_config_restore" ? (
                      <>
                        <div className="flex min-w-0 items-center justify-between gap-2">
                          <span className="min-w-0 break-all font-sans tabular-nums text-[11px] text-zinc-200">
                            DNS::ifIndex={op.interface_index} ({op.adapter_name})
                          </span>
                          <Badge tone="accent">
                            Restore DNS
                          </Badge>
                        </div>
                        <div className="break-all font-sans tabular-nums text-[10px] text-zinc-400">
                          Prior:{" "}
                          {op.previous_ipv4_dhcp
                            ? "DHCP (Automatic)"
                            : <><code>{op.previous_ipv4.join(", ")}</code>{op.previous_doh_template && " [DoH]"}</>}
                        </div>
                      </>
                    ) : (
                      <div className="flex items-center justify-between gap-2">
                        <span className="font-sans tabular-nums text-[11px] text-zinc-300">
                          {op.kind}
                        </span>
                        <Badge tone="neutral">
                          Legacy Op
                        </Badge>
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
          </Card>

          {/* Read-after-write verification report */}
          <Card className={`flex shrink-0 min-w-0 flex-col overflow-hidden ${lastReport ? "h-[168px]" : ""}`}>
            <div className={`flex shrink-0 items-center justify-between gap-2 px-3 py-2 ${lastReport ? "border-b border-line" : ""}`}>
              <span className="mafius-title">Last Revert Verification Report</span>
              {lastReport ? (
                <Badge tone={lastReport.all_verified ? "ok" : "danger"}>
                  {lastReport.all_verified ? (
                    <CheckCircle2 className="h-3 w-3" />
                  ) : (
                    <XCircle className="h-3 w-3" />
                  )}
                  {lastReport.succeeded}/{lastReport.total} Verified
                </Badge>
              ) : (
                <span className="text-[11px] text-zinc-400">No revert executed in this session.</span>
              )}
            </div>
            {lastReport && (
              <div className="mafius-inner-scroll flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto p-2.5">
                {lastReport.results.map((r, idx) => (
                  <div
                    key={idx}
                    className="flex min-w-0 shrink-0 items-center justify-between gap-2 rounded-md bg-raised px-2.5 py-1.5 text-[11px]"
                  >
                    <div className="flex min-w-0 items-center gap-2">
                      {r.ok ? (
                        <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-emerald-400" />
                      ) : (
                        <XCircle className="h-3.5 w-3.5 shrink-0 text-rose-400" />
                      )}
                      <span className="min-w-0 break-all font-mono text-zinc-200">
                        {r.target}
                      </span>
                    </div>
                    <Badge tone={r.ok ? "ok" : "danger"}>{formatStatus(r.status)}</Badge>
                  </div>
                ))}
              </div>
            )}
          </Card>
        </div>
      </div>
    </div>
  );
}
