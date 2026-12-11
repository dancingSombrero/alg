# Render report models to standalone HTML and PDF (headless Edge/Chrome).
#   scripts/report.ps1 -Model a.report.json [-Model b.report.json]   render these
#   scripts/report.ps1                                                render the P3 fixture samples
# Options: -Out DIR (default .cache/report), -Tiles osm|none, -Paper letter|a4.
param(
    [string[]]$Model = @(),
    [string]$Out = '.cache/report',
    [ValidateSet('osm', 'none')][string]$Tiles = 'osm',
    [ValidateSet('letter', 'a4')][string]$Paper = 'letter'
)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

function Invoke-Step { param([scriptblock]$Cmd) & $Cmd; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE } }

New-Item -ItemType Directory -Force $Out | Out-Null
Invoke-Step { npm --prefix app run build:report }

if ($Model.Count -eq 0) {
    # The P3 exit check, from fixtures only (no network for the data).
    $d8 = 'fixtures/traces/2026-12-08_prod_a4417d.json.gz'
    $d1 = 'fixtures/traces/2026-12-01_prod_a4417d.json.gz'
    $tz = 'America/New_York'
    Invoke-Step { cargo run -q -p alg-cli -- report $d8 --tz $tz --from '2026-12-08 11:00' --to '2026-12-08 15:00' --out "$Out/N3731T_single.report.json" }
    Invoke-Step { cargo run -q -p alg-cli -- report $d8 $d1 --tz $tz `
            --from '2026-12-08 11:00' --to '2026-12-08 15:00' `
            --from '2026-12-08 08:00' --to '2026-12-08 10:00' `
            --from '2026-12-01 08:30' --to '2026-12-01 19:00' `
            --out "$Out/N3731T_combined.report.json" }
    $Model = @("$Out/N3731T_single.report.json", "$Out/N3731T_combined.report.json")
}

foreach ($m in $Model) {
    $name = [IO.Path]::GetFileName($m) -replace '(\.report)?\.json$', ''
    $html = Join-Path $Out "$name.html"
    $pdf = Join-Path $Out "$name.pdf"
    Invoke-Step { node app/scripts/report.ts $m --html $html --pdf $pdf --tiles $Tiles --paper $Paper }
}
