# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

**alg** — ADS-B Log Generator. Its purpose is to pull data from the adsb.lol archives and turn it into presentable flight logs.

The design and phased plan are in `docs/DESIGN.md` and `docs/ROADMAP.md`. Read them before starting work. Prerequisites and the full command table are in `docs/DEVELOPMENT.md`.

## Structure

- Tauri 2 desktop app, with a Rust core (`crates/alg-core`), a Rust CLI (`crates/alg-cli`, binary `alg`), the Tauri shell (`app/src-tauri`) and a React + TypeScript UI (`app/ui`, built with Vite).
- One Cargo workspace at the root. `default-members` is core + CLI only, so `cargo build`/`cargo test` without `--workspace` skips compiling Tauri.
- The npm project lives in `app/` (Vite `root` is `app/ui`). Run npm commands from `app/`.
- `alg-core` stays UI-independent; the CLI and Tauri shell are thin layers.
- Data retrieval fetches only the needed tar bucket via HTTP Range requests rather than downloading whole day archives (see DESIGN.md, "Archival data retrieval").

## Commands

- All checks (what CI runs): `scripts/check.ps1` (or `scripts/check.sh`)
- Build CLI + app bundle: `scripts/build.ps1`; clean: `scripts/clean.ps1 [-All]`
- Run app (dev): `cd app && npm run tauri dev`
- Run CLI: `cargo run -p alg-cli -- inspect <trace.json>`
- Rust tests: `cargo test --workspace`; one test: `cargo test -p alg-core trace::tests::parses_gzipped`
- Network tests are `#[ignore]`d: `cargo test --workspace -- --ignored`
- UI tests: `cd app && npm test`; one test: `npx vitest run -t "<name>"`
- Cache: `--cache-dir`, else `ALG_CACHE_DIR`, else the OS cache dir. For dev, use `.cache/` (gitignored; `. scripts/dev-env.ps1`). Rebuild the aircraft DB slice: `cargo run -p alg-cli -- --cache-dir .cache dev aircraft-db-slice`
- Lint: `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all`; in `app/`: `npm run lint`, `npm run format`, `npm run typecheck`

## Conventions

- Branches are named `pN/<topic>`, and the work follows the roadmap phases.
- Never start work on a phase until every preceding phase is complete: its exit criteria in `docs/ROADMAP.md` are met and its branches are merged into main. This holds even when asked to begin a later phase. Instead, point out which earlier phase is unfinished and ask before going on.
- Default tests use checked-in fixtures; anything hitting the network is opt-in.
- Never commit third-party data without a clear licence (e.g. tar1090-db): commit a recipe under `fixtures/` and rebuild it into the cache.
- Licence: MIT OR Apache-2.0 for code; adsb.lol data is ODbL 1.0.
