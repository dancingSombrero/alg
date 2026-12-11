// The whole report: one page per window and, for a combined report, the
// summary page(s) first.

import { useEffect } from "react";
import type { Report, Tiles } from "./model";
import WindowPage from "./WindowPage";
import SummaryPage from "./SummaryPage";
import { pagePlan } from "./pages";
import { rendered } from "./ready";

export default function ReportDocument({ report, tiles }: { report: Report; tiles: Tiles }) {
  // Children's effects (which register what to wait for) run before this one.
  useEffect(() => rendered(), []);
  const plan = pagePlan(report);
  return (
    <div className="report">
      {plan.summaryPages.map((ws, i) => (
        <SummaryPage key={`summary-${i}`} report={report} windows={ws} plan={plan} page={i + 1} />
      ))}
      {report.windows.map((w) => (
        <WindowPage
          key={w.number}
          report={report}
          w={w}
          tiles={tiles}
          page={
            report.kind === "combined" ? { n: plan.windowPage(w.number), of: plan.total } : null
          }
        />
      ))}
    </div>
  );
}
