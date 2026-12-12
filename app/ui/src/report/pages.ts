// Page numbering of a report: a combined report starts with its summary
// page(s), then one page per window, or two when the window's data sources
// do not fit on its page.

import type { Fix, Report, WindowReport } from "./model";

/** Summary rows per page; a row can wrap to several lines of warnings. */
export const SUMMARY_ROWS_PER_PAGE = 10;

/** Lines the data-sources list takes: per UTC day, the release line, its
 * SHA-256 and its archive URLs. */
export function sourceLines(w: WindowReport): number {
  return w.sources.reduce((n, s) => n + 2 + s.asset_urls.length, 0);
}

/** Most source lines a window page holds, with the map at its minimum height
 * (report.css). One day (up to 5 lines) fits beside the full map; two days
 * shrink the map; more go on a page of their own. */
export const SOURCE_LINES_ON_PAGE = 12;

/** Whether window `w`'s data sources go on a continuation page. */
export function sourcesApart(w: WindowReport): boolean {
  return sourceLines(w) > SOURCE_LINES_ON_PAGE;
}

export interface PagePlan {
  /** Window numbers (1-based) on each summary page; empty for a single report. */
  summaryPages: number[][];
  /** Page number (1-based) of window `n`'s (first) page. */
  windowPage: (n: number) => number;
  total: number;
  /** Pages carry numbers: every report of more than one page. */
  numbered: boolean;
}

export function pagePlan(r: Report): PagePlan {
  const summaryPages: number[][] = [];
  if (r.kind === "combined") {
    const ns = r.windows.map((w) => w.number);
    for (let i = 0; i < ns.length; i += SUMMARY_ROWS_PER_PAGE) {
      summaryPages.push(ns.slice(i, i + SUMMARY_ROWS_PER_PAGE));
    }
  }
  const first = new Map<number, number>();
  let next = summaryPages.length + 1;
  for (const w of r.windows) {
    first.set(w.number, next);
    next += sourcesApart(w) ? 2 : 1;
  }
  const total = next - 1;
  return {
    summaryPages,
    windowPage: (n) => first.get(n) ?? 1,
    total,
    numbered: r.kind === "combined" || total > 1,
  };
}

/** `40.7751° N, 73.8673° W` */
export function latLon(f: Pick<Fix, "lat" | "lon">): string {
  const ns = f.lat >= 0 ? "N" : "S";
  const ew = f.lon >= 0 ? "E" : "W";
  return `${Math.abs(f.lat).toFixed(4)}° ${ns}, ${Math.abs(f.lon).toFixed(4)}° ${ew}`;
}
