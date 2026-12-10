# Build the CLI (release) and the desktop app bundle.
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

function Invoke-Step { param([scriptblock]$Cmd) & $Cmd; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE } }

Invoke-Step { cargo build --release -p alg-cli }
Push-Location app
try {
    Invoke-Step { npm ci --no-audit --no-fund }
    Invoke-Step { npm run tauri build }
} finally { Pop-Location }
