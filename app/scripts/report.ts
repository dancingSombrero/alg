// Renders a report model (from `alg report` or `alg fetch --report`) to a
// standalone HTML file and, optionally, a PDF printed by headless Edge or
// Chrome (the engine of WebView2), driven over the DevTools protocol. With
// OSM tiles, the map tiles are embedded in the HTML (one headless render).
//
//   npm run build:report      (once, and after UI changes)
//   npm run report -- <model.json> [--html out.html] [--pdf out.pdf]
//                     [--tiles osm|none] [--paper letter|a4]
//
// The browser: $ALG_BROWSER, else Edge or Chrome in their usual places.

import { spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { parseArgs } from "node:util";
import {
  inlineAssets,
  injectModel,
  injectTiles,
  type TileSet,
} from "../ui/src/report/standalone.ts";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const TEMPLATE = join(APP, "ui/dist-report/report.html");
const READY_TIMEOUT_MS = 60_000;
const PAPER = { letter: [8.5, 11], a4: [8.27, 11.69] } as const;

function fail(msg: string): never {
  console.error(`report: ${msg}`);
  process.exit(1);
}

/** The single-file template: the built page with its JS and CSS inlined. */
export function template(): string {
  if (!existsSync(TEMPLATE))
    fail(`no report template at ${TEMPLATE}; run \`npm run build:report\` first`);
  const html = readFileSync(TEMPLATE, "utf8");
  return inlineAssets(html, (p) => readFileSync(resolve(dirname(TEMPLATE), p), "utf8"));
}

/** Candidate browsers, in order: $ALG_BROWSER, else Edge, then Chrome/Chromium. */
function browsers(): string[] {
  const env = process.env.ALG_BROWSER;
  if (env) return [env];
  const pf = process.env["ProgramFiles"] ?? "C:\\Program Files";
  const pf86 = process.env["ProgramFiles(x86)"] ?? "C:\\Program Files (x86)";
  const found = [
    join(pf86, "Microsoft/Edge/Application/msedge.exe"),
    join(pf, "Microsoft/Edge/Application/msedge.exe"),
    join(pf, "Google/Chrome/Application/chrome.exe"),
    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/usr/bin/microsoft-edge",
    "/usr/bin/google-chrome",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
  ].filter((c) => existsSync(c));
  if (found.length === 0)
    fail("no Edge or Chrome found; set ALG_BROWSER to a Chromium-based browser");
  return found;
}

/** A minimal DevTools protocol client over the browser's WebSocket. */
class Cdp {
  private next = 1;
  private pending = new Map<number, { ok: (v: unknown) => void; err: (e: Error) => void }>();
  private ws: WebSocket;
  /** Events received so far (method and params). */
  events: { method: string; params: unknown }[] = [];
  private constructor(ws: WebSocket) {
    this.ws = ws;
    ws.addEventListener("message", (ev) => {
      const msg = JSON.parse(String(ev.data)) as {
        id?: number;
        method?: string;
        params?: unknown;
        result?: unknown;
        error?: { message: string };
      };
      if (msg.method) this.events.push({ method: msg.method, params: msg.params });
      const p = msg.id === undefined ? undefined : this.pending.get(msg.id);
      if (!p) return;
      this.pending.delete(msg.id!);
      if (msg.error) p.err(new Error(msg.error.message));
      else p.ok(msg.result);
    });
  }
  static connect(url: string): Promise<Cdp> {
    return new Promise((ok, err) => {
      const ws = new WebSocket(url);
      ws.addEventListener("open", () => ok(new Cdp(ws)));
      ws.addEventListener("error", () => err(new Error(`cannot connect to ${url}`)));
    });
  }
  send<T>(method: string, params: object = {}, sessionId?: string): Promise<T> {
    const id = this.next++;
    this.ws.send(JSON.stringify({ id, method, params, sessionId }));
    return new Promise<T>((ok, err) =>
      this.pending.set(id, { ok: ok as (v: unknown) => void, err }),
    );
  }
  close() {
    this.ws.close();
  }
}

function launch(browser: string, profile: string): Promise<{ proc: ChildProcess; url: string }> {
  const proc = spawn(
    browser,
    [
      "--headless=new",
      "--disable-gpu",
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-extensions",
      "--disable-background-mode",
      // Edge otherwise relaunches itself under a compatibility layer: a second
      // headless browser on the same profile that is never closed.
      "--edge-skip-compat-layer-relaunch",
      "--remote-debugging-port=0",
      `--user-data-dir=${profile}`,
      "about:blank",
    ],
    { stdio: ["ignore", "ignore", "pipe"] },
  );
  return new Promise((ok, err) => {
    let buf = "";
    const timer = setTimeout(() => err(new Error("the browser did not start")), 30_000);
    proc.stderr!.on("data", (d: Buffer) => {
      buf += d.toString();
      const m = /DevTools listening on (ws:\/\/\S+)/.exec(buf);
      if (m) {
        clearTimeout(timer);
        ok({ proc, url: m[1]! });
      }
    });
    proc.on("error", err);
    proc.on("exit", (code) => err(new Error(`the browser exited (${code}): ${buf.trim()}`)));
  });
}

const TILE_URL = /^https:\/\/tile\.openstreetmap\.org\/(\d+\/\d+\/\d+)\.png$/;

/** Renders the page; prints it to `pdf` if given, and returns the OSM tiles
 * it loaded (to embed in the saved HTML, as the app does). */
async function render(
  htmlPath: string,
  pdf: { path: string; paper: keyof typeof PAPER } | null,
): Promise<TileSet> {
  const profile = mkdtempSync(join(tmpdir(), "alg-report-"));
  let started: { proc: ChildProcess; url: string } | undefined;
  for (const b of browsers()) {
    try {
      started = await launch(b, profile);
      break;
    } catch (e) {
      // Some installs hand off to a running instance and exit at once.
      console.error(`report: ${b}: ${(e as Error).message}; trying the next browser`);
    }
  }
  if (!started) fail("no browser could be started headless; set ALG_BROWSER");
  const { proc, url } = started;
  const cdp = await Cdp.connect(url);
  try {
    const { targetId } = await cdp.send<{ targetId: string }>("Target.createTarget", {
      url: "about:blank",
    });
    const { sessionId } = await cdp.send<{ sessionId: string }>("Target.attachToTarget", {
      targetId,
      flatten: true,
    });
    const version = (
      JSON.parse(readFileSync(join(APP, "package.json"), "utf8")) as { version: string }
    ).version;
    // OpenStreetMap's tile policy asks for an identifying User-Agent.
    await cdp.send(
      "Network.setUserAgentOverride",
      { userAgent: `alg/${version} report renderer (+https://github.com/dancingSombrero/alg)` },
      sessionId,
    );
    await cdp.send("Network.enable", {}, sessionId);
    await cdp.send("Page.navigate", { url: pathToFileURL(htmlPath).href }, sessionId);
    const deadline = Date.now() + READY_TIMEOUT_MS;
    let ready = "";
    while (Date.now() < deadline) {
      const r = await cdp.send<{ result: { value?: string } }>(
        "Runtime.evaluate",
        {
          expression: "document.body ? document.body.dataset.ready || '' : ''",
          returnByValue: true,
        },
        sessionId,
      );
      ready = r.result.value ?? "";
      if (ready) break;
      await new Promise((r) => setTimeout(r, 250));
    }
    if (ready !== "1")
      fail(
        ready === "error"
          ? "the page could not read the model"
          : "the page did not get ready in time",
      );
    const tiles = await cdp.send<{ result: { value?: string[] } }>(
      "Runtime.evaluate",
      {
        expression: "[...document.querySelectorAll('.map')].map(m => m.dataset.tiles || '')",
        returnByValue: true,
      },
      sessionId,
    );
    if (tiles.result.value?.includes("incomplete"))
      console.error("report: warning: some map tiles did not load");
    const tileSet: TileSet = {};
    for (const e of cdp.events) {
      if (e.method !== "Network.responseReceived") continue;
      const p = e.params as { requestId: string; response: { url: string; status: number } };
      const m = TILE_URL.exec(p.response.url);
      if (!m || p.response.status !== 200) continue;
      const body = await cdp.send<{ body: string; base64Encoded: boolean }>(
        "Network.getResponseBody",
        { requestId: p.requestId },
        sessionId,
      );
      tileSet[m[1]!] = body.base64Encoded ? body.body : Buffer.from(body.body).toString("base64");
    }
    if (!pdf) return tileSet;
    const [w, h] = PAPER[pdf.paper];
    const { data } = await cdp.send<{ data: string }>(
      "Page.printToPDF",
      {
        printBackground: true,
        paperWidth: w,
        paperHeight: h,
        marginTop: 0.4,
        marginBottom: 0.4,
        marginLeft: 0.4,
        marginRight: 0.4,
      },
      sessionId,
    );
    writeFileSync(pdf.path, Buffer.from(data, "base64"));
    return tileSet;
  } finally {
    // Browser.close, then wait for the exit; a kill is the fallback (a killed
    // browser's helpers can outlive it and lock the profile).
    await Promise.race([
      cdp.send("Browser.close").catch(() => {}),
      new Promise((r) => setTimeout(r, 5_000)),
    ]);
    cdp.close();
    await Promise.race([
      new Promise((r) => (proc.exitCode !== null ? r(null) : proc.once("exit", r))),
      new Promise((r) => setTimeout(r, 10_000)),
    ]);
    proc.kill();
    await new Promise((r) => setTimeout(r, 500));
    rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  }
}

async function main() {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      html: { type: "string" },
      pdf: { type: "string" },
      tiles: { type: "string", default: "osm" },
      paper: { type: "string", default: "letter" },
    },
  });
  const [modelPath] = positionals;
  if (!modelPath || positionals.length > 1)
    fail("usage: report <model.json> [--html F] [--pdf F] [--tiles osm|none] [--paper letter|a4]");
  if (values.tiles !== "osm" && values.tiles !== "none") fail("--tiles is osm or none");
  if (values.paper !== "letter" && values.paper !== "a4") fail("--paper is letter or a4");
  const model = JSON.parse(readFileSync(modelPath, "utf8")) as unknown;
  if ((model as { format?: string }).format !== "alg-report/1")
    fail(`${modelPath} is not a report model`);
  const base = modelPath.replace(/(\.report)?\.json$/i, "");
  const htmlPath = resolve(values.html ?? `${base}.html`);
  const page = injectModel(template(), model, values.tiles);
  writeFileSync(htmlPath, page);
  const paper: keyof typeof PAPER = values.paper;
  const pdf = values.pdf ? { path: resolve(values.pdf), paper } : null;
  if (values.tiles === "osm" || pdf) {
    // One render: print the PDF, and embed the map tiles in the HTML, since
    // OSM refuses tiles to a page opened from disk (no Referer).
    const tiles = await render(htmlPath, pdf);
    if (values.tiles === "osm") writeFileSync(htmlPath, injectTiles(page, tiles));
  }
  console.log(htmlPath);
  if (pdf) console.log(pdf.path);
}

await main();
