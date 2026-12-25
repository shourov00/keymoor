#!/bin/bash
# Looks at how a server is locked, locks it better and lets a hub watch it, on a server that is
# thrown away afterwards (needs Docker and what scripts/build-hub.sh made).
set -euo pipefail
cd "$(dirname "$0")/.."
bash scripts/test-hub.sh keep >/dev/null
trap 'docker rm -f hub-test-server >/dev/null' EXIT
# What blocks addresses on most servers and is not in the small picture this one is made from.
docker exec hub-test-server sh -c 'apt-get update -q >/dev/null && apt-get install -y -q iptables nftables >/dev/null'
export HUB_TEST_PORT=2299 HUB_TEST_KEY="$PWD/build/hub-test/id" HUB_TEST_PROGRAM="$PWD/apple/App/Resources/Hub/hub-$(uname -m | sed s/arm64/aarch64/).gz"
(cd core && cargo test -q -p core-ffi --test guard -- --ignored --nocapture)
