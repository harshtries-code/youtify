# Run the native player in a disposable, muted profile.
param([string] $Executable = (Join-Path $PSScriptRoot '..\target\release\youtify.exe'), [switch] $CheckTarget)
$ErrorActionPreference = 'Stop'
$steps = @(
    '1:c:805,27', '1.8:t:https://youtu.be/dQw4w9WgXcQ', '3:k:Enter', '9:s:track',
    '10:c:422,28', '10.75:s:grain', '13:s:home',
    '14:c:790,26', '14.8:t:https://youtu.be/dQw4w9WgXcQ', '15.5:k:Enter',
    '22:m:802,431', '22.6:s:watch', '23:k:k',
    '24:c:284,26', '25.8:m:1174,605', '26.8:s:mini',
    '27.5:c:1228,608', '29:s:advanced', '30:c:1280,538',
    '32:m:500,210', '33:s:restored', '34:k:k', '35:c:284,26',
    '36.5:c:1318,538', '37.5:s:closed', '38:q'
)
$run = (& (Join-Path $PSScriptRoot 'test-theme-tour.ps1') -Executable $Executable -Service ytm -WalkOnly -SampleResources -Script ($steps -join ';') -Size '1366x768')[0]
Write-Output "Inspect the native captures in $run"
$trace = Get-Content (Join-Path $run 'trace.log') -Raw
if ($trace -notmatch '(?s)audio: start generation.*audio: pause at .*mpv HD ') {
    throw 'Music did not start and pause before loading video.'
}
if ($trace.Substring($trace.IndexOf('mpv HD ')) -match 'audio: (start generation|resume)') {
    throw 'Music resumed during video playback.'
}
if ([regex]::Matches($trace,'mpv HD ').Count -ne 1) {throw 'Expected one HD video load.'}
$events = [regex]::Matches($trace,'YouTube player (Toggle|Skip\(10\.0\)) at (\d+\.\d+)')
if (($events | ForEach-Object { $_.Groups[1].Value }) -join ',' -ne 'Toggle,Skip(10.0),Toggle') {
    throw 'Expected pause, floating seek and resume.'
}
$times = @($events | ForEach-Object {
    [double]::Parse($_.Groups[2].Value,[cultureinfo]::InvariantCulture)
})
if ($times[0] -lt 1 -or [Math]::Abs($times[2]-$times[1]-10) -gt 0.8) {
    throw "Expected a paused ten-second seek through Back and restore. Clocks $times."
}
if ($CheckTarget) {
    foreach ($event in 'created','registered','detached') {
        if ([regex]::Matches($trace,"mpv target $event").Count -ne 1) {
            throw "Expected one render target $event event."
        }
    }
    if ([regex]::Matches($trace,'mpv target resized').Count -lt 2) {
        throw 'Expected a resize into PiP and back without replacing the registration.'
    }
}
Write-Output "PASS. Music started, one HD load, Back, floating seek and restore. Clocks $times."
