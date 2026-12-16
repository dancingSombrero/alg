# DESIGN OUTLINE

## High-level purpose
Allow a user to specify an aircraft (tail number or ICAO hex) and individual or multiple time windows. Then for each time window:
- resolve the aircraft's ICAO 24-bit hex address
- retrieve only the relevant trace data from ADSB.lol's historical releases on GitHub
- filter the data to the time window and analyse it (legs, gaps, clipped flights)
- generate a printable graphical track log (PDF/HTML) and a data archive (zip)


# Source data

## ADSB.lol historical archives (verified 2026-12-09)
[ADSB.lol](https://adsb.lol) publishes its history in yearly GitHub repositories `adsblol/globe_history_2023` … `_2026`. **The first release is 2023-02-16**; there are no 2020–2022 repositories. A year's repository can start days or weeks early (`globe_history_2024` begins with 2023-12-28, `_2025` with 2024-12-29, `_2026` with 2025-12-14, mlatonly-only at first), so near New Year a day may be in either repository. Each repository has a `RELEASES.md` with links to every release and a **rounded** size (`MB` in 2023, `MiB` later).

| Fact | Detail |
|---|---|
| Release granularity | One release per **UTC day** per source: `vYYYY.MM.DD-planes-readsb-{prod,staging,mlatonly}-N`. Published around 03:30–05:30 UTC the following day. `N` is usually `0`. In 2023, 233 releases also have a `-1` (prod and test), close to `-0` in size. 2023 also has a `test` source. |
| Size | About **3.5 GB per day** per source in late 2026, split into `.tar.aa` (exactly 2,000,000,000 bytes) and `.tar.ab`. 2023 releases are **one unsplit `.tar`** (e.g. 1.86 GB on 2023-09-15). All of 2025 is about 2.1 TiB. |
| Container | A plain **uncompressed** tar. Member files are gzipped individually. |
| Layout | `./heatmap/*.bin.ttf` (about 760 MB), `./acas/`, licence files and `./traces/<last-2-hex>/trace_full_<icao>.json` (about 60k files, averaging about 40 KB, some over 1 MB). **The order of these regions varies by day** (2026-12-08: heatmap first; 2026-12-01: traces first, heatmap last), so nothing may assume it. |
| Ordering | Each bucket (`traces/1c/`) is **contiguous**, but neither the buckets nor the files within them are sorted. |
| HTTP | Release assets honour **HTTP Range requests** (206). The `github.com` download URL 302-redirects to a signed asset URL that **expires after about an hour**; its `Content-Range` gives the part's exact size, and its `ETag` identifies the upload. `adsb.lol/globe_history/...` is not publicly served (403). |
| Assets | Either one `.tar` (all of 2023, and small releases such as mlatonly) or `.tar.aa`, `.tar.ab`, … (2024 on, prod and staging). |
| Licence | **ODbL 1.0**, which requires attribution, and share-alike for derived databases. |

## Trace format
The files follow the readsb [trace JSON](https://github.com/wiedehopf/readsb/blob/dev/README-json.md#trace-jsons) spec:
- Header: `icao`, `r` (registration), `t` (type), `desc`, `dbFlags` (military/interesting/PIA/LADD), `timestamp` (00:00 UTC of the day).
- Each point: `[secs_after_timestamp, lat, lon, alt_ft | "ground" | null, gs_kt, track, flags, vrate_fpm, details | null, source, geom_alt, geom_rate, ias, roll]`. The last five fields exist only in 2022 and later files.
- Flags: `& 1` stale position, `& 2` **start of a new leg** (readsb's takeoff/landing separation), `& 4` geometric vertical rate, `& 8` geometric altitude.

## Aircraft identification
The archives are keyed by **ICAO hex**, not registration, so ALG must first resolve the user's input to a hex:
- Primary source: [`wiedehopf/tar1090-db`](https://github.com/wiedehopf/tar1090-db), branch `csv`, file `aircraft.csv.gz` (about 9 MB, updated daily). It is cached locally and refreshed periodically.
- US N-numbers are converted to hex **algorithmically** (A00001–ADF7C7), with no database needed.
- The user may enter an ICAO hex directly. This overrides the lookup.
- Registrations get re-assigned over time, so the trace's `r` field is checked against the input, and a mismatch raises a warning.

Implementation (`alg_core::aircraft`, P2 `p2/aircraft`):
- **Input.** Free-form input that is exactly 6 hex digits, optionally prefixed with `~`, is a hex; anything else is a registration. The CLI's `--hex`/`--reg` force the kind. `~` marks readsb's non-ICAO addresses (TIS-B and similar); they key archive files as `trace_full_~<hex>.json` and are never in the aircraft DB.
- **Order.** Hex input is taken as given (the DB row, if any, is attached for display). A valid N-number is converted algorithmically, so US aircraft resolve offline. Any other registration (including a malformed N-number) is looked up in the DB. A registration matching several DB rows is an error that lists the candidate hexes and asks for the hex; ALG never guesses.
- **Matching.** Registrations compare case-insensitively with hyphens and spaces removed (`GTUKT` finds `G-TUKT`). If some rows match the input exactly (case aside), only those count.
- **DB refresh.** The cached copy is used for 24 h after it was last *checked*. Then a conditional GET (`If-None-Match`, `If-Modified-Since`) revalidates it; a `304` only moves the check time. `db/aircraft.json` therefore records `checked_at_unix` beside `fetched_at_unix` (when the bytes were downloaded). If revalidation fails and a copy exists, the stale copy is used and the failure is reported; only "no copy at all" is an error, and even then N-numbers and hex input still resolve. Metadata whose recorded size does not match the file (an interrupted write) is ignored, forcing a fresh download. Responses are not transparently decompressed, so the file is byte-for-byte as published.
- **In memory.** The decompressed DB (~650k rows) is kept as one string with sorted hex and registration-hash indexes, not one allocation per row. Loading takes ~0.9 s in a release build, so the app loads it once and keeps it.
- **Mismatch check.** The expected registration is the user's input, or the DB's registration when the user entered a hex. A different `r` in the trace is the amber "registration mismatch" warning, worded by where the expectation came from. A trace without `r` is not a warning (many lack it), and a hex with no DB row has nothing to check.
- **CLI.** `alg resolve <aircraft> [--hex|--reg] [--offline]` and `alg db update [--force]`.


# Design considerations

## User Interaction

### Data Input
Users specify an aircraft and at least one time window. The aircraft field accepts a tail number or a 6-character ICAO hex. Once the input resolves, the hex, type and description are shown next to the field as the first validation signal.

Time windows are local dates and times with an **IANA time zone** (e.g. `America/New_York`) for each bound. The end-bound zone defaults to the start-bound zone. ADS-B data is stored in UTC, so the bounds are converted to UTC. A window maps to the set of UTC days it touches, and each day is retrieved only once even when several windows share it.

The user should be able to enter the time windows row-by-row, with an overall left-to-right workflow.

Validation:
- end must be after start
- maximum window length is 72 h
- a non-existent local time (DST gap) is rejected, and an ambiguous one (DST overlap) asks which instance is meant
- a window ending within the last ~30 h is warned as "data may not be published yet"
- a window before the first available archive is rejected as "no archive"

Implementation (`alg_core::window`, P2 `p2/windows`):
- **Half-open windows**, `[start, end)`. A window ending at 00:00 UTC does not touch the next UTC day, so a "midnight to midnight" window costs one day's retrieval, not two.
- **Time zones** come from the IANA database bundled into the binary (jiff `tzdb-bundle-always`), so a zone behaves the same on every platform and machine.
- **Input.** `YYYY-MM-DD HH:MM[:SS]` (a `T` works too) plus an IANA zone per bound. An unknown zone is an error naming the bound.
- **DST.** A local time in a gap is rejected. A time in an overlap is rejected with both candidate instants until the bound carries a choice (`earlier`/`later`); a choice on an unambiguous time is ignored.
- **Length.** "72 h" is elapsed time between the UTC instants, so a window across a DST change is measured correctly.
- **Archive start.** A window that ends on or before 2023-02-16T00:00Z is rejected ("no archive"). One that only starts before it is accepted with a warning, and its days start at 2023-02-16.
- **Publication.** A window ending less than 30 h before now is warned "data may not be published yet". A window *starting* in the future is rejected, which the outline did not say.
- **Days.** Each window maps to the UTC days it touches. `window::utc_days` takes the union over all windows, so each day is retrieved once.
- **CSV import** (P4 polish, `alg_core::import`). The app's **Import CSV…** button (beside "+ Add window") and `alg fetch|report --windows-csv FILE` read six columns: start date, start time, start zone, end date, end time, end zone, e.g. `1/15/2026,08:00:00,EST,1/15/2026,12:00:00,EST`. A header line and blank lines are skipped. Dates are `M/D/YYYY` or `YYYY-MM-DD`, times `H:MM[:SS]` (24 h). A zone is a North American abbreviation (EST/EDT, CST/CDT, MST/MDT, PST/PDT, AKST/AKDT, HST → `America/New_York`, `America/Chicago`, `America/Denver`, `America/Los_Angeles`, `America/Anchorage`, `Pacific/Honolulu`), `UTC`/`GMT`, an IANA name, or a whole-hour offset (`-05:00` → `Etc/GMT+5`). An abbreviation also fixes the offset: it must be the zone's at that time (EST on an August date is an error, not a silent hour's shift), and in a DST overlap it picks the instance, so imported rows never ask. In the app the rows replace a blank row or follow the others, are checked like typed rows, and a notice lists each skipped line with its number; the tail number is typed as usual. The CLI fails on any bad line or window, naming the line.
- **Not published yet.** When a window ends less than 30 h ago and a day it covers has no release listed yet, the row is red, "not published yet: releases appear the day after, around 05:30 UTC", with no archive or report, rather than a failed retrieval. Any other failure, or an older day without a release, is still an error.
- **Points.** `window_points` takes traces from several days and sources (the merge mode), keeps the points inside the window, sorts them by time and keeps one point per millisecond, from the first trace given (the caller orders sources by priority).

Example UI layout, preamble:
  (In drawing the UI, to preserve space, refer to the following legend      )
  (  $TC  = Trash-can, deletes selected row                                 )
  (  $DD  = Drop-down, in this case, usually to select a time zone          )
  (  $DTS = Date + Time selector                                            )
  (  $PI  = Page Icon, leads to drop-down to select PDF, or HTML            )
  (  $AI  = Archive Icon, leads to drop-down to select archive option       )

Example UI Layout:
+--------------------------------------------------------------------------------+
| ALG                                                                            |
| ADS-B Log Generator                                                            |
| _Generate presentable flight track logs_                                       |
+--------------------------------------------------------------------------------+
|  Tail Number / ICAO hex: [ entry ]  (A1B2C3 · C172 · CESSNA 172S)  [GENERATE]  |
+--------------------------------------------------------------------------------+
| Time Windows                                                           $PI $AI |
| $TC $DTS [Timezone $DD] --> $DTS [Timezone $DD] [    Progress Bar    ] $PI $AI |
| $TC $DTS [Timezone $DD] --> $DTS [Timezone $DD] [    Progress Bar    ] $PI $AI |
| +                                                                              |
+--------------------------------------------------------------------------------+
| Data sources:  abcdefghijklmnopqrstuvwxyz bla bla bla                          |
|   abcdefghijklmnopqrstuvwxyz bla bla bla                                       |
|   More generic footer info                                                     |
+--------------------------------------------------------------------------------+

Behavior:
- "Generate" button is greyed out until the user specifies a valid aircraft and at least one valid time window
- Progress bar, Page Icon, and Archive Icon are greyed out until the user clicks "Generate."
- Page Icon and Archive icon remain greyed out if the data could not be found.
- Page Icon and Archive icon illuminate if the data could be retrieved, whether there were warnings or not.
- Repeated presses of "Generate" will take no further actions on successfully completed entries.
- Adding rows after having pressed "Generate" is OK, and pressing "Generate" again thereafter will pull data and generate track logs for only the new time windows.
- Top Page Icon and Archive Icon buttons will generate combined track logs and archives, respectively, for all time windows for which the generate action was successful (see Data Output).

Implementation, the form (`app/ui/src/form/`, P4 `p4/form`):
- **State** is a pure reducer (`form/state.ts`): the aircraft text and its resolution, the rows (window input, check, progress, result), and whether a run is going. The UI talks to Rust through a `Backend` interface (`backend.ts`): the Tauri commands in the app, a fake in tests; outside Tauri every call fails and the footer says the core is not connected.
- **Aircraft field.** Resolved 300 ms after the last keystroke; the line beside it is the hex, type and description (`(a4417d · B738 · BOEING 737-800)`) or the reason it did not resolve. It resolves again when the aircraft DB finishes loading. A different hex clears every row's result (the core's session drops them too).
- **Rows.** Delete, start date-time (`datetime-local`, minute steps) and zone, →, end date-time and zone, then the row's status. The first row starts on the system zone, a new row copies the previous row's zones, and the end zone shows and follows the start zone until another is picked (sent as empty, which the core reads as the start zone). Each change is checked in Rust 250 ms later; the line under the row gives the UTC bounds and length (`UTC 2026-12-08 16:00 – 2026-12-08 20:00 · 4 h`) with any window warning, or the error. A DST overlap shows "Earlier (EDT, UTC-04)" / "Later (EST, UTC-05)" buttons; a new time or zone clears the choice.
- **Zone picker.** A combobox over the bundled IANA names: every word typed must appear in the name, with `_` and `/` read as spaces ("new y" finds `America/New_York`), cities starting with the query first, at most 40 shown; arrows, Enter and Escape; leaving the field keeps the previous zone unless a full name was typed.
- **Generate** is enabled when the aircraft resolves, nothing is running and some row is valid and not yet done (green or amber); with nothing new it stays disabled. It sends every valid row, the core skips the finished ones, and the inputs are locked while it runs. Editing or deleting a finished row tells the core to forget its result. A run that fails as a whole shows its error under the rows.

### Progress
The user should know the progress of the search, whether the data is unavailable, whether it is incomplete, and when collection is complete. Each row shows a progress bar with a stage label (resolving → indexing day N/M → fetching → analysing) and a final colour:
- **Grey** while filling up
- **Green**: data retrieved with no problems
- **Amber**: data retrieved with warnings (see below)
- **Red**: no data. There is no trace for the hex on any covered day, or the trace has no points inside the window.
- **Error** (grey bar with an error icon): retrieval failed, for example a network failure, a missing release or throttling. This is kept distinct from "no data".

Amber warning rules:
- the aircraft is airborne (not `ground`, no leg boundary) within 10 min of either window bound, so the window probably clips a flight. **Caveat (P0):** many GA transponders never report `ground` (the N269AS DV20 fixture has 3,284 points, 2 leg starts and no ground report), so P2 must not treat "not ground" alone as airborne. Use leg boundaries, ground speed and altitude change as well.
- an in-window gap of more than 10 min while airborne, which may mean unrelated flights or lost coverage
- the input registration does not match the trace's `r`
- prod and staging disagree significantly
- the fallback full download was used

The user can hover over the progress bar to reveal a tooltip with details (success, failure, or the list of warnings).

Implementation, the bars and actions (`app/ui/src/form/`, P4 `p4/progress`):
- **Bar** (`ProgressBar`, an ARIA `progressbar`): empty and faded before Generate; while the run goes, a grey fill at the core's fraction with the stage text beside it (`indexing day 1/2`); when done, full and in the status colour (green `#0aac23`, amber `#fbb315`, red `#dc3c3d`, error grey) with the report's icon and words beside it (● No warnings, ▲ 2 warnings, ■ No data, ✕ Retrieval failed), so colour is never the only signal. The tooltip (`title`) is the stage and megabytes so far while running, then the words and summary with one line per warning.
- **Page and Archive icons** (`Actions`), per row and at the top for the combined output: Page opens "Save PDF…" / "Save HTML…", Archive "Save archive (.zip)…". They are greyed out until the row has a green or amber result (the top ones until any row has), and while a run goes. Red and error rows keep them grey and can be generated again. The combined actions take every successful row in row order.
- **Saving** goes through `save_archive` and `save_report` (P4 `p4/pdf`); the line under the rows says where the file was saved, or why it could not be.

Implementation (`alg_core::analysis`, P2 `p2/analysis`):
- **Input.** The merged points of every trace loaded for the window (whole UTC days, all sources, `window::merge_points`), so the points just outside a bound are available.
- **Airborne inference** (per point, first rule that applies): `ground` reported → ground; ground speed ≥ 50 kt → airborne; altitude ≥ 500 ft above the lowest altitude of its readsb leg → airborne; ground speed < 30 kt → ground; otherwise the nearest classified point of the same leg decides. On the fixtures, every DV20 point (no `ground` reports, 59–120 kt) is airborne, and the B738's taxi and landing roll are ground.
- **Legs** follow readsb's leg flag; the first in-window point always starts leg 1. readsb does not flag a day's first point, so a flight crossing midnight UTC stays one leg. A long gap without a leg flag (the DV20 has 13 h, 00:17 → 13:43) is not split into legs; the gap warning reports it instead. Per leg: start, end, max altitude and *observed* airborne time (consecutive airborne points, gaps over 10 min left out).
- **Clipping** (amber "the window starts/ends while the aircraft is airborne"). At each bound, look at the nearest point inside the window and the nearest outside, each only if it is within 10 min of the bound. A new leg starting between them drops the outside one (readsb saw a landing). The window clips a flight if one of them is airborne and the other is not a nearby ground point. So taxiing at the start is not clipping, but climbing through 1,400 ft is, and so is coverage lost at 2,000 ft on a GA approach 5 min before the end (a known false positive: the landing is unseen).
- **Gaps** (amber): consecutive in-window points more than 10 min apart, either of them airborne, and the later one not starting a new leg. A gap across a leg start is a turnaround (2023 legs often start airborne after one) and is not warned.
- **prod/staging disagreement** (amber, when both sources are fetched, i.e. merge mode): coverage (time between consecutive points ≤ 60 s apart) differs by more than 10 min and a quarter, or, with at least 20 points compared against the other source's interpolated track, the median offset is over 1 km or over 5 % of points are more than 5 km apart. Stale points are not compared.
- **Status.** A covered day that could not be retrieved → error (wins over everything). No trace on any day, or no points in the window → red (with "the data may not be published yet" appended when the window ended under 30 h ago). Otherwise amber if there is any warning: clipping, gaps, registration mismatch, source disagreement, fallback used (listing the days), or a window starting before the archive. "May not be published" is dropped once data was retrieved.
- Warnings serialise as `{"kind": "...", ...}` for the UI; their `Display` is the tooltip text.
- **CLI.** `alg analyse <trace files…> --from … --to … [--tz …]` prints legs, status and warnings for local files.

Implementation, the GUI's run (`alg_core::job`, P4 `p4/job`):
- **One run, many rows.** `job::run` takes the resolution and the rows to process (row id + validated window), retrieves the union of their UTC days once, then assembles each window in row order. The retrieval is passed in as a closure (normally `fetch_days` over a `Retriever`), so the run is tested offline with fixtures.
- **Per-window progress.** `job::Tracker` turns the core's per-day `Progress` into one update per affected window: a shared day advances every window that covers it. A window's stage is that of its first unfinished day: *waiting* (another window's day is running), *resolving* (resolving, opening), *indexing* (indexing, locating), *fetching* (fetching, full-download fallback), and *analysing* once all its days are done; with several days the text says `indexing day 2/3`. The fraction is 95 % times the mean of its days' stage weights, and reaches 100 % only with the result. A day counts as finished when the next day starts, when it fails (the failure warning names it), or when retrieval returns. Bytes are the latest totals per day and release.
- **Events** (`JobEvent`, JSON tag `event`): `progress` (id, stage, day, text, fraction, bytes), then `finished` per window (id, status, summary, warnings as `{kind, text}`, `has_archive`, UTC bounds), after every progress update.
- **Window check** (`job::check_window`, for the form as the user types): valid with UTC bounds, labels in each bound's zone (`2026-12-08 11:00 EST`), length, UTC days and window warnings; or an error with its kind (`WindowError`'s tag), the bound it is about, the text, and for a DST overlap both instants with offset and abbreviation (`EDT -04` / `EST -05`) to choose from. An empty end zone means the start zone.
- **Zones.** `job::zones()` lists the bundled IANA names (sorted); `job::system_zone()` is the system's, the form's default.
- **Session.** `job::Session` keeps the aircraft and each row's outcome between runs. A row needs a run unless it has a green or amber outcome for the same bounds as entered (local time, zone, fold), so red and error rows are retried and an edited row runs again; a different hex drops every outcome. `exports(ids)` gives the archived rows' exports in the order asked, for pages and combined archives.
- **File names** (`file_label`, `file_stem`, `combined_stem`) moved here from the CLI, so the app saves files under the same names as `alg fetch`.

### Data Output

#### Track log report
Pressing a row's Page icon generates a one-page document (PDF or HTML):

+--------------------------------------------------------------------------------+
| <TAIL_NO> (<ICAO HEX>) · <TYPE> <DESC>                                         |
| <START DATE + TIME + ZONE> - <END DATE + TIME + ZONE>  (<UTC equivalents>)     |
| ADS-B Track log, generated 2026-02-20 20:59 EST                                |
+--------------------------------------------------------------------------------+
|                                                                                |
|                  Map view of track log (legs labelled)                         |
|                                                                                |
+--------------------------------------------------------------------------------+
|                                                                                |
|        Altitude + Airspeed Profile (shared time axis with the map)             |
|                                                                                |
+--------------------------------------------------------------------------------+
| Data sources                                                                   |
|  <Per UTC day: release, trace file and size, SHA-256 of the extracted trace>   |
|  Contains data from adsb.lol, made available under ODbL 1.0.                   |
| Relevant dataset can be furnished upon request.                                |
+--------------------------------------------------------------------------------+

Details:
- Timestamps use ISO-8601 dates.
- Legs are split and labelled using readsb's leg flag (`flags & 2`).
- The profile plots barometric altitude (geometric altitude dotted, where present) and ground speed (IAS where present). Its time ticks and colour scale match the map.
- `dbFlags` (military/interesting/PIA/LADD) appear in the report metadata, for information only.

Implementation, the report model (`alg_core::report`, P3 `p3/report-model`):
- **One model, drawn by the page.** The core builds a JSON model (`"format": "alg-report/1"`) and the page only draws it. Everything that depends on a time zone or on the analysis rules is decided in Rust: the header lines, local-time ticks, legs, gaps, status and warnings, sources and attribution. The same model serves a single report (`"kind": "single"`, one window) and the combined report (`"combined"`, the windows in order). Only windows with data (green or amber) are in it.
- **Contents.** `aircraft` (hex, registration, type, description, owner from the aircraft DB if loaded, `db_flags` and their names, and the title `N3731T · B738 BOEING 737-800` (the hex when there is no registration); trace header first, then the DB, as in the manifest), `generated_at` and `generated_local` (in the first window's start zone), and per window: the bounds (local time, zone, abbreviation, offset, UTC, ms), `period_local` (`2026-12-08 11:00 EST – 15:00 EST`, the end's date left out when it is the start's) and `period_utc`, status, summary, warnings (`kind` and tooltip text), stats (points, legs, airborne minutes, max altitude, first and last fix), legs (`L1`, … with point index ranges, times and per-leg figures), gaps, ticks, the bounding box, the point series and the sources (release, repository, the release page URL, asset URLs when known, fallback, and the extracted trace's SHA-256 and size).
- **Series** are columnar (one array per field: time ms, lat, lon, baro and geometric altitude, ground speed, IAS, leg, airborne), every point, not downsampled. Baro altitude is `null` on the ground.
- **Ticks** are at a round step (1, 2, 5, 10, 15, 20, 30 min, 1, 2, 3, 4, 6, 12, 24 h; at most 10 ticks) in the start bound's zone, from the window start to its end. Steps divide a day, so they stay aligned across midnight, and the local clock decides across DST. The date appears on the first tick and where it changes. Map and profile use the same ticks.
- **CLI.** `alg report <traces…> --from … --to … --tz …` builds the model from local trace files without the network (the aircraft from the trace header; each file's release from `--tag` or from a `<day>_<source>_<hex>.json.gz` name). `alg fetch --report` writes `<archive>.report.json` beside each zip and the combined zip.
- **Tests:** golden models in `fixtures/golden/report/` (regenerate with `ALG_UPDATE_GOLDEN=1 cargo test -p alg-core --lib report`), and model checks on the exit-check windows.

Implementation, the page (`app/ui/src/report/`, P3 `p3/report-page`):
- **Entry.** `app/ui/report.html`, a second Vite entry. The model comes from `<script type="application/json" id="alg-report">` in the page; in development `?model=<url>` loads it instead. `?tiles=none` (or `data-tiles="none"` on that script) draws no base map. `parseReport` checks the format.
- **Layout.** One `article.page` per window, a fixed 7.4 × 10.1 in box, which fits US Letter and A4 inside `@page { margin: 0.4in }`: header (P4 polish, `docs/POLISH.md`: the title; `HEX ID: a4417d`, then any aircraft DB markers that are set (Military, Interesting, PIA, LADD) and `Owner: …` when known; `Timeframe:` with the local period, and the UTC period unless both zones are UTC; then `ADS-B track log · [flight N of M ·] generated …`. The combined summary page has no timeframe line and reads `Combined ADS-B track log · N flights · generated …`), summary (status with icon and words, points, legs, warnings, and a legs table with each leg's airborne time and max altitude), the map (4.3 in), the time key, the profile, and the sources pinned to the foot. Printing breaks after each page.
- **Map** (Leaflet 1.9, SVG renderer, no interaction): the track as runs (split at leg changes and at gaps over 5 min, which are drawn dashed grey), each with a white casing and time-coloured pieces; a dot per time tick, labelled when at least 34 px from an earlier label; legs labelled `L1`, … at their first point, with an end dot. Tiles from `tile.openstreetmap.org` with the © OpenStreetMap contributors attribution; with no tiles, a plain background with a graticule and "No base map".
- **Time colour.** One sequential blue ramp (the dataviz reference ramp, steps 300–700, so the lightest end still shows on tiles and paper) over the plotted range: from the first point to the last (`plot` in the model; the window when there are no points), so the plots leave out empty time at either end while the header keeps the window (P4 polish). The map track and the barometric altitude line use it, and the time key under the map shows it with the shared ticks.
- **Profile** (Observable Plot 0.6, SVG): **one chart, altitude on the left axis and speed on the right** (changed in P4 at the user's request, from two stacked panels, to give the map more room). The speed scale is chosen so its ticks fall on the altitude gridlines (`scales.ts`): about five altitude gridlines (step 1, 2, 2.5 or 5 × 10^k), and a speed step of 1, 1.5, 2, 2.5, 3 or 5 × 10^k, for example 0/50/100 kt at 0/1k/2k ft, or 0/150/300 kt at 0/10,000/20,000 ft. Altitude labels are full numbers (`10,000`). So there is one grid, and each axis is labelled on its own side. The legend is one row: the altitude keys on the left, the speed keys and "Speed, kt" on the right. The x domain is the plotted range; its ticks are the model's (the date under the first and at midnight). Altitude: barometric, time-coloured; geometric dotted grey; ground spans as a grey strip at the foot. Speed: ground speed solid dark green (`#1e7b45`, apart from the blue ramp and the status green), IAS dotted. The barometric key reads just "barometric". Leg starts are dashed rules labelled `L1`, …; gaps are shaded and labelled "no data N min". A pointer tooltip shows all values at that time on screen; print ignores it. The chart is 190 px high, and the map takes the room left on the page (at least 4.3 in).
- **Ready flag.** Each map and profile registers with `ready.ts`; `<body data-ready="1">` is set once all are done (tiles loaded, or 20 s passed, marked `data-tiles="incomplete"`), or `data-ready="error"` if the model cannot be read. Headless PDF rendering waits for it.
- **Tests** (vitest, jsdom) render the golden models with no tiles: header, period, warnings, legs table, sources and SHA-256, attribution, one page per window, the ready flag; plus the run splitting, interpolation, colour ramp and formatting helpers.

#### Combined report
The top-row Page icon produces a multi-page PDF:
1. **A summary page**: a table with one row per successful window. Columns: window (local and UTC), legs found, first and last position (nearest airport if available), airborne duration, max altitude, status and warnings, and the page number of that window's report.
2. **The following pages**: one individual track log report per window, in window order.

A map-overlay summary of all windows is not adopted because of clutter risk. It may be revisited later with a mockup.

Implementation (`app/ui/src/report/`, P3 `p3/report-combined`):
- **Order.** A model of kind `combined` renders its summary page(s) first, then one page per window in window order, each in the single-window layout. A single report has no summary page.
- **Summary table**, one row per window with data: number, local period (with the UTC period beneath unless both zones are UTC), legs, first and last position (latitude/longitude to 4 decimals with hemisphere, and the local time), observed airborne time, max barometric altitude, status (icon and words) with the warning texts, and the page number of the window's page. Nearest airports are not shown (not in P3; OurAirports could supply them later).
- **Pages.** At most 10 rows per summary page (rows grow with warnings); further rows continue on another summary page. Every page of a combined report carries "Page N of M" centred in its bottom margin: in print a CSS margin box (`@page numbered { @bottom-center }`, counting printed pages, which match the page plan because each page box is exactly one printed page), on screen an element below the page box; the summary footer also carries the attribution and the dataset note, and each window page lists its own sources. A single report is one page and carries no page number.
- **Labels.** On the printed pages a window is called a *flight* or a *timeframe*: the summary header reads "N flights", the table's column is "Timeframe", and each flight page's header reads "flight N of M". The summary page's note is only "Airborne time counts only time covered by data; stretches of more than 10 minutes without data are not counted." Warning texts say *timeframe* (P4 polish): "timeframe may exclude the start of a flight" / "… the end of a flight", "no data for N min while airborne (2026-12-08 00:17–13:43 UTC)", "the whole day's archive was downloaded for …", "timeframe starts before the archive (…)". The model and code keep `window`.

#### Data archive
The Archive icon produces a zip containing:
- the raw `trace_full_<hex>.json` for each UTC day used, unaltered (the exact published bytes)
- the window-filtered points as **CSV**, **GeoJSON**, **KML** and **GPX**
- `manifest.json`: aircraft, window, sources (asset URLs, SHA-256 hashes), warnings and tool version
- `LICENSE-ODbL.txt`, because ODbL share-alike applies to the filtered extract

The combined archive puts each window's files in its own folder, with a top-level manifest.

Implementation (`alg_core::export`, P2 `p2/export`):
- **Single archive layout:** `manifest.json`, `LICENSE-ODbL.txt`, `track.csv`, `track.geojson`, `track.kml`, `track.gpx`, and `raw/<release tag>/trace_full_<hex>.json` for each covered day (and source, in merge mode) that has a trace. Raw traces are the exact published bytes, so they are **gzip-compressed despite the `.json` name**, as in the release tar; the manifest says `"encoding": "gzip"`.
- **Combined layout:** a top-level `manifest.json` (aircraft, and per window its folder, window, status, summary, warnings and the SHA-256 of its manifest) and `LICENSE-ODbL.txt`, then `window-01/`, `window-02/`, … each holding a complete single-window archive. Raw traces are repeated per folder, so each folder stands alone.
- **Manifest** (`"format": "alg-archive/1"`): tool and version, generation time, title, aircraft (the resolution plus the trace's own `r`/`t`/`desc`/`dbFlags`), window (local bounds with zone and fold, UTC bounds, end exclusive, UTC days), status, summary, warnings (`kind` plus tooltip `text`), point count, airborne minutes, max altitude, legs, sources (day, release tag, source, repository, asset URLs, fallback used, and the raw trace's path, SHA-256, size and encoding, or `null` when the release has no trace), every other file with its SHA-256, and the licence. Keys are in this order (serde_json `preserve_order`).
- **CSV:** one row per window point, RFC 4180 (CRLF). Columns: `time_utc` (ISO-8601, ms), `unix`, `leg`, `phase` (the inferred ground/airborne), `lat`, `lon`, `alt_baro_ft` (empty on the ground), `on_ground`, `alt_geom_ft`, `gs_kt`, `ias_kt`, `track_deg`, `vrate_fpm`, `geom_rate_fpm`, `roll_deg`, `flags`, `stale`, `source_type` (readsb's, e.g. `adsb_icao`) and `release` (the tag the point came from, which matters in merge mode).
- **Map formats:** one track per leg. GeoJSON is a FeatureCollection with a LineString per leg (a Point for a one-point leg) and a `times` array; KML is a Placemark per leg with a time-stamped `gx:Track`; GPX 1.1 is a `trk` per leg. Altitudes are **barometric** (pressure altitude, so they can be below zero on the ground), in metres. GPX leaves `<ele>` out where none was reported (on the ground); GeoJSON and KML need one per position, so such points take the nearest reported altitude of their leg.
- **Licence notice:** attribution plus the ODbL URI (ODbL 4.3 allows a URI in place of the full text), with a note that the track files are a Derivative Database.
- **Zip:** a small writer of our own (deflate via `flate2`, UTF-8 names, no zip64, every entry stamped with the generation time, so the same inputs give the same bytes). The `zip` crate's current releases need Rust 1.89; the workspace MSRV is 1.85. Checked with Python's `zipfile` and PowerShell's `Expand-Archive`.
- **Tests:** golden files in `fixtures/golden/export/single/` (N3731T, 2026-12-08 12:18–12:21 UTC: taxi, take-off and a clipped climb). Line endings are not compared, since git may convert them. Regenerate with `ALG_UPDATE_GOLDEN=1 cargo test -p alg-core --lib export` and review the diff. `ALG_EXPORT_SAMPLE_DIR=<dir>` also writes sample `single.zip` and `combined.zip` there.

### CLI
The core is also exposed as a command-line tool for headless and batch use, and for testing, e.g.:
`alg fetch --reg N12345 --from "2026-02-20 14:00" --to "2026-02-20 18:00" --tz America/New_York --out ./out`

Implementation (`alg_core::fetch` and `alg fetch`, P2 `p2/cli-fetch`):
- **Pipeline** (`alg_core::fetch`, shared with the Tauri shell): `fetch_days` retrieves every UTC day the windows cover, **once** across all windows, one day after another (each day's range requests run concurrently). A failed day does not stop the others. `assemble` then builds each window from the days it covers: the sources day by day in priority order (prod, staging, mlatonly), the traces merged before the analysis (so legs and gaps run across midnight), the registration check against the first trace that disagrees, prod against staging only over days that have both, and the fallback-used days. Any covered day that failed (no release, network, throttling) makes the window an **error**. A day with no trace for the aircraft is simply empty. Only green and amber windows get an archive: red has no points to export.
- **Arguments:** `--reg` or `--hex`; `--from`/`--to` repeated for several windows, paired in order; `--tz` (required) and `--to-tz` for the ends, or `--windows-csv FILE` instead of all of these (see "CSV import"); `--fold earlier|later` and `--to-fold` for a local time that occurs twice when DST ends (an ambiguous bound is an error that names the flag); `--source best|prod|staging|mlatonly|test` or `--merge`; `--no-fallback`; `--out DIR`; `--json` for a machine-readable summary on stdout instead of the archive paths.
- **Output files:** `<label>_<start>_<end>.zip` per window, with UTC bounds as `YYYYMMDDTHHMMZ` (UTC, so file names never depend on the zone or DST); with two or more archived windows also `<label>_<earliest start>_<latest end>_combined.zip`. The label is the registration (as entered, else from the aircraft DB) or the hex, upper-case, with anything but letters, digits and `-` replaced by `_`. Existing files are overwritten (written atomically). The generation time is truncated to the second.
- **Progress** goes to stderr: the resolution and the UTC days, each day's stages and transfer totals, the run's totals, then one line per window (local and UTC bounds, status, summary) and its warnings. Stdout carries only the archive paths, or the `--json` summary.
- **Exit status:** 0 when every window has an archive (green or amber); 3 when some window has no data (red) and none failed; 4 when some window could not be retrieved (error); 1 for other errors (bad window, unknown aircraft, I/O); 2 for bad arguments (clap). Amber is not an error: its warnings are in the output and the manifest.
- **Tests:** `assemble` on fixtures (one leg, failed and missing days, absent traces across midnight, merge-mode de-duplication and disagreement, fallback and registration warnings), and an ignored end-to-end test of the binary, `crates/alg-cli/tests/fetch_live.rs`, which runs the P2 exit check and verifies every hash in the zips.

## Code

### Language and architecture
**Tauri 2** desktop application with a **Rust** core and a **React + TypeScript** UI.

```
alg/
  crates/alg-core/   Rust library: aircraft DB, release resolution, range/tar probing,
                     trace parsing, window filtering, leg/gap analysis, archive export
  crates/alg-cli/    Thin CLI over alg-core
  app/src-tauri/     Tauri shell: commands + progress events -> UI
  app/ui/            React + TypeScript: input form, progress, report view
```

- Rust handles the streaming HTTP Range, gzip and tar work, and keeps the installer small (it uses the system webview, not a bundled Chromium).
- `alg-core` is UI-independent and fully testable through `alg-cli` before the GUI exists.
- The report is an HTML page rendered in the webview:
  - map: MapLibre GL or Leaflet with OSM raster tiles and attribution
  - profile chart: uPlot or Observable Plot
  - PDF export: the standalone page printed by headless Edge or Chrome (Chromium, the engine of WebView2), then opened in the system PDF viewer
  - HTML export: the same page saved standalone

Implementation, HTML and PDF export (P3 `p3/report-export`):
- **Standalone HTML.** `npm run build:report` (`app/vite.report.config.ts`) builds `report.html` alone into `app/ui/dist-report/` as one script chunk with every asset inlined (Leaflet's images as data URIs). `standalone.ts` then inlines that script and the stylesheet into the HTML (`</script` escaped) and injects a model at the `<script type="application/json" id="alg-report">` placeholder (`<` escaped as `\u003c`; read with `JSON.parse`, never run), with `data-tiles` and the page title. The result is one file (~0.75 MB plus the model) that opens from disk; only the map tiles come from the network. `alg-core` holds no UI assets: in P4 the Tauri shell injects into the same bundled template.
- **PDF.** `npm run report -- <model.json> [--html F] [--pdf F] [--tiles osm|none] [--paper letter|a4]` (`app/scripts/report.ts`, run by Node's own TypeScript type stripping, no new dependencies) writes the HTML, then prints it with headless Edge or Chrome (`$ALG_BROWSER` overrides; if one exits at launch, as Edge sometimes does when it hands off to a running instance, the next is tried). With OSM tiles it also embeds the tiles the render loaded in the HTML (`injectTiles`), as the app does. It drives the browser over the DevTools protocol with Node's built-in WebSocket: open the file, wait for `body[data-ready]` (60 s), warn if tiles were incomplete, then `Page.printToPDF` on Letter (or A4) with 0.4 in margins and backgrounds. Tile requests carry the User-Agent `alg/<version> report renderer (+repository URL)`, as OpenStreetMap's tile policy asks. This is the same Chromium engine as WebView2; the app prints the same way (P4).
- **Scripts.** `scripts/report.ps1` / `report.sh` render given models, or with none, the P3 samples from fixtures (N3731T: 2026-12-08 11:00–15:00 EST alone; and combined with 08:00–10:00 EST on 12-08 and 08:30–19:00 EST on 12-01) into `.cache/report/`.
- **Tests:** the inlining and injection helpers (vitest). Printing needs a browser, so it is not part of `check.ps1`.

Implementation, the data sources on a window page (P4 `p4/report-fit`, then `p4/sources-compact` at the user's request): one line per UTC day, in 6.5 pt: the date, the release (linked to its page), the trace file, its size and its SHA-256. The release names the day's archive, so the per-part asset URLs (`.tar.aa`, `.ab`, …) are left off the page; they stay in the report model and in the archive's manifest. A 72 h window spans at most four days, so four lines. The map is 4.3 in and may shrink to 3.4 in if the rest of the page needs room. The chart boxes take their heights before the charts are drawn, so the map measures its final size when it fits the track.

Implementation, PDF and HTML in the app (P4 `p4/pdf`):
- **Report model.** `report_model(ids, combined)` builds the model from the session's outcomes: one row's single report, or the combined report of the rows in the order given (a combined report even for one row, so it has its summary page), with the file name the CLI would use.
- **HTML.** The build runs `build:report` first and a Vite plugin emits the single-file template (assets inlined, as `npm run report` makes it) beside the app as `report-standalone.html`; in development the dev server serves the same. The UI fetches it and injects the model with `injectModel` (tiles on). `save_html` asks where, then renders the page once with the headless browser (as for a PDF, below) and records the OSM tiles it loads (DevTools `Network` events, then `Network.getResponseBody`). It embeds them in the page as a `<script type="application/json" id="alg-tiles">` block of base64 PNGs keyed `z/x/y`, writes the page and opens it in the default browser. This is needed because OSM requires a Referer from browser tile requests, and a page opened from disk sends none, so OSM answered such pages with 403 (found in the P4 exit check). The report map is a fixed view, so the embedded tiles are all it needs (about 0.5 MB a map). The saved page works offline and never asks OSM. When the report page finds the block, its tile layer reads tiles from it, and a missing tile is left transparent. If the render fails (no browser), the page is saved without tiles, with a warning.
- **PDF.** The UI builds the same standalone page and `save_pdf` asks where, writes the page to a temporary folder and prints it with headless Edge or Chrome (`pdf.rs`), as `npm run report` does: `$ALG_BROWSER`, else Edge, then Chrome or Chromium in their usual places (Windows, macOS, Linux), trying the next if one exits at launch. It drives the browser over the DevTools protocol (`tungstenite`, plain WebSocket to localhost): open the file, wait for `data-ready` (90 s), note incomplete tiles, then `Page.printToPDF` on Letter with 0.4 in margins, backgrounds and no browser header or footer, so the CSS page numbers from P3 apply. Tile requests carry the same identifying User-Agent as the script. Afterwards the browser is closed with `Browser.close` and awaited (a kill is only the fallback), and it runs with `--edge-skip-compat-layer-relaunch` and `--disable-background-mode`: without them Edge relaunches itself under a compatibility layer, leaving a second headless browser that holds the temporary profile (found in P4; `npm run report` had the same leak and now uses the same flags). The PDF is then opened in the default PDF viewer. A warning (incomplete tiles, or the viewer could not be opened) is shown beside "Saved …". With no Edge or Chrome the save fails with a message naming `ALG_BROWSER`.
- **Why not WebView2's own `PrintToPdf`.** A first version printed a hidden report window with WebView2 `PrintToPdf`; that is COM and needs `unsafe`, which the workspace forbids, and it showed the system print dialog off Windows. The headless browser needs neither, prints the same engine, and matches the P3 fixture renders exactly. So the app has no report windows, and `unsafe_code` stays forbidden everywhere.
- **Opening.** `tauri-plugin-opener` (the official plugin), called from Rust only, so the webview gets no opener permission.
- **CSP.** The app shows no report pages itself (they open in the browser or PDF viewer), so its CSP is unchanged: `'self'`, IPC, OSM tile images and inline styles (Leaflet).

Implementation, the app shell (`app/src-tauri`, P4 `p4/commands`):
- **Thin layer.** `commands.rs` holds the commands and `state.rs` the app state: the cache (see Settings), the aircraft DB, the `job::Session` and a one-run-at-a-time flag. The logic is `alg_core::job`.
- **Aircraft DB.** Loaded in the background at startup (download or revalidate, as `alg fetch` does), then announced with the `aircraft-db` event (`loading`, `ready`, `stale` when an older copy is used, `unavailable`). Until it is ready, N-numbers and hex addresses resolve and other registrations say the database is not available; the UI resolves again when the event arrives.
- **Commands.** `app_info` (version, cache folder, system zone), `list_zones`, `aircraft_db_status`, `resolve_aircraft` (hex, registration, type, description, owner, and the `a4417d · B738 · BOEING 737-800` line), `check_window` (`job::check_window` as of now), `generate`, `forget_row` and `save_archive`. Errors reach the UI as text.
- **Generate.** Takes the aircraft input and every valid row (id + window input). It resolves and validates again, gives the session the aircraft, runs only the rows the session says need it, streams `JobEvent`s over a Tauri `Channel` (`best` source selection, fallback on), stores the outcomes, and returns every row's result in row order. A second call while one runs is refused.
- **Packaging** (P5). The version lives in the root `Cargo.toml` (Tauri reads it from there) and in `app/package.json`. The product is called "ADS-B Log Generator" in the Start menu and the installers, not "ALG": a per-user install goes to `%LOCALAPPDATA%\<product name>`, and `%LOCALAPPDATA%\alg` is the cache. `npm run bundle` (`scripts/bundle.ts`) builds the CLI, writes the third-party notices and runs `tauri build` with `tauri.release.conf.json`, which adds both to the bundle; plain `tauri build` and `cargo build` need neither. It also shortens the source paths that the compilers put into the programs, which would give away the builder's user name; `release.ts` stops if the home folder is still in one. The NSIS installer is per user (no admin prompt), the MSI per machine. Uninstalling keeps the cache, and the NSIS uninstaller says where it is.
- **Notices** (`scripts/notices.ts`, P5). Reads the crates linked into the app and the CLI from `cargo metadata`, and the UI's packages from `package-lock.json`, with the licence texts found in the local registry and `node_modules`. No extra tool is needed. A package without a stated licence stops the build. The About box opens the installed file; it and its other links go through one command with a fixed list of targets, so the webview cannot open anything else.
- **Signing** (`scripts/sign.ts`, P5). Tauri runs it on each Windows binary and installer. It runs the command in `ALG_SIGN_COMMAND` and leaves the file unsigned when that is not set.
- **Errors in plain words** (P5). `Error::explain` (`alg_core::explain`) turns a retrieval error into what is wrong and what to do: no connection, no answer in time, GitHub limiting downloads (429, or 403 where it means throttling; the retries already honour `Retry-After`, and release downloads give no reset time to show), a GitHub failure (5xx), a full drive, a folder that cannot be written to, or an archive that is not in the expected form. A row's summary uses that text; the technical text goes to the CLI's warnings and the app's log. A save that Windows refuses names the ransomware-protection setting. Save PDF without Edge or Chrome suggests Save HTML. The footer has Retry when the aircraft DB could not be downloaded or refreshed.
- **Log** (`log.rs`, P5). `alg.log` in the app's log folder (footer: "Open log folder") gets the start-up, the aircraft DB's state, each generation with its rows' results, and the technical text of failures. Past 1 MB it becomes `alg.old.log`. It stays on the computer.
- **Settings** (`settings.rs`, P5). `settings.json` in the app's config folder holds the cache folder and the retention rules; a missing or unreadable file gives the defaults. The cache is the folder set there, else `ALG_CACHE_DIR`, else the OS default. If the set folder cannot be opened (an unplugged drive), the app uses the default for that run and the panel says so. A picked folder that already holds other files gets an `alg` subfolder. Changing the folder takes effect at once, leaves the old one as it is, and loads the aircraft DB into the new one. The gear button opens the panel: the folder, usage by area with the free space, "Clear all…" and "Clear a date range…" (which say how much goes before anything is removed), and the size and age limits, applied after each generation and at start-up. Clearing, changing the folder and generating exclude each other through the one `running` flag.
- **Saving.** The webview has no file-system permission: Rust builds the bytes, asks for the path with `tauri-plugin-dialog`'s save dialog (default name as `alg fetch` gives it), and writes the file directly (`write_saved`, P4 at the user's request): the bytes are complete in memory first, and there is no hidden temporary file and rename beside the target, because Windows' Controlled Folder Access reports each write an unlisted app makes in a protected folder (Documents, Desktop, …), so a save gives one warning rather than several. The cost is that an interrupted write can leave a partial file. Saves of PDFs and HTML reports work the same way. To save there without warnings, allow ALG under Ransomware protection → "Allow an app through Controlled folder access". `save_archive(ids, combined)` makes one row's zip, or the combined zip of the rows in the order given. Cancelling returns nothing.
- **UI wrappers.** `app/ui/src/tauri.ts` types every command and event; tests use Tauri's `mockIPC`.

### Archival data retrieval: partial range retrieval
Retrieval never downloads a whole day's archive in the normal case:
1. Determine the UTC days covered by all windows, and the release for each day. Releases are found from each year repository's `RELEASES.md` (~150 KB, every release with its size, fetched once and cached), not the GitHub API, whose unauthenticated limit is 60 requests an hour. Near New Year, the neighbouring year's repository is checked too. Use the **larger** of prod and staging (the upstream advice). An optional merge mode combines prod + staging (+ mlatonly), deduplicating points by timestamp.
2. Treat `.tar.aa` + `.tar.ab` as one virtual file (offsets continue across the split).
3. **Probe** the whole archive at an even stride (below the smallest bucket size, ~8 MB) with small Range requests (16–64 KB). Look for 512-byte-aligned tar headers (`ustar` magic and a valid checksum). Each hit identifies the bucket at that offset. A probe that lands inside a large trace member sees no header: when it sits next to a trace hit, it is re-probed, reading further (doubling) until a header turns up. Misses inside the heatmap region are left alone.
4. Bisect between probes to find the start and end of the target bucket (`hex[-2:]`), about 1/256 of the trace region (~8–9 MB). Bisection probes always extend, so that "no header" is never read as "another bucket".
5. Fetch that range, walk its headers, and extract `trace_full_<hex>.json`. Walking the headers is authoritative: it continues past the fetched range (on-demand reads) until it leaves the bucket, since the last member's data, or the bucket itself, may overrun the bisected bounds.
6. Cache the **per-day bucket map** so later lookups on that day need a single range request.

Prototype (2026-12-09): 40/40 evenly spaced probes found a bucket header, at about 0.19 s per probe sequentially.

#### P0 spike results (2026-12-10)
Code: `spike/p0-retrieval` (throwaway). Target: N3731T → `a4417d` (B738), prod releases, 8 concurrent requests, from a home connection.

| Day | Archive | Probes (coarse + retries + bisect) | Buckets seen | Bucket size / members | Transferred | Time | Trace |
|---|---|---|---|---|---|---|---|
| 2026-12-08 | 3.61 GB | 431 + 60 + 14 (64 KB) | 255/256 | 8.7 MB / 265 | 50.5 MB | 5.2 s | 121,164 gz bytes, 4,554 points, 3 leg starts |
| 2026-12-01 | 3.52 GB | 420 + 67 + 14 (64 KB) | 255/256 | 8.4 MB / 246 | 50.9 MB | 4.7 s | 98,452 gz bytes, 4,179 points, 2 leg starts |
| 2026-12-08 | 3.61 GB | 431 + 116 + 18 (16 KB) | 192/256 | 8.6 MB / 265 | 27.3 MB | 5.9 s | same |

- **Cost split.** A cold aircraft-day is the coarse pass (the per-day index, 18–40 MB depending on probe size) plus one bucket fetch (~8.5 MB). With the index cached, a further aircraft on that day costs one ~8.5 MB range request. Against 3.5 GB that is roughly 1/70 cold and 1/400 warm. The earlier 10–15 MB estimate holds only for the warm case.
- **Stride.** Must stay below the smallest bucket. 16 MB missed most buckets, the target included. 8 MB saw 255/256.
- **Probe size.** 16 KB probes halve the bytes but miss more headers, so more buckets need bisection or retries. Choosing the probe size for the real index is a P2 tuning item.
- **Bugs the spike caught.** Treating a header-less probe as "another bucket" truncated the bisection, and the first run wrongly reported "no trace". Walking the headers past the fetched range would also have recovered it. Both rules are now in steps 3–5.
- **Throughput.** Concurrency 4 vs 8: 7.2 s vs 5.2 s. No 429/403 seen. The `github.com` release URL 302-redirects to a signed asset-storage URL, which honours Range. It is resolved once per part per run, and P2 must re-resolve on expiry.
- **N-number → hex.** Checked against every US registration in the fetched buckets: 370/370 matched (124 on 2026-12-08, 127 on 2026-12-01, 119 on 2023-09-15).
- **2023 (single `.tar`, 1.86 GB).** Buckets are ~4.7 MB, so the 8 MB stride missed the target. 4 MB worked: 515 requests, 40.4 MB, 4.0 s. **The stride must scale with the trace region** (about trace-region size / 256 / 2), or come from a first sparse pass.
- **Bucket start marker.** Each bucket begins with a directory entry (`./traces/7d/`, size 0). Once the walk finds it, the start is known exactly.
- **Fixtures** for P1 were procured with this spike (see `fixtures/README.md`). One candidate aircraft was dropped because its `dbFlags` had LADD set: fixtures exclude PIA/LADD aircraft.

Etiquette and robustness:
- Concurrency is capped at 4–8 requests. Back off on 429/403, and use an honest User-Agent.
- **Fallback:** if probing fails (for example the layout changed), stream the full day archive, extract only the matching member, and never write the full archive to disk. Report this as an amber warning.

#### P2 implementation (`alg_core::retrieval`, branch `p2/retrieval`)
Changes from the outline above, learned while building it:
- **Release lists.** `RELEASES.md` is cached as `releases/globe_history_<year>.md` (+ `.json` with fetch time and ETag). A cached list is used as is unless it lacks the wanted day, is at least 1 h old, and was fetched less than 14 days after that day (after that it is taken as final); then it is revalidated with `If-None-Match`. A repository that does not exist yet (404) is recorded as empty. If revalidation fails, the cached list is used with a warning. A December day also consults next year's repository, a January day last year's.
- **Selection.** Sizes in `RELEASES.md` are rounded, so they only choose between releases: the larger of prod and staging; on a tie prod, then the lower `-N`. A tag listed by two repositories is taken from the day's own year. `--source prod|staging|mlatonly|test` takes the best of that source; `merge` returns the best release of each of prod, staging and mlatonly (merging their points is left to `p2/cli-fetch`/`p2/analysis`). A day with only mlatonly fails under `best`, listing what exists.
- **Assets.** Discovered by HEAD on the `github.com` URLs (no redirect following): `.tar` first for releases listed under 1.9 GB, else `.tar.aa`, `.tar.ab`, … until a 404. Each part's exact size and ETag come from a 512-byte range read. The per-day index records the part names, sizes and ETags. A different size or ETag on a later open means upstream replaced the asset, and the index is rebuilt. A signed URL refused with 401/403 is re-resolved once.
- **HTTP.** One client, 6 requests in flight, at most 5 attempts with backoff from 0.5 s doubling (capped at 30 s; `Retry-After` honoured) on network errors, 429 and 5xx, and on 403 from `github.com` (throttling). A 200 to a Range request is an error, never a whole download.
- **Probing**, revised from steps 3–4. (1) A sparse pass of 64 plain probes over the whole archive finds the trace region; only misses at its edges read on (up to 1 MB), so the edges are certain. (2) A dense pass over the trace region alone, at a stride of region/512, clamped to 1–8 MB (~5.5 MB for a 2026 day, ~2.2 MB for 2023). This replaces the fixed 8 MB stride, which missed 2023 buckets. (3) Misses (a probe inside a member larger than 64 KB, about a quarter of dense probes) are **not** re-read up front, which saved ~40 MB per day. Only when the target bucket was not hit are the in-region misses read on (up to 4 MB), then the gaps between differing classes are bisected (densify, up to 6 rounds). (4) Bisect both edges, (5) walk. A failure to make sense of the layout (no trace headers, bucket not found, an invalid header mid-walk) is the trigger for the fallback.
- **Per-day index** (`index/<day>/<tag>.json`): every probe as `[offset, class]`, plus, for each walked bucket, its exact bounds and every member's offset and size. A later lookup in a walked bucket costs one range request for the member, or nothing if the aircraft is absent. In another bucket it costs bisect + walk (~12 MB, ~20 requests on 2026-12-01).
- **Fallback.** Streams the parts in order through a tar walker that keeps only the wanted member and stops after the target bucket. It records that bucket in the index. It reports an amber warning ("probing failed …; streaming the full release").
- **Trace cache.** A found member is checked to parse as a trace of the wanted address before it is written to `traces/<day>/<tag>/<hex>.json.gz`. Whether the address is absent is answered by the index, not by a marker file.
- **Progress.** `alg_core::progress::Progress` (`Stage` per day and release: resolving, opening, indexing, locating, fetching, fallback, done; `Transfer` totals; `Warning`) over an unbounded tokio channel. `Reporter::none()` discards it.
- **CLI.** `alg releases <day> [--source …]` and `alg trace <aircraft> --day <day> [--source …] [--no-fallback] [--out DIR]` run one day by hand; `alg fetch` runs the whole pipeline (see "CLI").

P2 measurements (2026-12-10, home connection, cold cache, defaults):

| Day | Archive | Requests | Transferred | Time | Trace |
|---|---|---|---|---|---|
| 2026-12-08 (split) | 3.61 GB | 606 | 48.3 MB | ~5 s | a4417d, byte-identical to the fixture |
| 2026-12-01 (split) | 3.52 GB | 608 | 48.8 MB | 8.5 s (CLI, debug build) | a4417d, byte-identical |
| 2023-09-15 (single `.tar`) | 1.86 GB | 599 | 44.5 MB | ~5 s | a4417d, byte-identical |

Tuning left open: the probe length (64 KB) against the miss rate, and densify's cost when the target bucket is one of the ~5% not hit directly.

### Cache
Because only small pieces are retrieved, the cache is MB-scale plain files (no database). It is shared by the CLI and the app, and it is never part of the repository.

**Location.** The first that applies:
1. `--cache-dir <path>` (CLI), or the path set in the app's settings panel
2. the `ALG_CACHE_DIR` environment variable
3. the OS cache directory: `%LOCALAPPDATA%\alg` (Windows), `~/Library/Caches/alg` (macOS), `$XDG_CACHE_HOME/alg` or `~/.cache/alg` (Linux)

For development, `scripts/dev-env.{ps1,sh}` points `ALG_CACHE_DIR` at `.cache/` in the repository, which is gitignored.

**Layout** (layout version 1):
```
<root>/
  CACHEDIR.TAG                            marks the folder as a cache, so backup tools skip it
  cache.json                              {"layout": 1}, checked on open
  db/aircraft.csv.gz                      tar1090-db aircraft database, as downloaded
  db/aircraft.json                        source URL, fetched-at, checked-at, SHA-256, size,
                                          ETag / Last-Modified
  releases/globe_history_<year>.md        cached RELEASES.md (+ .json: URL, fetched-at, ETag)
  index/<YYYY-MM-DD>/<release-tag>.json   per-day index, one per release: parts (name, size,
                                          ETag), probes, walked buckets with their members
  traces/<YYYY-MM-DD>/<release-tag>/<icao>.json.gz
                                          extracted raw members, byte-for-byte as published
  fixtures/                               development-only data rebuilt from committed recipes
                                          (e.g. aircraft-db-slice.csv); never used by the app
```

Rules:
- Keys use the full release tag (`v2026.12.08-planes-readsb-prod-0`), because prod/staging/mlatonly and `-0`/`-1` are different data.
- The UTC day is the top level under `index/` and `traces/`, so clearing a date range removes whole day directories.
- Writes are atomic (write to a temporary file in the same directory, then rename), so an interrupted run never leaves a half-written entry.
- A layout version the code does not know is refused, not overwritten.

Full day archives are never kept.

#### Cache management
Implementation (`alg_core::cache`, P5 `p5/cache-ops`), shared by the CLI and the app:
- **Usage** (`Cache::usage`): bytes by area (aircraft DB, release lists, indexes, traces, fixtures) and by UTC day, and the free space on the volume (`fs4`).
- **Clearing** (`Cache::clear`): everything, or a range of UTC days (both ends included), e.g. all of 2023–2024. It must not run during a retrieval.
- **Only alg's own files are removed:** the DB's two files, `releases/globe_history_*`, and day-named directories under `index/` and `traces/`. Other files in the folder are left alone, so a cache pointed at a folder in use does no harm. `fixtures/`, `cache.json` and `CACHEDIR.TAG` always stay.
- **Retention** (`Cache::prune`): optional, off by default. An age limit drops days not *used* for N days; a size cap drops the least recently used days until the cache (without `fixtures/`) fits. Use is recorded in `index/<day>/.used` (Unix seconds) on every retrieval of the day, cached or not, so an old day that is still looked at stays. The DB and release lists count towards the size but are never pruned. A day cached before the marker existed counts as used when its folders last changed.
- **CLI:** `alg cache path`, `info [--json]`, `clear [--from D --to D] [--yes]` (asks first; without a terminal it needs `--yes`), `prune [--max-size 500MB] [--max-age 180d]`.
