# Builds stand-alone MAUI bridge. Requires cargo-ndk, Android NDK and arm64 Rust target.
param([string]$TargetDir = "$PSScriptRoot/../target/net-world-android")
$ErrorActionPreference = 'Stop'
$previous = $env:CARGO_PROFILE_RELEASE_PANIC
Push-Location "$PSScriptRoot/.."
try {
    $env:CARGO_PROFILE_RELEASE_PANIC = 'unwind'
    cargo ndk -t arm64-v8a --platform 26 rustc -p drawnui-add3d --features net-world --release --lib --target-dir $TargetDir --crate-type cdylib -- --cfg drawnui_maui_bridge -C link-arg=-Wl,--no-undefined
    if ($LASTEXITCODE) { throw "World3D bridge build failed ($LASTEXITCODE)" }
    $lib = Get-Item "$TargetDir/aarch64-linux-android/release/libdrawnui_add3d.so"
    Write-Output "-p:Add3DWorldAndroidArm64=$($lib.FullName)"
} finally {
    $env:CARGO_PROFILE_RELEASE_PANIC = $previous
    Pop-Location
}
