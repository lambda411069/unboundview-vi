#!/usr/bin/env bash
# Build UnboundView VI and assemble the PengVIn release package.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(grep -m1 '^version = ' Cargo.toml | cut -d '"' -f2)
if [ -z "$version" ]; then
    echo "could not read the package version from Cargo.toml" >&2
    exit 1
fi

cargo build --release --locked

rm -rf dist/unboundview-vi
mkdir -p dist/unboundview-vi
cp -f target/release/libunboundview_vi.so dist/unboundview-vi/libunboundview_vi.so
cp -f mod.toml dist/unboundview-vi/mod.toml
cp -f packaging/README.md dist/unboundview-vi/README.md
cp -f LICENSE dist/unboundview-vi/LICENSE
cp -f THIRD_PARTY.md dist/unboundview-vi/THIRD_PARTY.md
cp -f assets/branding/icon.svg dist/unboundview-vi/icon.svg
mkdir -p dist/unboundview-vi/licenses
cp -f vendor/pengvin-mod/LICENSE dist/unboundview-vi/licenses/pengvin-mod-MIT.txt
cp -f assets/fonts/OFL-Sora.txt dist/unboundview-vi/licenses/Sora-OFL.txt
cp -f assets/fonts/OFL-SpaceGrotesk.txt dist/unboundview-vi/licenses/SpaceGrotesk-OFL.txt

python3 - "$version" <<'PY'
import sys
import zipfile
from pathlib import Path

version = sys.argv[1]
root = Path("dist")
package = root / "unboundview-vi"
out = root / ("unboundview-vi-v" + version + ".zip")
if out.exists():
    out.unlink()
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as archive:
    for path in sorted(package.rglob("*")):
        if not path.is_file():
            continue
        rel = path.relative_to(root).as_posix()
        info = zipfile.ZipInfo.from_file(path, rel)
        info.external_attr = (0o100644 & 0xFFFF) << 16
        info.compress_type = zipfile.ZIP_DEFLATED
        archive.writestr(info, path.read_bytes())
print("wrote", out)
PY

(cd dist && sha256sum "unboundview-vi-v$version.zip" > SHA256SUMS)
echo "Built UnboundView VI v$version"
echo "Package: dist/unboundview-vi/"
echo "Release archive: dist/unboundview-vi-v$version.zip"
