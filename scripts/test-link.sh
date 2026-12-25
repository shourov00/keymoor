#!/bin/bash
# Private access between two machines that are thrown away afterwards (needs Docker): a server, and a
# machine that nothing reaches from outside.
#
#   scripts/test-link.sh          runs the test
#   scripts/test-link.sh keep     leaves both running, for trying the app: root on ports 2299 and 2298
set -euo pipefail
cd "$(dirname "$0")/.."
folder="$PWD/build/hub-test" image=hub-test-server
mkdir -p "$folder"
[ -e "$folder/id" ] || ssh-keygen -q -t ed25519 -N '' -C hub-test -f "$folder/id"
docker image inspect "$image" >/dev/null 2>&1 || docker build -q -t "$image" -f core/crates/hub/tests/server.Dockerfile "$folder"
end() { docker rm -f link-test-server link-test-home >/dev/null 2>&1 || true; docker network rm link-test >/dev/null 2>&1 || true; }
end
docker network create link-test >/dev/null
[ "${1:-}" = keep ] || trap end EXIT
begin() {
  docker run -d --name "$1" --hostname "$3" --network link-test --privileged --cgroupns=private --tmpfs /run --tmpfs /tmp -p "127.0.0.1:$2:22" "$image" >/dev/null
  until docker exec "$1" systemctl is-active -q ssh; do sleep 0.5; done
}
begin link-test-server 2299 meeting & begin link-test-home 2298 home-pc & wait
# The server has the same address for the home machine as for this one.
docker exec link-test-home sh -c 'printf "[Socket]\nListenStream=127.0.0.1:2299\n[Install]\nWantedBy=sockets.target\n" > /etc/systemd/system/way.socket
  printf "[Service]\nExecStart=/usr/lib/systemd/systemd-socket-proxyd link-test-server:22\n" > /etc/systemd/system/way.service
  systemctl enable -q --now way.socket'
if [ "${1:-}" != keep ]; then
  export LINK_TEST_KEY="$folder/id"
  (cd core && cargo test -q -p core-ffi --test link -- --ignored --nocapture)
fi
