// What the form needs from the Rust side. The app uses the Tauri commands;
// tests pass a fake. Outside Tauri (vite dev in a browser) every call fails,
// and the form says the core is not connected.

import * as tauri from "./tauri";
import type {
  ReportFormat,
  AircraftInfo,
  AboutLink,
  AppInfo,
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

export interface Backend {
  connected: boolean;
  appInfo(): Promise<AppInfo>;
  listZones(): Promise<string[]>;
  aircraftDbStatus(): Promise<DbInfo>;
  retryAircraftDb(): Promise<void>;
  openLogFolder(): Promise<void>;
  openAboutLink(link: AboutLink): Promise<void>;
  /** Calls `f` on each change; returns an unsubscribe function. */
  onAircraftDb(f: (d: DbInfo) => void): Promise<() => void>;
  resolveAircraft(input: string): Promise<AircraftInfo>;
  checkWindow(input: WindowInput): Promise<WindowCheck>;
  /** Asks for a CSV file of windows; null if cancelled. */
  importWindows(): Promise<ImportOut | null>;
  generate(aircraft: string, rows: Row[], onEvent: (e: JobEvent) => void): Promise<WindowResult[]>;
  forgetRow(id: number): Promise<void>;
  saveArchive(ids: number[], combined: boolean): Promise<string | null>;
  saveReport(ids: number[], combined: boolean, format: ReportFormat): Promise<string | null>;
  settingsView(): Promise<SettingsView>;
  setRetention(r: Retention): Promise<SettingsView>;
  /** Asks for a folder; null if cancelled. */
  chooseCacheDir(): Promise<SettingsView | null>;
  resetCacheDir(): Promise<SettingsView>;
  clearCache(scope: ClearScope): Promise<Cleared>;
}

const notConnected = () => Promise.reject(new Error("the core is not connected"));

export const tauriBackend: Backend = tauri.isTauri()
  ? {
      connected: true,
      appInfo: tauri.appInfo,
      listZones: tauri.listZones,
      aircraftDbStatus: tauri.aircraftDbStatus,
      retryAircraftDb: tauri.retryAircraftDb,
      openLogFolder: tauri.openLogFolder,
      openAboutLink: tauri.openAboutLink,
      onAircraftDb: tauri.onAircraftDb,
      resolveAircraft: tauri.resolveAircraft,
      checkWindow: tauri.checkWindow,
      importWindows: tauri.importWindows,
      generate: tauri.generate,
      forgetRow: tauri.forgetRow,
      saveArchive: tauri.saveArchive,
      saveReport: tauri.saveReport,
      settingsView: tauri.settingsView,
      setRetention: tauri.setRetention,
      chooseCacheDir: tauri.chooseCacheDir,
      resetCacheDir: tauri.resetCacheDir,
      clearCache: tauri.clearCache,
    }
  : {
      connected: false,
      appInfo: notConnected,
      listZones: notConnected,
      aircraftDbStatus: notConnected,
      retryAircraftDb: notConnected,
      openLogFolder: notConnected,
      openAboutLink: notConnected,
      onAircraftDb: () => Promise.resolve(() => {}),
      resolveAircraft: notConnected,
      checkWindow: notConnected,
      importWindows: notConnected,
      generate: notConnected,
      forgetRow: () => Promise.resolve(),
      saveArchive: notConnected,
      saveReport: notConnected,
      settingsView: notConnected,
      setRetention: notConnected,
      chooseCacheDir: notConnected,
      resetCacheDir: notConnected,
      clearCache: notConnected,
    };
