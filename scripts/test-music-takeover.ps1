# Check that a deliberate Music start stops a floating HD video exactly once.
param([Parameter(Mandatory)][string] $Executable)
$ErrorActionPreference = 'Stop'
$timeline = @(
    '1:a:search','2:t:https://youtu.be/dQw4w9WgXcQ','3:k:Enter',
    '14:s:watch','15:c:516,28','18:s:floating',
    '19:c:805,27','20:t:https://youtu.be/dQw4w9WgXcQ','21:k:Enter',
    '30:s:music','31:a:switch-spotify','34:s:dock','36:a:music-toggle','38:q'
)
$tour = Join-Path $PSScriptRoot 'test-theme-tour.ps1'
$dir = (& $tour -Executable $Executable -Service yt -KeyboardFocus -WalkOnly -SampleResources -Script ($timeline -join ';'))[0]
Write-Output $dir
$trace = Get-Content -Raw -LiteralPath (Join-Path $dir 'trace.log')
$order = '(?s)mpv HD .*playback ready.*service switch to YouTube Music.*mpv target resized.*mpv ok: command\[\d+\] stop.*audio: start generation.*service switch to Spotify.*tour input music-toggle.*audio: pause at'
if ($trace -notmatch $order -or [regex]::Matches($trace,'mpv HD ').Count -ne 1 -or
    [regex]::Matches($trace,'mpv ok: command\[\d+\] stop').Count -ne 1 -or
    [regex]::Matches($trace,'audio: start generation').Count -ne 1) {
    throw "Unexpected ownership changes in $dir"
}
Write-Output 'PASS. One floating video stopped before Music playback and the dock paused Music.'
