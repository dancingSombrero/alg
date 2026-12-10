# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

**alg** — ADS-B Log Generator. Its purpose is to pull data from the adsb.lol archives and turn it into presentable flight logs.

## Current state

There is no source code yet. The design and phased plan are in `docs/DESIGN.md` and `docs/ROADMAP.md`. Read them before starting work.

- Stack (decided): Tauri 2 desktop app, with a Rust core (`crates/alg-core`), a Rust CLI (`crates/alg-cli`) and a React + TypeScript UI (`app/`).
- Data retrieval fetches only the needed tar bucket via HTTP Range requests rather than downloading whole day archives (see DESIGN.md, "Archival data retrieval").
- Branches are named `pN/<topic>`, and the work follows the roadmap phases.

When the code scaffolding lands (roadmap P1), update this file with the real commands (build, lint, run all tests, run a single test).
