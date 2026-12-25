#!/bin/bash
# Makes the Linux packages in build/release (needs Docker, and `npm run core` in web/ before): release-linux.sh [arm64] [amd64]
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' desktop/Cargo.toml | head -1)
source scripts/release-common.sh
build_page build/linux/web
for arch in "${@:-arm64 amd64}"; do
  for a in $arch; do
    rm -rf "build/linux/$a"
    docker build --progress=plain --platform "linux/$a" -f desktop/linux.Dockerfile --build-arg "VERSION=$version" --output "type=local,dest=build/linux/$a" . >"build/linux/$a.log" 2>&1 || { tail -40 "build/linux/$a.log"; exit 1; }
    nothing_private "build/linux/$a"
    cp build/linux/"$a"/*kodescape-shell* build/linux/"$a"/Kodescape-Shell* build/release/
  done
done
nothing_private build/linux/web
sums
