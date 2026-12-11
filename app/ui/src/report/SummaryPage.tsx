// The first page(s) of a combined report: one row per window
// (DESIGN.md, "Combined report").

import type { Fix, Report } from "./model";
import { PageNumber, StatusBadge } from "./WindowPage";
import { duration, feet } from "./format";
import { latLon, type PagePlan } from "./pages";

function Position({ f }: { f: Fix | null }) {
  if (!f) return <>–</>;
  return (
    <>
      {latLon(f)}
      <div className="sub">{f.local}</div>
    </>
  );
}

export default function SummaryPage({
  report,
  windows,
  plan,
  page,
}: {
  report: Report;
  windows: number[];
  plan: PagePlan;
  page: number;
}) {
  const a = report.aircraft;
  const rows = report.windows.filter((w) => windows.includes(w.number));
  return (
    <>
      <article className="page numbered summary-page" data-page={page}>
        <header className="page-header">
          <h1>{a.title}</h1>
          <p className="period">
            Combined ADS-B track log · {report.windows.length} flight
            {report.windows.length === 1 ? "" : "s"}
          </p>
          <p className="generated">
            Generated {report.generated_local}
            {a.owner && <> · {a.owner}</>} · Aircraft DB flags:{" "}
            {a.db_flags_text.length ? a.db_flags_text.join(", ") : "none"}
          </p>
        </header>
        <table className="summary-table">
          <thead>
            <tr>
              <th>#</th>
              <th>Flight</th>
              <th className="num">Legs</th>
              <th>First position</th>
              <th>Last position</th>
              <th className="num">Airborne</th>
              <th className="num">Max altitude</th>
              <th>Status</th>
              <th className="num">Page</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((w) => (
              <tr key={w.number}>
                <td>{w.number}</td>
                <td>
                  {w.period_local}
                  {(w.start.zone !== "UTC" || w.end.zone !== "UTC") && (
                    <div className="sub">{w.period_utc}</div>
                  )}
                </td>
                <td className="num">{w.stats.legs}</td>
                <td>
                  <Position f={w.stats.first} />
                </td>
                <td>
                  <Position f={w.stats.last} />
                </td>
                <td className="num">{duration(w.stats.airborne_minutes)}</td>
                <td className="num">{feet(w.stats.max_alt_baro_ft)}</td>
                <td className="status-cell">
                  <StatusBadge status={w.status} count={w.warnings.length} />
                  {w.warnings.length > 0 && (
                    <ul className="warnings">
                      {w.warnings.map((x, i) => (
                        <li key={i}>{x.text}</li>
                      ))}
                    </ul>
                  )}
                </td>
                <td className="num">{plan.windowPage(w.number)}</td>
              </tr>
            ))}
          </tbody>
        </table>
        <p className="summary-note">
          Positions are the first and last in each flight. Airborne time is observed time: gaps over
          10 minutes are left out. Altitudes are barometric. Each flight&apos;s page lists its data
          sources with SHA-256 hashes.
        </p>
        <footer className="sources">
          <p>{report.attribution.data} Map data and tiles © OpenStreetMap contributors.</p>
          <p>{report.attribution.dataset_note}</p>
          <p className="tool">
            {report.tool.name} {report.tool.version}
          </p>
        </footer>
      </article>
      <PageNumber page={{ n: page, of: plan.total }} />
    </>
  );
}
