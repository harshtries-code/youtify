# Select every design from the reset link with Tab and Enter, without clicking a card.
param(
    [Parameter(Mandatory)][string] $Executable,
    [ValidateSet('sp','yt')][string[]] $Service = @('sp','yt'),
    [switch] $ReducedMotion
)
$ErrorActionPreference = 'Stop'
$tour = Join-Path $PSScriptRoot 'test-theme-tour.ps1'
$designs = Get-Content -Raw (Join-Path $PSScriptRoot '..\assets\themes\services.json') | ConvertFrom-Json
$failed = @()
foreach ($svc in $Service) {
    $ids = @($designs | Where-Object service -eq $svc | ForEach-Object id)
    $events = @('1:s:reset')
    $t = 1
    foreach ($id in $ids) {
        foreach ($action in 'k:Tab',"s:focus-$id",'k:Enter',"s:apply-$id") {
            $t += 0.45
            $events += $t.ToString('F2',[cultureinfo]::InvariantCulture) + ':' + $action
        }
    }
    $events += ($t+0.7).ToString('F2',[cultureinfo]::InvariantCulture) + ':q'
    foreach ($mode in 'dark','light') {
        $run = (& $tour -Executable $Executable -Service $svc -Route gallery -WalkOnly -KeyboardFocus -Appearance $mode -ReducedMotion:$ReducedMotion -Script ($events -join ';'))[0]
        Write-Output "$mode $svc $run"
        $trace = Get-Content -Raw -LiteralPath (Join-Path $run 'trace.log')
        $actual = [regex]::Matches($trace,"tour appearance $svc (\S+) scale=.+?reduced=$($ReducedMotion.IsPresent)",'IgnoreCase') |
            ForEach-Object { $_.Groups[1].Value }
        $key = $svc + '_theme'
        $saved = Get-Content -Raw -LiteralPath (Join-Path $run 'app.ron') | ConvertFrom-Json
        if (($actual -join ',') -ne ($ids -join ',') -or $saved.$key -ne $ids[-1]) {
            $failed += "$mode $svc selected $actual, saved $($saved.$key)"
        }
    }
}
if ($failed.Count) { throw ($failed -join [Environment]::NewLine) }
