# Live regression for a Watch reply that arrives after switching to Music.
# Add -Controls to exercise inline video and the player instead.
# Run on Windows against either build with a working internet connection.
# The profile is disposable, signed out and muted. No desktop input is sent.
param(
    [string] $Executable = (Join-Path $PSScriptRoot '..\target\debug\youtify.exe'),
    [ValidatePattern('^[A-Za-z0-9 ]{1,72}$')]
    [string] $Query = 'rust',
    [switch] $Controls
)

$ErrorActionPreference = 'Stop'
$profileDir = Join-Path $PSScriptRoot ("..\target\watch-switch-" + [guid]::NewGuid().ToString('N'))
$run = (New-Item -ItemType Directory -Path $profileDir).FullName
Write-Output "Screenshots and trace in $run"
Set-Content -LiteralPath (Join-Path $run 'app.ron') -Encoding ASCII -NoNewline -Value (
    '{"active_service":"ytm","language":"en-US","ytm_volume":"0","yt_volume":"0","volume":"0"}'
)

$trace = Join-Path $run 'trace.log'
$start = [System.Diagnostics.ProcessStartInfo]::new((Get-Item -LiteralPath $Executable).FullName)
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.WindowStyle = 'Hidden'
$start.EnvironmentVariables['YOUTIFY_DATA_DIR'] = $run
$start.EnvironmentVariables['YTM_SCRIPT_DIR'] = $run
$start.EnvironmentVariables['YTM_BACKGROUND'] = '1'
$start.EnvironmentVariables['YTM_MUTE'] = '1'
$start.EnvironmentVariables['YTM_SIZE'] = '1366x768'
$start.EnvironmentVariables['YTM_LOG'] = $trace
$start.EnvironmentVariables['RUST_LOG'] = 'warn,youtify=debug'
# Search from YouTube and open the first thumbnail. Switch before Watch returns.
# A scripted click releases 300 ms after its start. Use a shorter press on Music.
$start.EnvironmentVariables['YTM_SCRIPT'] = @(
    '1:s:music-before', '1.3:c:425,30', '2.5:c:810,26', "3.1:t:$Query", '4:k:Enter',
    '7.6:s:results', '8:c:430,228', '8.32:s:opening',
    '8.36:m:512,30', '8.43:d:512,30', '8.50:u:512,30',
    '9.5:s:music-return', '18.5:s:music-final', '19.5:q'
) -join ';'
if ($Controls) {
    $start.EnvironmentVariables['YTM_SCRIPT'] = @(
        '1.3:c:425,30', '2.5:c:810,26', "3.1:t:$Query", '4:k:Enter',
        '8:m:430,228', '12:s:preview', '12.5:c:430,228', '20:m:500,210', '20.5:s:playing',
        '21:k:k', '22:s:pause', '22.6:k:L', '24:s:seek', '24.5:k:Space',
        '26.5:c:550,212', '28:s:paused-by-surface', '28.5:c:293,434', '30:s:resumed-by-button',
        '30.5:k:t', '31.5:s:theater', '32:k:t', '33:c:284,24', '34:s:back', '35:q'
    ) -join ';'
}

$process = [System.Diagnostics.Process]::Start($start)
try {
    if (-not $process.WaitForExit(65000)) {
        $process.Kill()
        throw 'Inconclusive. The scripted window did not exit.'
    }
    if ($process.ExitCode -ne 0) { throw "Application exited with $($process.ExitCode)." }
} finally {
    $process.Dispose()
}

$log = Get-Content -Raw -LiteralPath $trace
if ($Controls) {
    if ($log -notmatch 'YouTube inline first frame' -or $log -match 'panicked at|mpv rejected|mpv error') {
        if ($log -match 'LOGIN_REQUIRED|sign in to play' -and $log -notmatch 'panicked at|mpv rejected|mpv error') {
            throw 'Inconclusive. YouTube required sign-in for this result. No inline playback verified.'
        }
        throw 'Missing preview or playback failure. Inspect the trace.'
    }
    $actions = [regex]::Matches($log, 'YouTube player (\S+) at (\d+\.\d+)')
    $names = @($actions | ForEach-Object { $_.Groups[1].Value }) -join ','
    if ($names -ne 'Toggle,Skip(10.0),Toggle,Toggle,Toggle,Theater,Theater') {
        throw "Unexpected controls. Got $names. Check the screenshots for a changed layout."
    }
    $times = @($actions | ForEach-Object {
        [double]::Parse($_.Groups[2].Value, [System.Globalization.CultureInfo]::InvariantCulture)
    })
    if ($times[0] -lt 1.0 -or [Math]::Abs($times[2] - $times[1] - 10.0) -gt 0.75) {
        throw 'The video clock failed to start or to seek ten seconds while paused.'
    }
    if ([Math]::Abs($times[4] - $times[3]) -gt 0.75 -or $times[5] -le $times[4]) {
        throw 'The surface did not pause or the play button did not resume the video.'
    }
    Write-Output "PASS. Inline playback, K, L, Space, surface, play button and theater. Clocks $times"
    return
}
$switches = [regex]::Matches($log, 'service switch to ([^(\r\n]+) \(generation \d+\)')
if ($switches.Count -ne 2 -or $switches[0].Groups[1].Value -ne 'YouTube' -or
    $switches[1].Groups[1].Value -ne 'YouTube Music') {
    throw 'Inconclusive. Expected Music, then YouTube, then Music. Check the screenshots.'
}
$after = $log.Substring($switches[1].Index)
if ($after -match 'audio: start generation \d+|mpv HD [^\r\n]+|video: picture [^\r\n]+') {
    throw "Video playback started after switching to idle Music. $($Matches[0])"
}
# A fast reply, missing result, offline error or changed layout cannot prove this fix.
if ($after -notmatch 'discarded stale YouTube Watch') {
    throw 'Inconclusive. No late Watch reply was discarded after the switch. Check the trace.'
}
Write-Output 'PASS. The late Watch reply was discarded and idle Music stayed silent.'
