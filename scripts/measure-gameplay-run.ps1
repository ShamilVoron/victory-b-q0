param(
    [Parameter(Mandatory)][string]$Log,
    [ValidateRange(1, 100000)][int]$MinDraws = 1000,
    [string]$SceneStartUtc,
    [ValidateRange(0, 300)][int]$SettleSeconds = 30,
    [ValidateRange(30, 3600)][int]$DurationSeconds = 300
)

$hostPattern = [regex]::new('^(\S+)\s+INFO victory_gpu::host:\s+([\d.]+) fps,.*?\s(\d+) draws/frame', 'Compiled')
$metricsPattern = [regex]::new('^[^ ]+\s+INFO victory_gpu::host:\s+[\d.]+ fps, [\d.]+ ms/frame \(([\d.]+) preparing: copies ([\d.]+) ms .*? textures ([\d.]+) ms .*?; ([\d.]+) on the GPU; ([\d.]+) copying back .*?\), (\d+) draws/frame', 'Compiled')
$framePattern = [regex]::new('^(\S+)\s+INFO victory_gpu::present_timing: DXGI accepted frame frame=(\d+) interval_us=(\d+)', 'Compiled')
$scene = if ($SceneStartUtc) { [DateTimeOffset]::Parse($SceneStartUtc) } else { $null }
$start = if ($null -ne $scene) { $scene.AddSeconds($SettleSeconds) } else { $null }
$end = if ($null -ne $start) { $start.AddSeconds($DurationSeconds) } else { $null }
$lastTime = $null
$firstFrame = $null
$lastFrame = $null
$worstFrame = $null
$worstTimeUtc = $null
$worstMs = -1.0
$values = [System.Collections.Generic.List[double]]::new()
$hostFps = [System.Collections.Generic.List[double]]::new()
$drawCounts = [System.Collections.Generic.List[double]]::new()
$preparing = [System.Collections.Generic.List[double]]::new()
$copies = [System.Collections.Generic.List[double]]::new()
$textures = [System.Collections.Generic.List[double]]::new()
$gpu = [System.Collections.Generic.List[double]]::new()
$readback = [System.Collections.Generic.List[double]]::new()
$occluded = 0

$file = [IO.FileStream]::new($Log, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::ReadWrite)
$reader = [IO.StreamReader]::new($file)
try {
while (($line = $reader.ReadLine()) -ne $null) {
    $clean = [regex]::Replace($line, '\x1b\[[0-9;]*m', '')
    if ($clean.Contains('DXGI_STATUS_OCCLUDED')) { $occluded++ }
    $h = $hostPattern.Match($clean)
    if ($h.Success) {
        $time = [DateTimeOffset]::Parse($h.Groups[1].Value)
        $fps = [double]::Parse($h.Groups[2].Value, [Globalization.CultureInfo]::InvariantCulture)
        $draws = [int]::Parse($h.Groups[3].Value)
        if ($null -eq $scene -and $draws -ge $MinDraws) {
            $scene = $time
            $start = $scene.AddSeconds($SettleSeconds)
            $end = $start.AddSeconds($DurationSeconds)
        }
        if ($null -ne $start -and $time -ge $start -and $time -lt $end) {
            $hostFps.Add($fps)
            $m = $metricsPattern.Match($clean)
            if ($m.Success) {
                $preparing.Add([double]::Parse($m.Groups[1].Value, [Globalization.CultureInfo]::InvariantCulture))
                $copies.Add([double]::Parse($m.Groups[2].Value, [Globalization.CultureInfo]::InvariantCulture))
                $textures.Add([double]::Parse($m.Groups[3].Value, [Globalization.CultureInfo]::InvariantCulture))
                $gpu.Add([double]::Parse($m.Groups[4].Value, [Globalization.CultureInfo]::InvariantCulture))
                $readback.Add([double]::Parse($m.Groups[5].Value, [Globalization.CultureInfo]::InvariantCulture))
                $drawCounts.Add([double]::Parse($m.Groups[6].Value, [Globalization.CultureInfo]::InvariantCulture))
            }
        }
        continue
    }
    if ($null -eq $start) { continue }
    $f = $framePattern.Match($clean)
    if (-not $f.Success) { continue }
    $time = [DateTimeOffset]::Parse($f.Groups[1].Value)
    if ($time -lt $start -or $time -ge $end) { continue }
    $frame = [long]::Parse($f.Groups[2].Value)
    $ms = [long]::Parse($f.Groups[3].Value) / 1000.0
    $values.Add($ms)
    if ($null -eq $firstFrame) { $firstFrame = $frame }
    $lastFrame = $frame
    if ($ms -gt $worstMs) {
        $worstMs = $ms
        $worstFrame = $frame
        $worstTimeUtc = $time.ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ss.fffZ')
    }
    $lastTime = $time
}

} finally { $reader.Dispose() }

if ($null -eq $scene) { throw "No gameplay frame with at least $MinDraws draws was found." }
if ($values.Count -eq 0) { throw 'No presented frames in the measurement window.' }
$sorted = $values.ToArray()
[Array]::Sort($sorted)
function Percentile([double[]]$xs, [double]$p) {
    $at = ($xs.Length - 1) * $p
    $lo = [int][Math]::Floor($at)
    $hi = [int][Math]::Ceiling($at)
    $xs[$lo] + ($xs[$hi] - $xs[$lo]) * ($at - $lo)
}
$seconds = ($lastTime - $start).TotalSeconds
[pscustomobject]@{
    Log = $Log
    SceneStart = $scene.ToLocalTime().ToString('yyyy-MM-dd HH:mm:ss')
    MeasureStart = $start.ToLocalTime().ToString('yyyy-MM-dd HH:mm:ss')
    MeasureStartUtc = $start.ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    MeasuredSeconds = [Math]::Round($seconds, 1)
    Frames = $sorted.Length
    FirstFrame = $firstFrame
    LastFrame = $lastFrame
    AverageFps = [Math]::Round($sorted.Length / $seconds, 2)
    MedianMs = [Math]::Round((Percentile $sorted 0.5), 2)
    P95Ms = [Math]::Round((Percentile $sorted 0.95), 2)
    P99Ms = [Math]::Round((Percentile $sorted 0.99), 2)
    MaxMs = [Math]::Round($sorted[-1], 2)
    WorstFrame = $worstFrame
    WorstTimeUtc = $worstTimeUtc
    FramesOver167Ms = @($sorted | Where-Object { $_ -gt 167 }).Count
    HostFiveSecondReports = $hostFps.Count
    HostReportsAtMost6Fps = @($hostFps | Where-Object { $_ -le 6 }).Count
    MeanDrawsPerFrame = if ($drawCounts.Count) { [Math]::Round(($drawCounts | Measure-Object -Average).Average, 0) } else { $null }
    MeanPreparingMs = if ($preparing.Count) { [Math]::Round(($preparing | Measure-Object -Average).Average, 1) } else { $null }
    MeanCopiesMs = if ($copies.Count) { [Math]::Round(($copies | Measure-Object -Average).Average, 1) } else { $null }
    MeanTexturesMs = if ($textures.Count) { [Math]::Round(($textures | Measure-Object -Average).Average, 1) } else { $null }
    MeanGpuMs = if ($gpu.Count) { [Math]::Round(($gpu | Measure-Object -Average).Average, 1) } else { $null }
    MeanReadbackMs = if ($readback.Count) { [Math]::Round(($readback | Measure-Object -Average).Average, 1) } else { $null }
    OccludedEvents = $occluded
} | ConvertTo-Json
