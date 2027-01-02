# Runs tests of drawnui-add3d on an Android phone: dev/android-tests.ps1 -Serial <id> [-Filter effects_on_vulkan] [-Shots <folder>]
# The test program goes to /data/local/tmp and is removed again. No app is installed.
param(
    [Parameter(Mandatory)][string]$Serial,
    [string]$Filter = "effects_on_vulkan",
    [string]$Shots = "",
    [string]$Ndk = $env:ANDROID_NDK_HOME
)
$ErrorActionPreference = "Stop"
Push-Location (Join-Path $PSScriptRoot "..")
try {
    $env:ANDROID_NDK_HOME = $Ndk
    $env:CARGO_TARGET_DIR = "target/a"
    cargo ndk -t arm64-v8a --platform 26 test -p drawnui-add3d --features net-world --release --lib --no-run
    # cargo-ndk 4 keeps cargo's messages to itself, and the folder differs between cargo versions: the newest program.
    $program = Get-ChildItem "target/a/aarch64-linux-android/release" -Recurse -File -Filter "drawnui_add3d-*" |
        Where-Object { -not $_.Extension } | Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName
    if ($LASTEXITCODE -or -not $program) { throw "the test program was not built" }
    $there = "/data/local/tmp/drawnui-tests"
    adb -s $Serial shell "rm -rf $there; mkdir -p $there/shots"
    adb -s $Serial push $program "$there/tests"
    $set = if ($Shots) { "ADD3D_SHOTS=$there/shots " } else { "" }
    adb -s $Serial shell "cd $there && chmod 755 tests && ${set}./tests $Filter --nocapture --test-threads=1"
    $code = $LASTEXITCODE
    if ($Shots) { adb -s $Serial pull "$there/shots/." $Shots }
    adb -s $Serial shell "rm -rf $there"
    exit $code
}
finally {
    Pop-Location
}
