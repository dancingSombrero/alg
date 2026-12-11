// A row's progress bar: grey while it fills, then the status colour, always
// with an icon and words beside it (never colour alone). Hover for details.
// See DESIGN.md, "Progress".

import type { RowState } from "./state";
import { STATUS, tooltip } from "./status";

export default function ProgressBar({ row, n }: { row: RowState; n: number }) {
  const r = row.result;
  const p = row.progress;
  const state = r ? r.status : p ? "running" : "idle";
  const fraction = r ? 1 : (p?.fraction ?? 0);
  const label = r ? STATUS[r.status].word(r.warnings.length) : p ? p.text : "";
  return (
    <div className={`progress progress-${state}`} title={tooltip(row)}>
      <div
        className="progress-track"
        role="progressbar"
        aria-label={`Window ${n} progress`}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(fraction * 100)}
        aria-valuetext={r ? `${label}: ${r.summary}` : label || "not generated"}
      >
        <div className="progress-fill" style={{ width: `${fraction * 100}%` }} />
      </div>
      <span className="progress-label" aria-hidden={!label}>
        {r && <span className="progress-icon">{STATUS[r.status].icon}</span>} {label}
      </span>
    </div>
  );
}
