# Settled-idle cost in the isolated off-screen tour.
# Two seconds after first paint (32 s for the browser fixture), the script goes quiet
# for -Seconds: YTM_IDLE_GAPS stops the script ticker forcing repaints, so only the
# app's own timers wake it. Prints the run folder, wakeups and CPU of the idle stage.
param(
    [Parameter(Mandatory)][string]$Executable,
    [ValidateSet('yt','ytm','sp')][string]$Case = 'yt',
    [ValidateRange(10, 300)][int]$Seconds = 60,
    [string]$Size = '1366x768',
    [switch]$ReducedMotion
)
$ErrorActionPreference = 'Stop'
$inv = [cultureinfo]::InvariantCulture
function T([double]$Seconds) { $Seconds.ToString('0.000', $inv) }
$settleAt = if ($Case -eq 'sp') { 32.0 } else { 2.0 }
$endAt = $settleAt + $Seconds
$steps = [Collections.Generic.List[string]]::new()
if ($Case -eq 'sp') { $steps.Add((T 0.5) + ':a:switch-spotify') } else { $steps.Add((T 0.5) + ':m:683,420') }
$steps.Add((T $settleAt) + ':p:settle')
$steps.Add((T $endAt) + ':p:end')
$steps.Add((T ($endAt + 0.3)) + ':s:end')
$steps.Add((T ($endAt + 0.7)) + ':q')
$script = $steps -join ';'

$names = 'YTM_TEST_FEED','YTM_FEED_STATE','YTM_TEST_SPOTIFY_WEB','YTM_TEST_WEB_LAYOUT','YTM_IDLE_GAPS','YTM_PERF_LOG','YTM_PERF_DUMP','YTM_FPS_LOG'
$previous = @{}
foreach ($name in $names) { $previous[$name] = [Environment]::GetEnvironmentVariable($name) }
try {
    foreach ($name in 'YTM_TEST_FEED','YTM_FEED_STATE','YTM_TEST_SPOTIFY_WEB','YTM_TEST_WEB_LAYOUT') { [Environment]::SetEnvironmentVariable($name, $null) }
    switch ($Case) {
        'yt' { $env:YTM_TEST_FEED = '1'; $env:YTM_FEED_STATE = 'perf-1200' }
        'sp' {
            $env:YTM_TEST_SPOTIFY_WEB = '1'
            $env:YTM_TEST_FEED = '1'
            $env:YTM_FEED_STATE = 'labels'
            $env:YTM_TEST_WEB_LAYOUT = '1'
        }
    }
    $env:YTM_IDLE_GAPS = '1'
    $env:YTM_PERF_LOG = '1'
    $env:YTM_PERF_DUMP = 'idle-frames.csv'
    $env:YTM_FPS_LOG = '1'
    $tourArgs = @{
        Executable = $Executable
        WalkOnly = $true
        Service = if ($Case -eq 'sp') { 'yt' } else { $Case }
        Appearance = 'dark'
        Size = $Size
        StartAt = [Math]::Ceiling($endAt) + 10
        Script = $script
        SampleResources = $true
    }
    if ($ReducedMotion) { $tourArgs.ReducedMotion = $true }
    $run = (& (Join-Path $PSScriptRoot 'test-theme-tour.ps1') @tourArgs)[0]
} finally {
    foreach ($name in $names) { [Environment]::SetEnvironmentVariable($name, $previous[$name]) }
}
Write-Output $run

$trace = Get-Content -LiteralPath (Join-Path $run 'trace.log')
if ($trace -match 'panicked') { throw 'The app panicked during the idle run.' }
$marks = @{}
foreach ($line in $trace) {
    if ($line -match 'perf-mark (\S+) (\d+) ([0-9.]+)') { $marks[$Matches[1]] = [long]$Matches[2] }
}
if (-not ($marks.ContainsKey('settle') -and $marks.ContainsKey('end'))) { throw 'Missing idle stage marks.' }
$from = $marks['settle']
$to = $marks['end']
$seconds = ($to - $from) / 1000.0

$frames = @()
$path = Join-Path $run 'idle-frames.csv'
if (Test-Path -LiteralPath $path) {
    foreach ($line in Get-Content -LiteralPath $path) {
        $parts = $line.Split(',')
        if ($parts.Length -eq 2 -and [long]$parts[0] -ge $from -and [long]$parts[0] -lt $to) { $frames += [long]$parts[0] }
    }
}
$frames = @($frames | Sort-Object)
$wakeups = $frames.Count / $seconds
# Include the quiet time before the first and after the last observed pass.
$edges = @($from) + $frames + @($to)
$maxGap = 0.0
for ($i = 1; $i -lt $edges.Count; $i++) {
    $maxGap = [Math]::Max($maxGap, ($edges[$i] - $edges[$i - 1]) / 1000.0)
}
Write-Output ("idle {0:F1} s: frames {1} ({2:F2}/s), longest gap {3:F1} s" -f $seconds, $frames.Count, $wakeups, $maxGap)

# Per-window wakeup counts the app logged at its 5 s boundaries.
$windows = @()
foreach ($line in $trace) {
    if ($line -match 'perf-frame n=(\d+) mean_us=(\d+) .*? p95_us=(\d+)') { $windows += "$($Matches[1])/$($Matches[2])/$($Matches[3])" }
}
if ($windows) { Write-Output ("5s windows n/mean_us/p95_us: " + ($windows -join ' ')) }

# CPU over the last part of the run (inside the idle stage for every case).
$rows = Import-Csv -LiteralPath (Join-Path $run 'resources.csv')
if ($rows.Count -gt 10) {
    $last = $rows[-1]
    $lastElapsed = [long]$last.elapsed_ms
    # The last (Seconds - 8) of the run: well past startup frames, inside the quiet stage.
    $slice = @($rows | Where-Object { [long]$_.elapsed_ms -ge ($lastElapsed - ($Seconds * 1000 - 8000)) -and [long]$_.elapsed_ms -lt ($lastElapsed - 500) })
    if ($slice.Count -ge 2) {
        $first = $slice[0]
        $end = $slice[-1]
        $cpuMs = [long]$end.cpu_ms - [long]$first.cpu_ms
        $elapsedMs = [long]$end.elapsed_ms - [long]$first.elapsed_ms
        $pct = 100.0 * $cpuMs / [Math]::Max(1, $elapsedMs)
        $ws = @($slice | Where-Object { $_.private_working_set } | ForEach-Object { [double]$_.private_working_set }) | Sort-Object
        $medianWs = if ($ws.Count) { $ws[[int]($ws.Count / 2)] / 1MB } else { [double]::NaN }
        Write-Output ("Native CPU {0:F1} ms over {1:F1} s = {2:F2}% of one core; median private working set {3:F1} MiB" -f $cpuMs, ($elapsedMs / 1000.0), $pct, $medianWs)
        if ($Case -eq 'sp') {
            if ([int]$first.webview_processes -lt 1 -or [int]$end.webview_processes -lt 1 -or !$first.webview_cpu_ms -or !$end.webview_cpu_ms) {
                throw 'Cannot verify browser idle cost without WebView2 samples.'
            }
            $web = 100.0 * ([double]$end.webview_cpu_ms - [double]$first.webview_cpu_ms) / $elapsedMs
            Write-Output ("WebView2 CPU {0:F2}% of one core, combined {1:F2}% (sampled children only)" -f $web, ($pct + $web))
        }
    }
}
