# Development guide

## Prerequisites

- **Rust** stable (with `rustfmt` and `clippy`), edition 2024. Install with [rustup](https://rustup.rs).
- **Node.js** LTS with npm (22.18 or later: the report script runs TypeScript directly).
- **Edge or Chrome** to print reports to PDF (optional; `ALG_BROWSER` picks one).
- **Tauri system dependencies**, see [tauri.app/start/prerequisites](https://tauri.app/start/prerequisites/):
  - Windows: Microsoft C++ Build Tools and WebView2 (preinstalled on Windows 11).
  - macOS: Xcode Command Line Tools.
  - Linux: `libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf` (Debian/Ubuntu names).

Once, after cloning: `cd app && npm ci`.

## Commands

Run Rust commands from the repository root and npm commands from `app/`.

| Task | Command |
|---|---|
| All checks (what CI runs) | `scripts/check.ps1` or `scripts/check.sh` |
| Build CLI + app bundle | `scripts/build.ps1` or `scripts/build.sh` |
| Installers with the CLI and the notices | `cd app && npm run bundle` |
| Release files for this platform (clean tree) | `scripts/release.ps1` or `scripts/release.sh`, see [RELEASING.md](RELEASING.md) |
| Third-party notices only | `cd app && npm run notices` |
| Clean build outputs | `scripts/clean.ps1 [-All]` or `scripts/clean.sh [--all]` |
| Run the desktop app (dev, hot reload) | `cd app && npm run tauri dev` |
| Run the CLI | `cargo run -p alg-cli -- <args>`, e.g. `cargo run -p alg-cli -- inspect trace.json` |
| Rust tests | `cargo test --workspace` |
| One Rust test | `cargo test -p alg-core trace::tests::parses_gzipped` |
| Network tests (opt-in) | `cargo test --workspace -- --ignored` |
| End-to-end `alg fetch` check (network) | `cargo test -p alg-cli --test fetch_live -- --ignored` (set `ALG_CACHE_DIR` to an **absolute** path to reuse a cache; tests run from the crate folder) |
| Regenerate export golden files (review the diff) | `ALG_UPDATE_GOLDEN=1 cargo test -p alg-core --lib export` |
| UI tests | `cd app && npm test` |
| One UI test | `cd app && npx vitest run -t "renders the header"` |
| Use the repo-local cache (`.cache/`) | `. scripts/dev-env.ps1` or `. scripts/dev-env.sh` (sets `ALG_CACHE_DIR`) |
| Show the cache root | `cargo run -p alg-cli -- cache path` |
| Resolve an aircraft to its hex | `cargo run -p alg-cli -- resolve N3731T` (`--offline` uses the cached DB only) |
| Download / revalidate the aircraft DB | `cargo run -p alg-cli -- db update [--force]` |
| Validate a time window (UTC bounds, days) | `cargo run -p alg-cli -- window --from "2026-12-08 18:00" --to "2026-12-09 01:00" --tz America/New_York` |
| Analyse a window over trace files (legs, warnings, status) | `cargo run -p alg-cli -- analyse fixtures/traces/2026-12-08_prod_a4417d.json.gz --from "2026-12-08 13:00" --to "2026-12-08 15:00"` |
| Report model (JSON) from local traces | `cargo run -p alg-cli -- report fixtures/traces/2026-12-08_prod_a4417d.json.gz --from "2026-12-08 11:00" --to "2026-12-08 15:00" --tz America/New_York --out single.report.json` |
| Regenerate report golden models (review the diff) | `ALG_UPDATE_GOLDEN=1 cargo test -p alg-core --lib report` |
| Build the standalone report template | `cd app && npm run build:report` |
| Report model → standalone HTML (+ PDF via headless Edge/Chrome) | `cd app && npm run report -- model.report.json --pdf out.pdf [--tiles none] [--paper a4]` |
| Render the P3 fixture sample reports (HTML + PDF into `.cache/report/`) | `scripts/report.ps1` or `scripts/report.sh` |
| Preview the report page in a browser | `cd app && npm run build`, copy a model into `ui/dist/`, `npx vite preview`, open `/report.html?model=<file>` (`&tiles=none` for no map tiles) |
| List a day's releases | `cargo run -p alg-cli -- releases 2026-12-08` |
| Extract one day's trace into the cache | `cargo run -p alg-cli -- trace N3731T --day 2026-12-08 [--out DIR]` |
| Rebuild the aircraft DB test slice | `cargo run -p alg-cli -- --cache-dir .cache dev aircraft-db-slice` |
| Rust lint / format | `cargo clippy --workspace --all-targets -- -D warnings` / `cargo fmt --all` |
| UI lint / format / types | `npm run lint` / `npm run format` / `npm run typecheck` |

A plain `cargo build` or `cargo test` without `--workspace` covers only `alg-core` and
`alg-cli` (the workspace `default-members`), which skips compiling Tauri.

## Cache

The CLI and app share one cache: `--cache-dir`, else `ALG_CACHE_DIR`, else the OS
cache directory (layout in DESIGN.md, "Cache"). During development, point it at
`.cache/` in the repository, which is gitignored. Data that tests need but that
cannot be committed (the aircraft DB slice) is rebuilt into `<cache>/fixtures/`
from a recipe committed in `fixtures/` (see `fixtures/README.md`).

## Conventions

- Branches are `pN/<topic>`, following the roadmap phases (see ROADMAP.md).
- Default tests use checked-in fixtures only. Tests that touch the network are `#[ignore]`. Tests that need rebuilt cache fixtures skip, with a message, when those are absent.
- `alg-core` stays UI-independent. The Tauri shell and CLI are thin layers over it.
- Clippy warnings fail CI.

## CI

`.github/workflows/ci.yml` runs lint (rustfmt, clippy, eslint, prettier, tsc) on Linux, and
tests plus an app build on Windows, macOS and Linux.
