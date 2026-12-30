#!/usr/bin/env bash
# Install the built UnboundView VI package into a PengVIn mods folder.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ "$#" -ge 1 ]; then
    mods="$1"
else
    mods="$HOME/.local/share/PengVIn/mods"
fi

src="$(pwd)/dist/unboundview-vi"
if [ ! -d "$src" ]; then
    echo "Package not built; run ./scripts/build.sh first." >&2
    exit 1
fi

mkdir -p "$mods"
mods_abs="$(cd "$mods" && pwd)"
dest="$mods_abs/unboundview-vi"
if [ "$dest" != "$src" ]; then
    rm -rf "$dest"
    cp -R "$src" "$dest"
fi

echo "Installed UnboundView VI into: $dest"
echo "Enable it in PengVIn -> Mods if needed, then press F8 in game."
