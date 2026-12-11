# DEVELOPMENT ROADMAP


## General guidelines
- Development proceeds in phases, and on branches.
- Standard branching conventions: pull latest from main, create a feature branch, make commits, implement testing and await review, merge to main when ready.
- Branches are named `pN/<topic>` (e.g. `p2/bucket-index`). For now, finished branches are merged into main locally once their tests pass. Pull requests gated by CI will come in once the project matures.
- There can be multiple branches and merges into main within a phase, but no single branch should span the work across multiple phases without prior authorization and reasonable cause.
- Tests that hit the network (GitHub releases, aircraft DB) are opt-in (`#[ignore]` / a separate job), so CI stays fast, deterministic and light on GitHub. Default tests run against checked-in fixtures.

## Phases
Data retrieval is the main technical risk, so it is proven first. The core pipeline is built and tested through the CLI before any GUI, which lets the GUI be wired to real data straight away.

### P0) Retrieval spike (time-boxed, ~2 days)
CLI-only throwaway or proto code: resolve registration → hex, range-probe one day's archive, extract one trace, print a summary.
Exit: a real trace extracted for a known flight, with bytes transferred and timings recorded in the design doc.

### P1) App structure
Cargo workspace (`alg-core`, `alg-cli`) plus the Tauri app (`app/src-tauri`, `app/ui`). Build and clean scripts, test harness (cargo test, UI unit tests), lint/format (rustfmt, clippy, eslint/prettier), and CI on GitHub Actions (Windows/macOS/Linux builds). Documentation, and CLAUDE.md updated with the real commands.
Procure small fixture data: real extracted traces for a few known flights, a slice of the aircraft DB, and a recorded tar header region.
Exit: green CI; the tests and the empty app run.

### P2) Core pipeline
In `alg-core`, exercised via `alg-cli`:
- aircraft DB download/lookup, plus N-number → hex conversion
- release resolution (prod/staging selection, optional merge)
- bucket probing, the per-day index cache, and the streaming fallback
- time-window → UTC-day mapping and filtering
- leg and gap analysis, and the warning rules
- archive export (raw JSON, CSV, GeoJSON, KML, GPX, manifest, licence)

Exit: the CLI produces a correct archive zip for real windows, and fixture tests cover the filtering and warning rules.

#### P2 plan
Inputs from P0/P1 that shape this phase: the archive starts 2023-02-16; year repositories overlap around New Year; 2023 releases are one `.tar` and often have `-1` twins; the region order in the tar varies by day; probe stride must scale with archive size; buckets begin with a directory entry; GA transponders often never report `ground`; tar1090-db has no licence (recipe + cache only). Each year's `RELEASES.md` (~150 KB) lists every release with a rounded size, so release resolution needs no GitHub API calls (the unauthenticated limit is 60 requests an hour); exact part sizes come from each asset's `Content-Range` (see DESIGN.md, "P2 implementation").

Technical decisions (recommended):
- **HTTP and concurrency:** `reqwest` + `tokio` in `alg-core`. Tauri already runs tokio, and async gives cancellation and bounded concurrency without a thread pool of our own. The CLI uses a tokio runtime. Requests are capped at 4–8 in flight, with backoff on 429/403/5xx and an honest User-Agent.
- **Time zones:** `jiff` (IANA zones bundled, DST gaps and overlaps reported explicitly), rather than `chrono` + `chrono-tz`.
- **Progress:** a core `Progress` event type (stage, day N/M, bytes, warnings) sent over a channel. The CLI prints it; the Tauri shell forwards it to the UI in P4.
- **Network tests:** `#[ignore]`, plus a local in-process HTTP server in tests that serves synthetic tars with Range support, so probing and fallback are tested offline.

Branches, in dependency order (the three marked ∥ need only the trace model and can run in parallel with the first two):
1. `p2/aircraft`: N-number → hex (from the spike, with its edge cases), hex validation including `~` non-ICAO, aircraft DB download into the cache (conditional GET with ETag, refresh after 24 h), registration lookup, the mismatch check against the trace `r`. Tests: unit tests, plus slice-based tests that skip if the slice is not built.
2. `p2/retrieval`: `RELEASES.md` parsing and caching; release resolution (year repository plus neighbour near New Year, `-N` choice, larger of prod/staging, `.tar` vs `.tar.aa/.ab`); redirect resolution with re-resolve on expiry; the range client; tar header parsing; coarse probe with adaptive stride and extension; bisect; authoritative header walk; per-day index cache (`index/<day>/<tag>.json`); trace cache; streaming fallback. Tests: `fixtures/tar`, synthetic tars over the local server, ignored live tests.
3. ∥ `p2/windows`: window model (local time + IANA zone per bound), validation (end after start, ≤ 72 h, DST gap rejected, DST overlap needs a choice, ending within ~30 h warned, before 2023-02-16 rejected), UTC-day mapping with de-duplication across windows, point filtering.
4. ∥ `p2/analysis`: legs from `flags & 2`, airborne inference (not `ground` alone: also leg boundaries, ground speed, altitude change), in-window gaps > 10 min while airborne, clipped-flight detection, prod/staging disagreement, fallback-used flag, final status (green/amber/red/error) with warning texts. Tests on the four trace fixtures, with windows chosen to clip and not clip.
5. ∥ `p2/export`: CSV, GeoJSON, KML, GPX, `manifest.json` (aircraft, window, sources with asset URLs and SHA-256, warnings, tool version), `LICENSE-ODbL.txt`, raw traces unaltered; single and combined zip layouts. Golden-file tests from fixtures.
6. `p2/cli-fetch`: `alg fetch --reg/--hex --from --to --tz [--to-tz] [--source] [--merge] --out`, multiple windows, progress output, exit codes. End-to-end check against real windows (ignored test plus a manual run recorded here).

Exit check: `alg fetch` for N3731T on windows covering 2026-12-08 (one leg, one clipped, one spanning two UTC days) produces archives whose manifests, hashes and warnings match expectations.

Exit check run (2026-12-11, `p2/cli-fetch`):

```
alg fetch --reg N3731T --tz America/New_York \
  --from "2026-12-08 11:00" --to "2026-12-08 15:00" \
  --from "2026-12-08 08:00" --to "2026-12-08 10:00" \
  --from "2026-12-08 15:30" --to "2026-12-08 22:00" --out <dir> --json
```

| Window (UTC) | Status | Summary | Warnings | Raw traces |
|---|---|---|---|---|
| 12-08 16:00–20:00 | green | 1045 points, 1 leg, 177 min airborne | none | 12-08 prod (`170a8d2d…`, as `fixtures/traces`) |
| 12-08 13:00–15:00 | amber | 633 points, 1 leg, 120 min airborne | clipped start, clipped end | 12-08 prod |
| 12-08 20:30–12-09 03:00 | amber | 1967 points, 2 legs, 265 min airborne | clipped end (the next leg, from 00:46, is airborne at 03:00) | 12-08 prod, 12-09 prod (`28105299…`) |

Exit status 0; three window zips plus `N3731T_20261208T1300Z_20261209T0300Z_combined.zip`. Every SHA-256 in every manifest (window and combined) matched its file, Python's `zipfile.testzip()` passed, and the 12-08 raw trace is byte-identical to the fixture. 12-08 was already cached (0 requests); 12-09 took 607 requests, 48.7 MB. A cold-cache run of the ignored test (`cargo test -p alg-cli --test fetch_live -- --ignored`) took 15 s. Also checked by hand: exit 3 for an aircraft absent that day, exit 4 for `--source test` (no such release), exit 1 with a `--fold` hint for 01:30 on 2026-11-01 in New York, exit 2 for `--merge` with `--source`.

### P3) Report
HTML track log report (header, map, altitude/airspeed profile, data sources and attribution), PDF export, and the combined report (summary table page + per-window pages). Rendered from fixtures.
Exit: one-page PDF and combined PDF reviewed and approved.

#### P3 plan
Inputs from P2 that shape this phase: everything a report needs already exists per window in `alg_core::fetch::WindowOutcome` (window with local and UTC bounds, sources with asset URLs and SHA-256, analysis with in-window points, phases, legs, gaps and clipping, assessment with status, summary and warnings) plus the `Resolution` (hex, registration, type, description, `dbFlags`). Points carry barometric altitude (below zero on the ground, absent while `ground` is reported), geometric altitude, ground speed and IAS where reported, the inferred phase and the leg. A busy day is ~3,000 points per aircraft, so the page can draw every point without downsampling. The fixtures cover a B738 multi-leg day (N3731T, 2026-12-08 and 2026-12-01), a 2023 day (2023-09-15) and a GA DV20 with no ground reports (N269AS, 2026-12-08). The Tauri CSP already allows `https://tile.openstreetmap.org` images. Time-zone handling lives in Rust (jiff), not in the UI.

Technical decisions (recommended):
- **How the report gets its data:** a versioned **report model** (`"format": "alg-report/1"`) built by a new `alg_core::report` module from `WindowOutcome` + `Resolution`, serialised as JSON. The core does everything zone- or rule-dependent: formatted header lines (local and UTC bounds, generation time in the start-bound zone), legs with labels, per-point series (UTC ms, lat, lon, baro, geom, gs, ias, leg, phase), gaps, time ticks in the window's local zone (so map and profile share them), sources and the attribution text. The UI only draws. The same model is the seam for fixtures (golden JSON), the CLI and, in P4, the Tauri commands. A combined model is a list of window models plus the summary rows.
- **Renderer:** React + TypeScript in `app/ui/src/report/`, built as a second Vite entry (`report.html`). The page reads the model from an embedded `<script type="application/json" id="alg-report">`, so one file works in the webview, standalone and in tests.
- **Map: Leaflet** (BSD-2) with OSM raster tiles and the "© OpenStreetMap contributors" attribution, the track drawn as SVG polylines. Over MapLibre GL: no WebGL canvas to capture when printing (MapLibre needs `preserveDrawingBuffer` and still prints a bitmap), the track stays vector in the PDF, and it is far smaller. The map is static in the report (fit to the track, no interaction needed). The tile URL is a setting, and a **no-tiles mode** (plain background, graticule, the track) is used by tests and fixture renders so nothing hits the network; the review PDFs are rendered once with real tiles, a few dozen tiles, within OSM's tile usage policy.
- **Profile chart: Observable Plot** (ISC, SVG) over uPlot (canvas). SVG prints as vector at any zoom, a few thousand points are well within its range. Altitude and speed are two stacked panels on one time axis (built in `p3/report-page`: no second y-axis); baro altitude solid, geometric dotted, ground speed solid and IAS dotted; gaps break the lines; leg boundaries marked and labelled as on the map.
- **Shared time and colour:** one sequential colour scale over the window's time (CVD-safe, from the dataviz palette), applied to the map track and to a time strip under the profile, with the same local-time ticks on both. Legs are labelled `L1`, `L2`, … at their first point on the map and at their start on the profile.
- **Page:** one page per window, **US Letter portrait** with print CSS that also fits A4 (shrink-to-fit inside a fixed content box). Combined report: summary table page(s), then one page per window with `break-before: page`, the summary's page numbers computed from the page order.
- **PDF path:** the report HTML is printed by Chromium in both places: in the app (P4 wires it), WebView2 `PrintToPdf` through `webview2-com` on Windows and the system print dialog elsewhere; for fixtures and the CLI, `msedge`/`chrome --headless --print-to-pdf` on the standalone HTML (`scripts/report.ps1`/`.sh`), which is the same engine as WebView2. Headless rendering waits for a `data-ready` flag the page sets once the map tiles and chart are done.
- **Standalone HTML:** the report entry is built into a single self-contained file (JS and CSS inlined) and the model JSON is injected at the placeholder. `alg-core` stays free of UI assets: the CLI writes the model JSON, and a small Node script (`npm run report`) does the injection and calls headless Chromium; in P4 the Tauri shell injects into the same bundled template.
- **Nearest airport** (combined summary, "if available"): not in P3. The summary shows first/last positions as coordinates. OurAirports (public domain) can be added later as a cached download, like the aircraft DB.
- **Tests:** golden report-model JSON from the fixtures (`fixtures/golden/report/`); vitest + Testing Library for the header, sources, summary table and page breaks on the golden models, rendered in no-tiles mode; a scripted fixture render to PDF that is not part of `check.ps1` (it needs a local Chromium).

Branches, in dependency order:
1. `p3/report-model`: `alg_core::report` (single and combined models, local-time ticks, header strings, gaps and leg labels), `alg report` in the CLI over local trace files (like `alg analyse`, with `--hex`/`--reg` from the trace when the DB slice is absent) and `alg fetch --report` writing `<name>.report.json` beside each zip. Golden model JSON for the fixture windows.
2. `p3/report-page`: the single-window page: header, Leaflet map (tiles / no-tiles), Observable Plot profile, shared colour and ticks, sources and attribution, `dbFlags`, status and warnings, print CSS. Vitest on the golden models.
3. `p3/report-combined`: summary page (window local and UTC, legs, first/last position, airborne time, max altitude, status and warnings, page number) followed by the window pages.
4. `p3/report-export`: the single-file standalone build, model injection, `npm run report` and `scripts/report.ps1`/`.sh` (headless Chromium → PDF, waiting for `data-ready`), and the fixture renders for review.

Exit check: from fixtures only, render (a) the one-page PDF for N3731T, 2026-12-08 16:00–20:00 UTC (green, one leg), and (b) the combined PDF for N3731T with three windows: 2026-12-08 16:00–20:00 (green), 2026-12-08 13:00–15:00 (amber, clipped both ends) and 2026-12-01 13:30–2026-12-02 00:00 (green, two legs, ~7 h airborne). Both are sent to the user, who reviews and approves them; the approval is recorded here.

Exit check run (2026-12-11, local `main` at `d284b39`): `scripts/report.ps1` rendered both from the fixtures via `alg report` (America/New_York, so the pages show local and UTC times) and headless Edge, into `.cache/report/`:

| PDF | Pages | Windows (local, EST) | Result |
|---|---|---|---|
| `N3731T_single.pdf` | 1, unnumbered | 12-08 11:00–15:00 | green, 1 leg |
| `N3731T_combined.pdf` | 4: summary, then one per window, "Page N of 4" centred in the bottom margin | 12-08 11:00–15:00; 12-08 08:00–10:00; 12-01 08:30–19:00 | green, 1 leg; amber, clipped both ends; green, 2 legs |

The user reviewed and approved both on 2026-12-11, after two requested changes made on the way: the printed pages call a window a *flight* (`p3/report-flights`), and the page number moved from the footer line to the centre of the bottom margin (`p3/report-page-number`).

### P4) GUI
Aircraft input with live resolution, time-window rows with IANA zone pickers and validation (including DST edge cases), progress bars driven by core progress events (stages, colours, tooltips), and per-row and combined Page/Archive actions. Wired to the real core.
Exit: end-to-end generation from the GUI for single and multiple windows.

### P5) Cache management & polish
Cache settings panel (usage, available space, size/age retention, clear all or by date range), error UX, packaging and code signing, and a release workflow.
Exit: an installable release artifact.
