// Types of the report model (`"format": "alg-report/1"`), as built by
// `alg_core::report` (crates/alg-core/src/report.rs). Keep the two in step.

export type Status = "green" | "amber" | "red" | "error";

export interface Report {
  format: "alg-report/1";
  kind: "single" | "combined";
  tool: { name: string; version: string };
  generated_at: string;
  generated_local: string;
  aircraft: Aircraft;
  windows: WindowReport[];
  attribution: { data: string; map: string; dataset_note: string };
}

export interface Aircraft {
  hex: string;
  registration: string | null;
  type: string | null;
  description: string | null;
  owner: string | null;
  db_flags: { military: boolean; interesting: boolean; pia: boolean; ladd: boolean };
  db_flags_text: string[];
  title: string;
}

export interface BoundInfo {
  local: string;
  zone: string;
  abbreviation: string;
  offset: string;
  utc: string;
  ms: number;
}

export interface Fix {
  ms: number;
  local: string;
  lat: number;
  lon: number;
}

export interface Leg {
  number: number;
  label: string;
  first: number;
  last: number;
  start_ms: number;
  end_ms: number;
  start_local: string;
  end_local: string;
  airborne_minutes: number;
  max_alt_baro_ft: number | null;
}

export interface Tick {
  ms: number;
  label: string;
  date: string | null;
}

export interface Series {
  t: number[];
  lat: number[];
  lon: number[];
  alt_baro: (number | null)[];
  alt_geom: (number | null)[];
  gs: (number | null)[];
  ias: (number | null)[];
  leg: number[];
  airborne: boolean[];
}

export interface Source {
  day: string;
  release: string;
  source: string;
  repository: string;
  release_url: string;
  asset_urls: string[];
  fallback_used: boolean;
  trace: { sha256: string; bytes: number } | null;
}

export interface WindowReport {
  number: number;
  start: BoundInfo;
  end: BoundInfo;
  period_local: string;
  period_utc: string;
  status: Status;
  summary: string;
  warnings: { kind: string; text: string }[];
  stats: {
    points: number;
    legs: number;
    airborne_minutes: number;
    max_alt_baro_ft: number | null;
    first: Fix | null;
    last: Fix | null;
  };
  legs: Leg[];
  gaps: { from_ms: number; to_ms: number; minutes: number }[];
  /** The plotted range: first to last point (the window if none). */
  plot: { start_ms: number; end_ms: number };
  ticks: Tick[];
  tick_zone: string;
  bbox: [number, number, number, number] | null;
  series: Series;
  sources: Source[];
}

/** Map background: OpenStreetMap tiles, or none (tests, offline renders). */
export type Tiles = "osm" | "none";

export const REPORT_FORMAT = "alg-report/1";

/** Checks the parts of a parsed model the page relies on. */
export function parseReport(json: unknown): Report {
  const r = json as Partial<Report> | null;
  if (!r || r.format !== REPORT_FORMAT) {
    throw new Error(`not a report model (expected format ${REPORT_FORMAT})`);
  }
  if (!Array.isArray(r.windows) || r.windows.length === 0) {
    throw new Error("the report has no windows");
  }
  return r as Report;
}
