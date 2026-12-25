#!/bin/bash
# Makes the Mac download in build/release: a disk image and its checksum. It has no developer's
# signature, so macOS warns at the first start; docs/Install.md says how to open it.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^MARKETING_VERSION = //p' apple/Config/Product.xcconfig)
source scripts/release-common.sh
out=build/release
image="$out/Keymoor-$version.dmg"
rm -rf "$out/disk" "$image" && mkdir -p "$out/disk"
(cd apple && xcodegen --quiet)
xcodebuild -skipPackagePluginValidation -project apple/App.xcodeproj -scheme "App (download)" -configuration Download \
  -destination "generic/platform=macOS" -derivedDataPath build/derived-download ONLY_ACTIVE_ARCH=NO build >"$out/build.log" 2>&1 \
  || { grep -E "error:" "$out/build.log" | sort -u | head -20; exit 1; }
app="$out/disk/Keymoor.app"
ditto "build/derived-download/Build/Products/Download/Keymoor.app" "$app"
# The widgets and the Finder part share data through an app group, which needs a developer's signature.
rm -rf "$app/Contents/PlugIns" "$app/Contents/embedded.provisionprofile"
# The symbols for debugging hold the folders of this Mac.
strip -S -x "$app/Contents/MacOS/Keymoor"
codesign --force --options runtime --sign - "$app"
codesign --verify --deep --strict "$app"
nothing_private "$app"
ln -s /Applications "$out/disk/Applications"
hdiutil create -quiet -fs HFS+ -format UDZO -volname "Keymoor" -srcfolder "$out/disk" "$image"
rm -rf "$out/disk"
sed -n "/^## $version /,/^## [0-9]/{/^## /d;p;}" CHANGELOG.md | sed 's#](docs/#](https://github.com/shourov00/keymoor/blob/main/docs/#g' >"$out/notes.md"
lipo -archs "build/derived-download/Build/Products/Download/Keymoor.app/Contents/MacOS/Keymoor"
ls -lh "$image"
sums
