#!/bin/bash
# Makes the Mac download in build/release: a disk image and its checksum. It has no developer's
# signature, so macOS warns at the first start; docs/Install.md says how to open it.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^MARKETING_VERSION = //p' apple/Config/Product.xcconfig)
out=build/release
image="$out/Kodescape-Shell-$version.dmg"
rm -rf "$out" && mkdir -p "$out/disk"
(cd apple && xcodegen --quiet)
xcodebuild -skipPackagePluginValidation -project apple/App.xcodeproj -scheme "App (download)" -configuration Download \
  -destination "generic/platform=macOS" -derivedDataPath build/derived-download ONLY_ACTIVE_ARCH=NO build >"$out/build.log" 2>&1 \
  || { grep -E "error:" "$out/build.log" | sort -u | head -20; exit 1; }
app="$out/disk/Kodescape Shell.app"
ditto "build/derived-download/Build/Products/Download/Kodescape Shell.app" "$app"
# The widgets and the Finder part share data through an app group, which needs a developer's signature.
rm -rf "$app/Contents/PlugIns" "$app/Contents/embedded.provisionprofile"
# The symbols for debugging hold the folders of this Mac.
strip -S -x "$app/Contents/MacOS/Kodescape Shell"
codesign --force --options runtime --sign - "$app"
codesign --verify --deep --strict "$app"
while read -r own; do
  grep -qF -- "$own" apple/Config/Product.xcconfig && continue
  if grep -rqF -- "$own" "$app"; then echo "something of yours is in the app: ${own:0:12}…" >&2; exit 1; fi
done < <(echo "$HOME"; [ ! -f apple/Config/Local.xcconfig ] || sed -nE 's/^[A-Z_]+ = (.{8,})$/\1/p' apple/Config/Local.xcconfig)
ln -s /Applications "$out/disk/Applications"
hdiutil create -quiet -fs HFS+ -format UDZO -volname "Kodescape Shell" -srcfolder "$out/disk" "$image"
(cd "$out" && shasum -a 256 "$(basename "$image")" >SHA256SUMS)
rm -rf "$out/disk"
sed -n "/^## $version /,/^## [0-9]/{/^## /d;p;}" CHANGELOG.md | sed 's#](docs/#](https://github.com/shourov00/kodescape-shell/blob/main/docs/#g' >"$out/notes.md"
lipo -archs "build/derived-download/Build/Products/Download/Kodescape Shell.app/Contents/MacOS/Kodescape Shell"
ls -lh "$image"
cat "$out/SHA256SUMS"
