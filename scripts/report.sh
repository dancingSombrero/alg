#!/usr/bin/env sh
# Render report models to standalone HTML and PDF (headless Edge/Chrome).
#   scripts/report.sh [a.report.json ...]   render these (default: the P3 fixture samples)
# Environment: OUT (default .cache/report), TILES osm|none, PAPER letter|a4.
set -eu
cd "$(dirname "$0")/.."
OUT="${OUT:-.cache/report}"
TILES="${TILES:-osm}"
PAPER="${PAPER:-letter}"
mkdir -p "$OUT"
npm --prefix app run build:report

if [ "$#" -eq 0 ]; then
  # The P3 exit check, from fixtures only (no network for the data).
  D8=fixtures/traces/2026-12-08_prod_a4417d.json.gz
  D1=fixtures/traces/2026-12-01_prod_a4417d.json.gz
  TZ_=America/New_York
  cargo run -q -p alg-cli -- report "$D8" --tz "$TZ_" --from "2026-12-08 11:00" --to "2026-12-08 15:00" \
    --out "$OUT/N3731T_single.report.json"
  cargo run -q -p alg-cli -- report "$D8" "$D1" --tz "$TZ_" \
    --from "2026-12-08 11:00" --to "2026-12-08 15:00" \
    --from "2026-12-08 08:00" --to "2026-12-08 10:00" \
    --from "2026-12-01 08:30" --to "2026-12-01 19:00" \
    --out "$OUT/N3731T_combined.report.json"
  set -- "$OUT/N3731T_single.report.json" "$OUT/N3731T_combined.report.json"
fi

for m in "$@"; do
  name=$(basename "$m" | sed -E 's/(\.report)?\.json$//')
  node app/scripts/report.ts "$m" --html "$OUT/$name.html" --pdf "$OUT/$name.pdf" \
    --tiles "$TILES" --paper "$PAPER"
done
