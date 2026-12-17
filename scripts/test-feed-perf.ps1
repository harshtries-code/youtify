# Long-feed scroll benchmark in the isolated off-screen tour (tasks/windows-optimization.md P0/P1).
# Prints the run folder first, then a summary: delivered inputs, the feed's scroll
# offset through each stage, and per-stage frame times from YTM_PERF_DUMP. A feed
# that never moved, input that never arrived, or an offset lost on return fails.
param(
    [Parameter(Mandatory)][string]$Executable,
    [ValidateSet('perf-120','perf-1200')][string]$Fixture = 'perf-1200',
    [string]$Size = '1366x768',
    [switch]$ReducedMotion,
    # Control run: same workload without YTM_PERF_LOG (sample-overhead check).
    [switch]$Control
)
$ErrorActionPreference = 'Stop'
$inv = [cultureinfo]::InvariantCulture
$steps = [Collections.Generic.List[string]]::new()
function Add-Step([double]$At, [string]$Step) { $steps.Add($At.ToString('0.000', $inv) + ':' + $Step) }

# Pointer into the grid, 2 s settle, 5 s quiet, then 20 s of sweeps: 6 s of same
# direction wheel to reach deep rows, 2 s of rapid reversals with partial lines,
# 7 s of touchpad swipes, 3 s back the other way, 2 s of small partial steps both
# ways. 2 s quiet, then Music and back to YouTube.
Add-Step 0.5 'm:683,420'
Add-Step 3.0 'p:settle'
Add-Step 8.0 'p:scroll'
$t = 8.0
$wheel = 0
$swipes = 0
for ($i = 0; $i -lt 60; $i++) { Add-Step $t 'w:2.5'; $wheel++; $t += 0.1 }
for ($i = 0; $i -lt 80; $i++) { Add-Step $t $(if ($i % 2) { 'w:-0.4' } else { 'w:0.35' }); $wheel++; $t += 0.025 }
for ($i = 0; $i -lt 20; $i++) { Add-Step $t 'f:60'; $swipes++; $t += 0.35 }
for ($i = 0; $i -lt 30; $i++) { Add-Step $t 'w:-2.2'; $wheel++; $t += 0.1 }
for ($i = 0; $i -lt 40; $i++) { Add-Step $t $(if ($i % 2) { 'w:-0.15' } else { 'w:0.2' }); $wheel++; $t += 0.05 }
$scrollEnd = $t
Add-Step $scrollEnd 'p:stop'
Add-Step ($scrollEnd + 2.0) 'p:leave'
Add-Step ($scrollEnd + 2.4) 'a:switch-music'
Add-Step ($scrollEnd + 4.8) 'a:switch-youtube'
Add-Step ($scrollEnd + 6.5) 'p:return'
Add-Step ($scrollEnd + 7.5) 'p:end'
Add-Step ($scrollEnd + 7.9) 's:end'
Add-Step ($scrollEnd + 8.4) 'q'
$script = $steps -join ';'
# One f: n is a start, five moves and a lift-off: seven wheel events.
$expected = $wheel + 7 * $swipes

$names = 'YTM_TEST_FEED','YTM_FEED_STATE','YTM_PERF_LOG','YTM_PERF_DUMP','YTM_FPS_LOG','YTM_FPS_DUMP','YTM_FPS','YTM_LOG_WHEEL','YTM_LOG_SCROLL'
$previous = @{}
foreach ($name in $names) { $previous[$name] = [Environment]::GetEnvironmentVariable($name) }
try {
    $env:YTM_TEST_FEED = '1'
    $env:YTM_FEED_STATE = $Fixture
    if ($Control) {
        $env:YTM_PERF_LOG = $null
        $env:YTM_PERF_DUMP = $null
    } else {
        $env:YTM_PERF_LOG = '1'
        $env:YTM_PERF_DUMP = 'perf-frames.csv'
    }
    $env:YTM_FPS_LOG = '1'
    $env:YTM_FPS_DUMP = 'fps-frames.csv'
    $env:YTM_FPS = '60'
    $env:YTM_LOG_WHEEL = '1'
    $env:YTM_LOG_SCROLL = '1'
    $tourArgs = @{
        Executable = $Executable
        WalkOnly = $true
        Service = 'yt'
        Appearance = 'dark'
        Size = $Size
        Script = $script
    }
    if ($ReducedMotion) { $tourArgs.ReducedMotion = $true }
    $run = (& (Join-Path $PSScriptRoot 'test-theme-tour.ps1') @tourArgs)[0]
} finally {
    foreach ($name in $names) { [Environment]::SetEnvironmentVariable($name, $previous[$name]) }
}
Write-Output $run

$trace = Get-Content -LiteralPath (Join-Path $run 'trace.log')
if (-not ($trace -match "tour fixture $Fixture")) { throw "The run did not load the $Fixture fixture." }

$delivered = 0
foreach ($line in $trace) {
    if ($line -match 'wheel t=') { $delivered++ }
}
if ($delivered -ne $expected) { throw "Delivered $delivered of $expected scripted wheel events." }

$offsets = @()
foreach ($line in $trace) {
    if ($line -match 'scroll at=(\d+) y=(-?[0-9.]+)') {
        $offsets += [pscustomobject]@{ at = [long]$Matches[1]; y = [double]::Parse($Matches[2], $inv) }
    }
}
if (-not $offsets) { throw 'The feed never logged a scroll offset.' }
# Stage boundaries in wall-clock milliseconds, from the script's p: marks.
$marks = @{}
foreach ($line in $trace) {
    if ($line -match 'perf-mark (\S+) (\d+)') { $marks[$Matches[1]] = [long]$Matches[2] }
}
foreach ($stage in 'settle','scroll','stop','leave','return','end') {
    if (-not $marks.ContainsKey($stage)) { throw "Missing stage mark $stage." }
}
$value = { param($At) $s = @($offsets | Where-Object { $_.at -le $At }); if ($s.Count) { $s[-1].y } else { [double]::NaN } }
$startY = & $value ($marks['scroll'] - 20)
$peakY = ($offsets | Measure-Object y -Maximum).Maximum
$stopStartY = & $value ($marks['stop'] + 500)
$stopEndY = & $value ($marks['leave'] - 50)
$leftY = & $value ($marks['leave'] + 300)
$returned = @($offsets | Where-Object { $_.at -ge $marks['return'] })
if (-not $returned) { throw 'The feed did not draw again after returning.' }
$returnY = $returned[-1].y
$moved = @($offsets | Where-Object { $_.at -ge ($marks['stop'] + 500) -and $_.at -le ($marks['leave'] - 50) -and [Math]::Abs($_.y - $stopEndY) -gt 0.5 })
if ($moved.Count) { throw "The feed moved after input stopped: $($moved[0].y) vs $stopEndY." }
if ($peakY - $startY -lt 1200) { throw "The feed barely moved: $startY -> $peakY." }
if ([Math]::Abs($stopEndY - $stopStartY) -gt 0.5) { throw "The feed moved after input stopped: $stopStartY -> $stopEndY." }
if ([Math]::Abs($returnY - $leftY) -gt 1.5) { throw "The feed came back at another place: $leftY -> $returnY." }
$intervals = @(Import-Csv -LiteralPath (Join-Path $run 'fps-frames.csv') -Header at,us)
if ($intervals.Count -lt 100) { throw 'Missing frame intervals.' }
for ($i = 1; $i -lt $intervals.Count; $i++) {
    if ([long]$intervals[$i].at -le [long]$intervals[$i-1].at) { throw 'Frame timestamps must advance at the test refresh rate.' }
}
$scroll = @($intervals | Where-Object { [long]$_.at -ge $marks['scroll'] -and [long]$_.at -lt $marks['stop'] })
if ($scroll.Count -lt 100) { throw 'Insufficient frame intervals during scrolling.' }
$slow = @($scroll | Where-Object { [long]$_.us -gt 33300 }).Count
Write-Output "Scroll intervals $($scroll.Count), over 33.3ms $slow"
if ($Control) {
    # No buckets in the control run: the fps windows show whether the probes cost frames.
    $trace | Where-Object { $_ -match 'fps ' } | ForEach-Object { Write-Output ($_ -replace '^.*?\] ', '') }
    return
}

$frames = @()
foreach ($line in Get-Content -LiteralPath (Join-Path $run 'perf-frames.csv')) {
    $parts = $line.Split(',')
    if ($parts.Length -eq 2) { $frames += [pscustomobject]@{ at = [long]$parts[0]; ns = [long]$parts[1] } }
}
if ($frames.Count -lt 100) { throw "Only $($frames.Count) measured frames." }
$stages = [ordered]@{ idle = @('settle','scroll'); scroll = @('scroll','stop'); quiet = @('stop','leave'); away = @('leave','return'); back = @('return','end') }
$summary = @()
foreach ($name in $stages.Keys) {
    $from = $marks[$stages[$name][0]]
    $to = $marks[$stages[$name][1]]
    $ns = @($frames | Where-Object { $_.at -ge $from -and $_.at -lt $to } | ForEach-Object { $_.ns } | Sort-Object)
    $n = $ns.Count
    if ($n -eq 0) { throw "No frames in stage $name." }
    $pct = { param($p) [Math]::Round($ns[[int][Math]::Ceiling($n * $p / 100.0) - 1] / 1000.0, 1) }
    $mean = [Math]::Round((($ns | Measure-Object -Sum).Sum / $n) / 1000.0, 1)
    $summary += [pscustomobject]@{
        stage = $name
        frames = $n
        mean_us = $mean
        p50_us = (& $pct 50)
        p95_us = (& $pct 95)
        p99_us = (& $pct 99)
        max_us = [Math]::Round($ns[$n - 1] / 1000.0, 1)
    }
}

# Cost totals across the trace's five-second perf windows, busiest first.
$buckets = @{}
foreach ($line in $trace) {
    if ($line -notmatch '\] perf .*?ui=') { continue }
    foreach ($m in [regex]::Matches($line, '(?<name>[a-z.]+)=(?<ns>\d+)/(?<calls>\d+)/(?<bytes>\d+)')) {
        $key = $m.Groups['name'].Value
        if (-not $buckets.ContainsKey($key)) { $buckets[$key] = @{ ns = [long]0; calls = [long]0; bytes = [long]0 } }
        $buckets[$key].ns += [long]$m.Groups['ns'].Value
        $buckets[$key].calls += [long]$m.Groups['calls'].Value
        $buckets[$key].bytes += [long]$m.Groups['bytes'].Value
    }
}
Write-Output ("inputs delivered {0}/{1}; scroll y start {2:F1} peak {3:F1} stop {4:F1}->{5:F1} leave {6:F1} return {7:F1}" -f $delivered, $expected, $startY, $peakY, $stopStartY, $stopEndY, $leftY, $returnY)
$summary | Format-Table -AutoSize | Out-String -Width 120 | Write-Output
$totalUi = 0
if ($buckets.ContainsKey('ui')) { $totalUi = $buckets['ui'].ns }
$buckets.Keys | Sort-Object { -$buckets[$_].ns } | ForEach-Object {
    $b = $buckets[$_]
    $share = if ($totalUi -gt 0) { 100.0 * $b.ns / $totalUi } else { 0 }
    Write-Output ("perf {0,-12} {1,8:F1} ms {2,6} calls {3,8} bytes {4,5:F1}% of ui" -f $_, ($b.ns / 1e6), $b.calls, $b.bytes, $share)
}
$summary | ConvertTo-Csv -NoTypeInformation | Set-Content -LiteralPath (Join-Path $run 'perf-summary.csv')
# Injection to first completed UI pass. Does not include physical display time.
$measured = 0
foreach ($line in $trace) {
    if ($line -match 'input-layout stage=(\S+) n=(\d+) p50_us=(\d+) p95_us=(\d+) p99_us=(\d+) max_us=(\d+)') {
        $measured += [int]$Matches[2]
        Write-Output ("input-layout {0,-7} n={1} p50={2}us p95={3}us p99={4}us max={5}us" -f $Matches[1], $Matches[2], $Matches[3], $Matches[4], $Matches[5], $Matches[6])
    }
}
if ($measured -ne $expected) { throw "Measured $measured of $expected inputs." }
