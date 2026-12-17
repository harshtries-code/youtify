# Measure a title in the off-screen renderer. A scrollbar fade or a hover
# highlight can change the picture even when the content hasn't moved.
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference = 'Stop'
$previousFeed = $env:YTM_TEST_FEED
$previousState = $env:YTM_FEED_STATE
try {
    $env:YTM_TEST_FEED = '1'
    $env:YTM_FEED_STATE = 'labels'
    $steps = '1.6:m:221,235;2:s:top;2.3:w:0.55;2.45:s:wheel;3.2:s:rest;3.5:f:18;3.76:s:swipe;4.85:s:halt;5.4:q'
    $run = (& (Join-Path $PSScriptRoot 'test-theme-tour.ps1') -Executable $Executable -WalkOnly -KeyboardFocus -Service yt -Size '760x480' -Script $steps)[0]
} finally {
    $env:YTM_TEST_FEED = $previousFeed
    $env:YTM_FEED_STATE = $previousState
}
Write-Output $run
Add-Type -AssemblyName System.Drawing
function Get-YoutifyTitlePosition([string]$Shot) {
    $frame = [System.Drawing.Bitmap]::new((Join-Path $run "$Shot.png"))
    try {
        $scale = $frame.Width / 760
        for ($y = [int](72*$scale); $y -lt $frame.Height; $y++) {
            $light = 0
            for ($x = [int](472*$scale); $x -lt 632*$scale; $x++) {
                if ($frame.GetPixel($x, $y).G -gt 210) { $light++ }
                if ($light -gt 7*$scale) { return $y/$scale }
            }
        }
        throw "The second video title was missing in $Shot"
    } finally { $frame.Dispose() }
}
$top = Get-YoutifyTitlePosition 'top'
$wheel = Get-YoutifyTitlePosition 'wheel'
$rest = Get-YoutifyTitlePosition 'rest'
$swipe = Get-YoutifyTitlePosition 'swipe'
$halt = Get-YoutifyTitlePosition 'halt'
Write-Output "Title positions in points: $top, $wheel, $rest, $swipe, $halt"
if ([Math]::Abs($top - $wheel - 38.5) -gt 2 -or [Math]::Abs($rest - $swipe - 45) -gt 2) {
    throw 'Expected only the input distance from 0.55 wheel lines and 18 touchpad units.'
}
if ($wheel -ne $rest -or $swipe -ne $halt) { throw 'The page moved after input stopped.' }
Write-Output 'PASS. No movement after wheel input or touchpad release.'
