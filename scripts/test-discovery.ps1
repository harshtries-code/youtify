# Signed-out native keyboard and playlist walkthroughs. With -KeyboardFocus
# only the isolated egui input is focused. No system keystrokes are sent.
param(
    [string] $Executable = (Join-Path $PSScriptRoot '..\target\release\youtify.exe'),
    [ValidateSet('yt','sp')] [string] $Service = 'yt',
    [ValidateSet('dark','light')] [string] $Appearance = 'dark'
)
$ErrorActionPreference = 'Stop'
$steps = if ($Service -eq 'yt') {
    @(
        '6:s:home', '6.5:c:547,90', '10:s:technology', '10.5:c:810,27',
        '11:s:focus', '11.4:t:lofi', '13.5:s:suggest', '14:k:Enter',
        '17:s:results', '17.5:c:1061,28', '18.3:s:recent',
        '19:t:uituyifuy', '20:k:Enter', '23:s:miss',
        '24:c:75,731', '25:c:170,280', '26:m:700,510', '26.5:w:9', '28:s:themes', '29:q'
    )
} else {
    @(
        '7:s:home', '8:c:348,320', '16:s:list', '16.5:c:410,255', '17.3:t:impala',
        '19:s:filtered', '20:c:61,142', '21.5:s:library', '22:q'
    )
}
$run = (& (Join-Path $PSScriptRoot 'test-theme-tour.ps1') -WalkOnly -KeyboardFocus -Executable $Executable -Service $Service -Appearance $Appearance -Size '1366x768' -Script ($steps -join ';'))[0]
Write-Output "Review the native captures in $run"
Add-Type -AssemblyName System.Drawing
function Measure-YoutifyColors([string]$Name, [int]$Left, [int]$Top, [int]$Width, [int]$Height) {
    $bitmap = [Drawing.Bitmap]::new((Join-Path $run "$Name.png"))
    try {
        $colors = [Collections.Generic.HashSet[int]]::new()
        for ($x = $Left; $x -lt $Left + $Width; $x += 3) {
            for ($y = $Top; $y -lt $Top + $Height; $y += 3) {
                [void]$colors.Add($bitmap.GetPixel($x,$y).ToArgb())
            }
        }
        return $colors.Count
    } finally { $bitmap.Dispose() }
}
if ($Service -eq 'yt') {
    # The active field has a blue outline. Check the upper edge, away from the cursor.
    foreach ($shot in @('focus','suggest','recent')) {
        $bitmap = [Drawing.Bitmap]::new((Join-Path $run "$shot.png"))
        try {
            $blue = 0
            foreach ($y in 5..11) {
                $color = $bitmap.GetPixel(850,$y)
                if ($color.B - $color.R -gt 50) { $blue++ }
            }
            if (!$blue) {throw "Missing focus ring in $shot"}
        } finally { $bitmap.Dispose() }
    }
    if ((Measure-YoutifyColors technology 320 148 325 190) -lt 90) {throw 'Topic artwork missing.'}
    if ((Measure-YoutifyColors recent 695 61 208 59) -lt 12) {throw 'Recent search menu missing.'}
    if ((Measure-YoutifyColors themes 452 222 670 407) -lt 120) {throw 'Check theme previews.'}
} else {
    if ((Measure-YoutifyColors home 279 265 122 120) -lt 90) {throw 'Missing first playlist cover.'}
    if ((Measure-YoutifyColors list 307 290 50 320) -lt 100) {throw 'Missing track artwork.'}
}
Write-Output 'PASS. Reviewed regions rendered. Inspect live labels and query-dependent matches separately.'
