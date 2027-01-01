# Dot-source before building a library that ships in a package: the finished file then holds /cargo/... and /src/...
# instead of this PC's user and checkout folders (panic messages keep the path of their source file).
# Cargo adds these flags to those of .cargo/config.toml (16 KB pages on Android). RUSTFLAGS would replace both, so a
# build that sets RUSTFLAGS itself adds $remap to it.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$remap = "--remap-path-prefix=$env:USERPROFILE=/user --remap-path-prefix=$(Resolve-Path "$PSScriptRoot/../..")=/src --remap-path-prefix=$cargoHome=/cargo"
foreach ($t in 'x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc', 'aarch64-linux-android', 'armv7-linux-androideabi', 'x86_64-linux-android', 'i686-linux-android', 'wasm32-unknown-emscripten') {
    Set-Item "Env:CARGO_TARGET_$($t.ToUpper().Replace('-', '_'))_RUSTFLAGS" $remap
}
