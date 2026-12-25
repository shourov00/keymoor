#!/bin/bash
# Builds the Rust core for the app and writes its Swift interface.
#
#   scripts/build-core.sh            all Apple platforms, optimised (needs Xcode)
#   scripts/build-core.sh mac        this Mac only: quicker while developing
#   scripts/build-core.sh linux      for running the Swift tests on Linux
set -euo pipefail
cd "$(dirname "$0")/.."
what="${1:-all}"
kit=apple/Packages/CoreKit
export MACOSX_DEPLOYMENT_TARGET=14.0 IPHONEOS_DEPLOYMENT_TARGET=17.0
# Without it the app would show the name of whoever built it in every path of an error message.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/home"

bindings() {
  local out="$PWD/$kit/Generated" library="$PWD/$1"
  rm -rf "$out" && mkdir -p "$out/swift" "$out/include"
  (
    cd core
    cargo build -q -p core-ffi --features generate --bin swift-bindings
    target/debug/swift-bindings --swift-sources "$library" "$out/swift"
    target/debug/swift-bindings --headers --modulemap "$library" "$out/include" --module-name CoreFFI --modulemap-filename module.modulemap
  )
  # One C module for all crates instead of one each.
  for f in "$out"/swift/*.swift; do
    sed -E 's/^( *#if canImport\()[a-z_]+FFI\)/\1CoreFFI)/; s/^( *import )[a-z_]+FFI$/\1CoreFFI/' "$f" >"$f.new" && mv "$f.new" "$f"
  done
  python3 scripts/patch-bindings.py "$out/swift/core_ffi.swift"
}

if [ "$what" = linux ]; then
  (cd core && cargo rustc -p core-ffi --lib --crate-type lib,staticlib,cdylib)
  bindings core/target/debug/libcore_ffi.a
  exit
fi

case "$what" in
  mac) targets=("$(uname -m | sed s/arm64/aarch64/)-apple-darwin") ;;
  all) targets=(aarch64-apple-darwin x86_64-apple-darwin aarch64-apple-ios aarch64-apple-ios-sim) ;;
  *) echo "usage: $0 [all|mac|linux]" >&2; exit 2 ;;
esac
if command -v rustup >/dev/null; then
  (cd core && rustup target add "${targets[@]}")
  # Homebrew's own Rust may come first in PATH and only builds for this Mac.
  RUSTC="$(cd core && rustup which rustc)"
  export RUSTC
fi
(cd core && cargo build --release -p core-ffi --lib $(printf -- '--target %s ' "${targets[@]}"))

lib() { echo "core/target/$1/release/libcore_ffi.a"; }
bindings "$(lib "${targets[0]}")"
include="$kit/Generated/include"
args=()
if [ "$what" = mac ]; then
  args+=(-library "$(lib "${targets[0]}")" -headers "$include")
else
  mkdir -p core/target/universal
  lipo -create "$(lib aarch64-apple-darwin)" "$(lib x86_64-apple-darwin)" -output core/target/universal/libcore_ffi.a
  args+=(-library core/target/universal/libcore_ffi.a -headers "$include")
  args+=(-library "$(lib aarch64-apple-ios)" -headers "$include")
  args+=(-library "$(lib aarch64-apple-ios-sim)" -headers "$include")
fi
rm -rf "$kit/CoreFFI.xcframework"
xcodebuild -create-xcframework "${args[@]}" -output "$kit/CoreFFI.xcframework"
