# Live Windows layout smoke test at the supplied desktop width. The launch
# begins with a signed-out Music profile and must switch via --youtube.
param(
    [string] $Executable = (Join-Path $PSScriptRoot '..\target\release\youtify.exe'),
    [ValidateSet('light','dark')] [string] $Appearance = 'dark'
)

$ErrorActionPreference = 'Stop'
$timeline = @(
    '0.5:s:loading', '7:s:ready', '8:c:361,27', '8.25:s:reload', '8.55:s:turn',
    '14:m:790,346', '16:s:home', '16.3:m:790,346', '16.6:w:10',
    '21:s:shelf', '21.5:c:1850,248', '24:s:second', '24.5:c:1850,248', '27:s:third',
    '27.5:c:1807,248', '30:s:previous', '30.5:m:797,350', '30.9:w:8', '35:s:below', '36:q'
) -join ';'
$walk = & (Join-Path $PSScriptRoot 'test-theme-tour.ps1') -WalkOnly -Executable $Executable `
    -YouTubeLaunch -Service ytm -Appearance $Appearance -Size '1899x955' -Script $timeline
$run = $walk[0]
Write-Output "Inspect the native captures in $run"
Add-Type -AssemblyName System.Drawing

# The tour drives logical coordinates but captures physical pixels at Windows DPI.
function Open-YoutifyHomeFrame {
    param([string]$Name)
    $source = [Drawing.Bitmap]::new((Join-Path $run "$Name.png"))
    try {
        $scale = $source.Width / 1899.0
        if ([Math]::Abs($source.Height - 955 * $scale) -gt 1) {
            throw "Unexpected capture size for $Name ($($source.Size))."
        }
        return [Drawing.Bitmap]::new($source, 1899, 955)
    } finally { $source.Dispose() }
}

# Check that the arrow actually rotates, then settles back to its idle position.
function Get-YoutifyReloadShape {
    param([string]$Name)
    $bmp = Open-YoutifyHomeFrame $Name
    try {
        $points = for ($x = 352; $x -lt 372; $x++) {
            for ($y = 15; $y -lt 35; $y++) {
                $red = $bmp.GetPixel($x,$y).R
                if (($Appearance -eq 'dark' -and $red -gt 125) -or
                    ($Appearance -eq 'light' -and $red -lt 170)) { "$x,$y" }
            }
        }
        $points -join ' '
    } finally { $bmp.Dispose() }
}
if ((Get-YoutifyReloadShape reload) -eq (Get-YoutifyReloadShape turn)) {
    throw 'The toolbar arrow stayed still during reload.'
}
if ((Get-YoutifyReloadShape ready) -ne (Get-YoutifyReloadShape home)) {
    throw 'The toolbar arrow did not settle after reload.'
}
Write-Output 'PASS. The toolbar arrow turned and settled.'
# Sample inside each expected artwork region, away from titles and dividers.
# Flat loading placeholders, a search prompt and missing posters must fail.
# This is a rendering check. The live Rust test checks the item types.
function Measure-YoutifyArtwork {
    param([string]$Name, [int[]]$Centers, [int]$Y)
    $bmp = Open-YoutifyHomeFrame $Name
    try {
        $count = 0
        foreach ($center in $Centers) {
            $colors = [Collections.Generic.HashSet[int]]::new()
            for ($x = $center - 100; $x -lt $center + 100; $x += 6) {
                for ($row = $Y - 70; $row -lt $Y + 70; $row += 6) {
                    $sample = $bmp.GetPixel($x, $row)
                    [void]$colors.Add($sample.ToArgb())
                }
            }
            if ($colors.Count -gt 80) { $count++ }
        }
        return $count
    } finally { $bmp.Dispose() }
}

# Compare corresponding thumbnail interiors. A single hidden card would
# let the first click move the row but leave the second click unchanged.
function Get-YoutifyShelfSamples {
    param([string]$Name)
    $bmp = Open-YoutifyHomeFrame $Name
    try {
        foreach ($x in @(420, 740, 1065, 1385, 1710)) {
            $samples = for ($i = -4; $i -le 4; $i++) {
                $bmp.GetPixel(($x + 23*$i), (458 + 29*$i)).ToArgb()
            }
            $samples -join ','
        }
    } finally { $bmp.Dispose() }
}
$rows = @{}
foreach ($name in 'shelf','second','third','previous') {
    $rows[$name] = @(Get-YoutifyShelfSamples $name)
}
foreach ($pair in @(@('shelf', 'second'), @('second', 'third'), @('third', 'previous'))) {
    $changed = @(0..4 | Where-Object { $rows[$pair[0]][$_] -ne $rows[$pair[1]][$_] })
    if ($changed.Count -lt 3) { throw "Shorts did not move between $($pair[0]) and $($pair[1])." }
}
Write-Output 'PASS. Shorts moved forward twice and back.'
$columns = @(516, 1058, 1600)
$upper = Measure-YoutifyArtwork home $columns 251
$lower = Measure-YoutifyArtwork home $columns 670
$shelf = Measure-YoutifyArtwork shelf @(410, 735, 1058, 1383, 1707) 416
$below = Measure-YoutifyArtwork below $columns 548
Write-Output "Artwork regions occupied. Home $upper + $lower, shelf $shelf, below $below."
if ($upper -lt 2 -or $lower -lt 2 -or $shelf -lt 4 -or $below -lt 2) {
    throw 'Missing artwork or a changed layout. Inspect the captures and check network availability.'
}
Write-Output 'PASS. Populated artwork above, within and below the shelf.'
