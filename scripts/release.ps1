# Build the release files for this platform into target/release-artifacts/v<version>/.
# Needs a clean working tree (see docs/RELEASING.md).
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

function Invoke-Step { param([scriptblock]$Cmd) & $Cmd; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE } }

Push-Location app
try {
    Invoke-Step { npm ci --no-audit --no-fund }
    Invoke-Step { npm run release }
} finally { Pop-Location }
