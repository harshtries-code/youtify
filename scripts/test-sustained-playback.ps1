# Muted, disposable profiles only. The web layout never simulates audio.
param([Parameter(Mandatory)][string] $Executable)
$ErrorActionPreference = 'Stop'
$steps = @(
    '14:s:music','15:a:switch-youtube','20:a:switch-spotify','27:s:browser',
    '29:a:switch-youtube','33:a:search','34:t:https://youtu.be/dQw4w9WgXcQ','35:k:Enter',
    '50:s:watch','83:s:playing','112:s:end','114:q'
)
$oldSmoke = $env:YTM_SMOKE
$oldLayout = $env:YTM_TEST_WEB_LAYOUT
try {
    $env:YTM_SMOKE = 'id:dQw4w9WgXcQ'
    $env:YTM_TEST_WEB_LAYOUT = '1'
    $run = (& (Join-Path $PSScriptRoot 'test-theme-tour.ps1') -Executable $Executable -Service ytm -WalkOnly -SampleResources -SampleGpuEngines -KeyboardFocus -StartAt 120 -Script ($steps -join ';'))[0]
} finally {
    $env:YTM_SMOKE = $oldSmoke
    $env:YTM_TEST_WEB_LAYOUT = $oldLayout
}
Write-Output $run
$log = Get-Content -Raw -LiteralPath (Join-Path $run 'trace.log')
$parts = $log -split 'tour input search at',2
if ($parts.Count -ne 2 -or $parts[0] -notmatch '(?s)audio: start generation.*service switch to YouTube .*service switch to Spotify.*service switch to YouTube ' -or
    $parts[0] -match 'audio: pause at' -or [regex]::Matches($parts[0], 'audio: start generation').Count -ne 1) {
    throw 'Music did not survive the tab switches as a single continuous play.'
}
if ($parts[1] -notmatch '(?s)audio: pause at .*mpv HD .*mpv audio decoder \S+' -or
    $parts[1] -match 'audio: (start generation|resume)|falling back to the CPU tier|mpv HD audio track unavailable' -or
    [regex]::Matches($parts[1], 'mpv HD ').Count -ne 1) { throw 'Music to HD handoff failed.' }
$events = [regex]::Matches($parts[1], 'mpv playback (\d+x\d+) hwdec=(\S+) dropped=(\d+) time=([\d.]+)')
if ($events.Count -lt 25) { throw 'Too few decoder samples.' }
$values = @($events | ForEach-Object { [double]::Parse($_.Groups[4].Value, [cultureinfo]::InvariantCulture) })
$elapsed = $values[-1] - $values[0]
if ($elapsed -lt 60) { throw "Only $elapsed seconds of HD playback." }
$last = $events[$events.Count - 1].Groups
Write-Output "PASS. $elapsed seconds of HD playback, $($last[1].Value), $($last[2].Value), $($last[3].Value) reported drops."
$rows = @(Import-Csv -LiteralPath (Join-Path $run 'resources.csv') | Where-Object {
    [long]$_.elapsed_ms -ge 51000 -and [long]$_.elapsed_ms -lt 111000
})
foreach ($counter in 'gpu_decode_ticks','gpu_3d_ticks') {
    $active = @($rows | Where-Object { $_.$counter -ne '' })
    if ($active.Count -lt 100) { Write-Warning "Insufficient samples for $counter"; continue }
    $ticks = [long]$active[-1].$counter - [long]$active[0].$counter
    $span = [long]$active[-1].elapsed_ms - [long]$active[0].elapsed_ms
    if ($ticks -lt 0 -or $span -le 0) { Write-Warning "Counter reset for $counter"; continue }
    Write-Output ("{0} native engine time {1:F2}% over {2:F1}s" -f $counter, ($ticks / ($span * 100)), ($span / 1000))
}
