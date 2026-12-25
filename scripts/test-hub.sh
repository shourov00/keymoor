#!/bin/bash
# Installs, updates, asks and removes the hub on a server that is thrown away afterwards (needs
# Docker and what scripts/build-hub.sh made).
#
#   scripts/test-hub.sh          runs the test
#   scripts/test-hub.sh keep     leaves the server running, for trying the app: root on port 2299
set -euo pipefail
cd "$(dirname "$0")/.."
name=hub-test-server folder="$PWD/build/hub-test"
mkdir -p "$folder"
[ -e "$folder/id" ] || ssh-keygen -q -t ed25519 -N '' -C hub-test -f "$folder/id"
docker build -q -t "$name" -f core/crates/hub/tests/server.Dockerfile "$folder"
docker rm -f "$name" >/dev/null 2>&1 || true
docker run -d --name "$name" --privileged --cgroupns=private --tmpfs /run --tmpfs /tmp -p 127.0.0.1:2299:22 "$name"
[ "${1:-}" = keep ] || trap 'docker rm -f "$name" >/dev/null' EXIT
until docker exec "$name" systemctl is-active -q ssh; do sleep 1; done
if [ "${1:-}" != keep ]; then
  export HUB_TEST_PORT=2299 HUB_TEST_KEY="$folder/id" HUB_TEST_PROGRAM="$PWD/apple/App/Resources/Hub/hub-$(uname -m | sed s/arm64/aarch64/).gz"
  (cd core && cargo test -q -p core-ffi --test hub -- --ignored --nocapture)
  # The same from the app's logic (needs scripts/build-core.sh first).
  swift test --package-path apple/Packages/AppLogic --filter testPutsTheHubOnAServer
fi
