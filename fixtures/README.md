# Test fixtures

Small, real data used by the default (offline) test suite. Contains data from
[adsb.lol](https://adsb.lol), made available under the
[ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/).

Fixtures were procured on 2026-12-10 with the P0 spike (`spike/p0-retrieval`).
Aircraft with privacy flags (PIA/LADD in `dbFlags`) are deliberately excluded.

## `traces/`

Raw `trace_full_<icao>.json` members, **byte-for-byte as published** (gzipped),
named `<UTC day>_<source>_<icao>.json.gz`.

| File | Release | Aircraft | Points | Leg starts | SHA-256 |
|---|---|---|---|---|---|
| `2023-09-15_prod_a4417d.json.gz` | `v2023.09.15-planes-readsb-prod-0` (single `.tar`) | N3731T, B738 | 2146 | 5 | `360a50bb…eb7c` |
| `2026-12-01_prod_a4417d.json.gz` | `v2026.12.01-planes-readsb-prod-0` | N3731T, B738 | 4179 | 2 | `1b597f46…1db5` |
| `2026-12-08_prod_a4417d.json.gz` | `v2026.12.08-planes-readsb-prod-0` | N3731T, B738 | 4554 | 3 | `170a8d2d…4763` |
| `2026-12-08_prod_a2a07d.json.gz` | `v2026.12.08-planes-readsb-prod-0` | N269AS, DV20 (no `desc`) | 3284 | 2 | `85ceeea2…f100` |

## `tar/`

`v2026.12.08-planes-readsb-prod-0_2083389440_262144.bin`: 256 KiB of the
virtual archive (`.tar.aa` + `.tar.ab`) starting at offset 2,083,389,440 (in
`.tar.ab` at 83,389,440). It spans the end of bucket `28` and the start of
bucket `7d`, including the `./traces/7d/` directory entry that marks the bucket
start. **Header blocks are byte-exact; all member data is zeroed** (it belonged
to other aircraft). Use it for header parsing and bucket-walk tests.

## `aircraft-db/`

`aircraft-slice.csv`: 34 rows of `wiedehopf/tar1090-db` (branch `csv`,
`aircraft.csv.gz`, fetched 2026-12-10). Semicolon-separated, no header:
`icao;registration;type;flags;description;year;owner/operator;`. `flags` is a
bit string (military, interesting, PIA, LADD), with trailing zeros omitted.
Includes the fixture aircraft, three "Miscode" rows, US and non-US entries,
and a military-flagged row. Rows with PIA/LADD flags are excluded.
