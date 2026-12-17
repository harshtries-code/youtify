# Muted Music playback with a controlled Watch error or missing duration.
param(
    [Parameter(Mandatory)][string] $Executable,
    [ValidateSet('offline','unknown')][string] $Case = 'offline'
)
$ErrorActionPreference = 'Stop'
$tour = Join-Path $PSScriptRoot 'test-theme-tour.ps1'
$oldOffline = $env:YTM_TEST_WATCH_OFFLINE
$oldDuration = $env:YTM_TEST_NO_DURATION
try {
    $env:YTM_TEST_WATCH_OFFLINE = if ($Case -eq 'offline') { '1' } else { '0' }
    $env:YTM_TEST_NO_DURATION = if ($Case -eq 'unknown') { '1' } else { '0' }
    $steps = if ($Case -eq 'offline') {
        @(
            '16:s:playing','17:c:420,28','19:a:search','20:t:https://youtu.be/dQw4w9WgXcQ',
            '21:k:Enter','23:s:failed','24:a:resume-music','30:s:resumed',
            '31:a:switch-spotify','33:s:dock','34:c:420,28','37:s:returned',
            '38:a:music-toggle','39:s:paused','40:q'
        )
    } else {
        @(
            '16:a:switch-spotify','19:s:elapsed','20:a:music-seek',
            '22:s:later','23:a:music-toggle','24:s:paused','25:q'
        )
    }
    $dir = (& $tour -Executable $Executable -Service ytm -Route music-dock -KeyboardFocus -WalkOnly -Script ($steps -join ';'))[0]
} finally {
    $env:YTM_TEST_WATCH_OFFLINE = $oldOffline
    $env:YTM_TEST_NO_DURATION = $oldDuration
}
Write-Output $dir
$trace = Get-Content -Raw -LiteralPath (Join-Path $dir 'trace.log')
$starts = [regex]::Matches($trace, 'audio: start generation (\d+)')
if ($Case -eq 'unknown') {
    if ($starts.Count -ne 1 -or $trace -match 'audio: seek to|tour input music-seek' -or
        $trace -notmatch '(?s)audio: start generation.*service switch to Spotify.*tour target unavailable: music-seek.*tour input music-toggle.*audio: pause at') {
        throw 'Missing duration must leave no seek target and a working pause action.'
    }
    Write-Output 'PASS unknown duration. Check elapsed and later frames for elapsed-only time.'
    return
}
$expected = '(?s)audio: start generation.*service switch to YouTube \(.*tour offline Watch response.*tour input resume-music.*resuming Music after failed video at Some\(([0-9.]+)s\).*audio: start generation.*service switch to Spotify.*service switch to YouTube \(.*tour input music-toggle.*audio: pause at ([0-9.]+)s'
$match = [regex]::Match($trace, $expected)
if (!$match.Success -or $starts.Count -ne 2 -or [regex]::Matches($trace,'tour offline Watch response').Count -ne 1 -or
    $trace -match 'mpv HD |tour target unavailable') {
    throw 'Expected a single offline Watch, explicit Music recovery and no automatic Watch restart.'
}
$saved = [double]::Parse($match.Groups[1].Value, [cultureinfo]::InvariantCulture)
$paused = [double]::Parse($match.Groups[2].Value, [cultureinfo]::InvariantCulture)
if ($saved -lt 5 -or $paused -le $saved -or $paused -gt $saved + 17) {
    throw "Unexpected Music position after recovery, saved $saved and paused $paused."
}
Write-Output "PASS explicit Music recovery. Saved $saved seconds and paused at $paused after returning."
