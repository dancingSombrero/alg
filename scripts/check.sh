#!/usr/bin/env sh
# Run every check CI runs: format, lint, tests (Rust and UI).
set -eu
cd "$(dirname "$0")/.."

cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

cd app
npm ci --no-audit --no-fund
npm run format:check
npm run lint
npm run typecheck
npm test
