# Real player menu, muted disposable profile. Sample the last row so the
# test does not depend on whether higher resolutions are offered today.
param([string] $Executable = (Join-Path $PSScriptRoot '..\target\release\youtify.exe'))
$ErrorActionPreference = 'Stop'
$steps = @(
    '1:c:812,26', '1.6:t:https://youtu.be/dQw4w9WgXcQ', '2.4:k:Enter',
    '8:m:540,328', '9:s:watch', '10:k:K', '11:c:842,435', '12:s:settings',
    '13:c:669,346', '13.12:s:transition', '14:s:quality', '15:c:649,389',
    '15.3:s:changing', '22:s:switched', '23:k:K', '25:q'
)
$run = (& (Join-Path $PSScriptRoot 'test-theme-tour.ps1') -Executable $Executable -Service yt `
    -WalkOnly -KeyboardFocus -Size '1366x768' -Script ($steps -join ';'))[0]
Write-Output "Inspect the native captures in $run"
$trace = Get-Content (Join-Path $run 'trace.log') -Raw
$choices = [regex]::Matches($trace,'YouTube player Quality\((\d+)\) at ([\d.]+)')
$loads = [regex]::Matches($trace,'mpv HD \S+: (\d+)x(\d+)')
if ($choices.Count -ne 1 -or $loads.Count -ne 2) { throw 'Expected one quality change and two loads.' }
$height = $choices[0].Groups[1].Value
if ($loads[1].Groups[2].Value -ne $height -or [int]$loads[0].Groups[2].Value -le [int]$height) {
    throw 'The new stream does not match the selected lower resolution.'
}
$decoded = 'mpv playback ' + $loads[1].Groups[1].Value + 'x' + $height + ' '
if (!$trace.Contains($decoded)) { throw 'The decoder did not confirm the new size.' }
foreach ($part in ($trace -split 'mpv HD \S+: \d+x\d+' | Select-Object -Skip 1)) {
    if ($part -notmatch 'mpv audio decoder \S+' -or $part -match 'mpv HD audio track unavailable|falling back to the CPU tier') {
        throw 'An HD stream did not confirm its audio decoder.'
    }
}
$times = [regex]::Matches($trace,'YouTube player Toggle at ([\d.]+)')
if ($times.Count -ne 2) { throw 'Expected pause and resume.' }
$first = [double]::Parse($times[0].Groups[1].Value, [cultureinfo]::InvariantCulture)
$last = [double]::Parse($times[1].Groups[1].Value, [cultureinfo]::InvariantCulture)
if ($first -lt 1 -or [Math]::Abs($first - $last) -gt 0.8) { throw "Position changed from $first to $last." }
Write-Output "PASS. Decoder confirmed ${height}p. The paused position stayed at $last seconds."
