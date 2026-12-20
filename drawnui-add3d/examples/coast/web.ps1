param(
    [string]$Emsdk = $env:EMSDK,
    [string]$Destination = "target/coast-web",
    [switch]$LegacyShaders
)
$ErrorActionPreference = "Stop"
$root = (Resolve-Path "$PSScriptRoot/../../..").Path
if (!$Emsdk) { throw "Supply -Emsdk or set EMSDK" }
. "$root/dev/web-env.ps1"
Push-Location $root
$oldUrl = $env:SKIA_BINARIES_URL
try {
    $saved = Set-WebEnv -Root $root -Emsdk $Emsdk
    $archive = Get-WebSkiaArchive $root
    if (!$oldUrl -and $archive) { $env:SKIA_BINARIES_URL = ([uri]$archive.FullName).AbsoluteUri }
    $features = @()
    if (!$LegacyShaders) { $features = @("--features", "coast-tuned") }
    cargo build --release --target wasm32-unknown-emscripten -p drawnui-add3d --example coast @features
    if ($LASTEXITCODE) { throw "Coast build failed" }
    $out = New-Item -ItemType Directory -Force $Destination
    $dir = "target/wasm32-unknown-emscripten/release/examples"
    Copy-Item "$dir/coast.js","$dir/coast.wasm","drawnui/web/drawnui_host.js","$PSScriptRoot/index.html","$PSScriptRoot/banner-0d0024c19ebf.jpg" $out.FullName
    Write-Host "Serve $($out.FullName) over HTTP"
} finally {
    if ($saved) { Restore-WebEnv $saved }
    $env:SKIA_BINARIES_URL = $oldUrl
    Pop-Location
}
