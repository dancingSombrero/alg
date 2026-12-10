# Point ALG at the repository-local cache for development. Dot-source it:
#   . scripts/dev-env.ps1
$env:ALG_CACHE_DIR = Join-Path (Resolve-Path (Join-Path $PSScriptRoot '..')) '.cache'
Write-Host "ALG_CACHE_DIR=$env:ALG_CACHE_DIR"
