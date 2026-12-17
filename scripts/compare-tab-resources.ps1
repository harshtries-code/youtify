# Alternate the order to reduce bias from machine warm-up. Each run gets its
# own muted profile. A run enters the manifest only after its assertions pass.
param(
    [Parameter(Mandatory)][string] $Original,
    [Parameter(Mandatory)][string] $Candidate,
    [Parameter(Mandatory)][string] $Manifest,
    [ValidateRange(1,10)][int] $Trials = 3
)
$ErrorActionPreference = 'Stop'
$originalHash = (Get-FileHash -LiteralPath $Original).Hash
$candidateHash = (Get-FileHash -LiteralPath $Candidate).Hash
$savedTrim = $env:YTM_TRIM_HIDDEN
$savedOptOut = $env:YTM_NO_TRIM_HIDDEN
try {
    foreach ($trial in 1..$Trials) {
        $variants = @('original', 'candidate', 'trim')
        foreach ($offset in 0..2) {
            $variant = $variants[($trial - 1 + $offset) % 3]
            $file = if ($variant -eq 'original') { $Original } else { $Candidate }
            $hash = if ($variant -eq 'original') { $originalHash } else { $candidateHash }
            if ((Get-FileHash -LiteralPath $file).Hash -ne $hash) { throw 'Binary changed during trial.' }
            if (Test-Path -LiteralPath $Manifest) {
                $rows = @(Import-Csv -LiteralPath $Manifest)
                if ($rows | Where-Object { $_.build -ne $(if ($_.variant -eq 'original') { $originalHash } else { $candidateHash }) }) {
                    throw 'Use a separate manifest for a new pair of binaries.'
                }
                if ($rows | Where-Object { $_.trial -eq $trial -and $_.variant -eq $variant }) { continue }
            }
            # Support both the opt-in experimental executable and subsequent
            # builds that ship the measured behavior by default.
            if ($variant -eq 'trim') {
                $env:YTM_TRIM_HIDDEN = '1'
                Remove-Item Env:YTM_NO_TRIM_HIDDEN -ErrorAction SilentlyContinue
            } else {
                Remove-Item Env:YTM_TRIM_HIDDEN -ErrorAction SilentlyContinue
                $env:YTM_NO_TRIM_HIDDEN = '1'
            }
            Write-Output "Starting trial $trial $variant at $(Get-Date -Format o)"
            $run = & (Join-Path $PSScriptRoot 'test-tab-resources.ps1') -Executable $file -Trials 1
            [pscustomobject]@{
                trial = $trial
                variant = $variant
                build = $hash
                path = $run
            } | Export-Csv -NoTypeInformation -LiteralPath $Manifest -Append
            Write-Output $run
        }
    }
} finally {
    $env:YTM_TRIM_HIDDEN = $savedTrim
    $env:YTM_NO_TRIM_HIDDEN = $savedOptOut
}
