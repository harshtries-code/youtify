# Run the real native shell and browser child off-screen with separate storage.
# This checks layout, startup, visibility and warm returns without logging in.
param(
    [Parameter(Mandatory)][string]$Executable,
    [switch]$SlowConnection,
    [switch]$LayoutFixture
)
$ErrorActionPreference = 'Stop'
$steps = @(
    '1.5:s:home', '2:a:switch-spotify', '2.52:s:opening', '3.1:s:waiting',
    '23:s:player', '23.4:c:220,28', '24.2:s:settings', '24.5:c:1128,72',
    '25.6:a:switch-youtube', '27:s:back', '27.2:a:switch-spotify', '28.5:s:return',
    '29:r:760,480', '33.6:s:narrow', '34:r:1536,826', '39.2:s:wide', '40:q'
)
# Keep the normal cold-start gate. On a slow line give the document its
# full active timeout before checking Settings and resizing the window.
if ($SlowConnection) {
    $culture = [Globalization.CultureInfo]::InvariantCulture
    $steps = foreach ($step in $steps) {
        $at, $action = $step -split ':', 2
        $time = [double]::Parse($at, $culture)
        if ($time -ge 23) { $time += 45 }
        $time.ToString($culture) + ':' + $action
    }
}
$previous = @{}
try {
    $flags = @{ YTM_TEST_SPOTIFY_WEB='1'; YTM_TEST_FEED='1'; YTM_FEED_STATE='labels'; YTM_FPS_LOG='1' }
    if ($LayoutFixture) {
        Write-Host 'Isolated layout test. No Spotify navigation or account.'
        $flags.YTM_TEST_WEB_LAYOUT = '1'
    } else {
        $flags.YTM_TEST_WEB_LAYOUT = '0'
    }
    foreach ($key in $flags.Keys) {
        $previous[$key] = [Environment]::GetEnvironmentVariable($key)
        [Environment]::SetEnvironmentVariable($key, $flags[$key])
    }
    $run = (& (Join-Path $PSScriptRoot 'test-theme-tour.ps1') -Executable $Executable -WalkOnly -KeyboardFocus -Service yt -Size '1200x780' -StartAt 90 -Script ($steps -join ';'))[0]
} finally {
    foreach ($key in $previous.Keys) {
        [Environment]::SetEnvironmentVariable($key, $previous[$key])
    }
}
Write-Output $run
$trace = Get-Content -Raw -LiteralPath (Join-Path $run 'trace.log')
if ($trace -match 'panicked|Spotify WebView2 .* failed|capture succeeded=false') {
    throw 'The web player or capture failed.'
}
if ([regex]::Matches($trace, 'Spotify controller ready').Count -ne 1) {
    throw 'Expected one controller across service switches.'
}
if ($trace -notmatch 'Spotify direct scroll enabled') {
    throw 'The embedded player did not install its vertical wheel handler.'
}
$shown = [regex]::Match($trace, 'Spotify page shown after (\d+) ms, content=(true|false)')
if (!$shown.Success) {
    throw 'No Spotify document became ready during this run. Check the navigation and timeout logs.'
}
$firstVisible = $trace.IndexOf('Spotify child visible=true')
if ($firstVisible -lt 0) { throw 'The document became ready but the child was never shown.' }
if ($firstVisible -lt $shown.Index) {
    throw 'The child became visible before the first page was ready.'
}
Write-Output "First page after navigation: $($shown.Groups[1].Value) ms. Content detected: $($shown.Groups[2].Value)."
if ($LayoutFixture -and ([int]$shown.Groups[1].Value -lt 13900 -or $shown.Groups[2].Value -ne 'true')) {
    throw 'A carousel arrow alone must not reveal the page before the delayed heading.'
}
if ($shown.Groups[2].Value -eq 'false') {
    Write-Warning 'The player showed alternative controls after the wait. Check the cold start separately.'
}
$states = [regex]::Matches($trace, 'Spotify child visible=(true|false)') | ForEach-Object { $_.Groups[1].Value }
if (($states -join ',') -notmatch '^true,false,true,false,true') {
    throw "Expected browser to hide under Settings and YouTube and return both times. Observed $states"
}
if ([regex]::Matches($trace, 'service switch to Spotify').Count -ne 2 -or $trace -notmatch 'service switch to YouTube ') {
    throw 'The scripted trip between services did not complete.'
}
# The backend's localized "Home" log covers both YouTube and Music.
if ($trace -match 'Music Home request') {
    throw 'A YouTube and Spotify session must not fetch the Music Home feed.'
}
$returns = [regex]::Matches($trace, 'Spotify warm return after (\d+) ms')
if ($returns.Count -ne 1 -or [int]$returns[0].Groups[1].Value -ge 1300) {
    throw 'Expected the retained player to be visible before the return screenshot.'
}
Write-Output "Warm switch to visible child including animation: $($returns[0].Groups[1].Value) ms."
Add-Type -AssemblyName System.Drawing
# The isolated feed has uniform thumbnail backgrounds. Count their spans
# across the first row rather than depending on localized text or artwork.
foreach ($page in 'home','back') {
    $image = [System.Drawing.Bitmap]::new((Join-Path $run "$page.png"))
    try {
        $start = [int]($image.Width * .20)
        $y = [int]($image.Height * .20)
        $base = $image.GetPixel($start, $y).R
        $cards = 0
        $span = 0
        for ($x = $start; $x -lt $image.Width; $x++) {
            if ($image.GetPixel($x, $y).R -gt $base + 6) { $span++ }
            else {
                if ($span -gt $image.Width * .15) { $cards++ }
                $span = 0
            }
        }
        if ($cards -ne 3) { throw "Expected three YouTube columns on $page, saw $cards." }
    } finally { $image.Dispose() }
}
function Get-YoutifyImageSize([string]$Path, [switch]$FrameOnly) {
    $bitmap = [System.Drawing.Bitmap]::new($Path)
    try {
        $colors = [System.Collections.Generic.HashSet[int]]::new()
        # Exclude the sidebar, header and footer. The site can otherwise
        # pass the check while its center is still blank.
        for ($y = [int]($bitmap.Height * .18); $y -lt $bitmap.Height * .75; $y += 11) {
            for ($x = [int]($bitmap.Width * .34); $x -lt $bitmap.Width * .85; $x += 13) {
                [void]$colors.Add($bitmap.GetPixel($x, $y).ToArgb())
            }
        }
        if (!$FrameOnly -and $colors.Count -lt 2) { throw "Blank body in $Path" }
        if ((Split-Path -Leaf $Path) -like 'web-*' -and $colors.Count -lt 50) { throw "Missing Spotify content in $Path" }
        if ($LayoutFixture -and (Split-Path -Leaf $Path) -like 'web-*') {
            foreach ($x in 4,($bitmap.Width-5)) {
                foreach ($y in 4,($bitmap.Height-5)) {
                    $pixel = $bitmap.GetPixel($x, $y)
                    if ($pixel.G -lt 180 -or $pixel.R -gt 120 -or $pixel.B -lt 145) {
                        throw "Missing green test border at $x,$y in $Path. Check clipping and the scroll fixture."
                    }
                }
            }
        }
        [pscustomobject]@{ Width = $bitmap.Width; Height = $bitmap.Height }
    } finally { $bitmap.Dispose() }
}
$null = Get-YoutifyImageSize (Join-Path $run 'opening.png')
$null = Get-YoutifyImageSize (Join-Path $run 'settings.png')
$ports = [regex]::Matches($trace, 'Spotify viewport x=(\d+) y=(\d+) width=(\d+) height=(\d+)')
$checked = 0
foreach ($name in 'player','narrow','wide') {
    # The native render buffer is covered by the browser child. Verify
    # the dimensions here and the contents in the matching WebView2 image.
    $frame = Get-YoutifyImageSize (Join-Path $run "$name.png") -FrameOnly
    # Only the settled viewport is captured. Intermediate animation frames
    # can also span the outer width including their temporary side insets.
    foreach ($v in $ports) {
        $x, $y, $w, $h = 1..4 | ForEach-Object { [int]$v.Groups[$_].Value }
        if ($x -ne [int][Math]::Round(4 * $frame.Width / @{player=1200;narrow=760;wide=1536}[$name])) { continue }
        if ([Math]::Abs($w + 2*$x - $frame.Width) -gt 1 -or [Math]::Abs($y + $h + $x - $frame.Height) -gt 1) { continue }
        $web = Get-YoutifyImageSize (Join-Path $run "web-$($w)x$($h).png")
        # CapturePreview rounds outwards at fractional scaling. At 125% a
        # 958 px viewport (766.4 logical pixels) produces a 959 px bitmap.
        if (($web.Width - $w) -notin 0,1 -or ($web.Height - $h) -notin 0,1) {
            throw "Browser size mismatch on $name. Saw $($web.Width)x$($web.Height), expected $($w)x$($h)."
        }
        Write-Output "$name $($frame.Width)x$($frame.Height) with a $($w)x$($h) player"
        $checked++
        break
    }
}
if ($checked -ne 3) { throw 'Expected three fitted player sizes.' }
if ($LayoutFixture) {
    Write-Output 'PASS. Offline page. Direct scrolling, delayed heading, Settings, one controller, two visits and four corners at three sizes.'
} else {
    Write-Output 'PASS. One browser, two service visits, settings, and three fitted surfaces.'
}
