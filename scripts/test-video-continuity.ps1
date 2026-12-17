# Muted native player, disposable profile. Compare the moving picture, excluding
# the transport, timecode, thumbnail row, title and ambient lighting.
param(
    [Parameter(Mandatory)][string] $Executable,
    [switch] $Interrupt
)
$ErrorActionPreference = 'Stop'
$steps = @(
    '1:c:812,26', '1.6:t:https://youtu.be/dQw4w9WgXcQ', '2.4:k:Enter',
    '7:s:a','11:s:b','15:s:c','19:s:d','23:s:e','27:s:f','31:s:g',
    '35:s:h','39:s:i','43:s:j','44:q'
)
$old = $env:YTM_TEST_VIDEO_RECOVERY
try {
    $env:YTM_TEST_VIDEO_RECOVERY = if ($Interrupt) { '1' } else { '0' }
    $run = (& (Join-Path $PSScriptRoot 'test-theme-tour.ps1') -Executable $Executable -Service yt -WalkOnly -KeyboardFocus -Size '1366x768' -Script ($steps -join ';'))[0]
} finally {
    $env:YTM_TEST_VIDEO_RECOVERY = $old
}
Write-Output $run
$trace = Get-Content -Raw -LiteralPath (Join-Path $run 'trace.log')
if ($trace -match 'panicked|yt-video-unavailable') { throw 'Player failed.' }
$attempts = [regex]::Matches($trace, 'YouTube switching to segmented playback at ([\d.]+)s')
if ($attempts.Count -gt 1) { throw 'Recovery loop.' }
if ($Interrupt -and ($attempts.Count -ne 1 -or $attempts[0].Groups[1].Value -notmatch '^(9|1[0-2])\.' -or $trace -notmatch 'stalled=true')) {
    throw 'The simulated loss of picture updates was not exercised.'
}
if ($attempts.Count) {
    $trace = ($trace -split 'YouTube switching to segmented playback at ',2)[1]
    if ($trace -notmatch 'application/vnd.apple.mpegurl') { throw 'No segmented replacement loaded.' }
}
if ($trace -notmatch 'mpv audio decoder \S+') { throw 'No audio decoder confirmed.' }
$clock = [regex]::Matches($trace, 'mpv playback \d+x\d+ .*time=([\d.]+)')
if ($clock.Count -lt 4 -or [double]$clock[-1].Groups[1].Value -lt 24) { throw 'Playback clock stalled.' }
Add-Type -AssemblyName System.Drawing
$previous = $null
foreach ($name in 'e','f','g','h','i','j') {
    $image = [System.Drawing.Bitmap]::new((Join-Path $run "$name.png"))
    try {
        $pixels = @(foreach ($y in 1..12) {
            foreach ($x in 1..20) {
                $image.GetPixel([int](($x*24+260)*$image.Width/1366), [int](($y*20+115)*$image.Height/768))
            }
        })
    } finally {
        $image.Dispose()
    }
    if ($previous) {
        $moving = 0
        for ($i=0; $i -lt $pixels.Count; $i++) {
            $a = $pixels[$i]
            $b = $previous[$i]
            $delta = [Math]::Abs([int]$a.R - $b.R) + [Math]::Abs([int]$a.G - $b.G) + [Math]::Abs([int]$a.B - $b.B)
            if ($delta -gt 30) { $moving++ }
        }
        if ($moving -lt 24) { throw "Picture stalled at $name ($moving of 240 samples changed)." }
    }
    $previous = $pixels
}
Write-Output "PASS. Five moving-picture intervals, decoder audio and clock at $($clock[-1].Groups[1].Value)s."
