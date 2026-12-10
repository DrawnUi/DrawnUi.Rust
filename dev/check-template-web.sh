#!/bin/sh
# Checks the line in every template's web.sh that finds drawnui's folder in `cargo metadata` (to
# copy web/drawnui_host.js): drawnui from crates.io (drawnui-<version>/), from a checkout
# (drawnui/), Windows paths as cargo writes them in JSON, and the add-ons next to it.
# Run: sh dev/check-template-web.sh
set -e
cd "$(dirname "$0")/.."
check() { # template, metadata line, expected folder
  line=$(grep '^manifest=$(cargo metadata' "templates/$1/web.sh" | sed 's/^manifest=\$(cargo metadata --format-version 1 | //; s/)$//')
  got=$(printf '%s
' "$2" | eval "$line")
  got=$(dirname "$got")
  if [ "$got" != "$3" ]; then echo "FAIL $1: $2 -> $got (expected $3)"; exit 1; fi
  echo "ok   $1: $3"
}
for t in app fiddle; do
  check $t '{"packages":[{"manifest_path":"/home/u/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/drawnui-add3d-1.0.1/Cargo.toml"},{"manifest_path":"/home/u/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/drawnui-skia-safe-0.153.7/Cargo.toml"},{"manifest_path":"/home/u/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/drawnui-1.8.0/Cargo.toml"}]}' /home/u/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/drawnui-1.8.0
  check $t '{"manifest_path":"/Users/u/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/drawnui-1.8.0-preview.1/Cargo.toml"}' /Users/u/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/drawnui-1.8.0-preview.1
  check $t '{"manifest_path":"C:\\Users\\u\\\.cargo\\registry\\src\\index.crates.io-1949cf8c6b5b557f\\drawnui-1.8.0\\Cargo.toml"}' C:/Users/u/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/drawnui-1.8.0
  check $t '{"manifest_path":"/src/DrawnUi.Rust/drawnui/Cargo.toml"}' /src/DrawnUi.Rust/drawnui
done
echo "template web.sh: drawnui found in every case"
