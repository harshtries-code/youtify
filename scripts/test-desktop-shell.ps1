# Headless playback-indicator fixture. The optional handoff test starts
# a muted public Music stream. No run signs in or plays anything on Spotify.
param(
    [Parameter(Mandatory)][string]$Executable,
    [switch]$MusicHandoff,
    [switch]$VideoHandoff,
    [switch]$TrayPreferences,
    [switch]$SlowConnection
)
$ErrorActionPreference = 'Stop'
$walk = @(
    '2:s:video', '2.5:a:switch-music', '4.2:s:music', '5:a:switch-spotify', '6.6:s:spotify',
    '10:a:switch-youtube', '12:s:video-dock', '12.5:a:switch-music', '14.2:s:music-dock',
    '15:a:spotify-back', '16.5:s:returned', '17:r:760,480', '18.5:s:compact-spotify',
    '19:a:switch-youtube', '21:s:compact-video', '21.5:a:switch-music', '23.5:s:compact-music',
    '24:a:spotify-back', '26:s:compact-back', '27:q'
)
$old = $env:YTM_TEST_SPOTIFY_DOCK
try {
    $env:YTM_TEST_SPOTIFY_DOCK = '1'
    $run = (& (Join-Path $PSScriptRoot 'test-theme-tour.ps1') -Executable $Executable -WalkOnly -KeyboardFocus -Service yt -Size '1200x780' -Script ($walk -join ';'))[0]
} finally {
    $env:YTM_TEST_SPOTIFY_DOCK = $old
}
Write-Output $run
$trace = Get-Content -Raw -LiteralPath (Join-Path $run 'trace.log')
if ($trace -match 'panicked|Spotify WebView2 .* failed' -or [regex]::Matches($trace, 'Spotify controller ready').Count -ne 1) {
    throw 'Expected a single reusable Spotify controller.'
}
if ([regex]::Matches($trace, 'service switch to Spotify').Count -ne 3) {
    throw 'Both sizes must support returning to Spotify through the dock.'
}
$music = [regex]::Matches($trace, 'Music Home request \d+')
$firstClick = $trace.IndexOf('tour input switch-music')
$nextClick = $trace.IndexOf('tour input switch-spotify')
if ($music.Count -ne 1 -or $firstClick -lt 0 -or $music[0].Index -lt $firstClick -or $music[0].Index -gt $nextClick) {
    throw 'Expected one Music Home request on the first visit and no duplicate on a return.'
}
Add-Type -AssemblyName System.Drawing
function Test-YoutifyChip([string]$Shot, [int]$Center, [bool]$Green, [bool]$Dock, [string]$Directory=$run, [switch]$ExpectNoDock) {
    $frame = [System.Drawing.Bitmap]::new((Join-Path $Directory "$Shot.png"))
    try {
        $scale = $frame.Width / $(if ($Shot.StartsWith('compact-')) { 760 } else { 1200 })
        $low = 99
        $high = 0
        for ($y = [int](6*$scale); $y -lt 52*$scale; $y++) {
            $p = $frame.GetPixel([int]($Center*$scale), $y)
            if (($Green -and $p.G - $p.R -gt 80) -or (!$Green -and $p.R - $p.G -gt 80)) {
                $low = [Math]::Min($low, $y)
                $high = $y
            }
        }
        if ([Math]::Abs(($low + $high + 1) / (2*$scale) - 28) -gt 1.5 -or ($high - $low + 1) / $scale -lt 24) {
            throw "Unexpected active tab position on $Shot ($low to $high)"
        }
        if ($Dock -or $ExpectNoDock) {
            $count = 0
            for ($x = [int](($Center + 62)*$scale); $x -lt $frame.Width; $x += 2) {
                $p = $frame.GetPixel($x, [int](27*$scale))
                if ($p.G - $p.R -gt 80) { $count++ }
            }
            if ($Dock -and $count -lt 3) { throw "Missing Spotify indicator on $Shot" }
            if ($ExpectNoDock -and $count -ge 3) { throw "The Spotify indicator persisted on $Shot" }
        }
    } finally { $frame.Dispose() }
}
Test-YoutifyChip 'video' 430 $false $false
Test-YoutifyChip 'music' 528 $false $false
Test-YoutifyChip 'spotify' 621 $true $false
Test-YoutifyChip 'video-dock' 430 $false $true
Test-YoutifyChip 'music-dock' 528 $false $true
Test-YoutifyChip 'compact-spotify' 372 $true $false
Test-YoutifyChip 'compact-video' 300 $false $true
Test-YoutifyChip 'compact-music' 336 $false $true
Write-Output 'PASS. All three tabs are aligned and the Spotify indicator works in both layouts.'

$tour = Join-Path $PSScriptRoot 'test-theme-tour.ps1'
$options = @{Executable=$Executable; WalkOnly=$true; KeyboardFocus=$true; Size='1200x780'}
if ($TrayPreferences) {
    # These are coordinates in the test renderer. The background hook
    # suppresses the actual desktop icon, even when both switches are on.
    $first = (& $tour @options -Service sp -Script '4:c:220,28;5:s:general;5.5:c:1054,517;6.3:s:minimize;7:q')[0]
    Write-Output $first
    $prefs = Get-Content -Raw -LiteralPath (Join-Path $first 'app.ron') | ConvertFrom-Json
    if ($prefs.minimize_to_tray -ne '1' -or $prefs.close_to_tray -ne '0') {
        throw 'Minimize to tray did not persist independently.'
    }
    $restart = (& $tour @options -Service sp -RestoreTour (Split-Path -Leaf $first) -Script '4:c:220,28;5:s:general;5.5:c:1054,427;6.3:s:both;7:q')[0]
    Write-Output $restart
    $prefs = Get-Content -Raw -LiteralPath (Join-Path $restart 'app.ron') | ConvertFrom-Json
    if ($prefs.minimize_to_tray -ne '1' -or $prefs.close_to_tray -ne '1') {
        throw 'Expected both tray settings after restart.'
    }
    Write-Output 'PASS. Both tray preferences persisted independently.'
}

if ($MusicHandoff -or $VideoHandoff) {
    $smoke = $env:YTM_SMOKE
    $steps = '10:s:music;10.5:a:switch-spotify;16:s:player;16.5:a:switch-youtube;18.5:s:dock;19:a:switch-music;21:s:music-dock;'
    $steps += if ($VideoHandoff) {
        '22:a:switch-youtube;24:a:search;25:t:https://youtu.be/dQw4w9WgXcQ;26:k:Enter;36:s:watch;37:a:switch-music;40:s:floating;41:q'
    } else { '22:q' }
    if ($SlowConnection) {
        # Leave the real public streams time to start. Keep the same
        # handoff, timing assertions and screenshots once playback begins.
        $culture = [Globalization.CultureInfo]::InvariantCulture
        $steps = ($steps.Split(';') | ForEach-Object {
            $time, $action = $_ -split ':', 2
            $at = [double]::Parse($time, $culture)
            $delay = if ($at -ge 36) { 100 } else { 50 }
            ($at + $delay).ToString($culture) + ':' + $action
        }) -join ';'
        $options.StartAt = 150
    }
    try {
        $env:YTM_TEST_SPOTIFY_DOCK = '1'
        $env:YTM_SMOKE = 'id:dQw4w9WgXcQ'
        $handoff = (& $tour @options -Service ytm -Script $steps)[0]
    } finally {
        $env:YTM_TEST_SPOTIFY_DOCK = $old
        $env:YTM_SMOKE = $smoke
    }
    Write-Output $handoff
    $trace = Get-Content -Raw -LiteralPath (Join-Path $handoff 'trace.log')
    # A later explicit video start can independently issue a native pause.
    $musicPhase = ($trace -split 'service switch to YouTube Music', 2)[0]
    if ($musicPhase -notmatch 'audio: start generation') {
        throw 'The public Music stream never started. The pause and takeover check could not run.'
    }
    if ($musicPhase -notmatch '(?s)audio: start generation.*service switch to Spotify.*audio: pause at.*service switch to YouTube ' -or
        [regex]::Matches($musicPhase, 'audio: pause at').Count -ne 1) {
        throw 'Expected the native Music track to pause exactly once when Spotify took over.'
    }
    Test-YoutifyChip 'dock' 430 $false $true $handoff
    Test-YoutifyChip 'music-dock' 528 $false $true $handoff
    Write-Output 'PASS. The simulated Spotify signal paused the native track and kept the dock on both other tabs.'
    if ($VideoHandoff) {
        if ($trace -notmatch '(?s)YouTube playback ready.*service switch to YouTube Music.*mpv target resized') {
            throw 'Expected the HD video to continue in the floating player on Music.'
        }
        Test-YoutifyChip 'floating' 528 $false $false $handoff -ExpectNoDock
        Write-Output 'PASS. The HD video took playback back from Spotify and remained visible on Music.'
    }
}
