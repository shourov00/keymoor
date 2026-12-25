#!/bin/bash
# Runs the user interface tests on an iPad and an iPhone simulator and on this Mac, with an SSH server of its own that
# only accepts a key made for this run. Needs the builds of build-app.sh.
#
#   scripts/test-app.sh                    all three
#   scripts/test-app.sh ipad|iphone|mac    one of them
set -uo pipefail
cd "$(dirname "$0")/.."
work=$(mktemp -d)
port=22022
ssh-keygen -q -t ed25519 -N "" -f "$work/host" && ssh-keygen -q -t ed25519 -N "" -f "$work/user"
cp "$work/user.pub" "$work/authorized_keys" && chmod 600 "$work/authorized_keys"
cat >"$work/config" <<C
Port $port
ListenAddress 127.0.0.1
HostKey $work/host
PidFile $work/pid
AuthorizedKeysFile $work/authorized_keys
StrictModes no
UsePAM no
PasswordAuthentication no
Subsystem sftp internal-sftp
C
/usr/sbin/sshd -D -e -f "$work/config" 2>"$work/log" &
server=$!
trap 'kill $server; rm -rf "$work"' EXIT
sleep 1
export TEST_RUNNER_DEMO_PORT=$port TEST_RUNNER_DEMO_USER=$(whoami) TEST_RUNNER_DEMO_KEY=$(base64 <"$work/user" | tr -d '\n')
ssh -p $port -i "$work/user" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null 127.0.0.1 echo the test server answers || cat "$work/log"

rm -rf "build/pictures/${1:-}" build/"${1:-*}".xcresult && mkdir -p build/pictures
result=0
walk() {
  local name=$1; shift
  xcodebuild test-without-building -skipPackagePluginValidation -project apple/App.xcodeproj -scheme App -derivedDataPath build/derived -resultBundlePath "build/$name.xcresult" "$@" >"build/$name-test.log" 2>&1 || result=1
  grep -E "Test Case.*(passed|failed|skipped)|error:" "build/$name-test.log" | sort -u
  xcrun xcresulttool export attachments --path "build/$name.xcresult" --output-path "build/pictures/$name" >/dev/null || true
}
simulator() { xcrun simctl list devices available -j | python3 -c 'import json,sys; d=json.load(sys.stdin)["devices"]; print(next(x["udid"] for r in sorted(d, reverse=True) if "iOS" in r for x in d[r] if sys.argv[1] in x["name"]))' "$1"; }
[ "${1:-ipad}" != ipad ] || walk ipad -destination "id=$(simulator 'iPad Pro')" ARCHS=arm64
[ "${1:-iphone}" != iphone ] || walk iphone -destination "id=$(simulator 'iPhone 17')" ARCHS=arm64
[ "${1:-mac}" != mac ] || walk mac -destination "platform=macOS"
cp "$work/log" build/pictures/server.log
cp build/*-test.log build/pictures/
exit $result
