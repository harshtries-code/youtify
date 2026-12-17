# Only disposable tour profiles. Exercise focus and restoration through the actual tab controls.
param(
    [Parameter(Mandatory)][string] $Executable,
    [ValidateSet('yt','sp')][string] $Service,
    [switch] $ReducedMotion
)
$ErrorActionPreference = 'Stop'
$tour = Join-Path $PSScriptRoot 'test-theme-tour.ps1'
$themes = Get-Content -Raw (Join-Path $PSScriptRoot '..\assets\themes\services.json') | ConvertFrom-Json
$failures = @()
foreach ($design in $themes) {
    $svc = $design.service
    if ($Service -and $Service -ne $svc) { continue }
    $id = $design.id
    $route = if ($svc -eq 'yt') { 'search' } else { 'filter' }
    $return = if ($svc -eq 'yt') { 'c:420,28' } else { 'a:switch-spotify' }
    foreach ($mode in 'dark','light') {
        $opts = @{
            Executable = $Executable
            Service = $svc
            Appearance = $mode
            KeyboardFocus = $true
            WalkOnly = $true
            ReducedMotion = $ReducedMotion
        }
        try {
            $pick = (& $tour @opts -Route gallery -Script "1.5:a:$id;1.62:s:hover;2.4:s:selected;3:q")[0]
            $sequence = "0.5:s:initial;2:a:$route;2.6:k:End;3:t:top;3.4:s:focused;4:k:Escape;4.5:c:515,28;4.95:s:motion;6:s:music;6.5:$return;8.3:s:back;9:q"
            $dir = (& $tour @opts -RestoreTour (Split-Path $pick -Leaf) -Route $route -Script $sequence)[0]
            Write-Output "$mode $id $dir"
            $trace = Get-Content -Raw -LiteralPath (Join-Path $dir 'trace.log')
            $dest = if ($svc -eq 'yt') { 'YouTube' } else { 'Spotify' }
            $pattern = "(?s)tour appearance $svc $id scale=.+?reduced=$($ReducedMotion.IsPresent).*?tour input $route at.*?service switch to YouTube Music .*?service switch to $dest \(.*?tour appearance $svc $id "
            if ($trace -notmatch $pattern -or [regex]::Matches($trace,'service switch to ').Count -ne 2) {
                throw 'Expected original preset, focused input, Music and same preset on return.'
            }
        } catch {
            $failures += "$mode $id"
            Write-Warning "$mode $id $_"
        }
    }
}
if ($failures.Count) { throw "Failed service returns: $failures" }
