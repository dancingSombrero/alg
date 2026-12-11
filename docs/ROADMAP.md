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

### P4) GUI
Aircraft input with live resolution, time-window rows with IANA zone pickers and validation (including DST edge cases), progress bars driven by core progress events (stages, colours, tooltips), and per-row and combined Page/Archive actions. Wired to the real core.
Exit: end-to-end generation from the GUI for single and multiple windows.

### P5) Cache management & polish
Cache settings panel (usage, available space, size/age retention, clear all or by date range), error UX, packaging and code signing, and a release workflow.
Exit: an installable release artifact.
