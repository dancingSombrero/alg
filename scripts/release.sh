#!/usr/bin/env sh
# Build the release files for this platform into target/release-artifacts/v<version>/.
# Needs a clean working tree (see docs/RELEASING.md).
set -eu
cd "$(dirname "$0")/../app"

npm ci --no-audit --no-fund
npm run release
