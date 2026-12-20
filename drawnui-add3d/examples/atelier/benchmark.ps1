# Usage from repository root after building Atelier:
# pwsh -File drawnui-add3d/examples/atelier/benchmark.ps1
[CmdletBinding()]
param(
    [string]$Executable = 'target/release/examples/atelier.exe',
    [string]$Output = "atelier-timings-$(Get-Date -Format yyyyMMdd-HHmmss)",
    [ValidateRange(1,600)][int]$Seconds = 60
)
$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $Executable).Path
$folder = New-Item -ItemType Directory -Path $Output
Get-FileHash -LiteralPath $exe | Format-List | Out-File (Join-Path $folder.FullName 'build.txt')
foreach ($run in 'idle1','flex1','flex2','idle2','idle3','flex3') {
    $start = [Diagnostics.ProcessStartInfo]::new($exe)
    $start.UseShellExecute = $false
    $start.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
    foreach ($key in @($start.Environment.Keys)) {
        if ($key -like 'ATELIER_*' -or $key -eq 'DRAWNUI_GPU_TIMES') {
            [void]$start.Environment.Remove($key)
        }
    }
    $start.Environment['DRAWNUI_NO_ACTIVATE'] = '1'
    $start.Environment['ATELIER_INSPECT'] = 'strap'
    $start.Environment['ATELIER_LEATHER'] = '1'
    $start.Environment['ATELIER_EXPLODE'] = '1'
    $start.Environment['ATELIER_SECONDS'] = [string]$Seconds
    if ($run.StartsWith('flex')) { $start.Environment['ATELIER_FLEX_LOOP'] = '1' }
    $report = Join-Path $folder.FullName "$run.txt"
    $start.Environment['ATELIER_TIMING'] = $report
    $process = [Diagnostics.Process]::Start($start)
    try {
        if (!$process.WaitForExit(($Seconds+45)*1000)) { throw "Timeout in $run" }
        if ($process.ExitCode -ne 0) { throw "Atelier exited with $($process.ExitCode) in $run" }
        $result = Get-Content -LiteralPath $report -Raw
        if (!$result.Contains("loop=$($run.StartsWith('flex').ToString().ToLowerInvariant())")) {
            throw "Unexpected playback mode for $run"
        }
        Write-Output "$run $result"
    } finally {
        $process.Dispose()
    }
}
Write-Output "Reports in $($folder.FullName)"

