// The whole report: one page per window (and, for a combined report, the
// summary first).

import { useEffect } from "react";
import type { Report, Tiles } from "./model";
import WindowPage from "./WindowPage";
import { rendered } from "./ready";

export default function ReportDocument({ report, tiles }: { report: Report; tiles: Tiles }) {
  // Children's effects (which register what to wait for) run before this one.
  useEffect(() => rendered(), []);
  return (
    <div className="report">
      {report.windows.map((w) => (
        <WindowPage key={w.number} report={report} w={w} tiles={tiles} />
      ))}
    </div>
  );
}
