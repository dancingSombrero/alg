// Typed wrappers over the Tauri commands (app/src-tauri/src/commands.rs).
// In a plain browser (vite dev, tests without mocks) `isTauri()` is false.

import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export { isTauri };

/** Version of the Rust core, or null when running in a plain browser (vite dev, tests). */
export async function coreVersion(): Promise<string | null> {
  if (!isTauri()) return null;
  return invoke<string>("core_version");
}

export interface AppInfo {
  version: string;
  cache_dir: string;
  system_zone: string;
}

export interface DbInfo {
  state: "loading" | "ready" | "stale" | "unavailable";
  text: string;
  records: number;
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
export const resolveAircraft = (input: string) =>
  invoke<AircraftInfo>("resolve_aircraft", { input });
export const checkWindow = (input: WindowInput) => invoke<WindowCheck>("check_window", { input });
export const forgetRow = (id: number) => invoke<void>("forget_row", { id });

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

/** Saves a row's archive, or the combined archive of `ids`; the path, or null if cancelled. */
export const saveArchive = (ids: number[], combined: boolean) =>
  invoke<string | null>("save_archive", { ids, combined });

export type ReportFormat = "pdf" | "html";

/** Saves a row's report page, or the combined report of `ids`, as PDF or HTML. */
export const saveReport = (ids: number[], combined: boolean, format: ReportFormat) =>
  invoke<string | null>("save_report", { ids, combined, format });

/** Calls `f` whenever the aircraft DB's state changes. */
export function onAircraftDb(f: (d: DbInfo) => void): Promise<UnlistenFn> {
  return listen<DbInfo>("aircraft-db", (e) => f(e.payload));
}
