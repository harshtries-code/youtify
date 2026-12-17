# Run from PowerShell 7 on Windows. Each trial uses the separate Benchmark profile.
param([ValidateRange(1,5)][int] $Trials = 1,
      [ValidateRange(0,600)][int] $ObserveSeconds = 0)
$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot 'target\release\spotify-web-probe.exe')).Path
$base = Join-Path $PSScriptRoot ('target\sample-' + [Guid]::NewGuid().ToString('N'))
$csv = "$base.csv"
$cores = [Environment]::ProcessorCount

function Get-ProcessTreeSample($processes, $rootId, $group, $time, $phase, $last, $gpuMemory, $gpuEngines) {
    $ids = [Collections.Generic.HashSet[int]]::new()
    [void] $ids.Add($rootId)
    do {
        $before = $ids.Count
        foreach ($item in $processes) {
            if ($ids.Contains($item.CreatingProcessID)) { [void] $ids.Add($item.IDProcess) }
        }
    } while ($before -ne $ids.Count)
    $members = @($processes | Where-Object { $ids.Contains($_.IDProcess) })
    if (!$members) { return }
    $busy = 0
    $pairs = 0
    foreach ($item in $members) {
        $previous = $last[$item.IDProcess]
        if ($previous) {
            $interval = $item.Timestamp_Sys100NS - $previous.Timestamp_Sys100NS
            $cpu = $item.PercentProcessorTime - $previous.PercentProcessorTime
            if ($interval -gt 0 -and $cpu -ge 0) {
                $busy += $cpu / $interval
                $pairs++
            }
        }
    }
    $graphics = @($gpuMemory | Where-Object { $_.Name -match '^pid_(\d+)_' -and $ids.Contains([int]$Matches[1]) })
    $engines = @($gpuEngines | Where-Object { $_.Name -match '^pid_(\d+)_' -and $ids.Contains([int]$Matches[1]) })
    [pscustomobject]@{
        Trial = $trial
        Source = $group
        Phase = $phase
        Seconds = [Math]::Round($time, 2)
        Processes = $members.Count
        WebViewProcesses = @($members | Where-Object Name -like 'msedgewebview2*').Count
        PrivateMiB = [Math]::Round(($members | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB, 2)
        CommitMiB = [Math]::Round(($members | Measure-Object PrivateBytes -Sum).Sum / 1MB, 2)
        WorkingSetSumMiB = [Math]::Round(($members | Measure-Object WorkingSet -Sum).Sum / 1MB, 2)
        CpuPct = if ($pairs) { [Math]::Round(100 * $busy / $cores, 3) }
        GpuDedicatedMiB = if ($graphics) { [Math]::Round(($graphics | Measure-Object DedicatedUsage -Sum).Sum / 1MB,2) }
        GpuSharedMiB = if ($graphics) { [Math]::Round(($graphics | Measure-Object SharedUsage -Sum).Sum / 1MB,2) }
        PeakGpuEnginePct = if ($engines) { ($engines | Measure-Object UtilizationPercentage -Maximum).Maximum }
    }
}

Write-Output $csv
for ($trial = 1; $trial -le $Trials; $trial++) {
    $running = Get-Process -Name youtify -ErrorAction SilentlyContinue
    $last = @{}
    $timer = [Diagnostics.Stopwatch]::StartNew()
    if ($ObserveSeconds) {
        $probe = @(Get-Process -Name spotify-web-probe -ErrorAction SilentlyContinue | Where-Object Path -eq $exe)
        if ($probe.Count -ne 1) { throw 'Open exactly one interactive test window first.' }
        $probe = $probe[0]
        $limit = $ObserveSeconds
    } else {
        $probe = Start-Process -FilePath $exe -ArgumentList '--benchmark' -WindowStyle Hidden -RedirectStandardOutput "$base-$trial.log" -RedirectStandardError "$base-$trial.err" -PassThru
        $limit = 80
    }
    while (!$probe.HasExited -and $timer.Elapsed.TotalSeconds -lt $limit) {
        $items = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Property Name,IDProcess,CreatingProcessID,PercentProcessorTime,Timestamp_Sys100NS,WorkingSet,WorkingSetPrivate,PrivateBytes
        $time = $timer.Elapsed.TotalSeconds
        $phase = switch ($time) {
            { $ObserveSeconds } { 'interactive';break }
            { $_ -lt 10 } { 'startup';break }
            { $_ -lt 25 } { 'visible';break }
            { $_ -lt 33 } { 'transition';break }
            { $_ -lt 49 } { 'hidden';break }
            { $_ -lt 55 } { 'transition';break }
            { $_ -lt 67 } { 'restored';break }
            default { 'transition' }
        }
        $memory = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -Property Name,SharedUsage,DedicatedUsage -ErrorAction SilentlyContinue
        $engines = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Property Name,UtilizationPercentage -ErrorAction SilentlyContinue
        $records = @(
            Get-ProcessTreeSample $items $probe.Id 'Web' $time $phase $last $memory $engines
            foreach ($app in $running) {
                Get-ProcessTreeSample $items $app.Id 'Youtify' $time $phase $last $memory $engines
            }
        )
        $records | Export-Csv -LiteralPath $csv -Append
        $last = @{}
        foreach ($item in $items) { $last[$item.IDProcess] = $item }
        Start-Sleep -Milliseconds 550
    }
    if ($ObserveSeconds) { continue }
    if (!$probe.WaitForExit(5000) -or $probe.ExitCode -ne 0) { throw 'Probe did not exit normally.' }
    $events = Get-Content -LiteralPath "$base-$trial.log"
    $events
    if (!($events -match ' closed$') -or !($events -match ' navigation-finished$')) { throw 'Incomplete navigation or timing sequence.' }
    foreach ($name in 'visible','hidden','restored') {
        $batch = @(Import-Csv -LiteralPath $csv | Where-Object { $_.Trial -eq $trial -and $_.Source -eq 'Web' -and $_.Phase -eq $name })
        if ($batch.Count -lt 3 -or ($batch | Where-Object { [int]$_.WebViewProcesses -lt 2 })) { throw "Insufficient $name samples." }
    }
    Start-Sleep -Seconds 3
}
