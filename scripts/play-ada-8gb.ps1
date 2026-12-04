# One-click launcher tuned for 8 GB NVIDIA RTX 40/50 Laptops (AD106/AD107/GB206:
# 8 GB GDDR6, 128-bit bus, large L2 cache, hybrid P+E laptop CPU, Dynamic Boost power budget).
# PLAY_ADA_8GB.cmd runs this.
#
# Key principles on an 8 GB Ada laptop:
#   - Stay below the 8 GB WDDM eviction cliff (DARNER_VRAM_BUDGET_MB=6200)
#   - Pin frame-critical render targets, card buffers, and RT heaps at MAXIMUM residency
#   - Keep Frame Generation off by default so DLSS-G's ~800 MB-1.2 GB optical-flow/history
#     surfaces do not trigger PCIe VRAM thrashing on 8 GB cards
#   - Offload texture detiling to GPU compute (DARNER_GPU_DETILE=1) and pin background
#     pools + D3D shader compilers onto E-cores (DARNER_E_CORE_BG=1) to preserve Dynamic Boost
#     power headroom and P-core latency
#   - Enable hardware Variable-Rate Shading (DARNER_VRS=1) and zero busy-wait spin (DARNER_WAIT_SPIN=0)
#   - Mode 3 enables experimental DXR 1.1 Hardware RT with async static BLAS compaction
#     (DARNER_HW_RT_COMPACT=1) and a 768 MiB BLAS budget
param(
    [ValidateSet('1', '2', '3', '4', '5')][string]$Mode = '1',
    [string]$GameDir = '',
    [switch]$Check,
    [switch]$NoBackup
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent

function Test-GameDir([string]$d) {
    if (-not $d -or -not (Test-Path -LiteralPath (Join-Path $d 'game_scarlett_master.exe'))) { return $false }
    return (Test-Path -LiteralPath (Join-Path $d 'shaders.rpf')) -or (Test-Path -LiteralPath (Join-Path $d 'MicrosoftGame.config'))
}
function Find-GameDir {
    $txt = Join-Path $repo 'game_dir.txt'
    if (Test-Path -LiteralPath $txt) {
        $d = (Get-Content -LiteralPath $txt -Encoding UTF8 -TotalCount 1).Trim().Trim('"')
        if (Test-GameDir $d) { return $d }
    }
    foreach ($drive in (Get-PSDrive -PSProvider FileSystem | Where-Object { $null -ne $_.Free })) {
        $cands = @(Get-ChildItem -LiteralPath $drive.Root -Directory -ErrorAction SilentlyContinue)
        $cands += @($cands | ForEach-Object { Get-ChildItem -LiteralPath $_.FullName -Directory -ErrorAction SilentlyContinue })
        foreach ($c in $cands) { if (Test-GameDir $c.FullName) { return $c.FullName } }
    }
    return $null
}

if (-not $GameDir) { $GameDir = Find-GameDir }
if (-not (Test-GameDir $GameDir)) {
    Write-Host 'Game folder not found. Put its full path on the first line of game_dir.txt in this folder.'
    exit 1
}
$gameExe = Join-Path $GameDir 'game_scarlett_master.exe'

$more = @{
    DARNER_VRAM_BUDGET_MB     = '6200'
    DARNER_RESIDENCY_HIGH     = '1'
    DARNER_GPU_DETILE         = '1'
    DARNER_E_CORE_BG          = '1'
    DARNER_VRS                = '1'
    DARNER_VRS_MASK           = '1'
    DARNER_WAIT_SPIN          = '0'
    DARNER_MIP_BIAS           = 'auto-soft'
    DARNER_ANISOTROPY         = '16'
    DARNER_ALIAS_KEEP_PARTIAL = '1'
    DARNER_TEXTURE_QUALITY    = 'high'
    DARNER_PLACED_ORDER       = '1'
    DARNER_REFLEX             = 'on'
    DARNER_DSTORAGE_IO        = 'ioring'
    DARNER_AUDIO_MMCSS        = '1'
    DARNER_AUDIO_AVX2         = '1'
    DARNER_RAW_MOUSE          = '1'
    DARNER_NAN_FIREWALL       = '1'
    DARNER_LOW_JITTER_OS      = '1'
    DARNER_FRAME_LATENCY_1    = '1'
    DARNER_DRS                = '1'
    DARNER_PANEL_IO           = '1'
}

# Experimental opt-in switches (uncomment or export before launching to test):
#   DARNER_GPU_BCPACK=1     GPU compute BCPack BC1-BC7 unpacker
#   DARNER_DLSS_RR=1        NVIDIA DLSS 3.5 Ray Reconstruction (requires sl.dlss_d.dll)
#   DARNER_HW_RT_OMM=1      Ada Opacity Micro-Maps for foliage alpha-tested geometry
#   DARNER_HW_RT_PTLAS=1    Partitioned TLAS dirty-cell incremental updates
#   DARNER_LATE_LATCH=1     ReBAR pre-submit camera CBV late-latching

switch ($Mode) {
    '1' {
        $opts = @{ SeriesS = $true; Dlss = 'quality'; Fps = 60 }
        $what = 'Ada 8GB 60 FPS Crisp: Series S, DLSS Quality, Reflex On, 6.2 GB VRAM cap'
    }
    '2' {
        $opts = @{ SeriesS = $true; Dlss = 'balanced'; Fps = 60 }
        $more.DARNER_REFLEX = 'boost'
        $what = 'Ada 8GB Max Smoothness: Series S, DLSS Balanced, Reflex Boost, 60 FPS'
    }
    '3' {
        $opts = @{ SeriesS = $true; Dlss = 'balanced'; Fps = 60 }
        $more.DARNER_HW_RT = '1'
        $more.DARNER_HW_RT_COMPACT = '1'
        $more.DARNER_HW_RT_BLAS_BUDGET_MB = '768'
        $more.DARNER_HW_RT_SCRATCH_MB = '48'
        $more.DARNER_HW_RT_CULL_DIST = '140'
        $more.DARNER_EXACT64 = '1'
        $more.DARNER_VRAM_BUDGET_MB = '6000'
        $what = 'Ada 8GB Hardware RT: Series S, DLSS Balanced, DXR 1.1 Compacted BLAS (768 MB)'
    }
    '4' {
        $opts = @{ SeriesS = $true; Dlss = 'quality'; Fps = 1000 }
        $what = 'Ada 8GB High Refresh: Series S, DLSS Quality, Reflex On, uncapped FPS'
    }
    '5' {
        $opts = @{ SeriesS = $false; Res = '1080to1440'; Dlss = 'off'; Fps = 60 }
        $more.DARNER_NATIVE_1080P_DLAA = '1'
        $more.DARNER_HW_RT = '1'
        $more.DARNER_HW_RT_COMPACT = '1'
        $more.DARNER_HW_RT_BLAS_BUDGET_MB = '768'
        $more.DARNER_HW_RT_SCRATCH_MB = '48'
        $more.DARNER_HW_RT_CULL_DIST = '140'
        $more.DARNER_EXACT64 = '1'
        $more.DARNER_VRAM_BUDGET_MB = '6100'
        $what = 'Ada 8GB Native 1080p Scene: Series X (1920x1080 internal -> 1440p UI), Compacted HWRT, 60 FPS'
    }
}

$sl = Join-Path $repo 'nvidia-sdk\Streamline\bin\x64'
$darner = Join-Path $repo 'target\release\darner.exe'
$gpuName = (Get-CimInstance Win32_VideoController -ErrorAction SilentlyContinue | Where-Object { $_.Name -match 'NVIDIA' } | Select-Object -First 1).Name
$cpus = [Environment]::ProcessorCount
if ($cpus -ge 20) {
    $more.DARNER_THIN_THREADS = '8'
    $more.DARNER_UNDER_THREADS = '6'
    $more.DARNER_LAND_THREADS = '6'
} elseif ($cpus -ge 16) {
    $more.DARNER_THIN_THREADS = '8'
    $more.DARNER_UNDER_THREADS = '4'
    $more.DARNER_LAND_THREADS = '4'
}

if ($Check) {
    Write-Host "repo:    $repo"
    Write-Host "game:    $gameExe"
    Write-Host "mode:    $Mode ($what)"
    Write-Host "DLSS:    $(if (Test-Path (Join-Path $sl 'sl.interposer.dll')) { 'present' } else { 'not yet (downloaded at first start)' })"
    Write-Host "GPU:     $(if ($gpuName) { $gpuName } else { 'no NVIDIA card found' })"
    Write-Host "CPUs:    $cpus logical"
    Write-Host "built:   $(if (Test-Path $darner) { 'yes' } else { 'no (built at first start)' })"
    Write-Host ("tunings: " + (($more.GetEnumerator() | Sort-Object Name | ForEach-Object { "$($_.Name)=$($_.Value)" }) -join ' '))
    exit 0
}
if (Get-Process darner -ErrorAction SilentlyContinue) { Write-Host 'The game is already running. Close it first.'; exit 1 }

# Saves backup, verified file by file.
if (-not $NoBackup) {
    Push-Location $repo
    $encoding = [Console]::OutputEncoding
    try {
        [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
        $config = if (Test-Path $darner) { & $darner config }
                  else { cargo run --quiet --locked --release -p darner -- config }
        $dataLine = $config | Select-String '^data_dir\s+: (.+)$'
        if ($LASTEXITCODE -ne 0 -or -not $dataLine) { throw 'Could not determine the save directory for backup.' }
        $src = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath(
            (Join-Path $dataLine.Matches[0].Groups[1].Value '7952987A'))
    } finally {
        [Console]::OutputEncoding = $encoding
        Pop-Location
    }
    if (Test-Path -LiteralPath $src) {
        $root = if (Test-Path 'D:\') { 'D:\darner-save-backups' } else { Join-Path $env:USERPROFILE 'darner-save-backups' }
        $dst = Join-Path $root ('7952987A-{0:yyyyMMdd-HHmmss}-before-ada8gb' -f (Get-Date))
        New-Item -ItemType Directory -Force $root | Out-Null
        Copy-Item -LiteralPath $src -Destination $dst -Recurse -Force
        $files = @(Get-ChildItem -LiteralPath $src -Recurse -File -Force)
        $bad = 0
        foreach ($f in $files) {
            $t = Join-Path $dst $f.FullName.Substring($src.Length)
            try {
                if (-not (Test-Path -LiteralPath $t) -or (Get-FileHash -LiteralPath $f.FullName).Hash -ne (Get-FileHash -LiteralPath $t).Hash) { $bad++ }
            } catch { $bad++ }
        }
        if ($bad) { Write-Host "Save backup check failed ($bad of $($files.Count) files). Not starting."; exit 1 }
        Write-Host "Saves backed up and checked: $dst ($($files.Count) files)"
    }
}

# Fetch NVIDIA Streamline / DLSS DLLs once if missing.
if (-not (Test-Path (Join-Path $sl 'sl.interposer.dll'))) {
    Write-Host 'Getting NVIDIA DLSS files (about 70 MB, once) ...'
    try { & (Join-Path $PSScriptRoot 'get-nvidia-sdks.ps1') }
    catch { Write-Host "Could not get them ($($_.Exception.Message)): the game runs without DLSS." }
}

if (-not (Test-Path $darner)) { Write-Host 'First start: building the layer, a few minutes ...' }
Write-Host "Starting the game: $what"
Write-Host 'In the game: F1 settings menu, F3 stats panel. Keep this window open while playing.'
Write-Host ("Ada 8GB profile ({0} logical CPUs): {1}" -f $cpus, (($more.GetEnumerator() | Sort-Object Name | ForEach-Object { "$($_.Name)=$($_.Value)" }) -join ' '))
$env:DARNER_GAME_DIR = $GameDir
$ErrorActionPreference = 'Continue'
$opts.More = $more
& (Join-Path $PSScriptRoot 'play-nvidia.ps1') -Exe $gameExe -Build release @opts
