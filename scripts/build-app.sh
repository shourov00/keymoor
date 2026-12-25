#!/bin/bash
# Compiles the app without signing it: ipad (simulator), mac, or direct (the Mac edition with local
# shells). Prints every error, not only the first.
set -uo pipefail
cd "$(dirname "$0")/.."
case "${1:-mac}" in
  ipad) args=(-scheme App -configuration Debug -destination "generic/platform=iOS Simulator" ARCHS=arm64 build-for-testing) ;;
  mac) args=(-scheme App -configuration Debug -destination "platform=macOS" build-for-testing) ;;
  direct) args=(-scheme "App (outside the App Store)" -configuration Direct -destination "platform=macOS" build) ;;
  *) echo "usage: $0 ipad|mac|direct" >&2; exit 2 ;;
esac
mkdir -p build
printf 'CODE_SIGN_ENTITLEMENTS =\nCODE_SIGN_ENTITLEMENTS[sdk=macosx*] =\n' >build/unsigned.xcconfig
# SwiftTerm brings a build plugin that writes its version into a source file. Xcode asks before it runs a
# plugin for the first time; nobody could answer here. The version of SwiftTerm is fixed in project.yml.
xcodebuild -skipPackagePluginValidation -project apple/App.xcodeproj -derivedDataPath build/derived -IDEBuildingContinueBuildingAfterErrors=YES \
  -xcconfig build/unsigned.xcconfig "${args[@]}" ONLY_ACTIVE_ARCH=YES CODE_SIGN_STYLE=Manual CODE_SIGN_IDENTITY=- >"build/$1.log" 2>&1
code=$?
if [ $code != 0 ]; then
  grep -E "error:|^ld: |^Undefined|^  \"" "build/$1.log" | sed "s#$PWD/##" | sort -u
  echo ----
  tail -30 "build/$1.log"
fi
echo "$1: xcodebuild ended with $code"
exit $code
