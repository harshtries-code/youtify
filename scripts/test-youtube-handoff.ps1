# Real muted video and one clock across all three services. Requires a playable public clip.
param(
    [string] $Executable = (Join-Path $PSScriptRoot '..\target\release\youtify.exe'),
    [ValidatePattern('^[a-zA-Z0-9_-]{11}$')][string] $VideoId = 'dQw4w9WgXcQ'
)
$ErrorActionPreference = 'Stop'
$timeline = @(
    '1:c:790,26', "1.7:t:https://youtu.be/$VideoId", '2.6:k:Enter',
    '11:m:500,210', '11.5:s:watch', '12:k:k', '12.6:k:k',
    '13.3:c:516,28', '13.75:s:transition', '16:s:music',
    '16.5:c:615,28', '19:s:spotify', '19.5:c:420,28',
    '21.5:m:500,210', '22:k:k', '23:s:returned', '24:q'
) -join ';'
$run = (& (Join-Path $PSScriptRoot 'test-theme-tour.ps1') -Executable $Executable -Service ytm `
    -WalkOnly -YouTubeLaunch -Script $timeline -Size '1366x768')[0]
Write-Output "Inspect the native captures in $run"
$trace = Get-Content -LiteralPath (Join-Path $run 'trace.log') -Raw
$times = @([regex]::Matches($trace, 'YouTube player Toggle at (\d+\.\d+)') | ForEach-Object {
    [double]::Parse($_.Groups[1].Value, [System.Globalization.CultureInfo]::InvariantCulture)
})
if ($times.Count -ne 3 -or $times[0] -lt 1.0) {
    throw "The watch clock or toggle was unavailable. Check the player, network and sign-in requirements."
}
if ($trace -notmatch '(?s)service switch to YouTube Music .*service switch to Spotify .*service switch to YouTube \(') {
    throw 'Expected video, Music, Spotify and video again at fixed pill coordinates.'
}
if ($times[2] - $times[1] -lt 6.0 -or $times[2] - $times[1] -gt 11.5) {
    throw "Clock did not advance continuously across services. $times"
}
if ($trace -match 'panicked at|mpv rejected|mpv error') {throw "Player error. Inspect the trace."}
Write-Output "PASS. One advancing playback clock across YouTube, Music and Spotify. $times"
