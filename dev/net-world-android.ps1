# Builds stand-alone MAUI bridge. Requires cargo-ndk, Android NDK and arm64 Rust target.
param([string]$TargetDir = "$PSScriptRoot/../target/net-world-android")
$ErrorActionPreference = 'Stop'
$saved = @{}
foreach ($key in 'CARGO_PROFILE_RELEASE_PANIC', 'ANDROID_NDK_HOME', 'ANDROID_NDK_ROOT', 'ANDROID_NDK', 'SKIA_BINARIES_URL') {
    $saved[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
}
Push-Location "$PSScriptRoot/.."
try {
    # Match dev/android.ps1 and dev/skia-binaries.ps1 when NDK 26 is installed.
    if ($env:ANDROID_HOME -and (Test-Path "$env:ANDROID_HOME/ndk")) {
        $ndk = Get-ChildItem "$env:ANDROID_HOME/ndk" -Directory -Filter '26.*' | Sort-Object Name | Select-Object -Last 1
        if ($ndk) {
            $env:ANDROID_NDK_HOME = $ndk.FullName
            $env:ANDROID_NDK_ROOT = $ndk.FullName
            $env:ANDROID_NDK = $ndk.FullName
        }
    }
    if (!$env:SKIA_BINARIES_URL -and (Select-String -Quiet '^drawnui-skia-bindings = \{ path' Cargo.toml) -and (Test-Path 'target/skia-bin/skia-binaries-*-aarch64-linux-android-*.tar.gz')) {
        # Bindings expand {key} from checkout commit, target and features.
        $env:SKIA_BINARIES_URL = "file://$($PWD.Path.Replace('\','/'))/target/skia-bin/skia-binaries-{key}.tar.gz"
    }
    $env:CARGO_PROFILE_RELEASE_PANIC = 'unwind'
    cargo ndk -t arm64-v8a --platform 26 rustc -p drawnui-add3d --features net-world --release --lib --target-dir $TargetDir --crate-type cdylib -- --cfg drawnui_maui_bridge -C link-arg=-Wl,--no-undefined
    if ($LASTEXITCODE) { throw "World3D bridge build failed ($LASTEXITCODE)" }
    $lib = Get-Item "$TargetDir/aarch64-linux-android/release/libdrawnui_add3d.so"
    Write-Output "-p:Add3DWorldAndroidArm64=$($lib.FullName)"
} finally {
    foreach ($key in $saved.Keys) {
        if ($null -eq $saved[$key]) { Remove-Item "Env:$key" -ErrorAction SilentlyContinue } else { [Environment]::SetEnvironmentVariable($key, $saved[$key], 'Process') }
    }
    Pop-Location
}
