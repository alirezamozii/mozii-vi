# Removes web scaffold files created in browser/container environments and runs all 4 Darner CI gates.
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root

try {
    $strayFiles = @(
        'package.json',
        'metadata.json',
        'index.html',
        'vite.config.ts',
        'tsconfig.json',
        'eslint.config.js',
        'bun.lock'
    )
    $strayDirs = @('src', 'public')

    Write-Host '=== Cleaning web scaffold artifacts (if present) ===' -ForegroundColor Cyan
    foreach ($f in $strayFiles) {
        if (Test-Path $f) {
            Remove-Item -Force $f
            Write-Host "  removed file: $f"
        }
    }
    foreach ($d in $strayDirs) {
        if (Test-Path $d) {
            Remove-Item -Recurse -Force $d
            Write-Host "  removed dir:  $d"
        }
    }

    Write-Host '=== Gate 1/4: cargo clippy --workspace --all-targets --locked -- -D warnings ===' -ForegroundColor Cyan
    & cargo clippy --workspace --all-targets --locked -- -D warnings
    if ($LASTEXITCODE -ne 0) { throw "Gate 1 (clippy default features) failed with exit code $LASTEXITCODE" }

    Write-Host '=== Gate 2/4: cargo clippy --workspace --all-targets --all-features --locked -- -D warnings ===' -ForegroundColor Cyan
    & cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
    if ($LASTEXITCODE -ne 0) { throw "Gate 2 (clippy --all-features) failed with exit code $LASTEXITCODE" }

    Write-Host '=== Gate 3/4: cargo test --workspace --locked ===' -ForegroundColor Cyan
    & cargo test --workspace --locked
    if ($LASTEXITCODE -ne 0) { throw "Gate 3 (cargo test --workspace) failed with exit code $LASTEXITCODE" }

    Write-Host '=== Gate 4/4: cargo xtask policy ===' -ForegroundColor Cyan
    & cargo xtask policy
    if ($LASTEXITCODE -ne 0) { throw "Gate 4 (cargo xtask policy) failed with exit code $LASTEXITCODE" }

    Write-Host 'ALL 4 DARNER CI GATES PASSED!' -ForegroundColor Green
}
finally {
    Pop-Location
}
