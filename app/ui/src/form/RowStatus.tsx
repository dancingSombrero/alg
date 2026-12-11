// A row's run state, beside its window: the stage while it runs, then the
// status and summary. (p4/progress turns this into the progress bar.)

import type { RowState } from "./state";

export default function RowStatus({ row }: { row: RowState }) {
  const text = row.result
    ? `${row.result.status}: ${row.result.summary}`
    : (row.progress?.text ?? "");
  return (
    <span className="row-status" aria-live="polite">
      {text}
    </span>
  );
}
