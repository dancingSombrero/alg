// The Settings panel: the cache folder, what it holds, the retention rules and
// clearing. See DESIGN.md, "Implementation, settings".

import { useEffect, useState } from "react";
import type { Backend } from "../backend";
import type { CacheUsage, ClearScope, Retention, SettingsView } from "../tauri";
import { bytesText } from "./format";

const AREAS: { key: "traces" | "index" | "aircraft_db" | "releases"; name: string }[] = [
  { key: "traces", name: "Traces" },
  { key: "index", name: "Indexes" },
  { key: "aircraft_db", name: "Aircraft database" },
  { key: "releases", name: "Release lists" },
];

const days = (n: number) => `${n} day${n === 1 ? "" : "s"}`;
const message = (e: unknown) => String(e instanceof Error ? e.message : e);

/** Bytes that can be cleared (development fixtures stay). */
const clearable = (u: CacheUsage) => u.total - u.fixtures;

function Usage({ u }: { u: CacheUsage }) {
  const total = clearable(u);
  return (
    <div className="usage">
      <p>
        <strong>{bytesText(total)}</strong> used, {days(u.days.length)} of flight data
        {u.free !== null && <> · {bytesText(u.free)} free on the drive</>}
      </p>
      <div className="usage-bar" aria-hidden="true">
        {total > 0 &&
          AREAS.filter((a) => u[a.key] > 0).map((a) => (
            <span
              key={a.key}
              className={`usage-${a.key}`}
              style={{ width: `${(u[a.key] / total) * 100}%` }}
            />
          ))}
      </div>
      <ul className="usage-key">
        {AREAS.map((a) => (
          <li key={a.key}>
            <span className={`usage-swatch usage-${a.key}`} /> {a.name} {bytesText(u[a.key])}
          </li>
        ))}
      </ul>
    </div>
  );
}

/** A rule's number, or null when it is off or not a whole number above 0. */
const positive = (text: string) => (/^[1-9]\d{0,6}$/.test(text.trim()) ? Number(text) : null);

function RetentionForm({
  value,
  disabled,
  onSave,
}: {
  value: Retention;
  disabled: boolean;
  onSave: (r: Retention) => void;
}) {
  const [sizeOn, setSizeOn] = useState(value.max_bytes !== null);
  const [size, setSize] = useState(String(Math.max(1, Math.round((value.max_bytes ?? 5e8) / 1e6))));
  const [ageOn, setAgeOn] = useState(value.max_age_days !== null);
  const [age, setAge] = useState(String(value.max_age_days ?? 180));
  const valid = (!sizeOn || positive(size) !== null) && (!ageOn || positive(age) !== null);
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        onSave({
          max_bytes: sizeOn ? positive(size)! * 1e6 : null,
          max_age_days: ageOn ? positive(age) : null,
        });
      }}
    >
      <p className="setting-line">
        <label>
          <input type="checkbox" checked={sizeOn} onChange={(e) => setSizeOn(e.target.checked)} />{" "}
          Keep the cache under
        </label>{" "}
        <input
          aria-label="Largest cache size in MB"
          inputMode="numeric"
          value={size}
          disabled={!sizeOn}
          onChange={(e) => setSize(e.target.value)}
        />{" "}
        MB
      </p>
      <p className="setting-line">
        <label>
          <input type="checkbox" checked={ageOn} onChange={(e) => setAgeOn(e.target.checked)} />{" "}
          Remove days not used for
        </label>{" "}
        <input
          aria-label="Days without use"
          inputMode="numeric"
          value={age}
          disabled={!ageOn}
          onChange={(e) => setAge(e.target.value)}
        />{" "}
        days
      </p>
      {!valid && <p className="run-error">Enter a whole number above 0.</p>}
      <button type="submit" disabled={disabled || !valid}>
        Save rules
      </button>{" "}
      <span className="muted">
        Applied after each generation and when ALG starts, least recently used days first.
      </span>
    </form>
  );
}

function Clear({
  u,
  disabled,
  onClear,
}: {
  u: CacheUsage;
  disabled: boolean;
  onClear: (s: ClearScope) => void;
}) {
  const [mode, setMode] = useState<"all" | "days" | null>(null);
  const [from, setFrom] = useState("");
  const [to, setTo] = useState("");
  const open = (m: "all" | "days") => {
    setMode(m);
    setFrom(u.days[0]?.day ?? "");
    setTo(u.days.at(-1)?.day ?? "");
  };
  const hit = u.days.filter((d) => from !== "" && to !== "" && from <= d.day && d.day <= to);
  const nothing = mode === "all" ? clearable(u) === 0 : hit.length === 0;
  return (
    <>
      <button type="button" disabled={disabled} onClick={() => open("all")}>
        Clear all…
      </button>{" "}
      <button type="button" disabled={disabled} onClick={() => open("days")}>
        Clear a date range…
      </button>
      {mode && (
        <div className="confirm" role="group" aria-label="Confirm clearing">
          {mode === "days" && (
            <p className="setting-line">
              From{" "}
              <input
                type="date"
                aria-label="First day to clear"
                value={from}
                onChange={(e) => setFrom(e.target.value)}
              />{" "}
              to{" "}
              <input
                type="date"
                aria-label="Last day to clear"
                value={to}
                onChange={(e) => setTo(e.target.value)}
              />{" "}
              (UTC days)
            </p>
          )}
          <p>
            {nothing
              ? "Nothing to remove."
              : mode === "all"
                ? `Remove all downloaded data (${bytesText(clearable(u))})? It is downloaded again when needed.`
                : `Remove ${days(hit.length)} (${bytesText(hit.reduce((n, d) => n + d.bytes, 0))})? They are downloaded again when needed.`}
          </p>
          <button
            type="button"
            className="danger"
            disabled={disabled || nothing}
            onClick={() => {
              setMode(null);
              onClear(mode === "all" ? { kind: "all" } : { kind: "days", from, to });
            }}
          >
            Remove
          </button>{" "}
          <button type="button" onClick={() => setMode(null)}>
            Cancel
          </button>
        </div>
      )}
    </>
  );
}

export default function Settings({
  backend,
  running,
  onCacheDir,
  onClose,
}: {
  backend: Backend;
  /** A generation is going: nothing can be changed. */
  running: boolean;
  onCacheDir: (dir: string) => void;
  onClose: () => void;
}) {
  const [view, setView] = useState<SettingsView | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<{ ok: boolean; text: string } | null>(null);

  useEffect(() => {
    let live = true;
    backend
      .settingsView()
      .then((v) => live && setView(v))
      .catch((e) => live && setNotice({ ok: false, text: message(e) }));
    return () => {
      live = false;
    };
    // Measured again when a generation ends.
  }, [backend, running]);

  const act = async (f: () => Promise<string | null>) => {
    setBusy(true);
    setNotice(null);
    try {
      const text = await f();
      if (text) setNotice({ ok: true, text });
    } catch (e) {
      setNotice({ ok: false, text: message(e) });
    } finally {
      setBusy(false);
    }
  };

  const switched = (v: SettingsView | null, old: string) => {
    if (!v) return null;
    setView(v);
    onCacheDir(v.usage.root);
    return v.usage.root === old
      ? null
      : `The cache is now in ${v.usage.root}. The old folder, ${old}, was left as it is.`;
  };

  const clear = (scope: ClearScope) =>
    act(async () => {
      const { removed, view: v } = await backend.clearCache(scope);
      setView(v);
      if (removed.failed.length > 0)
        throw new Error(`Some files could not be removed:\n${removed.failed.join("\n")}`);
      return `Removed ${days(removed.days)}, ${bytesText(removed.bytes)}.`;
    });

  const disabled = busy || running;
  return (
    <section className="panel settings" aria-labelledby="settings-title">
      <div className="windows-head">
        <h2 id="settings-title">Settings</h2>
        <button type="button" className="icon-button" aria-label="Close settings" onClick={onClose}>
          ✕
        </button>
      </div>
      {running && <p className="muted">Settings can be changed when the generation ends.</p>}
      {view && (
        <>
          <h3>Cache folder</h3>
          <p className="setting-line">
            <code>{view.usage.root}</code>{" "}
            <button
              type="button"
              disabled={disabled}
              onClick={() =>
                void act(async () => switched(await backend.chooseCacheDir(), view.usage.root))
              }
            >
              Change…
            </button>{" "}
            {view.custom_cache_dir && (
              <button
                type="button"
                disabled={disabled}
                onClick={() =>
                  void act(async () => switched(await backend.resetCacheDir(), view.usage.root))
                }
              >
                Use the default
              </button>
            )}
          </p>
          {view.note && <p className="row-warning">{view.note}</p>}
          <Usage u={view.usage} />
          <Clear u={view.usage} disabled={disabled} onClear={(s) => void clear(s)} />
          <h3>Limits</h3>
          <RetentionForm
            value={view.retention}
            disabled={disabled}
            onSave={(r) =>
              void act(async () => {
                setView(await backend.setRetention(r));
                return "Rules saved.";
              })
            }
          />
        </>
      )}
      {notice && (
        <p className={notice.ok ? "notice" : "notice notice-error"} role="status">
          {notice.text}
        </p>
      )}
    </section>
  );
}
