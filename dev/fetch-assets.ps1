# Puts the large app files that are not in git (models of several MB) where the example reads them.
# Each `<file>.fetch` in an example's assets folder names one: line 1 its URL, line 2 its SHA-256.
# A file already there with that hash stays; a missing or different one is downloaded and checked.
#   dev\fetch-assets.ps1 -Example shaders3d
#   dev\fetch-assets.ps1 -Example shaders3d -From C:\path\to\folder   -> copies from a folder instead
# dev\build.ps1 and dev\android.ps1 run it before they build.
param(
    [Parameter(Mandatory)][string]$Example,
    [string]$From = ""
)
$ErrorActionPreference = "Stop"
$assets = Join-Path (Split-Path $PSScriptRoot -Parent) "examples\$Example\assets"
foreach ($fetch in Get-ChildItem $assets -Filter *.fetch -Recurse -ErrorAction SilentlyContinue) {
    $url, $hash = (Get-Content $fetch.FullName | Where-Object { $_.Trim() }) | ForEach-Object { $_.Trim() }
    $file = $fetch.FullName -replace '\.fetch$', ''
    $sha = { param($f) (Get-FileHash $f -Algorithm SHA256).Hash.ToLower() }
    if ((Test-Path $file) -and (& $sha $file) -eq $hash.ToLower()) { continue }
    $name = Split-Path $file -Leaf
    if ($From) { Copy-Item (Join-Path $From $name) "$file.part" -Force }
    else {
        Write-Host "fetching $name from $url"
        Invoke-WebRequest $url -OutFile "$file.part"
    }
    if ((& $sha "$file.part") -ne $hash.ToLower()) {
        Remove-Item "$file.part"
        throw "$name does not match its SHA-256 in $($fetch.Name)"
    }
    Move-Item "$file.part" $file -Force
}
