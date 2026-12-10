# alg

ADS-B Log Generator: pull data from the [adsb.lol](https://adsb.lol) archives and create presentable flight logs.

## Status

Early development. See [docs/ROADMAP.md](docs/ROADMAP.md) for the phases and [docs/DESIGN.md](docs/DESIGN.md) for the design.

## Layout

```
crates/alg-core/   Rust library: retrieval, trace parsing, analysis, export
crates/alg-cli/    `alg` command-line tool over alg-core
app/src-tauri/     Tauri 2 desktop shell
app/ui/            React + TypeScript UI (Vite)
scripts/           check / build / clean (PowerShell and sh)
docs/              design, roadmap, development guide
```

## Getting started

Prerequisites, commands and conventions are in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## Data licence

Trace data comes from adsb.lol and is made available under the
[ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/).
