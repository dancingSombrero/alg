#!/usr/bin/env sh
# Remove build outputs. Pass --all to also remove node_modules.
set -eu
cd "$(dirname "$0")/.."

cargo clean
rm -rf app/ui/dist app/node_modules/.tmp app/src-tauri/gen/schemas
if [ "${1:-}" = "--all" ]; then
  rm -rf app/node_modules
fi
