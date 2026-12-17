# Exercise the actual player in the native renderer with a muted, disposable profile.
param(
    [string] $Executable = (Join-Path $PSScriptRoot '..\target\release\youtify.exe'),
    [switch] $Pacing
)
$ErrorActionPreference = 'Stop'
$tour = Join-Path $PSScriptRoot 'test-theme-tour.ps1'
if ($Pacing) {
    # The same input sequence runs on builds from before the dock was added.
    # These are UI frame intervals, independent of the video's frame rate.
    $steps = @(
        '1:c:805,27', '1.8:t:https://youtu.be/dQw4w9WgXcQ', '3:k:Enter', '9:s:track',
        '10:c:422,28', '10.6:s:grain', '11.18:s:shrink', '11.4:s:flight',
        '11.9:s:arrive', '14:s:home', '14.7:m:762,372'
    )
    foreach ($i in 0..79) {
        $time = (15 + $i * 0.125).ToString('0.000', [cultureinfo]::InvariantCulture)
        $direction = if (($i % 20) -lt 10) { 1 } else { -1 }
        $steps += "${time}:w:$direction"
    }
    $steps += '25.4:s:scrolled','26:c:615,28','28.3:s:spotify','29:c:517,28','30.35:s:reverse','31.3:s:music','32:q'
    $previous = $env:YTM_FPS_LOG
    try {
        $env:YTM_FPS_LOG = '1'
        $run = (& $tour -Executable $Executable -Service ytm -WalkOnly -SampleResources -Script ($steps -join ';') -Size '1366x768')[0]
    } finally {
        $env:YTM_FPS_LOG = $previous
    }
    Write-Output "Inspect the native captures in $run"
    $trace = Get-Content -LiteralPath (Join-Path $run 'trace.log') -Raw
    if ($trace -notmatch '(?s)audio: start generation.*service switch to YouTube \(.*service switch to Spotify.*service switch to YouTube Music' -or
        [regex]::Matches($trace,'fps [0-9]').Count -lt 6) {
        throw 'Missing audio, service transitions or pacing samples.'
    }
    $trace -split '\r?\n' | Where-Object { $_ -match 'fps |service switch|audio: start' }
    return
}
$steps = @(
    '1:c:805,27', '1.8:t:https://youtu.be/dQw4w9WgXcQ', '3:k:Enter', '8:s:music',
    '9:c:422,28', '9.6:s:grain', '10.4:s:fold', '10.65:s:flight', '12:s:home',
    '13:c:1052,27', '14:s:paused', '15:c:1052,27', '16:c:615,28', '18.5:s:spotify',
    '19:c:909,27', '19.6:s:returning', '20.4:s:reverse', '22:s:back', '23:q'
)
$run = (& $tour -Executable $Executable -Service ytm -WalkOnly -Script ($steps -join ';') -Size '1366x768')[0]
Write-Output "Inspect the native captures in $run"
$trace = Get-Content -LiteralPath (Join-Path $run 'trace.log') -Raw
$changes = [regex]::Matches($trace, 'service switch to (.+?) \(generation')
$services = @($changes | ForEach-Object { $_.Groups[1].Value })
if (($services -join ',') -ne 'YouTube,Spotify,YouTube Music') {
    throw "Expected the Spotify cover to return to Music after visiting YouTube. Observed $services."
}
$audio = [regex]::Matches($trace, 'audio: (start generation|resume|pause at)')
if (($audio.Value -join ',') -ne 'audio: start generation,audio: pause at,audio: resume' -or
    $audio[0].Index -gt $changes[0].Index -or $audio[1].Index -lt $changes[0].Index -or
    $audio[2].Index -gt $changes[1].Index -or
    $trace -notmatch '(?s)audio: start generation (\d+)\b.*audio: resume \(generation \1\)') {
    throw 'Expected one track and exactly one pause and resume from the YouTube pill.'
}
Write-Output 'PASS. The compact controls paused and resumed the same track. The Spotify cover reopened Music.'
