// The form's state and its transitions (pure, so it is tested on its own).
// See DESIGN.md, "Data Input" (behaviour) and "Implementation, the form".

import type {
  AircraftInfo,
  JobEvent,
  Row,
  WindowCheck,
  WindowInput,
  WindowProgress,
  WindowResult,
} from "../tauri";

export interface RowState {
  id: number;
  input: WindowInput;
  check: WindowCheck | null;
  progress: WindowProgress | null;
  result: WindowResult | null;
}

export interface FormState {
  aircraft: string;
  info: AircraftInfo | null;
  /** The hex the rows' results belong to. */
  resultsHex: string | null;
  rows: RowState[];
  nextId: number;
  running: boolean;
  /** The last generation's failure, if it failed as a whole. */
  error: string | null;
}

export type Action =
  | { type: "aircraft"; text: string }
  | { type: "info"; info: AircraftInfo | null }
  | { type: "add"; zone: string }
  /** Rows read from a CSV file: they replace blank rows, else follow the others. */
  | { type: "import"; inputs: WindowInput[] }
  | { type: "remove"; id: number }
  | { type: "edit"; id: number; patch: Partial<WindowInput> }
  | { type: "check"; id: number; check: WindowCheck }
  | { type: "start" }
  | { type: "event"; event: JobEvent }
  | { type: "done"; results: WindowResult[] }
  | { type: "failed"; error: string };

export function emptyInput(zone: string): WindowInput {
  return { start: "", start_zone: zone, start_fold: null, end: "", end_zone: "", end_fold: null };
}

export function initialState(zone: string): FormState {
  return {
    aircraft: "",
    info: null,
    resultsHex: null,
    rows: [{ id: 1, input: emptyInput(zone), check: null, progress: null, result: null }],
    nextId: 2,
    running: false,
    error: null,
  };
}

/** The end zone as shown: the start zone until the user picks another. */
export const endZone = (w: WindowInput) => w.end_zone || w.start_zone;

/** A row has finished successfully (green or amber with data). */
export const done = (r: RowState) => r.result?.has_archive === true;

const clearRun = (r: RowState): RowState => ({ ...r, progress: null, result: null });

function edit(input: WindowInput, patch: Partial<WindowInput>): WindowInput {
  const next = { ...input, ...patch };
  // A new time or zone makes an earlier DST choice meaningless.
  if (("start" in patch || "start_zone" in patch) && !("start_fold" in patch))
    next.start_fold = null;
  if (("end" in patch || "end_zone" in patch || "start_zone" in patch) && !("end_fold" in patch))
    next.end_fold = null;
  return next;
}

export function reduce(s: FormState, a: Action): FormState {
  switch (a.type) {
    case "aircraft":
      return { ...s, aircraft: a.text };
    case "info": {
      const hex = a.info?.ok ? a.info.hex : null;
      // Another aircraft: the results no longer apply.
      const stale = s.resultsHex !== null && hex !== s.resultsHex;
      return {
        ...s,
        info: a.info,
        rows: stale ? s.rows.map(clearRun) : s.rows,
        resultsHex: stale ? null : s.resultsHex,
      };
    }
    case "add": {
      const last = s.rows.at(-1)?.input;
      const input = emptyInput(last?.start_zone || a.zone);
      if (last?.end_zone) input.end_zone = last.end_zone;
      const row = { id: s.nextId, input, check: null, progress: null, result: null };
      return { ...s, rows: [...s.rows, row], nextId: s.nextId + 1 };
    }
    case "import": {
      if (a.inputs.length === 0) return s;
      const kept = s.rows.filter((r) => r.input.start !== "" || r.input.end !== "");
      const rows = a.inputs.map((input, i) => ({
        id: s.nextId + i,
        input,
        check: null,
        progress: null,
        result: null,
      }));
      return { ...s, rows: [...kept, ...rows], nextId: s.nextId + rows.length };
    }
    case "remove":
      return { ...s, rows: s.rows.filter((r) => r.id !== a.id) };
    case "edit":
      return {
        ...s,
        rows: s.rows.map((r) =>
          r.id === a.id ? { ...clearRun(r), input: edit(r.input, a.patch), check: null } : r,
        ),
      };
    case "check":
      return {
        ...s,
        rows: s.rows.map((r) => (r.id === a.id ? { ...r, check: a.check } : r)),
      };
    case "start":
      return {
        ...s,
        running: true,
        error: null,
        resultsHex: s.info?.hex ?? null,
        // Rows about to run start from an empty bar.
        rows: s.rows.map((r) => (runnable(r) ? clearRun(r) : r)),
      };
    case "event": {
      const e = a.event;
      return {
        ...s,
        rows: s.rows.map((r) => {
          if (r.id !== e.id) return r;
          if (e.event === "progress") {
            const { id, stage, day, text, fraction, bytes } = e;
            return { ...r, progress: { id, stage, day, text, fraction, bytes } };
          }
          const { id, status, summary, warnings, has_archive, start_utc, end_utc } = e;
          return {
            ...r,
            result: { id, status, summary, warnings, has_archive, start_utc, end_utc },
          };
        }),
      };
    }
    case "done": {
      const byId = new Map(a.results.map((x) => [x.id, x]));
      return {
        ...s,
        running: false,
        rows: s.rows.map((r) => {
          const result = byId.get(r.id);
          return result ? { ...r, result } : r;
        }),
      };
    }
    case "failed":
      return { ...s, running: false, error: a.error };
  }
}

/** A row Generate would process: valid and not yet done. */
export const runnable = (r: RowState) => r.check?.valid === true && !done(r);

/** Generate is enabled: the aircraft resolves, nothing runs, some row is runnable. */
export const canGenerate = (s: FormState) =>
  s.info?.ok === true && !s.running && s.rows.some(runnable);

/** The rows to send: every valid row (the core skips the finished ones). */
export const rowsToSend = (s: FormState): Row[] =>
  s.rows.filter((r) => r.check?.valid).map((r) => ({ id: r.id, window: r.input }));

/** Rows with results that make pages and archives, in row order. */
export const archivedIds = (s: FormState) => s.rows.filter(done).map((r) => r.id);
