// One window's track log page (DESIGN.md, "Track log report").

import type { Report, Status, Tiles, WindowReport } from "./model";
import MapView from "./MapView";
import Profile from "./Profile";
import { RAMP_GRADIENT } from "./timeColour";
import { duration, feet } from "./format";

const STATUS: Record<Status, { icon: string; word: string }> = {
  green: { icon: "●", word: "No warnings" },
  amber: { icon: "▲", word: "Warnings" },
  red: { icon: "■", word: "No data" },
  error: { icon: "✕", word: "Retrieval failed" },
};

export function StatusBadge({ status, count }: { status: Status; count: number }) {
  const s = STATUS[status];
  const word = status === "amber" ? `${count} warning${count === 1 ? "" : "s"}` : s.word;
  return (
    <span className={`status status-${status}`}>
      <span aria-hidden="true">{s.icon}</span> {word}
    </span>
  );
}

function Header({ report, w }: { report: Report; w: WindowReport }) {
  const a = report.aircraft;
  return (
    <header className="page-header">
      <h1>{a.title}</h1>
      <p className="period">
        {w.period_local}
        {w.start.zone !== "UTC" || w.end.zone !== "UTC" ? (
          <span className="utc"> ({w.period_utc})</span>
        ) : null}
      </p>
      <p className="generated">
        ADS-B track log, generated {report.generated_local}
        {a.owner && <> · {a.owner}</>} · Aircraft DB flags:{" "}
        {a.db_flags_text.length ? a.db_flags_text.join(", ") : "none"}
      </p>
    </header>
  );
}

function Summary({ w }: { w: WindowReport }) {
  return (
    <section className="summary">
      <div className="facts">
        <StatusBadge status={w.status} count={w.warnings.length} />
        <span>{w.stats.points.toLocaleString("en-US")} points</span>
        <span>
          {w.stats.legs} leg{w.stats.legs === 1 ? "" : "s"}
        </span>
        <span>{duration(w.stats.airborne_minutes)} airborne</span>
        <span>max {feet(w.stats.max_alt_baro_ft)}</span>
      </div>
      {w.warnings.length > 0 && (
        <ul className="warnings">
          {w.warnings.map((x, i) => (
            <li key={i}>{x.text}</li>
          ))}
        </ul>
      )}
      <table className="legs">
        <thead>
          <tr>
            <th>Leg</th>
            <th>First point</th>
            <th>Last point</th>
            <th className="num">Airborne</th>
            <th className="num">Max altitude</th>
          </tr>
        </thead>
        <tbody>
          {w.legs.map((l) => (
            <tr key={l.number}>
              <td>
                <strong>{l.label}</strong>
              </td>
              <td>{l.start_local}</td>
              <td>{l.end_local}</td>
              <td className="num">{duration(l.airborne_minutes)}</td>
              <td className="num">{feet(l.max_alt_baro_ft)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

function TimeKey({ w }: { w: WindowReport }) {
  const span = Math.max(1, w.end.ms - w.start.ms);
  return (
    <div className="time-key" aria-label="Time colour scale">
      <span className="time-key-name">Time, {w.start.abbreviation}</span>
      <div className="time-key-bar-wrap">
        <div className="time-key-bar" style={{ background: RAMP_GRADIENT }} />
        {w.ticks.map((t) => (
          <span
            key={t.ms}
            className="time-key-tick"
            style={{ left: `${((t.ms - w.start.ms) / span) * 100}%` }}
          >
            {t.label}
          </span>
        ))}
      </div>
    </div>
  );
}

function bytes(n: number): string {
  return n >= 1e6 ? `${(n / 1e6).toFixed(1)} MB` : `${(n / 1e3).toFixed(0)} kB`;
}

type PageNo = { n: number; of: number } | null;

/** The page number, centred in the bottom margin: on screen this element
 * (below the page box), in print the `numbered` page's margin box. */
export function PageNumber({ page }: { page: PageNo }) {
  if (!page) return null;
  return (
    <div className="page-no">
      Page {page.n} of {page.of}
    </div>
  );
}

function Sources({ report, w }: { report: Report; w: WindowReport }) {
  return (
    <footer className="sources">
      <h2>Data sources</h2>
      <ul>
        {w.sources.map((s) => (
          <li key={`${s.release}-${s.day}`}>
            <span className="src-day">{s.day}</span> <a href={s.release_url}>{s.release}</a>
            {s.fallback_used && <> (full download)</>}
            {s.trace ? (
              <>
                {" "}
                · trace_full_{report.aircraft.hex}.json, {bytes(s.trace.bytes)}, SHA-256{" "}
                <code>{s.trace.sha256}</code>
              </>
            ) : (
              <> · no trace for this aircraft</>
            )}
            {s.asset_urls.length > 0 && (
              <div className="assets">
                {s.asset_urls.map((u) => (
                  <code key={u}>{u}</code>
                ))}
              </div>
            )}
          </li>
        ))}
      </ul>
      <p>{report.attribution.data} Map data and tiles © OpenStreetMap contributors.</p>
      <p>{report.attribution.dataset_note}</p>
      <p className="tool">
        {report.tool.name} {report.tool.version} · flight {w.number}
        {report.kind === "combined" && ` of ${report.windows.length}`}
      </p>
    </footer>
  );
}

/** The heading of a window's continuation page. */
function ContinuedHeader({ report, w }: { report: Report; w: WindowReport }) {
  return (
    <header className="page-header">
      <h1>{report.aircraft.title}</h1>
      <p className="period">
        {w.period_local}
        <span className="utc"> · flight {w.number}, continued</span>
      </p>
    </header>
  );
}

/** Window `w`'s page, and a continuation page with its data sources when
 * `sourcesApart` (pages.ts). `page` is the first page's number, if numbered. */
export default function WindowPage({
  report,
  w,
  tiles,
  page = null,
  sourcesApart = false,
}: {
  report: Report;
  w: WindowReport;
  tiles: Tiles;
  page?: PageNo;
  sourcesApart?: boolean;
}) {
  const className = page ? "page numbered" : "page";
  const next = page && { n: page.n + 1, of: page.of };
  return (
    <>
      <article className={className} data-window={w.number} data-page={page?.n ?? 1}>
        <Header report={report} w={w} />
        <Summary w={w} />
        <MapView w={w} tiles={tiles} />
        <TimeKey w={w} />
        <Profile w={w} />
        {!sourcesApart && <Sources report={report} w={w} />}
      </article>
      <PageNumber page={page} />
      {sourcesApart && (
        <>
          <article
            className={`${className} continued`}
            data-window={w.number}
            data-page={next?.n ?? 2}
          >
            <ContinuedHeader report={report} w={w} />
            <Sources report={report} w={w} />
          </article>
          <PageNumber page={next} />
        </>
      )}
    </>
  );
}
