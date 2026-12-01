param(
    [Parameter(Mandatory)][string]$GameExe,
    [string]$Adapter = 'NVIDIA GeForce RTX 5060',
    [string]$AuxAdapter = 'NVIDIA GeForce RTX 3050',
    [string]$PreparedZlib = ''
)
$ErrorActionPreference = 'Stop'

# Etalon bytes only. Does not read or write B-STABLE-0838-SEALED.
$here = $PSScriptRoot
$runtime = Join-Path $here 'victory-B-Q0.exe'
$expected = '17F9DD152B16F1A35A157382D5D57CA5207C64DDDF6ADAFC8DFA82A4EB3FFD6F'
$play = Join-Path $here 'scripts\play-foxhound.ps1'

if (Get-Process | Where-Object { $_.ProcessName -like 'victory*' }) {
    throw 'A Victory runtime is already running. Close it first.'
}
foreach ($p in @($runtime, $play, $GameExe)) {
    if (-not (Test-Path -LiteralPath $p)) { throw "Missing: $p" }
}

$hash = (Get-FileHash -LiteralPath $runtime -Algorithm SHA256).Hash
if ($hash -ne $expected) { throw "Etalon hash mismatch: $hash" }

$local = Join-Path $here 'local'
$cache = Join-Path $here 'cache'
$data = Join-Path $here 'data'
$logs = Join-Path $here 'logs'
New-Item -ItemType Directory -Force -Path $local, $cache, $data, $logs | Out-Null

$env:LOCALAPPDATA = $local
$env:VICTORY_DATA_DIR = $data
$env:VICTORY_CACHE_DIR = $cache
$env:VICTORY_GAME_DIR = (Split-Path -Parent $GameExe)
Remove-Item Env:VICTORY_CONFIG, Env:VICTORY_THIN_QUANTUM, Env:VICTORY_KEYS -ErrorAction SilentlyContinue

$more = @{
    VICTORY_ADAPTER = $Adapter
    VICTORY_AUX_ADAPTER = $AuxAdapter
    VICTORY_AUX_TEXTURES = '1'
    VICTORY_WIDE_THREADS = '6'
    VICTORY_LAND_THREADS = '4'
    VICTORY_HELPER_PRIORITY = '1'
    VICTORY_RECHECK_SOON = '0'
    VICTORY_PANEL = '1'
    VICTORY_BOUNDED_READBACK = '1'
    VICTORY_LIST_RECYCLE_ASIDE = '1'
    VICTORY_FRONT_LONG_FIRST = '1'
    VICTORY_PRESENT_TIMING = '1'
    VICTORY_REFRESH_TAIL = '1'
    VICTORY_XMEM_PRIVATE_WATCH = '1'
    VICTORY_PRIVATE_SOURCE_TRACE = '1'
    VICTORY_TIMER_LOG = '1'
    VICTORY_DSTORAGE_LOG = (Join-Path $logs 'dstorage-etalon.tsv')
}
if ($PreparedZlib -and (Test-Path -LiteralPath $PreparedZlib)) {
    $more.VICTORY_DSTORAGE_PREPARED_ZLIB = $PreparedZlib
    $more.VICTORY_DSTORAGE_PREPARED_INDEX_CRC32 = '3727650418'
}

Write-Host "Etalon SHA-256: $hash"
Write-Host 'Series S, 30 FPS cap, DLSS off, RECHECK_SOON=0, wide 6, land 4, helper priority 1.'
& $play -Exe $GameExe -Build diag -SeriesS -Fps 30 -Dlss off -NoPrepare -Runtime $runtime -More $more
