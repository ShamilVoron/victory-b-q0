# Builds the launcher (launcher\Launcher.cs) into target\launcher\Foxhound.exe with the C# compiler of the
# .NET Framework that Windows 10 and 11 have; nothing to install.
#   .\scripts\build-launcher.ps1
#   .\scripts\build-launcher.ps1 -Package     also builds victory.exe (release, without this PC's paths in it)
#                                             and puts both, a README.txt and the licence into
#                                             target\foxhound-windows-x64 and its .zip
#   .\scripts\build-launcher.ps1 -Package -Diagnostics
#                                             builds the B diagnostics profile and puts it in
#                                             target\foxhound-b-diagnostics-windows-x64.zip
param([switch]$Package, [switch]$Diagnostics)
$ErrorActionPreference = 'Stop'
if ($Diagnostics -and -not $Package) { throw '-Diagnostics requires -Package.' }
$repo = Split-Path $PSScriptRoot -Parent
$csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
if (-not (Test-Path $csc)) { throw "No $csc (the .NET Framework 4 compiler)." }
$out = Join-Path $repo 'target\launcher'
New-Item -ItemType Directory -Force $out | Out-Null
$exe = Join-Path $out 'Foxhound.exe'
& $csc -nologo -target:winexe -platform:x64 -optimize+ "-out:$exe" -r:System.dll -r:System.Drawing.dll -r:System.Windows.Forms.dll (Join-Path $repo 'launcher\Launcher.cs')
if ($LASTEXITCODE -ne 0) { throw 'the launcher did not compile' }
"built $exe"
if ($Package) {
    # The layer, built here so that no path of this PC is left in the program (the compiler writes source paths
    # into it for its error messages): into a target folder of its own, so the usual one keeps its build.
    $previousRustflags = $env:RUSTFLAGS
    $env:RUSTFLAGS = "--remap-path-prefix=$($env:USERPROFILE)=~ --remap-path-prefix=$repo=."
    Push-Location $repo
    # (cargo writes its progress to the error stream: that must not end this script)
    $ErrorActionPreference = 'Continue'
    $cargoArgs = if ($Diagnostics) {
        @('build', '--profile', 'diag', '-p', 'victory', '--features', 'diagnostics', '--locked')
    } else {
        @('build', '--release', '--locked', '-p', 'victory')
    }
    $cargoArgs += @('--target-dir', (Join-Path $repo 'target\dist'))
    try { & cargo @cargoArgs; $built = $LASTEXITCODE }
    finally {
        Pop-Location
        if ($null -eq $previousRustflags) { Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue }
        else { $env:RUSTFLAGS = $previousRustflags }
        $ErrorActionPreference = 'Stop'
    }
    if ($built -ne 0) { throw 'the layer did not build' }
    $profile = if ($Diagnostics) { 'diag' } else { 'release' }
    $victory = Join-Path $repo "target\dist\$profile\victory.exe"
    $name = if ($Diagnostics) { 'foxhound-b-diagnostics-windows-x64' } else { 'foxhound-windows-x64' }
    $targetRoot = [IO.Path]::GetFullPath((Join-Path $repo 'target'))
    $dir = [IO.Path]::GetFullPath((Join-Path $targetRoot $name))
    if (-not $dir.StartsWith($targetRoot + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
        throw "Package destination is outside target: $dir"
    }
    Remove-Item -Recurse -Force $dir -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force $dir | Out-Null
    Copy-Item $exe, $victory $dir
    Copy-Item (Join-Path $repo 'launcher\README.txt') $dir
    Copy-Item (Join-Path $repo 'LICENSE') $dir
    if ($Diagnostics) {
        Copy-Item (Join-Path $repo 'docs\b-diagnostics.md') (Join-Path $dir 'B-DIAGNOSTICS.md')
        'B diagnostics snapshot. See B-DIAGNOSTICS.md before running. This build has not been validated as a performance release.' |
            Set-Content -LiteralPath (Join-Path $dir 'BUILD.txt') -Encoding UTF8
    }
    $zip = "$dir.zip"
    Remove-Item $zip -ErrorAction SilentlyContinue
    Compress-Archive -Path (Join-Path $dir '*') -DestinationPath $zip
    Get-ChildItem $dir, $zip | ForEach-Object { '{0,12:N0}  {1}  {2}' -f $_.Length, (Get-FileHash $_.FullName -Algorithm SHA256).Hash, $_.Name }
}
