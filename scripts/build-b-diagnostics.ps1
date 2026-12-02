param(
    [ValidateRange(1, 64)][int]$Jobs = 4,
    [switch]$Offline
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$previousJobs = $env:CARGO_BUILD_JOBS
$env:CARGO_BUILD_JOBS = [string]$Jobs
$cargoArgs = @('build', '--profile', 'diag', '-p', 'victory', '--features', 'diagnostics', '--locked')
if ($Offline) { $cargoArgs += '--offline' }

Push-Location $root
try {
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed with code $LASTEXITCODE" }
    $exe = Join-Path $root 'target\diag\victory.exe'
    if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Build produced no executable: $exe" }
    $hash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
    Write-Host "Built: $exe"
    Write-Host "SHA-256: $hash"
} finally {
    Pop-Location
    if ($null -eq $previousJobs) { Remove-Item Env:CARGO_BUILD_JOBS -ErrorAction SilentlyContinue }
    else { $env:CARGO_BUILD_JOBS = $previousJobs }
}
