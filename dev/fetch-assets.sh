#!/usr/bin/env bash
# Puts the large app files that are not in git (models of several MB) where the example reads them,
# as dev/fetch-assets.ps1 does on Windows. Each `<file>.fetch` in an example's assets folder names
# one: line 1 its URL, line 2 its SHA-256. A file already there with that hash stays; a missing or
# different one is downloaded and checked.
#   dev/fetch-assets.sh shaders3d
#   dev/fetch-assets.sh shaders3d /path/to/folder   -> copies from a folder instead
set -euo pipefail
example="${1:?usage: dev/fetch-assets.sh <example> [from-folder]}"
from="${2:-}"
assets="$(cd "$(dirname "$0")/.." && pwd)/examples/$example/assets"
sha() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }
find "$assets" -name '*.fetch' -print0 2>/dev/null | while IFS= read -r -d '' fetch; do
    url="$(grep -v '^[[:space:]]*$' "$fetch" | sed -n 1p | tr -d '[:space:]')"
    hash="$(grep -v '^[[:space:]]*$' "$fetch" | sed -n 2p | tr -d '[:space:]' | tr 'A-F' 'a-f')"
    file="${fetch%.fetch}"
    name="$(basename "$file")"
    if [ -f "$file" ] && [ "$(sha "$file")" = "$hash" ]; then continue; fi
    if [ -n "$from" ]; then cp "$from/$name" "$file.part"
    else
        echo "fetching $name from $url"
        curl -fsSL --retry 2 -o "$file.part" "$url"
    fi
    if [ "$(sha "$file.part")" != "$hash" ]; then
        rm -f "$file.part"
        echo "$name does not match its SHA-256 in $(basename "$fetch")" >&2
        exit 1
    fi
    mv -f "$file.part" "$file"
done
