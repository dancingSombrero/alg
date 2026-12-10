#!/usr/bin/env sh
# Build the CLI (release) and the desktop app bundle.
set -eu
cd "$(dirname "$0")/.."

cargo build --release -p alg-cli
cd app
npm ci --no-audit --no-fund
npm run tauri build
