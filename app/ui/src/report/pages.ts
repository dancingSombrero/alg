// Page numbering of a report: a combined report starts with its summary
// page(s), then one page per window.

import type { Fix, Report } from "./model";

/** Summary rows per page; a row can wrap to several lines of warnings. */
export const SUMMARY_ROWS_PER_PAGE = 10;

export interface PagePlan {
  /** Window numbers (1-based) on each summary page; empty for a single report. */
  summaryPages: number[][];
  /** Page number (1-based) of window `n`'s page. */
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
  const index = new Map(r.windows.map((w, i) => [w.number, i]));
  const total = summaryPages.length + r.windows.length;
  return {
    summaryPages,
    windowPage: (n) => summaryPages.length + (index.get(n) ?? 0) + 1,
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
