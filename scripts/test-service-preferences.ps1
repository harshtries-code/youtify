# Drive gallery hit areas, close normally, reload saved preferences in a clean
# process, then reset and compare the saved Music and inactive service keys.
param(
    [Parameter(Mandatory)][string] $Executable,
    [ValidateSet('yt','sp')][string[]] $Service = @('yt','sp'),
    [ValidateSet('dark','light')][string[]] $Appearance = @('dark','light'),
    [string[]] $Only = @(),
    [switch] $ReducedMotion
)
$ErrorActionPreference = 'Stop'
$tour = Join-Path $PSScriptRoot 'test-theme-tour.ps1'
$themes = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot '..\assets\themes\services.json') | ConvertFrom-Json
$selected = @($themes | Where-Object { $_.service -in $Service -and (!$Only.Count -or $_.id -in $Only) })
if (!$selected.Count) { throw 'No selected designs.' }
foreach ($mode in $Appearance) {
    foreach ($theme in $selected) {
        $id = $theme.id
        $svc = $theme.service
        $base = if ($svc -eq 'sp') { 'spotify' } else { 'youtube' }
        $other = if ($svc -eq 'sp') { 'yt_theme' } else { 'sp_theme' }
        $key = $svc + '_theme'
        $opts = @{
            Executable = $Executable
            Service = $svc
            Appearance = $mode
            KeyboardFocus = $true
            WalkOnly = $true
            Route = 'gallery'
            ReducedMotion = $ReducedMotion
        }
        $pick = (& $tour @opts -Script "2:s:before;3:a:$id;3.12:s:hover;4:s:selected;5:q")[0]
        Write-Output "$mode $id pick $pick"
        $saved = Get-Content -Raw -LiteralPath (Join-Path $pick 'app.ron') | ConvertFrom-Json
        $log = Get-Content -Raw -LiteralPath (Join-Path $pick 'trace.log')
        if ($saved.$key -ne $id -or $log -notmatch "tour input $id at" -or
            $log -notmatch "tour appearance $svc $id scale=.+ reduced=$($ReducedMotion.IsPresent)") {
            throw "Gallery did not select $id with the requested motion setting."
        }
        $restart = (& $tour @opts -RestoreTour (Split-Path -Leaf $pick) -Script '2:s:restored;3:a:reset-theme;4:s:reset;5:q')[0]
        Write-Output "$mode $id restart $restart"
        $log = Get-Content -Raw -LiteralPath (Join-Path $restart 'trace.log')
        $reset = Get-Content -Raw -LiteralPath (Join-Path $restart 'app.ron') | ConvertFrom-Json
        if ($log -notmatch "(?s)tour appearance $svc $id scale=.*tour input reset-theme at" -or
            $reset.$key -ne $base -or $reset.ytm_theme -ne $saved.ytm_theme -or
            $reset.$other -ne $saved.$other -or $reset.theme -ne $saved.theme) {
            throw "Restart persistence, reset or service isolation failed for $id."
        }
        Write-Output "PASS $mode $id restart and reset"
    }
}
