[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Ext,
    [Parameter(Mandatory)][string]$Khr,
    [string]$Output = "strap-comparison-$(Get-Date -Format yyyyMMdd-HHmmss)"
)
$ErrorActionPreference='Stop'
$folder=New-Item -ItemType Directory -Path $Output
$paths=@{ext=(Resolve-Path -LiteralPath $Ext).Path; khr=(Resolve-Path -LiteralPath $Khr).Path}
if ((Get-FileHash $paths.ext).Hash -eq (Get-FileHash $paths.khr).Hash) {throw 'Expected distinct builds'}
foreach($mode in 'ext','khr'){
    foreach($state in 'held','released'){
        $start=[Diagnostics.ProcessStartInfo]::new($paths[$mode])
        $start.UseShellExecute=$false
        $start.WindowStyle=[Diagnostics.ProcessWindowStyle]::Hidden
        foreach($key in @($start.Environment.Keys)){if($key -like 'ATELIER_*'){[void]$start.Environment.Remove($key)}}
        $start.Environment['DRAWNUI_NO_ACTIVATE']='1'
        $start.Environment['ATELIER_INSPECT']='strap'
        $start.Environment['ATELIER_LEATHER']='1'
        $start.Environment['ATELIER_EXPLODE']='1'
        if($state -eq 'held'){$start.Environment['ATELIER_PRESSED']='1'}
        $start.Environment['ATELIER_CAPTURE']="$($folder.FullName)/$mode-$state.rgba"
        $p=[Diagnostics.Process]::Start($start)
        if(!$p.WaitForExit(30000)){throw 'timeout'}
        if($p.ExitCode -ne 0){throw "capture exited $($p.ExitCode)"}
    }
}
$previous=$null
foreach($state in 'held','released'){
    $frame=Get-Item (Join-Path $folder.FullName "ext-$state.rgba")
    $ref=(Get-FileHash $frame.FullName).Hash
    $candidate=(Get-FileHash (Join-Path $folder.FullName "khr-$state.rgba")).Hash
    if($frame.Length -eq 0 -or $ref -ne $candidate){throw "Frames differ or empty at $state"}
    if($previous -eq $ref){throw 'Press did not change frame'}
    $previous=$ref
    Write-Output "$state $($frame.Length) bytes SHA256 $ref"
}

