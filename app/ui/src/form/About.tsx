// The About box: versions, licences and the sources' notices.

import { useState } from "react";
import type { Backend } from "../backend";
import type { AboutLink, AppInfo } from "../tauri";

export default function About({
  backend,
  info,
  onClose,
}: {
  backend: Backend;
  info: AppInfo | null;
  onClose: () => void;
}) {
  const [error, setError] = useState<string | null>(null);
  const open = (to: AboutLink) => {
    setError(null);
    backend
      .openAboutLink(to)
      .catch((e) => setError(`Could not open it: ${String(e instanceof Error ? e.message : e)}`));
  };
  const link = (to: AboutLink, text: string) => (
    <button type="button" className="link" onClick={() => open(to)}>
      {text}
    </button>
  );
  return (
    <section className="panel about" aria-labelledby="about-title">
      <div className="windows-head">
        <h2 id="about-title">About ALG</h2>
        <button type="button" className="icon-button" aria-label="Close about" onClick={onClose}>
          ✕
        </button>
      </div>
      <p>
        ADS-B Log Generator {info?.version ?? ""}
        {info?.webview && <span className="muted"> · web view {info.webview}</span>}
      </p>
      <p>
        © 2026 The alg contributors. Licensed under MIT or Apache-2.0, at your option.{" "}
        {link("homepage", "Project page")} · {link("notices", "Third-party notices")}
      </p>
      <p>
        Flight data: contains data from {link("adsb_lol", "adsb.lol")}, made available under the{" "}
        {link("odbl", "Open Database License (ODbL) 1.0")}.
      </p>
      <p>Maps: © {link("open_street_map", "OpenStreetMap contributors")}, under the ODbL.</p>
      {error && (
        <p className="run-error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}
