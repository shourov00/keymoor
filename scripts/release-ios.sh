#!/bin/bash
# Makes the iPhone and iPad file in build/release. It is not signed: AltStore, SideStore or Sideloadly sign it with
# the Apple ID of whoever installs it; docs/Install.md says how. Needs scripts/build-core.sh before, like the app.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^MARKETING_VERSION = //p' apple/Config/Product.xcconfig)
source scripts/release-common.sh
out=build/ios
ipa="$PWD/build/release/Kodescape-Shell-$version.ipa"
rm -rf "$out/Payload" "$ipa" && mkdir -p "$out/Payload" build/release
(cd apple && xcodegen --quiet)
xcodebuild -skipPackagePluginValidation -project apple/App.xcodeproj -scheme "App (download)" -configuration Download \
  -destination "generic/platform=iOS" -derivedDataPath build/derived-ios CODE_SIGNING_ALLOWED=NO build >"$out/build.log" 2>&1 \
  || { grep -E "error:" "$out/build.log" | sort -u | head -20; exit 1; }
app="$out/Payload/Kodescape Shell.app"
ditto "build/derived-ios/Build/Products/Download-iphoneos/Kodescape Shell.app" "$app"
# The widgets and the part of the Files app share data through an app group, which a free Apple ID cannot sign.
rm -rf "$app/PlugIns"
# The symbols for debugging hold the folders of this Mac.
strip -S -x "$app/Kodescape Shell"
nothing_private "$app"
(cd "$out" && zip -qry -X "$ipa" Payload)
ls -lh "$ipa"
sums
