import { Badge, DiffValue, StatusCheck } from "./ui";

export function OptimalBadge() {
  return <StatusCheck />;
}

interface StatusRecBadgeProps {
  isOptimal: boolean;
  liveLabel?: string;
  recLabel?: string;
  notSet?: boolean;
  warnWhenSuboptimal?: boolean;
}

export function StatusRecBadge({
  isOptimal, liveLabel, recLabel, notSet, warnWhenSuboptimal,
}: StatusRecBadgeProps) {
  if (isOptimal) return <OptimalBadge />;
  return (
    <span className="inline-flex shrink-0 items-center gap-1">
      {liveLabel !== undefined && (
        <Badge tone={!notSet && warnWhenSuboptimal ? "warn" : "neutral"}>
          {notSet ? "Not Set" : <>Live: <DiffValue value={liveLabel} /></>}
        </Badge>
      )}
      {recLabel && <Badge tone="accent">Rec: <DiffValue value={recLabel} /></Badge>}
    </span>
  );
}
