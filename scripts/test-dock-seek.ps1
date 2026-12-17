# Use the full-width Music dock on the Spotify tab in a disposable profile.
param([Parameter(Mandatory)][string] $Executable, [switch] $Interrupted)
$ErrorActionPreference = 'Stop'
$inputs = @(
    '1:c:805,27', '1.8:t:https://youtu.be/dQw4w9WgXcQ', '3:k:Enter',
    # Allow the first range request to recover through the alternate host.
    '25:a:switch-spotify', '28:a:music-toggle', '29:s:paused',
    '30:d:965,8', '30.5:m:1043,8', '31:s:preview', '31.5:u:1043,8',
    '33:s:released', '34:k:ArrowRight', '36:s:keyboard',
    '37:a:music-toggle'
)
if ($Interrupted) {
    $inputs += '47:s:resumed', '49:a:music-toggle', '50:q'
} else {
    $inputs += '38:s:resumed', '39:q'
}
$previous = $env:YTM_TEST_SEEK_INTERRUPTED
try {
    $env:YTM_TEST_SEEK_INTERRUPTED = if ($Interrupted) { '1' } else { '0' }
    $run = (& (Join-Path $PSScriptRoot 'test-theme-tour.ps1') -Executable $Executable -Service ytm -KeyboardFocus -WalkOnly -Size '1366x768' -Script ($inputs -join ';'))[0]
} finally {
    $env:YTM_TEST_SEEK_INTERRUPTED = $previous
}
Write-Output $run
$trace = Get-Content -LiteralPath (Join-Path $run 'trace.log') -Raw
$prefix = if ($Interrupted) { 'deferred ' } else { '' }
$seeks = @([regex]::Matches($trace, "audio: ${prefix}seek to ([0-9.]+)s ") | ForEach-Object {
    [double]::Parse($_.Groups[1].Value, [cultureinfo]::InvariantCulture)
})
if ($Interrupted) {
    $pattern = '(?s)audio: start generation 1\b.*service switch to Spotify.*tour input music-toggle.*audio: pause at .*audio: deferred seek to .*audio: deferred seek to .*tour input music-toggle.*audio: resume deferred seek at ([0-9.]+)s.*tour seek interruption.*decoder ready at ([0-9.]+)s.*audio: start generation 2\b.*tour input music-toggle.*audio: pause at ([0-9.]+)s'
    $match = [regex]::Match($trace, $pattern)
    if (!$match.Success -or [regex]::Matches($trace, 'audio: start generation').Count -ne 2 -or
        [regex]::Matches($trace, 'audio: resume').Count -ne 1 -or $seeks.Count -ne 2) {
        throw "Expected a paused failure, two deferred targets and one explicit restart. Observed $seeks."
    }
    $resume, $decoder, $paused = 1..3 | ForEach-Object {
        [double]::Parse($match.Groups[$_].Value, [cultureinfo]::InvariantCulture)
    }
    if ([Math]::Abs($resume - $seeks[1]) -gt 0.1 -or [Math]::Abs($decoder - $resume) -gt 0.1 -or $paused -le $resume) {
        throw "Resume $resume, decoder $decoder and paused $paused did not follow the final seek."
    }
} elseif ($trace -notmatch '(?s)audio: start generation (\d+)\b.*service switch to Spotify.*audio: pause at .*audio: seek to .*audio: seek to .*audio: resume \(generation \1\)' -or
    [regex]::Matches($trace, 'audio: start generation').Count -ne 1 -or
    [regex]::Matches($trace, 'service switch to').Count -ne 1) {
    throw "Expected one track, Spotify, pause, drag, arrow seek and same-track resume. Observed seeks $seeks."
}
if ($seeks.Count -ne 2 -or $seeks[0] -lt 90 -or $seeks[0] -gt 115 -or
    [Math]::Abs($seeks[1] - $seeks[0] - 5) -gt 0.5) {
    throw "Expected a midpoint seek followed by a five-second advance. Observed $seeks."
}
Write-Output "PASS. Music paused, sought to $seeks and resumed. Compare preview, released and keyboard frames."
