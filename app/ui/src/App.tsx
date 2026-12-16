// The generator: aircraft → time windows → Generate, then pages and archives.
// See DESIGN.md, "Data Input" and "Implementation, the form".

import { useEffect, useReducer, useState } from "react";
import { tauriBackend, type Backend } from "./backend";
import type { AppInfo, DbInfo, WindowInput } from "./tauri";
import AircraftField from "./form/AircraftField";
import WindowRow from "./form/WindowRow";
import ProgressBar from "./form/ProgressBar";
import Actions, { type Save } from "./form/Actions";
import Settings from "./form/Settings";
import About from "./form/About";
import { archivedIds, canGenerate, done, initialState, reduce, rowsToSend } from "./form/state";

export default function App({ backend = tauriBackend }: { backend?: Backend }) {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [zones, setZones] = useState<string[]>([]);
  const [db, setDb] = useState<DbInfo | null>(null);
  const [dbVersion, setDbVersion] = useState(0);
  const [state, dispatch] = useReducer(reduce, "UTC", initialState);
  const [notice, setNotice] = useState<{ ok: boolean; text: string } | null>(null);

  const [settingsOpen, setSettingsOpen] = useState(false);
  const [aboutOpen, setAboutOpen] = useState(false);

  useEffect(() => {
    let live = true;
    backend
      .appInfo()
      .then((i) => {
        if (!live) return;
        setInfo(i);
        // The first row starts on the system zone.
        dispatch({ type: "edit", id: 1, patch: { start_zone: i.system_zone } });
      })
      .catch(() => undefined);
    backend
      .listZones()
      .then((z) => live && setZones(z))
      .catch(() => undefined);
    backend
      .aircraftDbStatus()
      .then((d) => live && setDb(d))
      .catch(() => undefined);
    const unlisten = backend.onAircraftDb((d) => {
      setDb(d);
      setDbVersion((v) => v + 1);
    });
    return () => {
      live = false;
      void unlisten.then((f) => f());
    };
  }, [backend]);

  const edit = (id: number, patch: Partial<WindowInput>) => {
    const row = state.rows.find((r) => r.id === id);
    if (row && done(row)) void backend.forgetRow(id);
    dispatch({ type: "edit", id, patch });
  };

  const importCsv = async () => {
    setNotice(null);
    try {
      const r = await backend.importWindows();
      if (!r) return;
      dispatch({ type: "import", inputs: r.windows });
      const n = r.windows.length;
      const read = `Imported ${n} window${n === 1 ? "" : "s"} from ${r.file}`;
      setNotice(
        r.errors.length === 0
          ? { ok: true, text: read }
          : {
              ok: false,
              text: `${read}; ${r.errors.length} line${r.errors.length === 1 ? "" : "s"} skipped:\n${r.errors.join("\n")}`,
            },
      );
    } catch (e) {
      setNotice({
        ok: false,
        text: `Import failed: ${String(e instanceof Error ? e.message : e)}`,
      });
    }
  };

  const remove = (id: number) => {
    void backend.forgetRow(id);
    dispatch({ type: "remove", id });
  };

  const generate = async () => {
    dispatch({ type: "start" });
    try {
      const results = await backend.generate(state.aircraft, rowsToSend(state), (event) =>
        dispatch({ type: "event", event }),
      );
      dispatch({ type: "done", results });
    } catch (e) {
      dispatch({ type: "failed", error: String(e instanceof Error ? e.message : e) });
    }
  };

  const save = async (ids: number[], combined: boolean, s: Save) => {
    setNotice(null);
    try {
      const path =
        s.kind === "archive"
          ? await backend.saveArchive(ids, combined)
          : await backend.saveReport(ids, combined, s.format);
      if (path) setNotice({ ok: true, text: `Saved ${path}` });
    } catch (e) {
      setNotice({
        ok: false,
        text: `Could not save: ${String(e instanceof Error ? e.message : e)}`,
      });
    }
  };
  const archived = archivedIds(state);

  return (
    <div className="app">
      <header className="panel app-header">
        <div>
          <h1>ALG</h1>
          <p className="subtitle">ADS-B Log Generator</p>
          <p className="tagline">Generate presentable flight track logs</p>
        </div>
        <button
          type="button"
          className="icon-button gear"
          aria-label="Settings"
          title="Settings"
          aria-expanded={settingsOpen}
          onClick={() => setSettingsOpen((o) => !o)}
        >
          ⚙
        </button>
      </header>

      {settingsOpen && (
        <Settings
          backend={backend}
          running={state.running}
          onCacheDir={(cache_dir) => setInfo((i) => i && { ...i, cache_dir })}
          onClose={() => setSettingsOpen(false)}
        />
      )}

      <section className="panel aircraft">
        <AircraftField
          backend={backend}
          value={state.aircraft}
          info={state.info}
          dbVersion={dbVersion}
          onText={(text) => dispatch({ type: "aircraft", text })}
          onInfo={(i) => dispatch({ type: "info", info: i })}
        />
        <button
          type="button"
          className="generate"
          disabled={!canGenerate(state)}
          onClick={() => void generate()}
        >
          {state.running ? "Generating…" : "Generate"}
        </button>
      </section>

      <section className="panel windows" aria-labelledby="windows-title">
        <div className="windows-head">
          <h2 id="windows-title">Time Windows</h2>
          <Actions
            what="combined"
            disabled={archived.length === 0 || state.running}
            onSave={(s) => void save(archived, true, s)}
          />
        </div>
        <ol className="window-rows">
          {state.rows.map((r, i) => (
            <WindowRow
              key={r.id}
              backend={backend}
              n={i + 1}
              input={r.input}
              check={r.check}
              zones={zones}
              disabled={state.running}
              status={
                <>
                  <ProgressBar row={r} n={i + 1} />
                  <Actions
                    what={`window ${i + 1}`}
                    disabled={!done(r) || state.running}
                    onSave={(s) => void save([r.id], false, s)}
                  />
                </>
              }
              onEdit={(patch) => edit(r.id, patch)}
              onCheck={(check) => dispatch({ type: "check", id: r.id, check })}
              onRemove={() => remove(r.id)}
            />
          ))}
        </ol>
        <button
          type="button"
          className="add-row"
          disabled={state.running}
          onClick={() => dispatch({ type: "add", zone: info?.system_zone ?? "UTC" })}
        >
          + Add window
        </button>
        <button
          type="button"
          className="add-row import-csv"
          disabled={state.running}
          title="Start date, time, zone, end date, time, zone per line, e.g. 1/15/2026,08:00,EST,1/15/2026,12:00,EST"
          onClick={() => void importCsv()}
        >
          Import CSV…
        </button>
        {notice && (
          <p className={notice.ok ? "notice" : "notice notice-error"} role="status">
            {notice.text}
          </p>
        )}
        {state.error && (
          <p className="run-error" role="alert">
            Generation failed: {state.error}
          </p>
        )}
      </section>

      {aboutOpen && <About backend={backend} info={info} onClose={() => setAboutOpen(false)} />}

      <footer className="panel footer">
        <p>Data sources: Contains data from adsb.lol, made available under ODbL 1.0.</p>
        <p className="muted" title={db?.detail ?? undefined}>
          {db?.text}
          {(db?.state === "unavailable" || db?.state === "stale") && (
            <>
              {" "}
              <button
                type="button"
                className="link"
                onClick={() => void backend.retryAircraftDb().catch(() => undefined)}
              >
                Retry
              </button>
            </>
          )}
        </p>
        <p className="muted">
          ALG {info?.version ?? "(not connected)"} ·{" "}
          <button
            type="button"
            className="link"
            aria-expanded={aboutOpen}
            onClick={() => setAboutOpen((o) => !o)}
          >
            About
          </button>
          {info && (
            <>
              {" "}
              · cache: {info.cache_dir} ·{" "}
              <button
                type="button"
                className="link"
                onClick={() =>
                  void backend
                    .openLogFolder()
                    .catch((e) => setNotice({ ok: false, text: `Could not open it: ${String(e)}` }))
                }
              >
                Open log folder
              </button>
            </>
          )}
        </p>
      </footer>
    </div>
  );
}
