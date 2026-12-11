// Entry of the report page (report.html). The model is embedded in
// <script type="application/json" id="alg-report">; in development it can
// come from `?model=<url>` instead. `?tiles=none` (or data-tiles="none" on the
// script) draws no base map. In the app, `?job=N` is a report window opened
// for printing: the model comes from the `report_job` command, and the page
// reports back with `report_rendered` once it is ready (DESIGN.md, "PDF in the app").

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import ReportDocument from "./ReportDocument";
import { parseReport, type Report, type Tiles } from "./model";
import "./report.css";

async function load(): Promise<{ report: Report; tiles: Tiles }> {
  const params = new URLSearchParams(location.search);
  const el = document.getElementById("alg-report");
  const tiles: Tiles = (params.get("tiles") ?? el?.dataset.tiles) === "none" ? "none" : "osm";
  const job = params.get("job");
  if (job) {
    const { invoke } = await import("@tauri-apps/api/core");
    const model = await invoke<unknown>("report_job", { job: Number(job) });
    return { report: parseReport(model), tiles };
  }
  const url = params.get("model");
  const text = url ? await (await fetch(url)).text() : (el?.textContent ?? "");
  if (!text.trim()) throw new Error("no report model in the page");
  return { report: parseReport(JSON.parse(text)), tiles };
}

/** For a print job: tells the app once `data-ready` is set (or it failed). */
async function reportBack(error: string | null) {
  const job = new URLSearchParams(location.search).get("job");
  if (!job) return;
  const { invoke } = await import("@tauri-apps/api/core");
  if (!error) {
    const deadline = Date.now() + 90_000;
    while (document.body.dataset.ready !== "1" && Date.now() < deadline) {
      await new Promise((r) => setTimeout(r, 100));
    }
    // Give the last tiles a frame to paint.
    await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 100)));
  }
  await invoke("report_rendered", { job: Number(job), error });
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
    void reportBack(null);
  },
  (e: unknown) => {
    document.body.dataset.ready = "error";
    root.render(<p className="load-error">Cannot show the report: {String(e)}</p>);
    void reportBack(String(e));
  },
);
