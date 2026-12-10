# Proposal: TBD resolutions and design/roadmap revisions

Status: **draft for review** (2026-12-09). Nothing in `DESIGN.md` or `ROADMAP.md` has been changed yet. Once the open decisions are settled, the accepted items get folded into those two files.

---

## 1. What the archives actually contain (verified)

Checked against `adsblol/globe_history_2025` (release `v2025.12.30-planes-readsb-prod-0`) and `globe_history_2026`:

| Fact | Detail |
|---|---|
| Release granularity | One GitHub release per **UTC day** per source: `vYYYY.MM.DD-planes-readsb-{prod,staging,mlatonly}-0`. Releases appear around 03:30–05:30 UTC the next day. |
| Size | About **3.2 GB per day** per source, split into `.tar.aa` (exactly 2,000,000,000 bytes) and `.tar.ab`. All of 2025 is about 2.1 TiB. |
| Container | A plain **uncompressed** tar. The member files are gzipped individually. |
| Layout | `./heatmap/*.bin.ttf` (about 760 MB, first in the tar), `./acas/`, licences, then `./traces/<last-2-hex>/trace_full_<icao>.json` (about 60k files, averaging about 40 KB each). |
| Ordering | Buckets (`traces/1c/`) are **contiguous** in the tar, but neither the buckets nor the files inside them are sorted (it is filesystem order). |
| Format | Your guess was right: it is the readsb [trace JSON](https://github.com/wiedehopf/readsb/blob/dev/README-json.md#trace-jsons). `timestamp` is 00:00 UTC of the day, and each point is `[secs_after_ts, lat, lon, alt\|"ground", gs, track, flags, vrate, details\|null, source, geom_alt, geom_rate, ias, roll]`. The header includes `r` (registration), `t` (type), `desc` and `dbFlags`. |
| Useful flags | `flags & 2` = **start of a new leg** (readsb's own takeoff/landing separation). `flags & 1` = stale position. |
| HTTP | Release assets honour **Range requests** (206). `adsb.lol/globe_history/...` is **not** publicly served (403). |
| Licence | **ODbL 1.0**, which requires attribution, and share-alike for derived *databases*. |

### Gap found: the archives are keyed by ICAO hex, not by tail number
Nothing in the archive can be searched by registration without opening every file. ALG needs a **registration → ICAO 24-bit hex** lookup before it searches:
- Primary source: [`wiedehopf/tar1090-db`](https://github.com/wiedehopf/tar1090-db), branch `csv`, file `aircraft.csv.gz` (about 9 MB, updated daily). It is the same database readsb uses to fill in `r`/`t`.
- US N-numbers map to hex **algorithmically** (A00001–ADF7C7), so they work offline and without the database.
- Registrations get re-assigned over time, and the database only reflects the present. **Verify** against the `r` field inside each trace and warn on a mismatch. Also let the user **enter the ICAO hex directly** as an override.

---

## 2. Key revision: partial retrieval instead of downloading whole archives

The design assumes each day's archive must be downloaded, which is what drives the heavy cache-management requirements. That isn't necessary:

1. Treat `.aa` + `.ab` as one virtual file (offsets continue across the split).
2. **Probe** the trace region with small Range requests (128 KB each) and look for 512-byte-aligned tar headers (`ustar` magic plus a valid checksum). Each hit tells you which bucket that region belongs to.
3. Bisect between probes to find the start and end offsets of the target bucket (`hex[-2:]`), which is about 1/256 of the trace region, roughly 10 MB.
4. Fetch that one range, walk its headers, and extract `trace_full_<hex>.json`.
5. Cache the **per-day bucket map** (256 offsets, a few KB) so later lookups on that day cost one ~10 MB request.

**Prototype result (today):** 40 probes spread evenly across a real archive found a bucket header in **40/40**, at about 0.19 s per probe sequentially. Rough cost estimate: **around 10–15 MB and under 30 s per aircraft-day, against 3.2 GB.**

Risks and mitigations:
- The approach depends on undocumented tar ordering. **Fallback:** a streaming full download that extracts only the matching member and never writes the 3.2 GB to disk.
- GitHub may throttle aggressive probing. Use a small concurrency cap (4–8), back off on 429/403, and send an honest User-Agent.
- Prod and staging can differ. Default to the **larger** of the two (that is the upstream README's advice). Offer an optional "merge prod + staging (+ mlatonly)" mode for gap filling, deduplicating points by timestamp.

### What this does to caching
The cache shrinks from terabytes to megabytes. Proposed cache contents:
- `index/<date>-<source>.json`: the bucket offset map.
- `traces/<date>/<hex>.json.gz`: the extracted raw member, byte-for-byte as published.
- `db/aircraft.csv.gz` plus a refresh timestamp.

The cache management UI from the design (usage display, size/age retention, clear by date range) still makes sense, but it becomes a simple settings panel rather than a core subsystem. I recommend **no database**: plain files keep the original bytes, which also makes "dataset furnished upon request" trivially provable. The "binary format / database" idea can be dropped.

---

## 3. Resolution for the language/architecture TBD

**Recommendation: Tauri 2 desktop app, with a Rust core and a React + TypeScript UI.**

```
alg/
  crates/alg-core/   Rust library: aircraft DB, release resolution, range/tar probing,
                     trace parsing, window filtering, leg/gap analysis, archive export
  crates/alg-cli/    Thin CLI over alg-core (used for spikes, tests, scripting)
  app/src-tauri/     Tauri shell: commands + progress events -> UI
  app/ui/            React + TS: input form, progress bars, report view
```

Why this fits:
- It is your preferred option, and it suits the workload: streaming HTTP Range, gzip and tar parsing are Rust's strong suit, and the installer is small (about 10 MB, no bundled Chromium).
- Keeping the core as a separate crate with its own CLI lets the data pipeline be built and tested **before** any GUI exists (see the roadmap changes below).
- The report is an HTML page rendered in the webview. The map is MapLibre GL or Leaflet with OSM raster tiles plus attribution; the profile chart uses uPlot or Observable Plot. On Windows (WebView2), "Save as PDF" goes through `PrintToPdf`; elsewhere it goes through the system print dialog. HTML export is the same page saved standalone.

Alternatives considered:
- **Python (FastAPI) backend + React in the browser:** fastest to prototype, but awkward to distribute as a desktop app.
- **Electron + Node:** works, but the installer is around 100 MB and the core advantage over Tauri is small.

---

## 4. Other design revisions (recommended)

**Input**
- Accept **ICAO hex** as well as a tail number. Show the resolved hex, type and description next to the field as soon as it resolves; that is your first validation signal.
- Use IANA time zones (`America/New_York`), not abbreviations. Default the end-bound zone to the start-bound zone. Handle DST gaps and overlaps: reject a non-existent local time, and ask which instance for an ambiguous one.
- Validation rules: end > start; a maximum window length (proposed: 72 h); a window that ends inside the last ~30 h gets a "data not published yet" warning; windows before 2020-ish get "no archive".
- A window maps to the set of UTC days it touches. Fetch each day once even when several windows share it.

**Progress and status**
- Make the per-row status richer than one bar: a stage label (resolving → indexing day N/M → fetching → analysing) plus a final colour. Keep the tooltip.
- Concrete rules for amber (warnings):
  - the aircraft is airborne (not `ground`, and not a leg boundary) within 10 min of either window bound, meaning the window probably clips a flight;
  - an in-window gap of more than 10 min while airborne;
  - a registration mismatch between the database and the trace `r`;
  - prod and staging disagree significantly;
  - the fallback full download was used.
- Use readsb's **leg flag** (`flags & 2`) to split and label legs on the report.
- Red means no trace for the hex on any covered day, or no points inside the window. Use a distinct state (grey with an icon) for **error**, such as network failure or a release not found, so it is not confused with "no data".

**Output**
- Report header: show times in the user's zone **and** UTC. Use ISO-8601 for the generation timestamp (`2026-02-20 20:59 EST`) rather than `02/20/2026`, which is ambiguous internationally.
- The profile chart should plot altitude (baro, with geometric as a dotted line where present) and ground speed, with IAS when present, on a shared time axis that is linked to the map (same colour scale or time ticks).
- Footer and data sources: list the exact release asset URLs **and the SHA-256 of each extracted trace member**, plus the ODbL attribution: "Contains data from adsb.lol, made available under ODbL 1.0".
- Archive output (zip), default contents: the raw `trace_full_<hex>.json` per day (unaltered, published bytes), the window-filtered data as CSV and GeoJSON (optionally KML), a `manifest.json` (sources, hashes, window, tool version), and `LICENSE-ODbL.txt`. ODbL share-alike applies to the filtered extract, so include the licence.

**Other**
- Include `dbFlags` in the report metadata (military/interesting/PIA/LADD), which is informational only.
- Add a CLI mode (`alg fetch --reg N12345 --from ... --to ... --tz ...`) for headless/batch use. It costs nothing because it is needed for testing anyway.

---

## 5. Roadmap revisions

The main change is to **de-risk data retrieval first**. It is the only real unknown, and in the current plan it is P4, after the GUI and report are built on assumptions.

| # | Phase | Contents | Exit criteria |
|---|---|---|---|
| P0 | **Retrieval spike** (time-boxed, ~2 days) | CLI-only: resolve reg → hex, range-probe one day, extract one trace, print summary | Real trace extracted for a known flight; MB/s and timings recorded |
| P1 | App structure | Workspace (core/cli/tauri/ui), CI (GitHub Actions: fmt, clippy, tests, UI lint/test, build on Win/macOS/Linux), fixture data (real extracted traces checked in, small), docs, CLAUDE.md commands | Green CI; `cargo test`, `npm test` and the app run |
| P2 | Core pipeline | Aircraft DB, release resolution (prod/staging choice), bucket index + cache, fallback streaming, window filtering, leg/gap analysis, archive export, all exercised via the CLI against fixtures plus a few live tests | CLI produces a correct CSV/GeoJSON/zip for real windows |
| P3 | Report | HTML report (map + profile + sources), PDF export, rendered from fixtures | Pixel-reviewable one-page PDF |
| P4 | GUI | Input rows, validation, TZ handling, progress events from core, per-row and combined exports, wired to the real core (no dummy stage needed) | End-to-end from the GUI |
| P5 | Cache management & polish | Settings panel (usage, retention, clear by range), error UX, packaging/signing, release workflow | Installable release artifact |

Dropping the separate dummy-GUI and dummy-report phases is possible because the core lands first, so the GUI can be wired to real data straight away. Fixture-driven tests replace the "sample data" stage.

Guideline additions:
- Branch naming `pN/<topic>`, PRs gated by CI.
- Live-network tests kept separate (`--ignored` / opt-in) so CI isn't flaky or rude to GitHub.

---

## 6. Decisions (resolved 2026-12-10)

1. **Stack:** Tauri 2, with a Rust core and CLI and a React + TypeScript UI, laid out as in §3.
2. **Combined export (top-row Page icon):** a multi-page PDF.
   - **Page 1 is a summary table** with one row per successful window: window (local and UTC), legs found, first and last position (nearest airport if available), airborne duration, max altitude, status and warnings, and the page number of that window's report.
   - **The pages after it** are the individual one-page reports, in window order.
   - A map **overlay** summary is *not* adopted. It stays a possible future option, pending a mockup, because of the clutter risk.
3. **Archive formats:** all of them. The zip has raw trace JSON (unaltered), CSV, GeoJSON, KML and GPX, plus `manifest.json` and `LICENSE-ODbL.txt`. The combined archive holds each window's files in its own folder.
4. **Cache:** extracted traces only, plus the per-day bucket indexes and the aircraft database. There is no mode for keeping full archives. The settings panel covers usage, size/age retention and clear-by-date-range.
