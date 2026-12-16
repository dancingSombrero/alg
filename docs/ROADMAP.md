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
- **PDF path:** the report HTML is printed by Chromium in both places: in the app (P4 wires it; see the P4 change below); for fixtures and the CLI, `msedge`/`chrome --headless --print-to-pdf` on the standalone HTML (`scripts/report.ps1`/`.sh`), which is the same engine as WebView2. Headless rendering waits for a `data-ready` flag the page sets once the map tiles and chart are done.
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

#### P4 plan
Inputs from P2/P3 that shape this phase: the whole pipeline exists in `alg-core` and is driven by `alg fetch` in five steps (ensure the aircraft DB, resolve the aircraft, parse the windows, `fetch_days` over the union of UTC days, `assemble` per window), so the GUI needs no new retrieval logic. Progress is a core `Progress` stream per *day* and release (stage, transfer totals, warnings), while the GUI shows one bar per *window*, and windows share days. Time-zone work (parsing, DST gaps and overlaps, UTC days) is in Rust (jiff with the bundled tzdb, which can list every zone). The report page is already the second entry of the app's Vite build, and the standalone HTML template plus `injectModel` exist in `app/ui/src/report/`. The app has only `core:default` permissions, and its CSP allows `'self'`, IPC and OSM tiles. Tauri is 2.11.6 on wry 0.55 / `webview2-com` 0.38.

Technical decisions (recommended):
- **A core job API, so the shell stays thin.** A new `alg_core::job` module runs one generation: given the resolution and a list of windows (each with the row's id), it fetches the union of days once, assembles each window, and turns day-level `Progress` into **per-window progress** (stage label "resolving → indexing day N/M → fetching → analysing", a 0–1 fraction over the window's days, bytes so far; a shared day advances every window that covers it). The CLI keeps working as is. Tested offline with the existing in-process test server.
- **Validation and zones from Rust.** A `validate_window` command returns the UTC bounds, length, UTC days and warnings, or a structured error per bound (unknown zone, DST gap, too long, end before start, no archive, starts in the future). A DST overlap returns both candidate instants, and the row asks "earlier (EDT) / later (EST)". `list_zones` returns jiff's bundled IANA names, and the default zone is the system's (`TimeZone::system()`). The UI never does time-zone arithmetic.
- **Commands and events.** Tauri commands: `aircraft_db_status`/`ensure_aircraft_db` (on startup, in the background), `resolve_aircraft` (debounced ~300 ms in the UI: N-numbers and hex resolve without the DB, other registrations need it), `validate_window`, `list_zones`, `generate` (streams per-window progress over a Tauri `ipc::Channel`, returns each window's status, summary and warnings), `report_model` and `save_archive`. The outcomes stay in Rust app state, keyed by row id, so later actions (pages, archives, combined) reuse them without fetching again. Editing a completed row or the aircraft drops its outcome.
- **Rows and Generate**, as DESIGN.md describes: Generate is enabled once the aircraft resolves and at least one row is valid; it processes only rows that have no successful outcome (green or amber), so pressing it again after adding rows fetches only the new ones, and red or error rows are retried. One generation runs at a time; there is no cancel in P4 (closing the app stops it).
- **Inputs.** Date and time with the native `datetime-local` input (minute steps; parsed in Rust, so a typed value works too); the zone with a searchable combobox over the IANA list (type "new y" → `America/New_York`); the end zone follows the start zone until changed.
- **Progress bar.** Grey while filling, then green / amber / red, or grey with an error icon; colour is never alone (icon and stage or status word beside it, as on the report). The tooltip lists the stage detail while running and the summary or warnings when done (the same texts as the CLI and the manifest).
- **Saving files.** `tauri-plugin-dialog` (MIT/Apache, the official plugin) for the save dialog; Rust writes the file, so no file-system permission is given to the webview. Default names follow the CLI (`N3731T_20261208T1600Z_20261208T2000Z.zip`, `…_combined.zip`, and `.pdf`/`.html` alike). Page icon: PDF or HTML; Archive icon: the zip (one option for now). The top icons act on every successful row, in row order.
- **HTML export.** The UI injects the model into the standalone report template (built by `build:report` and served as an app asset) with the existing `injectModel`, and Rust writes it. The report numbers flights in row order.
- **PDF export.** *Changed during P4 (user decision, 2026-12-11):* the first version printed a hidden report window with WebView2 `PrintToPdf`, which needs `unsafe` COM calls. Instead, the app prints the standalone report page with headless Edge or Chrome over the DevTools protocol, as `npm run report` does for P3 (Letter, 0.4 in margins, backgrounds, no browser header/footer, so the CSS page-number margin boxes apply). Saved PDFs and HTML pages then open in the system's default viewer. No report windows, no print dialog, and `unsafe_code` stays forbidden.
- **Tests:** Rust tests for `alg_core::job` (progress mapping, shared days, retry of failed rows) and for the window validation output; vitest with Tauri's `mockIPC` for the form (enable rules, DST choice, zone search), progress states and the action menus. PDF printing needs a real browser: an `#[ignore]`d test prints a page with the installed Edge or Chrome, and the exit check covers the app.

Branches, in dependency order:
1. `p4/job`: `alg_core::job` (per-window progress, shared days, outcomes by row id) and the structured window validation and zone list. The CLI is unchanged.
2. `p4/commands`: the Tauri commands and channel, app state, aircraft DB on startup, `save_archive` with the dialog plugin, capabilities.
3. `p4/form`: aircraft field with live resolution, window rows (date-time, zone combobox, add and delete, validation messages, DST choice), Generate rules, footer with data sources and DB status.
4. `p4/progress`: progress bars, colours, icons, tooltips; per-row and top Page/Archive menus; re-generate only new or failed rows.
5. `p4/pdf`: `report_model`, PDF and HTML export. Then `p4/pdf-headless`: PDF through headless Edge/Chrome instead of WebView2 `PrintToPdf`, and saved reports open in the default viewer.

Exit check: in the built app (`scripts/build.ps1`), against the live archive: N3731T with (a) one window, 2026-12-08 11:00–15:00 America/New_York → green; save its PDF, HTML and zip; (b) then add 08:00–10:00 and 15:30–22:00 the same day and press Generate again → only the two new rows fetch (amber, amber); save the combined PDF and combined zip. Every SHA-256 in the zips' manifests matches its file, and the raw traces match the CLI's for the same windows. A DST-overlap time (2026-11-01 01:30 New York) shows the earlier/later choice. The user reviews the app and the saved files and approves; the result is recorded here.

Exit check run (2026-12-11 to 12-12): the user ran the check above in the built app. All 23 SHA-256s in the saved zips' manifests matched their files, the four raw traces were byte-identical to `alg fetch`'s for the same windows, and the DST-overlap time offered earlier/later (a 01:30 EDT start printed as 05:30Z). Changes requested along the way, all merged into local `main`:
- `p4/browser-exit`, `p4/report-fit`: headless Edge closes cleanly and frees its profile; the report page fits the map and charts before drawing.
- `p4/html-tiles`: saved HTML embeds its map tiles (OpenStreetMap refuses `file://` pages, which send no Referer).
- `p4/sources-compact`, `p4/profile-combined`: one line per data source, and altitude and speed on one chart (speed on the right axis), so the map gets the room.
- The polish in `docs/POLISH.md`: `p4/report-header` (four-line headers, "Timeframe" column, trimmed notes), `p4/warning-text` (shorter warnings in terms of the timeframe), `p4/report-plots` (plots trimmed to the first..last point, thousands on the altitude axis, green ground speed, shorter map facts), `p4/csv-import` (Import CSV… in the app and `--windows-csv` in the CLI, with zone abbreviations checked against the date; a recent window with no release yet is red "not published yet"), and `p4/direct-save` (saved files written in one write, so Windows' ransomware protection warns once per save, not several times).

The CSV regression run (`alg fetch --reg … --windows-csv timeframes.csv --report`, a 12-line file) gave 11 windows with data (5 green, 6 amber) and the most recent row red "not published yet", exit 3; the combined report rendered on 13 pages. The user approved P4 on 2026-12-12.

### P5) Cache management & polish
Cache settings panel (usage, available space, size/age retention, clear all or by date range), error UX, packaging and code signing, and a release workflow.
Exit: an installable release artifact.

#### P5 plan
Inputs from P1–P4 that shape this phase: the cache layout is version 1, with the UTC day at the top of `index/` and `traces/` (so a date range is whole directories) and `fixtures/` kept apart; the app takes its cache from `ALG_CACHE_DIR` or the OS cache directory and has no settings yet. Errors reach the UI as plain text (a row's summary, "Generation failed: …", the save notice). The app bundles as MSI and NSIS on Windows (verified by hand) and builds on macOS and Linux in CI (not installed or run there). The icons are still the P1 placeholders, the version is 0.1.0, nothing is signed, and local `main` is ahead of `origin` (merges stay local until the user says otherwise).

Decisions (user, 2026-12-15):
- **Code signing:** not yet. Releases are unsigned, the SmartScreen "More info → Run anyway" step is documented, and signing is wired in so it can be switched on later from secrets (Azure Trusted Signing or a CA certificate; macOS needs an Apple Developer account).
- **Version:** `0.2.0`.
- **Icon:** an original, simple icon (an aircraft track over a log page), generated into every size with `tauri icon`.
- **Publishing:** the release workflow runs on GitHub when a `v*` tag is pushed. Pushing `main` and the tag stays the user's own step; the exit check is met locally.

Technical decisions (recommended):
- **Cache operations in `alg-core`** (`cache::usage`, `cache::clear`, `cache::prune`), so the CLI and the app share them. Usage: total bytes, bytes by area (aircraft DB, release lists, indexes, traces, fixtures) and by UTC day, the oldest and newest day, and the free space on the cache's volume (the `fs4` crate, MIT/Apache). Clear: everything except `fixtures/`, or a UTC date range (whole day directories, both `index/` and `traces/`). Clearing never runs during a generation, and the layout files and `CACHEDIR.TAG` stay.
- **Retention.** Off by default (the cache is MB-scale). Two optional rules, applied after each generation and at start-up: a size cap (drop the least recently *used* days until under it) and an age limit (drop days not used for N days). "Used" is a per-day marker (`index/<day>/.used`, its modification time) touched whenever a day is read or fetched, so a 2023 day the user still looks at is kept. The aircraft DB and release lists are never pruned (they refresh themselves).
- **CLI.** `alg cache info` (usage as text or `--json`), `alg cache clear [--from YYYY-MM-DD --to YYYY-MM-DD]` (asks to confirm unless `--yes`), `alg cache prune [--max-size 500MB] [--max-age 180d]`.
- **App settings.** A settings file in the app's config folder (`settings.json`: cache folder, retention), read at start-up. A Settings panel (a gear button in the header): the cache folder (change, or reset to default; a new folder takes effect at once when no run is going, and the old one is left in place, with a note), usage with a bar by area and the free space, the retention rules, and "Clear all…" / "Clear a date range…" with a confirmation that says how much will be removed. Precedence stays as DESIGN.md says: the app's setting, then `ALG_CACHE_DIR`, then the OS default.
- **Error UX.** Core errors get a kind (offline or DNS, timeout, GitHub rate limit with its reset time, HTTP 5xx, no release yet, disk full or permission denied, archive layout changed), and the app shows a short sentence and what to do (retry later, check the connection, choose another folder). Saves into a folder Windows' ransomware protection guards get that hint. "No Edge or Chrome found" on Save PDF suggests Save HTML. A failed aircraft DB download gets a Retry button. A log file (rotated, in the app's log folder) records errors and run summaries, and the footer has "Open log folder".
- **Packaging.** Version and icon as above; bundle metadata (publisher, copyright, description, homepage, licence); NSIS installs per user (no admin prompt), the MSI per machine; WebView2 through the bootstrapper. The installer ships the `alg` CLI beside the app. An About box shows the versions, the licences (MIT OR Apache-2.0), the adsb.lol ODbL and OpenStreetMap notices, and a generated third-party notices file (`cargo-about` for Rust crates and the npm licence list for the UI, both dev tools, not committed binaries). Uninstalling leaves the cache, and the installer says where it is.
- **Signing hook.** `bundle.windows.signCommand` runs a script that signs when signing secrets are set and does nothing otherwise, so local and unsigned builds keep working.
- **Release workflow.** `scripts/release.ps1` builds from a clean tree: installers, a CLI zip per platform it can build, `THIRD-PARTY-NOTICES`, and `SHA256SUMS`, into `target/release-artifacts/v<version>/`. `.github/workflows/release.yml` runs on a `v*` tag: the same build on Windows, macOS and Linux (`tauri-apps/tauri-action`), signing when the secrets exist, and a **draft** GitHub Release with the artifacts and checksums for the user to publish. `docs/RELEASING.md` lists the steps.
- **Tests.** Core tests for usage, clear by range, prune by size and age, and that `fixtures/` and the layout files survive; CLI tests for `alg cache`; vitest for the Settings panel (confirmations, numbers), the error texts and the About box; a test that the settings file round-trips and a bad one falls back to defaults.

Branches, in dependency order:
1. `p5/cache-ops`: `alg_core::cache` usage, clear, prune and the per-day use marker; `alg cache info|clear|prune`.
2. `p5/settings`: the settings file, the Settings panel (cache folder, usage, retention, clearing), retention after runs and at start-up.
3. `p5/errors`: error kinds in the core, the app's texts and hints, DB retry, the log file.
4. `p5/packaging`: version, icon, bundle metadata, the CLI in the installer, About box, third-party notices, the signing hook.
5. `p5/release`: `scripts/release.ps1`, `release.yml` (draft release), `docs/RELEASING.md`.

Exit check: from a clean checkout of `main`, `scripts/release.ps1` produces the Windows installers, the CLI zip, the notices and `SHA256SUMS`. On this machine: install with the NSIS installer (no admin prompt), start ALG from the Start menu, generate N3731T for 2026-12-08 11:00–15:00 America/New_York and save its PDF; the Settings panel shows the usage and the free space, clearing a date range removes exactly those days, and a size cap prunes the least recently used days; turn off the network and see the offline message; the About box shows the versions and notices; the CLI from the installer runs `alg cache info`; uninstall leaves the cache. The user reviews the installer, the app and the files and approves; the result is recorded here. If the user decides to publish, pushing a `v0.2.0` tag produces a draft GitHub Release with the same artifacts.

Exit check run (2026-12-15): from a fresh clone of `main` (cd81ff3), `scripts/release.ps1` produced the NSIS and MSI installers, the CLI zip, the third-party notices and `SHA256SUMS`, and all files matched their sums. On a copy of a real cache, the CLI cleared exactly the days in a date range, and a size cap pruned down to the limit. The user then ran the installed-app check on this machine and it passed. The user approved the icon and P5 on 2026-12-15. Nothing is published: `release.yml` has not run yet.

Differences from the plan:
- The product is called "ADS-B Log Generator" in the installers and the Start menu, because a per-user install of "ALG" would share the cache's folder (`%LOCALAPPDATA%\alg`).
- The third-party notices come from `app/scripts/notices.ts`, not `cargo-about`, so no tool needs installing.
- `release.yml` runs the same `npm run release` as the local script and makes the draft with `gh`, not `tauri-apps/tauri-action`.
- The message for GitHub's download limit has no reset time, because release downloads do not give one.
