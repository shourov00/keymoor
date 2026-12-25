#!/bin/bash
# Makes the Android app in build/release, with the tools of the Android SDK and NDK and without Gradle.
# Needs `npm run core` in web/ before. `quick` builds only for the emulator and new phones, and does not optimize.
#
# Android installs an update only if it is signed with the same key as before. To sign a release, name yours:
# ANDROID_KEYSTORE=path ANDROID_KEYSTORE_PASSWORD=… scripts/release-android.sh. Otherwise a test key is made in build/android.
set -euo pipefail
cd "$(dirname "$0")/.."
sdk=${ANDROID_HOME:-$HOME/Library/Android/sdk}
newest() { ls -d "$1"/* | sort -V | tail -1; }
tools=$(newest "$sdk/build-tools") ndk=$(newest "$sdk/ndk") jar=$sdk/platforms/android-36/android.jar
min=29 target=36
version=$(sed -n 's/^version = "\(.*\)"/\1/p' android/native/Cargo.toml | head -1)
code=$(echo "$version" | awk -F. '{ print $1 * 10000 + $2 * 100 + $3 }')
source scripts/release-common.sh
out=build/android
bin=$(echo "$ndk"/toolchains/llvm/prebuilt/*/bin)
abis="arm64-v8a:aarch64-linux-android armeabi-v7a:armv7-linux-androideabi x86_64:x86_64-linux-android" profile=release folder=release
if [ "${1:-}" = quick ]; then abis="arm64-v8a:aarch64-linux-android" profile=dev folder=debug; fi

rm -rf "$out/app" "$out/classes" "$out/dex" "$out/gen"
mkdir -p "$out/app/lib" "$out/classes" "$out/dex" "$out/gen"
build_page "$out/app/assets/web"
cp LICENSE apple/App/Resources/Licenses.txt "$out/app/assets/"

RUSTC=$(cd core && rustup which rustc) CARGO=$(cd core && rustup which cargo)
export RUSTC RUSTFLAGS="--remap-path-prefix=$HOME=/home -C link-arg=-Wl,-z,max-page-size=16384" ANDROID_NDK_ROOT=$ndk
for a in $abis; do
  abi=${a%%:*} triple=${a##*:}
  clang=$bin/${triple/armv7-/armv7a-}$min-clang name=${triple//-/_}
  export "CFLAGS_$name=-ffile-prefix-map=$HOME=/home" "CC_$name=$clang" "CXX_$name=$clang++" "AR_$name=$bin/llvm-ar" "CARGO_TARGET_$(echo "$name" | tr a-z A-Z)_LINKER=$clang"
  "$CARGO" build --locked --profile "$profile" --lib --target "$triple" --manifest-path android/native/Cargo.toml
  mkdir -p "$out/app/lib/$abi"
  "$bin/llvm-strip" -o "$out/app/lib/$abi/libkodescape.so" "android/native/target/$triple/$folder/libkodescape.so"
done

"$tools/aapt2" compile --dir android/res -o "$out/res.zip"
"$tools/aapt2" link -I "$jar" --manifest android/AndroidManifest.xml --min-sdk-version $min --target-sdk-version $target \
  --version-code "$code" --version-name "$version" --java "$out/gen" -o "$out/half.apk" "$out/res.zip"
javac -nowarn -Xlint:-options --release 11 -classpath "$jar" -d "$out/classes" $(find android/src "$out/gen" -name '*.java')
jar cf "$out/classes.jar" -C "$out/classes" .
"$tools/d8" --release --min-api $min --lib "$jar" --output "$out/dex" "$out/classes.jar"
nothing_private "$out/app"
root=$PWD
(cd "$out/dex" && zip -q "$root/$out/half.apk" classes.dex)
# The libraries stay uncompressed, because Android maps them right out of the file.
(cd "$out/app" && zip -qr "$root/$out/half.apk" assets && zip -qr0 "$root/$out/half.apk" lib)
"$tools/zipalign" -f -P 16 4 "$out/half.apk" "$out/aligned.apk"

if [ -z "${ANDROID_KEYSTORE:-}" ]; then
  ANDROID_KEYSTORE=$out/test.keystore ANDROID_KEYSTORE_PASSWORD=android
  [ -f "$ANDROID_KEYSTORE" ] || keytool -genkeypair -keystore "$ANDROID_KEYSTORE" -storepass android -alias test -keyalg RSA -keysize 3072 -validity 10000 -dname "CN=Kodescape Shell test" 2>/dev/null
  echo "signed with the test key in $out; see the top of this script before you publish it"
fi
export ANDROID_KEYSTORE_PASSWORD
apk=build/release/Kodescape-Shell-$version.apk
[ "$profile" = release ] || apk=$out/quick.apk
"$tools/apksigner" sign --ks "$ANDROID_KEYSTORE" --ks-pass env:ANDROID_KEYSTORE_PASSWORD --out "$apk" "$out/aligned.apk"
rm -f "$apk.idsig" "$out/half.apk" "$out/aligned.apk"
"$tools/apksigner" verify --min-sdk-version $min "$apk"
ls -lh "$apk"
[ "$profile" != release ] || sums
