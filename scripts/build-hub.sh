#!/bin/bash
# Builds the hub for Linux servers. The app carries it along and installs it over SSH.
#
#   scripts/build-hub.sh                  both kinds of processor (needs Docker)
#   scripts/build-hub.sh arm64|amd64      one of them
set -euo pipefail
cd "$(dirname "$0")/.."
out=apple/App/Resources/Hub
for arch in ${1:-arm64 amd64}; do
  docker build --platform "linux/$arch" --build-arg "TARGETARCH=$arch" -f core/crates/hub/linux.Dockerfile --output "type=local,dest=build/hub-$arch" core
  mkdir -p "$out"
  case "$arch" in arm64) name=aarch64 ;; *) name=x86_64 ;; esac
  cp "build/hub-$arch/hub.gz" "$out/hub-$name.gz"
  ls -l "$out/hub-$name.gz"
done
