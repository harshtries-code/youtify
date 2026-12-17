# Each row is a point sample. Trace timestamps are rounded to whole seconds,
# so the nearest log window is indicative, not a per-event latency measure.
param(
    [Parameter(Mandatory)][string] $Manifest,
    [ValidateSet('Feed','Music','PiP')][string] $Scenario = 'Feed'
)
$ErrorActionPreference = 'Stop'
function ConvertTo-MiB($bytes) {
    if ($null -ne $bytes -and "$bytes" -ne '') { [Math]::Round([double]$bytes / 1MB, 2) }
}
foreach ($case in Import-Csv -LiteralPath $Manifest) {
    $samples = @(Import-Csv -LiteralPath (Join-Path $case.path 'resources.csv'))
    $logs = Get-Content -LiteralPath (Join-Path $case.path 'trace.log')
    $start = [datetimeoffset]::Parse($logs[0].Substring(1,20))
    $events = foreach ($line in $logs) {
        if ($line -match '^\[([0-9T:Z-]+) .+?\] (fps |mem: |owners: |thumbnail textures=)(.*)') {
            [pscustomobject]@{
                seconds = ([datetimeoffset]::Parse($Matches[1]) - $start).TotalSeconds
                topic = $Matches[2]
                data = $Matches[3]
            }
        }
    }
    # Match the input schedules in test-music-dock -Pacing, test-youtube-pip
    # and test-tab-resources. Screen state still needs separate confirmation.
    $stages = switch ($Scenario) {
        'Music' { [ordered]@{track=9;home=14;scroll=24;spotify=28;returnToMusic=31} }
        'PiP' { [ordered]@{track=9;watch=22;mini=27;advanced=29;restored=33;closed=37} }
        'Feed' { [ordered]@{idle=4;home=10;deep=32;warm=37;grace=55;idle60=99;restored=103;ten=164;twenty=224;cycled=286} }
    }
    foreach ($stage in $stages.Keys) {
        $second = $stages[$stage]
        $sample = $samples | Where-Object { [int]$_.elapsed_ms -ge 1000*$second } | Select-Object -First 1
        if (!$sample) { throw "Missing $stage sample for $($case.path)" }
        $row = [ordered]@{
            trial=$case.trial
            variant=$case.variant
            stage=$stage
            ms=$sample.elapsed_ms
            cpu_ms=$sample.cpu_ms
            private_MiB=ConvertTo-MiB $sample.private_bytes
            private_ws_MiB=ConvertTo-MiB $sample.private_working_set
            ws_MiB=ConvertTo-MiB $sample.working_set
            dedicated_MiB=ConvertTo-MiB $sample.gpu_dedicated
            shared_MiB=ConvertTo-MiB $sample.gpu_shared
            handles=$sample.handles
            threads=$sample.threads
            textures=$null
            texture_MiB=$null
            buffers=$null
            thumbnail_MiB=$null
            owners=$null
            window_s=$null
            fps=$null
            worst_ms=$null
            p50_us=$null
            p95_us=$null
            p99_us=$null
        }
        foreach ($e in $events) {
            $age = $second - $e.seconds
            if ($e.topic -eq 'fps ') {
                if ([Math]::Abs($age) -gt 3 -or ($null -ne $row.window_s -and
                    [Math]::Abs($age) -ge [Math]::Abs($second - $row.window_s))) { continue }
                if ($e.data -match '^([\d.]+), longest frame (\d+) ms') {
                    $row.window_s=$e.seconds
                    $row.fps=$Matches[1]
                    $row.worst_ms=$Matches[2]
                }
                if ($e.data -match 'p50_us=(\d+) p95_us=(\d+) p99_us=(\d+)') {
                    $row.p50_us=$Matches[1]
                    $row.p95_us=$Matches[2]
                    $row.p99_us=$Matches[3]
                }
            } elseif ($age -ge 0 -and $age -le 3) {
                if ($e.topic -eq 'mem: ' -and $e.data -match '^(\d+) textures ([\d.]+) MB.* (\d+) audio buffers') {
                    $row.textures=$Matches[1]
                    $row.texture_MiB=$Matches[2]
                    $row.buffers=$Matches[3]
                } elseif ($e.topic -eq 'owners: ') {
                    $row.owners=$e.data
                } elseif ($e.topic -eq 'thumbnail textures=' -and $e.data -match 'bytes=(\d+)') {
                    $row.thumbnail_MiB=ConvertTo-MiB $Matches[1]
                }
            }
        }
        [pscustomobject]$row
    }
}
