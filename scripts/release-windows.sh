#!/bin/bash
# Makes the Windows installer in build/release (needs Docker, and `npm run core` in web/ before). It is not
# signed, so Windows warns at the first start; docs/Install.md says how to open it.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' desktop/Cargo.toml | head -1)
source scripts/release-common.sh
out=build/windows
rm -rf "$out/out"
build_page "$out/web"
docker build --progress=plain -f desktop/windows.Dockerfile --build-arg "VERSION=$version" --output "type=local,dest=$out/out" . >"$out/build.log" 2>&1 || { tail -40 "$out/build.log"; exit 1; }
nothing_private "$out/out/app"
cp "$out/out/Kodescape-Shell-$version-Setup.exe" build/release/
sums
