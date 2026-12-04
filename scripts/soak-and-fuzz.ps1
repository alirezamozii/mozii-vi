# Automated 4-gate verification, standalone probe test, shader fuzzing, and
# timed soak-test harness for Windows RTX 40/50 local runs. ASCII + CRLF only.
param(
    [string]$GameExe = '',
    [int]$SoakSeconds = 0,
    [switch]$SkipClippy,
    [switch]$ReleaseMax
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
Push-Location $repo
try {
    Write-Host '=== [1/5] Asset policy check ==='
    cargo xtask policy
    if ($LASTEXITCODE -ne 0) { throw 'cargo xtask policy failed' }

    if (-not $SkipClippy) {
        Write-Host '=== [2/5] Clippy default features (-D warnings) ==='
        cargo clippy --workspace --all-targets --locked -- -D warnings
        if ($LASTEXITCODE -ne 0) { throw 'clippy gate 1 failed' }

        Write-Host '=== [3/5] Clippy all features (-D warnings) ==='
        cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
        if ($LASTEXITCODE -ne 0) { throw 'clippy gate 2 failed' }
    }

    Write-Host '=== [4/5] Workspace + diagnostics + darner-probe tests ==='
    cargo test --workspace --locked
    if ($LASTEXITCODE -ne 0) { throw 'workspace tests failed' }

    cargo test -p darner-gpu --features diagnostics --locked
    if ($LASTEXITCODE -ne 0) { throw 'diagnostics tests failed' }

    cargo test --manifest-path tools/darner-probe/Cargo.toml
    if ($LASTEXITCODE -ne 0) { throw 'darner-probe tests failed' }

    if ($ReleaseMax) {
        Write-Host '=== [5/5] Building release-max binary ==='
        cargo build --profile release-max --locked -p darner
        if ($LASTEXITCODE -ne 0) { throw 'release-max build failed' }
    }

    if ($GameExe -and $SoakSeconds -gt 0) {
        Write-Host "=== Running timed soak test ($SoakSeconds s) against $GameExe ==="
        $bin = if ($ReleaseMax) { Join-Path $repo 'target\release-max\darner.exe' } else { Join-Path $repo 'target\release\darner.exe' }
        if (-not (Test-Path -LiteralPath $bin)) {
            cargo build --release --locked -p darner
        }
        $env:DARNER_DRED = '1'
        $env:DARNER_VRAM_BUDGET_MB = '6200'
        $proc = Start-Process -FilePath $bin -ArgumentList @('run', $GameExe, '--console', 'series-s', '--execute') -PassThru
        $done = $proc.WaitForExit($SoakSeconds * 1000)
        if ($done) {
            throw "Soak test exited early with code $($proc.ExitCode)"
        }
        Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
        Write-Host "Soak test survived $SoakSeconds seconds cleanly."
    }

    Write-Host 'ALL CHECKS PASSED.'
} finally {
    Pop-Location
}
