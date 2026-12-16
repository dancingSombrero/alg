# ALG · ADS-B Log Generator

[![CI](https://github.com/dancingSombrero/alg/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/dancingSombrero/alg/actions/workflows/ci.yml)

Enter an aircraft and one or more time windows, and ALG creates presentable flight logs from the [adsb.lol](https://adsb.lol) archives, which go back to February 2023.

**Status: beta.**

## What it makes

For each time window:

- **A report** (PDF or HTML): the track on a map, altitude and speed over time, the legs flown, and the data sources.
- **An archive** (ZIP): the track as CSV, GeoJSON, KML and GPX, the raw data as published, and a manifest with checksums.

Several windows can also go into one combined report or archive.

<img src="docs/images/report-flight.png" alt="Report page for N3731T, a Boeing 737-800: its track from Boston to Florida on a map, with altitude and ground speed below" width="640">

## Example: the app

1. Enter a tail number or ICAO hex address, here `N3731T`.
2. Add time windows, each with its own time zone, or import them from a CSV file.
3. Choose **Generate**. ALG downloads only the parts of the archive it needs.
4. Save a report or an archive for one window, or for all of them together with the buttons at the top.

![The app with three finished time windows for N3731T, one of them with two warnings](docs/images/app.png)

ALG points out what a reader should know, for example when a window starts or ends in the middle of a flight. A combined report opens with a summary of all windows:

![Summary table of a combined report: three timeframes with legs, first and last positions, airborne time, maximum altitude and warnings](docs/images/report-summary.png)

A CSV file has one window per line: start date, time and zone, then end date, time and zone.

```
12/8/2026,11:00,EST,12/8/2026,15:00,EST
12/8/2026,08:00,EST,12/8/2026,10:00,EST
12/1/2026,08:30,EST,12/1/2026,19:00,EST
```

## Example: the command line

The `alg` tool does the same without the app:

```
alg fetch --reg N3731T --tz America/New_York --from "2026-12-08 11:00" --to "2026-12-08 15:00" --out logs
```

It reports each window's result and writes `logs/N3731T_20261208T1600Z_20261208T2000Z.zip` (file names use UTC):

```
window 1: … green: 1045 points, 1 leg, 177 min airborne
```

Use `--windows-csv windows.csv` in place of `--tz`, `--from` and `--to` to read the windows from a file. `alg --help` lists the other commands.

## Installing

There is no public release yet. [docs/RELEASING.md](docs/RELEASING.md) says how to build the installers and what to expect from unsigned ones.

## Development

[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) has the prerequisites, commands and conventions, [docs/DESIGN.md](docs/DESIGN.md) the design, and [docs/ROADMAP.md](docs/ROADMAP.md) the phases.

```
crates/alg-core/   Rust library: retrieval, trace parsing, analysis, export
crates/alg-cli/    `alg` command-line tool over alg-core
app/src-tauri/     Tauri 2 desktop shell
app/ui/            React + TypeScript UI (Vite)
scripts/           check / build / release / clean (PowerShell and sh)
docs/              design, roadmap, development and release guides
```

## Licence

ALG is dual-licensed under the [MIT License](LICENSE-MIT) and the [Apache License 2.0](LICENSE-APACHE) (`MIT OR Apache-2.0`). Contributions are accepted under the same terms.

### Data

Trace data, including the files in `fixtures/traces` and `fixtures/tar` and the tracks in the images above, comes from adsb.lol and is made available under the [ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/). It is not covered by the code licence. Archives that ALG exports carry the ODbL as well. Map data and tiles in the images are © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright).
