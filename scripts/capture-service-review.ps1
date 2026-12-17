# Create a candidate-specific review sheet. Successful capture leaves status
# unrun until a person or an interaction test has checked the expected behavior.
param(
    [Parameter(Mandatory)] [string] $Executable,
    [string[]] $Viewport = @('760x480','1366x768','1899x955'),
    [string[]] $Route = @(),
    [string[]] $Service = @('yt','sp'),
    [string[]] $Appearance = @('light','dark'),
    [double] $DisplayScale = 1.25
)
$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $Executable).Path
$hash = (Get-FileHash -LiteralPath $exe).Hash
$root = Join-Path $PSScriptRoot '..\target'
$review = Join-Path $root ('review-' + $hash.Substring(0,12) + '-' + [Guid]::NewGuid().ToString('N') + '.csv')
$rows = Import-Csv -LiteralPath (Join-Path $PSScriptRoot '..\tasks\theme-review.csv')
if ($rows.Count -ne 324 -or ($rows | Group-Object service,theme_id,appearance,viewport,route).Count -ne 324) {
    throw 'Incomplete or duplicate review keys.'
}
$selected = @($rows | Where-Object {
    $_.service -in $Service -and $_.viewport -in $Viewport -and $_.appearance -in $Appearance -and
    (!$Route.Count -or $_.route -in $Route)
})
if (!$selected.Count) { throw 'No matching review inputs.' }
Write-Output $review
foreach ($group in ($selected | Group-Object service,appearance,viewport,route)) {
    $case = $group.Group[0]
    $width, $height = $case.viewport.Split('x') | ForEach-Object { [int]$_ }
    $mid = [int]($width / 2)
    $field = if ($width -lt 900) { 150 } else { 322 }
    $start = 9
    $actions = switch ($case.route) {
        'home' {
            if ($width -lt 900) {
                # Six videos stack vertically in the single-column layout.
                $start = 12
                '6:m:300,230;6.5:w:15;8:w:15;9.5:w:8;10:m:20,30'
            } else { "6:m:$mid,330;6.5:w:13" }
        }
        'filter' { '5:a:filter;6:t:top;7:s:typed;7.45:s:caret' }
        'search' { '5:a:search;6:k:End;6.5:t: beats;7:s:typed;7.45:s:caret' }
        'playlist' { "7:m:$field,360" }
        'shorts' { $start = 15; "8:m:$mid,300;9:w:5" }
        'comments' { $start = 14; "9:m:$mid,340;10:w:20;11:s:before;11.5:a:replies" }
        'watch-gear' {
            $start = 14
            "8:m:$mid,250;9:k:K;9.5:m:410,220;10:a:gear;10.75:s:gear;11:a:quality;11.45:s:slide;12:a:gear-back;12.75:s:back;13:a:quality"
        }
        'featured' { "6:m:$field,309" }
        'gallery' { "5:m:$mid,325" }
        'music-dock' {
            $start = 26
            # The compact header replaces the three tabs with a service menu.
            $switch = if ($width -lt 900) { '20:c:370,25;20.5:s:services;21:c:420,144' } else { '21:a:switch-spotify' }
            "19:s:music;$switch;22.4:s:flight;24:s:docked"
        }
        default { '' }
    }
    $opts = @{
        Executable = $exe
        Size = $case.viewport
        DisplayScale = $DisplayScale
        Appearance = $case.appearance
        Service = $case.service
        Route = $case.route
        KeyboardFocus = $true
        StartAt = $start
        Step = 0.7
        Script = $actions
    }
    if ($case.route -eq 'music-dock') { $opts.StartupService = 'ytm' }
    try {
        if ((Get-FileHash -LiteralPath $exe).Hash -ne $hash) { throw 'Candidate changed during capture.' }
        $output = @(& (Join-Path $PSScriptRoot 'test-theme-tour.ps1') @opts)
        $dir = $output[0]
        $trace = Get-Content -Raw -LiteralPath (Join-Path $dir 'trace.log')
        if ($trace -match 'tour target unavailable') { throw "Missed a control in $dir" }
        if ($case.route -eq 'comments' -and $trace -notmatch 'YouTube replies toggled, opening=true') {
            throw "Replies did not open in $dir"
        }
        if ($case.route -eq 'music-dock' -and ($trace -notmatch '(?s)audio: start generation.*service switch to Spotify' -or
            [regex]::Matches($trace,'audio: start generation').Count -ne 1)) {
            throw "Expected one playing Music track before switching to Spotify in $dir"
        }
        if ($case.route -eq 'watch-gear' -and $trace -notmatch '(?s)tour player menu 0 -> 2.*tour player menu 2 -> 0.*tour player menu 0 -> 2') {
            throw "Quality menu round trip failed in $dir"
        }
        foreach ($row in $group.Group) {
            $shots = @(Get-ChildItem -LiteralPath $dir -Filter "theme_*_$($row.theme_id).png")
            if ($shots.Count -ne 1) { throw "Missing or duplicate $($row.theme_id) in $dir" }
            $row.evidence_path = $shots[0].FullName
            $row.build = $hash
            $row.scale = $DisplayScale
            $row.data_source = 'live signed-out'
            $row.reason = 'Awaiting route, visual and interaction review'
        }
        Write-Output "$($group.Name) $dir"
    } catch {
        foreach ($row in $group.Group) {
            $row.status = 'fail'
            $row.reason = $_.Exception.Message
        }
        Write-Warning $_.Exception.Message
    }
    $rows | Export-Csv -LiteralPath $review -Encoding UTF8
}
if ($selected | Where-Object status -eq 'fail') { throw "Capture failures in $review" }
