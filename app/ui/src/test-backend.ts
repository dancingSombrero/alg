// A fake Backend for UI tests: records calls, answers like the core does for
// the fixture aircraft N3731T / a4417d.

import { vi } from "vitest";
import type { Backend } from "./backend";
import type {
  AboutLink,
  AircraftInfo,
  Cleared,
  ClearScope,
  DbInfo,
  ImportOut,
  JobEvent,
  Retention,
  Row,
  SettingsView,
  WindowCheck,
  WindowInput,
  WindowResult,
} from "./tauri";

export const N3731T: AircraftInfo = {
  ok: true,
  hex: "a4417d",
  registration: "N3731T",
  type_code: "B738",
  description: "BOEING 737-800",
  owner: null,
  summary: "a4417d · B738 · BOEING 737-800",
  error: null,
  by: "n_number",
};

export function validCheck(over: Partial<WindowCheck> = {}): WindowCheck {
  return {
    valid: true,
    start_utc: "2026-12-08T16:00:00Z",
    end_utc: "2026-12-08T20:00:00Z",
    start_label: "2026-12-08 11:00 EST",
    end_label: "2026-12-08 15:00 EST",
    hours: 4,
    days: ["2026-12-08"],
    warnings: [],
    error: null,
    ...over,
  };
}

export const AMBIGUOUS: WindowCheck = {
  valid: false,
  start_utc: null,
  end_utc: null,
  start_label: null,
  end_label: null,
  hours: null,
  days: [],
  warnings: [],
  error: {
    kind: "ambiguous",
    which: "start",
    text: "start: occurs twice",
    choices: [
      { fold: "earlier", utc: "2026-11-01T05:30:00Z", offset: "-04", abbreviation: "EDT" },
      { fold: "later", utc: "2026-11-01T06:30:00Z", offset: "-05", abbreviation: "EST" },
    ],
  },
};

export function result(id: number, over: Partial<WindowResult> = {}): WindowResult {
  return {
    id,
    status: "green",
    summary: "1045 points, 1 leg, 177 min airborne",
    warnings: [],
    has_archive: true,
    start_utc: "2026-12-08T16:00:00Z",
    end_utc: "2026-12-08T20:00:00Z",
    ...over,
  };
}

export function settingsView(over: Partial<SettingsView> = {}): SettingsView {
  const day = (d: string) => ({ day: d, bytes: 300_000, last_used: "2026-12-12T00:00:00Z" });
  return {
    custom_cache_dir: false,
    retention: { max_bytes: null, max_age_days: null },
    usage: {
      root: "C:\\cache\\alg",
      total: 10_002_000,
      aircraft_db: 8_900_000,
      releases: 100_000,
      index: 100_000,
      traces: 900_000,
      fixtures: 2_000,
      days: [day("2023-05-01"), day("2024-07-01"), day("2026-12-08")],
      free: 366_500_000_000,
    },
    note: null,
    ...over,
  };
}

export interface FakeOptions {
  check?: (w: WindowInput) => WindowCheck;
  generate?: (rows: Row[], onEvent: (e: JobEvent) => void) => Promise<WindowResult[]>;
  imported?: ImportOut | null;
}

export function fakeBackend(o: FakeOptions = {}) {
  const b = {
    connected: true,
    appInfo: vi.fn(async () => ({
      version: "0.2.0",
      webview: "143.0.1",
      cache_dir: "C:\\cache\\alg",
      system_zone: "America/New_York",
    })),
    listZones: vi.fn(async () => ["America/Chicago", "America/New_York", "Europe/London", "UTC"]),
    aircraftDbStatus: vi.fn(async (): Promise<DbInfo> => ({
      state: "ready",
      text: "Aircraft database: 600000 aircraft",
      records: 600000,
      detail: null,
    })),
    retryAircraftDb: vi.fn(async () => {}),
    openLogFolder: vi.fn(async () => {}),
    openAboutLink: vi.fn<(link: AboutLink) => Promise<void>>(async () => {}),
    onAircraftDb: vi.fn(async () => () => {}),
    resolveAircraft: vi.fn(async (input: string) =>
      input.trim().toUpperCase() === "N3731T"
        ? N3731T
        : { ...N3731T, ok: false, hex: null, summary: "", error: `${input}: not found` },
    ),
    checkWindow: vi.fn(async (w: WindowInput) => (o.check ? o.check(w) : validCheck())),
    generate: vi.fn(
      async (_a: string, rows: Row[], onEvent: (e: JobEvent) => void) =>
        o.generate?.(rows, onEvent) ?? rows.map((r) => result(r.id)),
    ),
    importWindows: vi.fn(async () => o.imported ?? null),
    forgetRow: vi.fn(async () => {}),
    saveArchive: vi.fn(async () => "C:\\out\\file.zip"),
    saveReport: vi.fn(async () => "C:\\out\\file.pdf"),
    settingsView: vi.fn(async () => settingsView()),
    setRetention: vi.fn(async (retention: Retention) => settingsView({ retention })),
    chooseCacheDir: vi.fn(async (): Promise<SettingsView | null> =>
      settingsView({
        custom_cache_dir: true,
        usage: { ...settingsView().usage, root: "D:\\data\\alg" },
      }),
    ),
    resetCacheDir: vi.fn(async () => settingsView()),
    clearCache: vi.fn(async (scope: ClearScope): Promise<Cleared> => {
      const { days } = settingsView().usage;
      const hit = days.filter(
        (d) => scope.kind === "all" || (scope.from <= d.day && d.day <= scope.to),
      );
      return {
        removed: { days: hit.length, bytes: hit.length * 300_000, failed: [] },
        view: settingsView(),
      };
    }),
  } satisfies Backend;
  return b;
}
