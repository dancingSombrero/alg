// Entry of the report page (report.html). The model is embedded in
// <script type="application/json" id="alg-report">; in development it can
// come from `?model=<url>` instead. `?tiles=none` (or data-tiles="none" on the
// script) draws no base map.

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import ReportDocument from "./ReportDocument";
import { parseReport, type Report, type Tiles } from "./model";
import "./report.css";

async function load(): Promise<{ report: Report; tiles: Tiles }> {
  const params = new URLSearchParams(location.search);
  const el = document.getElementById("alg-report");
  const tiles: Tiles = (params.get("tiles") ?? el?.dataset.tiles) === "none" ? "none" : "osm";
  const url = params.get("model");
  const text = url ? await (await fetch(url)).text() : (el?.textContent ?? "");
  if (!text.trim()) throw new Error("no report model in the page");
  return { report: parseReport(JSON.parse(text)), tiles };
}

const root = createRoot(document.getElementById("root")!);
load().then(
  ({ report, tiles }) => {
    document.title = `${report.aircraft.title} · track log`;
    root.render(
      <StrictMode>
        <ReportDocument report={report} tiles={tiles} />
      </StrictMode>,
    );
  },
  (e: unknown) => {
    document.body.dataset.ready = "error";
    root.render(<p className="load-error">Cannot show the report: {String(e)}</p>);
  },
);
