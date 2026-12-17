# Check the shared HD texture during a route change. Start on a known video,
# pause to create a stable reference frame, open a related item and sample
# during loading. Test data and controls never touch the desktop profile.
param([string] $Executable = (Join-Path $PSScriptRoot '..\target\release\youtify.exe'))
$ErrorActionPreference = 'Stop'
$steps = @(
    '1:c:812,26', '1.6:t:https://youtu.be/dQw4w9WgXcQ?t=42', '2.4:k:Enter',
    '11:k:K', '12:m:1150,414', '13:s:paused', '13.6:s:check',
    '14:c:1066,224'
)
for ($i=0; $i -lt 18; $i++) {
    $time = (14.8 + $i * 0.4).ToString('0.0', [cultureinfo]::InvariantCulture)
    $steps += "${time}:s:step$i"
}
$steps += '24:s:destination', '25:q'
$walk = & (Join-Path $PSScriptRoot 'test-theme-tour.ps1') -WalkOnly -Executable $Executable `
    -YouTubeLaunch -Service ytm -Size '1366x768' -Script ($steps -join ';')
$run = $walk[0]
Write-Output "Inspect the native captures in $run"
Add-Type -AssemblyName System.Drawing

# Avoid the center spinner, rounded corners, controls and subtitles.
function Get-YoutifySample {
    param([string]$Name)
    $bmp = [Drawing.Bitmap]::new((Join-Path $run "$Name.png"))
    try {
        $sample = [Collections.Generic.List[int]]::new()
        foreach ($x in 406,448,490,532,699,740,781,822) {
            for ($y=132; $y -lt 359; $y+=11) {
                $sample.Add($bmp.GetPixel($x,$y).ToArgb())
            }
        }
        return ($sample -join ',')
    } finally { $bmp.Dispose() }
}

$before = Get-YoutifySample paused
if (($before.Split(',') | Sort-Object -Unique).Count -lt 30 -or (Get-YoutifySample check) -ne $before) {
    throw 'Inconclusive. The first item was missing or failed to pause.'
}
$left = $false
for ($i=0; $i -lt 18; $i++) {
    $same = (Get-YoutifySample "step$i") -eq $before
    if (!$same) { $left = $true }
    if ($left -and $same) { throw "The previous picture reappeared in step$i." }
}
if (!$left -or (Get-YoutifySample destination) -eq $before) {
    throw 'Inconclusive. The selection did not leave the original video.'
}
Write-Output 'PASS. The previous paused frame did not reappear in the 18 transition samples.'
