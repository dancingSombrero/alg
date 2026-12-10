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

### P3) Report
HTML track log report (header, map, altitude/airspeed profile, data sources and attribution), PDF export, and the combined report (summary table page + per-window pages). Rendered from fixtures.
Exit: one-page PDF and combined PDF reviewed and approved.

### P4) GUI
Aircraft input with live resolution, time-window rows with IANA zone pickers and validation (including DST edge cases), progress bars driven by core progress events (stages, colours, tooltips), and per-row and combined Page/Archive actions. Wired to the real core.
Exit: end-to-end generation from the GUI for single and multiple windows.

### P5) Cache management & polish
Cache settings panel (usage, available space, size/age retention, clear all or by date range), error UX, packaging and code signing, and a release workflow.
Exit: an installable release artifact.
