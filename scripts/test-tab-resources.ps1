# Sample only the child from this isolated tour. Preserve the interactive profile.
param(
    [Parameter(Mandatory)] [string] $Executable,
    [ValidateRange(1,10)] [int] $Trials = 3,
    [switch] $LayoutFixture
)
$ErrorActionPreference = 'Stop'
$steps = @('4:s:idle','5:c:422,28','10:s:home','11:m:760,340')
foreach ($i in 0..19) {
    $steps += ('{0}:w:3' -f (12 + $i))
}
$steps += '32:s:deep','33:c:615,28','35:c:422,28','37:s:warm','38:c:517,28',
          '55:s:grace','99:s:idle60','100:c:422,28','103:s:restored'
foreach ($i in 0..29) {
    $time = 104 + 6 * $i
    $steps += "${time}:c:615,28", "$($time+2):c:517,28", "$($time+4):c:422,28"
}
$steps += '286:s:cycled','287:q'
$old = $env:YTM_FPS_LOG
$oldMem = $env:YTM_MEM
$oldLayout = $env:YTM_TEST_WEB_LAYOUT
try {
    if ($LayoutFixture) {
        Write-Host 'Isolated browser layout. No Spotify navigation or account.'
        $env:YTM_TEST_WEB_LAYOUT = '1'
    } else {
        $env:YTM_TEST_WEB_LAYOUT = '0'
    }
    $env:YTM_FPS_LOG = '1'
    $env:YTM_MEM = '2'
    foreach ($trial in 1..$Trials) {
        $run = (& (Join-Path $PSScriptRoot 'test-theme-tour.ps1') -Executable $Executable -Service ytm -WalkOnly -SampleResources -StartAt 300 -Script ($steps -join ';'))[0]
        Write-Output $run
        $trace = Get-Content -LiteralPath (Join-Path $run 'trace.log') -Raw
        $actual = [regex]::Matches($trace,'service switch to (.+?) \(generation') | ForEach-Object { $_.Groups[1].Value }
        $expected = @('YouTube','Spotify','YouTube','YouTube Music','YouTube') + (@('Spotify','YouTube Music','YouTube') * 30)
        if (($actual -join ',') -ne ($expected -join ',')) { throw "Unexpected service sequence in $run" }
        # The first Spotify visit lasts two seconds, followed by 69 seconds
        # away. A wall-clock deadline would immediately reveal the child on
        # return (or fail the load) before it has checked for content.
        if ([regex]::Matches($trace,'Spotify controller ready').Count -ne 1) {
            throw "Expected one Spotify controller in $run"
        }
        $shown = [regex]::Match($trace, 'Spotify page shown after (\d+) ms, content=(true|false)')
        if (!$shown.Success) { throw "The browser never showed a ready document in $run" }
        if ([long]$shown.Groups[1].Value -gt 60000) { throw "Spotify counted hidden time in $run" }
        if ($trace.IndexOf('Spotify child visible=true') -lt $shown.Index) { throw "Unexpected browser visibility in $run" }
        if ($LayoutFixture) {
            $reveals = [regex]::Matches($trace, 'Spotify child visible=true').Count
            $hides = [regex]::Matches($trace, 'Spotify child visible=false').Count
            if ($reveals -lt 28 -or $reveals -gt 30 -or $hides -ne $reveals) {
                throw "Unbalanced browser visits in $run. Shown $reveals times and hidden $hides times."
            }
        }
        if ($shown.Groups[2].Value -eq 'false') {
            Write-Warning 'Alternative controls appeared without the primary heading or artwork. Verify the site separately.'
        }
        $samples = Import-Csv -LiteralPath (Join-Path $run 'resources.csv')
        if ($samples.Count -lt 500) { throw "Incomplete resource trace in $run" }
    }
} finally {
    $env:YTM_FPS_LOG = $old
    $env:YTM_MEM = $oldMem
    $env:YTM_TEST_WEB_LAYOUT = $oldLayout
}
