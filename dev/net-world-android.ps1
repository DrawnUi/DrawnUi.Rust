# Builds stand-alone MAUI bridge. Requires cargo-ndk, Android NDK and the Rust targets of the ABIs given.
# The library an app ships has no symbols; the same build with them is kept in <TargetDir>/symbols/<abi>, to read
# crash reports: ndk-stack -sym <TargetDir>/symbols/<abi> -dump crash.txt
param(
    [string]$TargetDir = "$PSScriptRoot/../target/net-world-android",
    [string[]]$Abis = @('arm64-v8a')
)
$Abis = $Abis -split ','  # "-Abis a,b" from the command line arrives as one string
$triples = @{ 'arm64-v8a' = 'aarch64-linux-android'; 'armeabi-v7a' = 'armv7-linux-androideabi'; 'x86_64' = 'x86_64-linux-android'; 'x86' = 'i686-linux-android' }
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
    . "$PSScriptRoot/remap-paths.ps1"
    $strip = Get-ChildItem "$env:ANDROID_NDK_HOME/toolchains/llvm/prebuilt/*/bin/llvm-strip*" | Select-Object -First 1
    if (!$strip) { throw 'llvm-strip not found: set ANDROID_NDK_HOME' }
    $names = @{ 'arm64-v8a' = 'Arm64'; 'armeabi-v7a' = 'Arm'; 'x86_64' = 'X64'; 'x86' = 'X86' }
    foreach ($abi in $Abis) {
        cargo ndk -t $abi --platform 26 rustc -p drawnui-add3d --features net-world --release --lib --target-dir $TargetDir --crate-type cdylib -- --cfg drawnui_maui_bridge -C link-arg=-Wl,--no-undefined -C link-arg=-Wl,--build-id
        if ($LASTEXITCODE) { throw "World3D bridge build failed for $abi ($LASTEXITCODE)" }
        $built = "$TargetDir/$($triples[$abi])/release/libdrawnui_add3d.so"
        New-Item -ItemType Directory -Force "$TargetDir/symbols/$abi", "$TargetDir/lib/$abi" | Out-Null
        Copy-Item $built "$TargetDir/symbols/$abi" -Force
        & $strip.FullName --strip-unneeded -o "$TargetDir/lib/$abi/libdrawnui_add3d.so" $built
        if ($LASTEXITCODE) { throw "stripping failed for $abi" }
        $lib = Get-Item "$TargetDir/lib/$abi/libdrawnui_add3d.so"
        Write-Host ("{0}: {1:N0} bytes, with symbols {2:N0}" -f $abi, $lib.Length, (Get-Item $built).Length)
        Write-Output "-p:Add3DWorldAndroid$($names[$abi])=$($lib.FullName)"
    }
} finally {
    foreach ($key in $saved.Keys) {
        if ($null -eq $saved[$key]) { Remove-Item "Env:$key" -ErrorAction SilentlyContinue } else { [Environment]::SetEnvironmentVariable($key, $saved[$key], 'Process') }
    }
    Pop-Location
}
