param(
    [Parameter(Mandatory)]
    [ValidateSet('base-source', 'stable-sog', 'b-sog-copy', 'b-diagnostics', 'revictory', 'leonida', 'combined', 'foxhound-current', 'gpu-baseline', 'gpu-agent')]
    [string]$Variant,
    [string]$ExperimentRoot,
    [switch]$PrepareOnly,
    [switch]$FullShaderScan,
    [switch]$Rewarm,
    [switch]$AllHot,
    [switch]$CurrentStable,
    [switch]$FreshSave,
    [switch]$NoPrepare,
    [string]$DataDir,
    [ValidatePattern('^[A-Za-z0-9-]+$')][string]$TraceSuffix,
    [ValidateRange(1, 64)][int]$WarmJobs = 1,
    [ValidateRange(0, 1000000)][int]$WarmLimit = 0,
    [ValidateRange(0, 1024)][int]$BCPackRamMB = 0,
    [ValidateRange(0, 10000000)][int]$FrameProbeUs = 0,
    [ValidateRange(50, 97)][int]$TextureRoomPercent,
    [ValidateRange(1, 1500)][int]$BakeTexturesMs,
    [ValidateRange(0, 1)][int]$AskFirst,
    [switch]$DeserializeCompute,
    [switch]$DeepTrace,
    [switch]$GpuDebug,
    [switch]$GpuValidation,
    [switch]$GpuTiming,
    [ValidatePattern('^[0-9]+(,[0-9]+)*$')][string]$CaptureFrames,
    [ValidatePattern('^[0-9]+,[0-9]+,[0-9]+$')][string]$ProfileWindow
)

$ErrorActionPreference = 'Stop'
$root = if ($ExperimentRoot) { (Resolve-Path -LiteralPath $ExperimentRoot).Path } else { $PSScriptRoot }
if (-not (Test-Path -LiteralPath (Join-Path $root 'runner-local\scripts\play-foxhound.ps1') -PathType Leaf)) {
    throw "Pass -ExperimentRoot with the victory-cpu-experiments directory. Current root: $root"
}
$oldSeal = 'G:\Victory-Test-Runs\ssd-adaptive\B-STABLE-0838-SEALED'
if ($Variant -in @('stable-sog', 'b-sog-copy', 'gpu-baseline', 'gpu-agent')) { $CurrentStable = $true }
$seal = if ($CurrentStable) { 'G:\Victory-Test-Runs\ssd-adaptive\B-STABLE-SOG-20261130' } else { $oldSeal }
$run = if ($CurrentStable) { Join-Path $root "runs-sog-allhot-20261202\$Variant" } else { Join-Path $root "runs\$Variant" }
if (-not $DataDir) { $DataDir = Join-Path $run 'data' }
$runtime = Join-Path $root "$Variant\target\diag\victory.exe"
if ($Variant -eq 'base-source') {
    $runtime = Join-Path $seal 'victory-B-Q0.exe'
} elseif ($Variant -eq 'stable-sog') {
    $runtime = Join-Path $seal 'victory-B-SOG.exe'
} elseif ($Variant -eq 'b-sog-copy') {
    $runtime = Join-Path $root 'b-sog-copy\victory-B-SOG.exe'
} elseif ($Variant -eq 'gpu-baseline') {
    $runtime = Join-Path $root 'b-sog-copy\victory-B-SOG.exe'
} elseif ($Variant -eq 'gpu-agent') {
    $runtime = Join-Path $root 'gpu-agent\target\diag\victory.exe'
} elseif ($Variant -eq 'b-diagnostics') {
    $runtime = Join-Path $root 'b-diagnostics-source\target\diag\victory.exe'
} elseif ($Variant -eq 'foxhound-current') {
    $runtime = Join-Path $root 'foxhound-upstream-20261202\target\diag\victory.exe'
}
$play = Join-Path $root 'runner-local\scripts\play-foxhound.ps1'
$gameDir = 'C:\Users\andre\Downloads\GTA.6.Recomp-InsaneRamZes\Game'
$game = Join-Path $gameDir 'game_scarlett_master.exe'
$config = Get-Content -LiteralPath (Join-Path $seal 'start-config-original.json') -Raw | ConvertFrom-Json
$sogSeed = Join-Path $root 'stable-seed-sog-20261202'
$stableCache = if ($CurrentStable) { Join-Path $sogSeed 'cache' } else { $config.CacheDir }
$stablePipelines = if ($CurrentStable) { Join-Path $sogSeed 'cache\pipelines' } else { Join-Path $seal 'sealed-pre-q-pipelines' }

function Get-LatestSaveSource {
    param([string[]]$DataDirectories)

    $candidates = foreach ($directory in $DataDirectories) {
        $saves = Join-Path $directory '7952987A\saves'
        if (-not (Test-Path -LiteralPath $saves -PathType Container)) { continue }
        $latestManifest = Get-ChildItem -LiteralPath $saves -Recurse -File -Filter 'manifest' |
            Where-Object { $_.Length -gt 0 -and (Test-Path -LiteralPath (Join-Path $_.DirectoryName '0') -PathType Leaf) } |
            Sort-Object LastWriteTime -Descending |
            Select-Object -First 1
        if ($latestManifest) {
            [pscustomobject]@{ Data = $directory; Saved = $latestManifest.LastWriteTime; Manifest = $latestManifest.FullName }
        }
    }
    $candidates | Sort-Object Saved -Descending | Select-Object -First 1
}

if ($FreshSave) {
    if (-not $CurrentStable) { throw '-FreshSave requires -CurrentStable.' }
    if ($PSBoundParameters.ContainsKey('DataDir')) { throw 'Choose either -FreshSave or -DataDir.' }
    $session = Join-Path $run ('test-saves\sog-{0:yyyyMMdd-HHmmss}-{1}' -f (Get-Date), [guid]::NewGuid().ToString('N').Substring(0, 8))
    $DataDir = Join-Path $session 'data'
    if (Get-Process -Name 'victory*' -ErrorAction SilentlyContinue) {
        throw 'Close Victory before cloning its latest save.'
    }
    $sourceDirectories = @((Join-Path $sogSeed 'data'), (Join-Path $seal 'data'))
    $runsRoot = Join-Path $root 'runs-sog-allhot-20261202'
    foreach ($variantDirectory in (Get-ChildItem -LiteralPath $runsRoot -Directory)) {
        $sessions = Join-Path $variantDirectory.FullName 'test-saves'
        if (Test-Path -LiteralPath $sessions -PathType Container) {
            $sourceDirectories += @(Get-ChildItem -LiteralPath $sessions -Directory | ForEach-Object { Join-Path $_.FullName 'data' })
        }
    }
    $latestSave = Get-LatestSaveSource -DataDirectories $sourceDirectories
    if (-not $latestSave) { throw 'No complete saved game was found in the stable or test directories.' }
    $sourceData = $latestSave.Data
    Write-Host "Latest recorded save: $($latestSave.Manifest) ($($latestSave.Saved))"
    New-Item -ItemType Directory -Path $DataDir -Force | Out-Null
    & robocopy.exe $sourceData $DataDir /E /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "Fresh save clone failed (robocopy $LASTEXITCODE)" }
    Write-Host "Fresh stable save: $DataDir"
}

if ($CurrentStable) {
    foreach ($part in @('cache', 'data', 'local')) {
        New-Item -ItemType Directory -Path (Join-Path $run $part) -Force | Out-Null
    }
}

foreach ($path in @($runtime, $play, $game, $stableCache, $stablePipelines, (Join-Path $run 'cache'), $DataDir, (Join-Path $run 'local'))) {
    if (-not (Test-Path -LiteralPath $path)) { throw "Missing required path: $path" }
}
if ($Variant -in @('b-sog-copy', 'gpu-baseline')) {
    $expected = 'D01E1CB28824F3A439CCD450A1F3D3BC3264275CB10617C39EA1883D5535D778'
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $stream = [System.IO.File]::OpenRead($runtime)
    try { $actual = [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '') }
    finally { $stream.Dispose(); $sha.Dispose() }
    if ($actual -ne $expected) {
        throw 'The B-SOG test copy differs from the sealed stable executable.'
    }
}
if (-not $PrepareOnly -and (Get-Process -Name 'victory*' -ErrorAction SilentlyContinue)) {
    throw 'A Victory process is already running.'
}

# Import the stable image/shader cache and sealed pipeline seed into this
# variant's private cache. Keep entries learned by earlier variant runs.
$cache = Join-Path $run 'cache'
$seedMarker = Join-Path $cache $(if ($CurrentStable) { 'stable-sog-seed-complete.txt' } else { 'stable-0838-seed-complete.txt' })
if (-not (Test-Path -LiteralPath $seedMarker)) {
    if ($CurrentStable) {
        $sourceData = Join-Path $sogSeed 'data'
        if (-not (Test-Path -LiteralPath $sourceData)) { throw "Stable data is missing: $sourceData" }
        Write-Host "Importing current stable save into $Variant..."
        & robocopy.exe $sourceData (Join-Path $run 'data') /E /R:1 /W:1 /NFL /NDL /NJH /NJS /NP
        if ($LASTEXITCODE -ge 8) { throw "Stable save import failed (robocopy $LASTEXITCODE)" }
    }
    foreach ($part in @('images', 'shaders', 'pipelines')) {
        $source = if ($part -eq 'pipelines') { $stablePipelines } else { Join-Path $stableCache $part }
        $destination = Join-Path $cache $part
        if (-not (Test-Path -LiteralPath $source)) { throw "Stable cache is missing: $source" }
        New-Item -ItemType Directory -Path $destination -Force | Out-Null
        Write-Host "Importing stable $part cache into $Variant..."
        & robocopy.exe $source $destination /E /XC /XN /XO /R:1 /W:1 /NFL /NDL /NJH /NJS /NP
        if ($LASTEXITCODE -ge 8) { throw "Stable $part cache import failed (robocopy $LASTEXITCODE)" }
    }
    [IO.File]::WriteAllText($seedMarker, "Stable cache: $stableCache`r`nPipeline seed: $stablePipelines`r`n")
}

$settings = @{}
foreach ($property in $config.Settings.PSObject.Properties) {
    $settings[$property.Name] = [string]$property.Value
}
$settings.VICTORY_LOG += ',victory_gpu::pipeline::library=info,victory_gpu::pipeline::known=info,victory_gpu::pipeline_wait=info,victory_gpu::host=info,victory_hle::modules::dstorage=info,victory_loader=info'
$settings.VICTORY_PRESENT_TIMING = '1'
$settings.VICTORY_TIMER_LOG = '1'
$settings.VICTORY_DSTORAGE_TRACE = '1'
$settings.VICTORY_WALLS_TRACE = '1'
if ($DeepTrace) {
    $settings.VICTORY_LOG = 'trace'
    $settings.VICTORY_DSTORAGE_TRACE = '2'
    $settings.VICTORY_WALLS_TRACE = '2'
}
if ($GpuDebug -or $GpuValidation) { $settings.VICTORY_D3D12_DEBUG = '1' }
if ($GpuValidation) { $settings.VICTORY_D3D12_GBV = '1' }
if ($GpuTiming) { $settings.VICTORY_GPU_TIMING = '1' }
if ($CaptureFrames) {
    $settings.VICTORY_CAPTURE = Join-Path $(if ($FreshSave) { $session } else { $run }) 'capture'
    $settings.VICTORY_CAPTURE_FRAMES = $CaptureFrames
    $settings.VICTORY_DUMP_TARGETS = '1'
}
if ($ProfileWindow) {
    $settings.VICTORY_PROFILE = "$ProfileWindow,$(Join-Path $(if ($FreshSave) { $session } else { $run }) 'profile.tsv')"
}
$settings.Remove('VICTORY_THIN_QUANTUM')
if ($CurrentStable) {
    $settings.Remove('VICTORY_KEYS_FILE')
    $settings.VICTORY_KEYS = '8:Y,10:Enter,12:Enter,15:Enter'
    $settings.VICTORY_SUBMIT_SPLIT = '1'
    $settings.VICTORY_OFF_LINE = '1'
    $settings.VICTORY_GUARD_BATCH = '1'
    $settings.VICTORY_ASK_FIRST = '0'
    # The measured B-SOG pack is the default. -AllHot below is an explicit experiment.
    $primaryPack = 'G:\Victory-SSD-prefetch-bench\prepared-zlib-ab28c440c31dd9ba-2e3ddc7c36d0f051.bin'
    foreach ($path in @($primaryPack, ($primaryPack + '.idx'))) {
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing primary SSD pack: $path" }
    }
    $settings.VICTORY_DSTORAGE_PREPARED_ZLIB = $primaryPack
    $settings.VICTORY_DSTORAGE_PREPARED_INDEX_CRC32 = '3727650418'
}
$settings.VICTORY_DSTORAGE_LOG = Join-Path $(if ($FreshSave) { $session } else { $run }) 'dstorage.tsv'
if ($Variant -eq 'b-diagnostics') {
    # This extra switch exists only in the b-diagnostics source build.
    $settings.VICTORY_DSTORAGE_WAIT_LOG = '1'
    $settings.VICTORY_SLOW_SUBMIT_US = '80000'
}
if ($PSBoundParameters.ContainsKey('BCPackRamMB')) {
    $settings.VICTORY_DSTORAGE_BCPACK_RAM_MB = [string]$BCPackRamMB
}
if ($PSBoundParameters.ContainsKey('FrameProbeUs')) {
    $settings.VICTORY_FRAME_PROBE_US = [string]$FrameProbeUs
}
if ($PSBoundParameters.ContainsKey('TextureRoomPercent')) {
    $settings.VICTORY_TEXTURE_ROOM_PERCENT = [string]$TextureRoomPercent
}
if ($PSBoundParameters.ContainsKey('BakeTexturesMs')) {
    $settings.VICTORY_BAKE_TEXTURES_MS = [string]$BakeTexturesMs
}
if ($PSBoundParameters.ContainsKey('AskFirst')) {
    $settings.VICTORY_ASK_FIRST = [string]$AskFirst
}
if ($DeserializeCompute) {
    throw 'Serialized compute remains experimental: the short SOG run showed a grey screen. Use the safe fallback for comparisons.'
}
$settings.Remove('VICTORY_DESERIALIZE_COMPUTE')
if ($AllHot) {
    $pack = 'G:\Victory-SSD-prefetch-bench\prepared-zlib-allhot-20261201.bin'
    $manifestPath = $pack + '.manifest.json'
    $index = $pack + '.idx'
    foreach ($path in @($pack, $manifestPath, $index)) {
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing AllHot file: $path" }
    }
    $manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
    if ((Get-Item -LiteralPath $pack).Length -ne [long]$manifest.pack_bytes -or
        (Get-Content -LiteralPath $index -TotalCount 1) -ne "VICTORY_DSTORAGE_PREPARED_ZLIB_V1`t$($manifest.pack_bytes)" -or
        [int]$manifest.selected_entries -ne 61895 -or [int]$manifest.decode_failures -ne 0) {
        throw 'AllHot pack failed manifest validation.'
    }
    $settings.VICTORY_DSTORAGE_PREPARED_ZLIB = $pack
    $settings.VICTORY_DSTORAGE_PREPARED_INDEX_CRC32 = [string]$manifest.index_crc32
    $traceName = if ($TraceSuffix) { "dstorage-allhot-$TraceSuffix.tsv" } else { 'dstorage-allhot.tsv' }
    $settings.VICTORY_DSTORAGE_LOG = Join-Path $(if ($FreshSave) { $session } else { $run }) $traceName
}
$settings.VICTORY_BOUNDED_READBACK = '1'
$settings.VICTORY_WIDE_THREADS = '6'
$settings.VICTORY_LAND_THREADS = '4'
$settings.VICTORY_PANEL = '1'
if ($Variant -eq 'gpu-agent') { $settings.VICTORY_LOADING_BAR = '1' }
if ($Variant -in @('leonida', 'combined')) {
    $settings.VICTORY_WC_SUBRANGE_NO_BACK = '1'
}

$env:LOCALAPPDATA = Join-Path $run 'local'
$env:VICTORY_DATA_DIR = $DataDir
$env:VICTORY_CACHE_DIR = Join-Path $run 'cache'
$env:VICTORY_GAME_DIR = $gameDir
Remove-Item Env:VICTORY_CONFIG, Env:VICTORY_THIN_QUANTUM, Env:VICTORY_DESERIALIZE_COMPUTE -ErrorAction SilentlyContinue

$launchParams = @{ Exe = $game; Build = 'diag'; SeriesS = $true; Fps = 30; Dlss = 'off'; Runtime = $runtime; More = $settings; WarmJobs = $WarmJobs; WarmLimit = $WarmLimit }
if (-not $FullShaderScan) { $launchParams.SkipShaders = $true }
if ($Rewarm) { $launchParams.WarmAgain = $true }
if ($PrepareOnly) { $launchParams.PrepareOnly = $true }
if ($NoPrepare) { $launchParams.NoPrepare = $true }
$savedErrorAction = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
$global:LASTEXITCODE = 0
try { & $play @launchParams } finally { $ErrorActionPreference = $savedErrorAction }
if ($LASTEXITCODE -ne 0) { throw "Victory exited with code $LASTEXITCODE" }
