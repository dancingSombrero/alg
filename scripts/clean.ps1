# Remove build outputs. Pass -All to also remove node_modules.
param([switch]$All)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

cargo clean
foreach ($p in 'app/ui/dist', 'app/node_modules/.tmp', 'app/src-tauri/gen/schemas', 'app/src-tauri/bundled') {
    if (Test-Path $p) { Remove-Item -Recurse -Force $p }
}
if ($All -and (Test-Path 'app/node_modules')) { Remove-Item -Recurse -Force 'app/node_modules' }
