# Source before building a library that ships in a package (Mac, Linux): the finished file then holds /cargo/... and
# /src/... instead of this computer's home and checkout folders (panic messages keep the path of their source file).
# Cargo adds these flags to those of .cargo/config.toml. RUSTFLAGS would replace both, so a build that sets RUSTFLAGS
# itself adds $remap to it. Dynamic libraries on macOS also need: -C link-arg=-Wl,-S -C link-arg=-Wl,-install_name,@rpath/<name>.dylib,
# because Apple's linker writes paths of its own, and CARGO_PROFILE_RELEASE_STRIP=none, or macOS does not load them. Other checkouts the build reads (../DrawnUi.Audio, ../rust-skia) lie under $HOME or beside this one.
if [ -z "${BASH_SOURCE:-}" ]; then echo "remap-paths.sh: run it in bash, zsh does not say where this file is" >&2; return 1; fi
remap_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
remap="--remap-path-prefix=$HOME=/user --remap-path-prefix=$(dirname "$remap_root")=/src --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
for t in aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios aarch64-apple-ios-macabi x86_64-apple-ios-macabi aarch64-apple-darwin x86_64-apple-darwin x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu; do
    export "CARGO_TARGET_$(echo "$t" | tr 'a-z-' 'A-Z_')_RUSTFLAGS=$remap"
done
