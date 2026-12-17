# Freeze one read-only surface at a time. Leave the normal app and account untouched.
param(
    [Parameter(Mandatory)][string] $Executable,
    [ValidateSet('sp','yt')][string[]] $Service = @('sp','yt'),
    [ValidateSet('loading','empty','error','labels')][string[]] $State = @('loading','empty','error','labels'),
    [string] $Size = '1366x768',
    [double] $DisplayScale = 1.25
)
$ErrorActionPreference = 'Stop'
$tour = Join-Path $PSScriptRoot 'test-theme-tour.ps1'
$prevTest = $env:YTM_TEST_FEED
$prevState = $env:YTM_FEED_STATE
try {
    $env:YTM_TEST_FEED = '1'
    foreach ($svc in $Service) {
        foreach ($mode in 'dark','light') {
            foreach ($case in $State) {
                $env:YTM_FEED_STATE = $case
                $run = (& $tour -Executable $Executable -Service $svc -Appearance $mode -Size $Size -DisplayScale $DisplayScale -StartAt 2 -Step 0.48 -Script '1:m:12,8')[0]
                $trace = Get-Content -Raw -LiteralPath (Join-Path $run 'trace.log')
                if (!$trace.Contains("tour fixture $case")) { throw "No fixture in $run" }
                Write-Output "$svc $mode $case $run"
            }
        }
    }
} finally {
    $env:YTM_TEST_FEED = $prevTest
    $env:YTM_FEED_STATE = $prevState
}
