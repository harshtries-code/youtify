# Run the native renderer in an isolated profile. A partial tour is a failure.
param(
    [string] $Executable = (Join-Path $PSScriptRoot '..\target\release\youtify.exe'),
    [ValidateSet('yt','ytm','sp')] [string] $Service = 'yt',
    [ValidateSet('light','dark')] [string] $Appearance = 'dark',
    [string] $Script = '',
    [ValidateSet('home','featured','filter','search','watch-gear','comments','shorts','gallery','playlist','library','music-dock','')] [string] $Route = '',
    [string] $Size = '1366x768',
    [ValidateRange(0.5,4.0)] [double] $DisplayScale = 1,
    [double] $StartAt = 5,
    [double] $Step = 0.4,
    [switch] $WalkOnly,
    [switch] $SampleResources,
    [switch] $SampleGpuEngines,
    [switch] $KeyboardFocus,
    [switch] $ReducedMotion,
    [ValidateRange(0.5,2.0)] [double] $Zoom = 1,
    [string] $RestoreTour = '',
    [ValidateSet('yt','ytm','sp','')] [string] $StartupService = '',
    [switch] $YouTubeLaunch
)
$ErrorActionPreference = 'Stop'
$folder = "tour-$Service-$Appearance-" + [Guid]::NewGuid().ToString('N')
$run = (New-Item -ItemType Directory -Path (Join-Path $PSScriptRoot "..\target\$folder")).FullName
Write-Output $run
$presets = Get-ChildItem (Join-Path $PSScriptRoot '..\assets\themes\presets') -Filter '*.json' |
    ForEach-Object { (Get-Content -Raw -LiteralPath $_.FullName | ConvertFrom-Json).id }
if ($Service -ne 'ytm') {
    $designs = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot '..\assets\themes\services.json') | ConvertFrom-Json
    $presets = @($designs | Where-Object service -eq $Service | ForEach-Object { $_.id })
}
if ($env:YTM_TOUR_ONLY) {
    $presets = @($presets | Where-Object { $_ -in $env:YTM_TOUR_ONLY.Split(',') })
}
$settings = Join-Path $run 'app.ron'
if ($RestoreTour) {
    if ($RestoreTour -notmatch '^tour-(yt|ytm|sp)-(light|dark)-[a-f0-9]{32}$') {
        throw 'Only restore a disposable tour by folder name.'
    }
    $source = Get-Item -LiteralPath (Join-Path $PSScriptRoot "..\target\$RestoreTour")
    if ($source.LinkType -or !(Test-Path -LiteralPath (Join-Path $source.FullName 'trace.log'))) {
        throw 'Missing isolated tour evidence.'
    }
    Copy-Item -LiteralPath (Join-Path $source.FullName 'app.ron') -Destination $settings
} else {
    $prefs = @{active_service=$Service;startup_service=$StartupService;language='en-US';yt_volume='0';ytm_volume='0';volume='0'}
    if ($ReducedMotion) { $prefs.anim_speed = 'off' }
    if ($Zoom -ne 1) { $prefs.egui = '(options:(zoom_factor:' + $Zoom.ToString('0.00',[cultureinfo]::InvariantCulture) + '))' }
    $prefs | ConvertTo-Json -Compress | Set-Content -LiteralPath $settings -Encoding ASCII -NoNewline
}
$info = [System.Diagnostics.ProcessStartInfo]::new((Get-Item -LiteralPath $Executable).FullName)
$info.UseShellExecute = $false
$info.WindowStyle = 'Hidden'
if ($YouTubeLaunch) { $info.Arguments = '--youtube' }
$info.CreateNoWindow = $true
$info.EnvironmentVariables['YOUTIFY_DATA_DIR'] = $run
$info.EnvironmentVariables['YTM_SCRIPT_DIR'] = $run
$info.EnvironmentVariables['YTM_LOG'] = Join-Path $run 'trace.log'
$info.EnvironmentVariables['RUST_LOG'] = 'warn,youtify=debug'
$info.EnvironmentVariables['YTM_SCRIPT'] = $Script
if ($Route) {
    $info.EnvironmentVariables['YTM_TOUR_ROUTE'] = $Route
    if ($Route -eq 'gallery') { $info.EnvironmentVariables['YTM_SCROLL'] = '330' }
    if ($Route -eq 'music-dock') { $info.EnvironmentVariables['YTM_SMOKE'] = 'id:dQw4w9WgXcQ' }
}
if ($KeyboardFocus) { $info.EnvironmentVariables['YTM_SCRIPT_FOCUS'] = '1' }
$info.EnvironmentVariables['YTM_APPEARANCE'] = $Appearance
$info.EnvironmentVariables['YTM_SIZE'] = $Size
$info.EnvironmentVariables['YTM_MUTE'] = '1'
$info.EnvironmentVariables['YTM_BACKGROUND'] = '1'
if (!$WalkOnly) {
    $info.EnvironmentVariables['YTM_SCREENSHOT_AT'] = $StartAt.ToString([cultureinfo]::InvariantCulture)
    $info.EnvironmentVariables['YTM_SCREENSHOT'] = Join-Path $run 'theme.png'
    $info.EnvironmentVariables['YTM_THEME_TOUR'] = $Step.ToString([cultureinfo]::InvariantCulture)
} elseif (!$Script.EndsWith(':q')) {
    throw 'A scripted walk must end with a timed quit.'
}
$p = [System.Diagnostics.Process]::Start($info)
try {
    $timeout = [int](1000 * (60 + $StartAt + $Step * $presets.Count))
    if ($SampleResources) {
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $samples = [Collections.Generic.List[object]]::new()
        $previousCpu = @{}
        $webTicks = 0L
        $nextSample = 500
        while ($clock.ElapsedMilliseconds -lt $timeout -and !$p.WaitForExit([Math]::Max(1,[int]($nextSample - $clock.ElapsedMilliseconds)))) {
            $nextSample += 500
            $p.Refresh()
            if ($p.HasExited) { break }
            $resident = $dedicated = $shared = $null
            $decodeTicks = $renderTicks = $null
            $webCount = $webResident = $webCommit = $null
            $webMs = $null
            # Process instance suffixes change when other app windows exit.
            # Resolve the ID from the same snapshot as the private working set.
            try {
                $proc = [Diagnostics.PerformanceCounterCategory]::new('Process').ReadCategory()
                $parent = $proc['Creating Process ID']
                $browser = @{}
                foreach ($entry in $proc['ID Process'].Values) {
                    if ($entry.RawValue -eq $p.Id) {
                        $resident = $proc['Working Set - Private'][$entry.InstanceName].RawValue
                    } elseif ($parent -and $entry.InstanceName -like 'msedgewebview2*') {
                        $browser[$entry.RawValue] = $entry.InstanceName
                    }
                }
                # Follow only the WebView2 descendants of this disposable
                # process. A fresh snapshot avoids counting stale process IDs.
                if ($parent -and $null -ne $resident) {
                    $webCount = $webResident = $webCommit = 0
                    $currentCpu = @{}
                    $owned = [Collections.Generic.HashSet[long]]::new()
                    [void]$owned.Add($p.Id)
                    do {
                        $before = $owned.Count
                        foreach ($child in $browser.Keys) {
                            $instance = $browser[$child]
                            if ($owned.Contains($parent[$instance].RawValue) -and $owned.Add($child)) {
                                $webCount++
                                $webResident += $proc['Working Set - Private'][$instance].RawValue
                                $webCommit += $proc['Private Bytes'][$instance].RawValue
                                # Raw processor time is cumulative in 100 ns units. Match
                                # both PID and creation time across consecutive snapshots.
                                $identity = "$child/$($proc['Elapsed Time'][$instance].RawValue)"
                                $ticks = $proc['% Processor Time'][$instance].RawValue
                                if ($previousCpu.ContainsKey($identity)) {
                                    $webTicks += [Math]::Max(0L, [long]($ticks - $previousCpu[$identity]))
                                }
                                $currentCpu[$identity] = $ticks
                            }
                        }
                    } while ($before -ne $owned.Count)
                    $previousCpu = $currentCpu
                    $webMs = $webTicks / 10000.0
                }
                $gpu = [Diagnostics.PerformanceCounterCategory]::new('GPU Process Memory').ReadCategory()
                foreach ($entry in $gpu['Dedicated Usage'].Values) {
                    if ($entry.InstanceName -like "pid_$($p.Id)_*") {
                        $dedicated += $entry.RawValue
                        $shared += $gpu['Shared Usage'][$entry.InstanceName].RawValue
                    }
                }
                if ($SampleGpuEngines) {
                    # Cumulative time in 100 ns units. Keep engine types separate.
                    $engines = [Diagnostics.PerformanceCounterCategory]::new('GPU Engine').ReadCategory()
                    foreach ($engine in $engines['Running Time'].Values) {
                        if ($engine.InstanceName -like "pid_$($p.Id)_*_engtype_VideoDecode") {
                            $decodeTicks += $engine.RawValue
                        } elseif ($engine.InstanceName -like "pid_$($p.Id)_*_engtype_3D") {
                            $renderTicks += $engine.RawValue
                        }
                    }
                }
            } catch {
                if (!$warned) { Write-Warning "Unavailable performance counters: $_"; $warned = $true }
            }
            if ($p.HasExited) { break }
            $samples.Add([pscustomobject]@{
                elapsed_ms = $clock.ElapsedMilliseconds
                cpu_ms = [long]$p.TotalProcessorTime.TotalMilliseconds
                working_set = $p.WorkingSet64
                private_bytes = $p.PrivateMemorySize64
                private_working_set = $resident
                webview_processes = $webCount
                webview_cpu_ms = $webMs
                webview_private_working_set = $webResident
                webview_private_bytes = $webCommit
                gpu_dedicated = $dedicated
                gpu_shared = $shared
                gpu_decode_ticks = $decodeTicks
                gpu_3d_ticks = $renderTicks
                handles = $p.HandleCount
                threads = $p.Threads.Count
            })
        }
        $samples | Export-Csv -LiteralPath (Join-Path $run 'resources.csv')
        $timeout = [Math]::Max(1000, [int]($timeout - $clock.ElapsedMilliseconds))
    }
    if (!$p.HasExited -and !$p.WaitForExit($timeout)) {
        $p.Kill()
        throw 'Tour timed out.'
    }
    if ($p.ExitCode) { throw "Youtify exited with $($p.ExitCode)" }
} finally { $p.Dispose() }
if ($WalkOnly) {
    $names = [regex]::Matches($Script, ':s:([a-zA-Z0-9_-]+)') | ForEach-Object { $_.Groups[1].Value }
    if (!$names) { throw 'No screenshots requested.' }
    foreach ($name in $names) {
        if (!(Test-Path -LiteralPath (Join-Path $run "$name.png"))) { throw "Missing screenshot $name" }
    }
    Write-Output "Walk captured $($names.Count) screenshots."
    return
}
Add-Type -AssemblyName System.Drawing
$shots = @(Get-ChildItem -LiteralPath $run -Filter 'theme_*.png')
$dimensions = $Size.Split('x')
$width = [Math]::Round([double]$dimensions[0] * $DisplayScale, [MidpointRounding]::AwayFromZero)
$height = [Math]::Round([double]$dimensions[1] * $DisplayScale, [MidpointRounding]::AwayFromZero)
$actual = foreach ($shot in $shots) {
    $img = [Drawing.Image]::FromFile($shot.FullName)
    try {
        if ($img.Width -ne $width -or $img.Height -ne $height) {
            throw "Expected ${width}x${height} physical pixels at scale $DisplayScale for $Size. Got $($img.Width)x$($img.Height) in $shot."
        }
    } finally { $img.Dispose() }
    $shot.BaseName -replace '^theme_\d+_', ''
}
$missing = @($presets | Where-Object { $_ -notin $actual })
if ($missing.Count -or $shots.Count -ne $presets.Count) {
    throw "Captured $($shots.Count) of $($presets.Count). Missing $($missing -join ', ')"
}
Write-Output "Captured $($shots.Count) presets for $Service in $Appearance at $Size, scale $DisplayScale."
