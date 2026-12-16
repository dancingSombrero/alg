// Typed wrappers over the Tauri commands (app/src-tauri/src/commands.rs).
// In a plain browser (vite dev, tests without mocks) `isTauri()` is false.

import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { injectModel } from "./report/standalone";

export { isTauri };

/** Version of the Rust core, or null when running in a plain browser (vite dev, tests). */
export async function coreVersion(): Promise<string | null> {
  if (!isTauri()) return null;
  return invoke<string>("core_version");
}

export interface AppInfo {
  version: string;
  /** The system web view's version. */
  webview: string | null;
  cache_dir: string;
  system_zone: string;
}

export interface DbInfo {
  state: "loading" | "ready" | "stale" | "unavailable";
  text: string;
  records: number;
  /** The technical reason when it is not ready. */
  detail: string | null;
}

export interface AircraftInfo {
  ok: boolean;
  hex: string | null;
  registration: string | null;
  type_code: string | null;
  description: string | null;
  owner: string | null;
  summary: string;
  error: string | null;
  by: "hex_input" | "n_number" | "database" | null;
}

export type Fold = "earlier" | "later";

export interface WindowInput {
  start: string;
  start_zone: string;
  start_fold: Fold | null;
  end: string;
  /** Empty means the start zone. */
  end_zone: string;
  end_fold: Fold | null;
}

export interface WarningInfo {
  kind: string;
  text: string;
}

export interface FoldChoice {
  fold: Fold;
  utc: string;
  offset: string;
  abbreviation: string;
}

export interface CheckError {
  kind: string;
  which: "start" | "end" | null;
  text: string;
  choices: FoldChoice[];
}

export interface WindowCheck {
  valid: boolean;
  start_utc: string | null;
  end_utc: string | null;
  start_label: string | null;
  end_label: string | null;
  hours: number | null;
  days: string[];
  warnings: WarningInfo[];
  error: CheckError | null;
}

export type Status = "green" | "amber" | "red" | "error";

export interface WindowProgress {
  id: number;
  stage: "waiting" | "resolving" | "indexing" | "fetching" | "analysing";
  day: [number, number] | null;
  text: string;
  fraction: number;
  bytes: number;
}

export interface WindowResult {
  id: number;
  status: Status;
  summary: string;
  warnings: WarningInfo[];
  has_archive: boolean;
  start_utc: string;
  end_utc: string;
}

export type JobEvent =
  ({ event: "progress" } & WindowProgress) | ({ event: "finished" } & WindowResult);

export interface Row {
  id: number;
  window: WindowInput;
}

export const appInfo = () => invoke<AppInfo>("app_info");
export const listZones = () => invoke<string[]>("list_zones");
export const aircraftDbStatus = () => invoke<DbInfo>("aircraft_db_status");
/** Tries the download again; the state comes over `onAircraftDb`. */
export const retryAircraftDb = () => invoke<void>("retry_aircraft_db");
export type AboutLink = "homepage" | "adsb_lol" | "odbl" | "open_street_map" | "notices";
export const openAboutLink = (link: AboutLink) => invoke<void>("open_about_link", { link });
export const openLogFolder = () => invoke<void>("open_log_folder");
export const resolveAircraft = (input: string) =>
  invoke<AircraftInfo>("resolve_aircraft", { input });
export const checkWindow = (input: WindowInput) => invoke<WindowCheck>("check_window", { input });
export const forgetRow = (id: number) => invoke<void>("forget_row", { id });

/** alg_core::cache::Usage, in bytes. */
export interface CacheUsage {
  root: string;
  total: number;
  aircraft_db: number;
  releases: number;
  index: number;
  traces: number;
  fixtures: number;
  days: { day: string; bytes: number; last_used: string }[];
  free: number | null;
}

export interface Retention {
  max_bytes: number | null;
  max_age_days: number | null;
}

export type ClearScope = { kind: "all" } | { kind: "days"; from: string; to: string };

export interface SettingsView {
  custom_cache_dir: boolean;
  retention: Retention;
  usage: CacheUsage;
  note: string | null;
}

export interface Cleared {
  removed: { days: number; bytes: number; failed: string[] };
  view: SettingsView;
}

export const settingsView = () => invoke<SettingsView>("settings_view");
export const setRetention = (retention: Retention) =>
  invoke<SettingsView>("set_retention", { retention });
/** Asks for a folder; null if cancelled. */
export const chooseCacheDir = () => invoke<SettingsView | null>("choose_cache_dir");
export const resetCacheDir = () => invoke<SettingsView>("reset_cache_dir");
export const clearCache = (scope: ClearScope) => invoke<Cleared>("clear_cache", { scope });

/** Runs a generation; `onEvent` gets progress and results as they happen. */
export function generate(
  aircraft: string,
  rows: Row[],
  onEvent: (e: JobEvent) => void,
): Promise<WindowResult[]> {
  const ch = new Channel<JobEvent>();
  ch.onmessage = onEvent;
  return invoke<WindowResult[]>("generate", { aircraft, rows, onEvent: ch });
}

/** Windows read from a CSV file (see alg_core::import). */
export interface ImportOut {
  file: string;
  windows: WindowInput[];
  /** `line N: why` for each line that could not be read. */
  errors: string[];
}

/** Asks for a CSV file and reads its windows; null if cancelled. */
export const importWindows = () => invoke<ImportOut | null>("import_windows");

/** Saves a row's archive, or the combined archive of `ids`; the path, or null if cancelled. */
export const saveArchive = (ids: number[], combined: boolean) =>
  invoke<string | null>("save_archive", { ids, combined });

export type ReportFormat = "pdf" | "html";

export interface ReportOut {
  model: unknown;
  /** File name without extension. */
  stem: string;
}

export const reportModel = (ids: number[], combined: boolean) =>
  invoke<ReportOut>("report_model", { ids, combined });

/** A saved report, opened in the system's viewer; `warning` if something was off. */
export interface Saved {
  path: string;
  warning: string | null;
}

/** Prints a standalone report page to a PDF the user picks (headless Edge/Chrome), then opens it. */
export const savePdf = (stem: string, contents: string) =>
  invoke<Saved | null>("save_pdf", { stem, contents });

/** Saves a standalone report page where the user picks, then opens it in the browser. */
export const saveHtml = (stem: string, contents: string) =>
  invoke<Saved | null>("save_html", { stem, contents });

/** The standalone report template the build puts beside the app (vite.config.ts). */
export const STANDALONE_TEMPLATE = "./report-standalone.html";

/** Saves a row's report page, or the combined report of `ids`, as PDF or HTML,
 * and opens it in the system's viewer. Returns what to tell the user. */
export async function saveReport(
  ids: number[],
  combined: boolean,
  format: ReportFormat,
): Promise<string | null> {
  const [{ model, stem }, template] = await Promise.all([
    reportModel(ids, combined),
    fetch(STANDALONE_TEMPLATE).then((r) => {
      if (!r.ok) throw new Error(`the report template is missing (${r.status})`);
      return r.text();
    }),
  ]);
  const page = injectModel(template, model, "osm");
  const saved = await (format === "pdf" ? savePdf : saveHtml)(stem, page);
  if (!saved) return null;
  return saved.warning ? `${saved.path} (${saved.warning})` : saved.path;
}

/** Calls `f` whenever the aircraft DB's state changes. */
export function onAircraftDb(f: (d: DbInfo) => void): Promise<UnlistenFn> {
  return listen<DbInfo>("aircraft-db", (e) => f(e.payload));
}
