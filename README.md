# alg

ADS-B Log Generator: pull data from the [adsb.lol](https://adsb.lol) archives and create presentable flight logs.

## Status

Early development. See [docs/ROADMAP.md](docs/ROADMAP.md) for the phases and [docs/DESIGN.md](docs/DESIGN.md) for the design.

## Installing

There is no public release yet. [docs/RELEASING.md](docs/RELEASING.md) says how the installers are built and what to expect from unsigned ones.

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

## Licence

The code is licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in this project by you, as defined in the Apache-2.0 licence,
shall be dual-licensed as above, without any additional terms or conditions.

### Data

Trace data (including the files in `fixtures/traces` and `fixtures/tar`) comes
from adsb.lol and is made available under the
[ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/). It is not covered
by the code licence above. Archives that ALG exports carry the ODbL as well.
