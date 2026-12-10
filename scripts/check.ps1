# Run every check CI runs: format, lint, tests (Rust and UI).
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

function Invoke-Step { param([scriptblock]$Cmd) & $Cmd; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE } }

Invoke-Step { cargo fmt --all -- --check }
Invoke-Step { cargo clippy --workspace --all-targets -- -D warnings }
Invoke-Step { cargo test --workspace }

Push-Location app
try {
    Invoke-Step { npm ci --no-audit --no-fund }
    Invoke-Step { npm run format:check }
    Invoke-Step { npm run lint }
    Invoke-Step { npm run typecheck }
    Invoke-Step { npm test }
} finally { Pop-Location }
