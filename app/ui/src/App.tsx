import { useEffect, useState } from "react";
import { coreVersion } from "./tauri";

export default function App() {
  const [version, setVersion] = useState<string | null>(null);

  useEffect(() => {
    coreVersion()
      .then(setVersion)
      .catch(() => setVersion(null));
  }, []);

  return (
    <div className="app">
      <header className="panel">
        <h1>ALG</h1>
        <p className="subtitle">ADS-B Log Generator</p>
        <p className="tagline">Generate presentable flight track logs</p>
      </header>

      <section className="panel aircraft">
        <label htmlFor="aircraft">Tail Number / ICAO hex:</label>
        <input id="aircraft" type="text" disabled placeholder="Coming in P4" />
        <button type="button" disabled>
          Generate
        </button>
      </section>

      <section className="panel windows">
        <h2>Time Windows</h2>
        <p className="placeholder">Time-window rows arrive in P4.</p>
      </section>

      <footer className="panel footer">
        <p>Data sources: Contains data from adsb.lol, made available under ODbL 1.0.</p>
        <p className="muted">alg-core {version ?? "(not connected)"}</p>
      </footer>
    </div>
  );
}
