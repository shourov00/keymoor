#!/bin/sh
# Needs rustup, and on a Mac `brew install llvm`. Pass `quick` for a faster build while working on the core.
set -eu
cd "$(dirname "$0")/../../core"
out=../web/src/core/pkg
version=$(grep -A1 'name = "wasm-bindgen"$' Cargo.lock | tail -1 | cut -d'"' -f2)
tools=${WEB_TOOLS:-target/web-tools}
# Homebrew's own Rust may come first in PATH and has no WebAssembly target.
RUSTC=$(rustup which rustc)
export RUSTC
# Apple's clang and ar cannot handle WebAssembly, which SQLite is compiled to.
if [ "$(uname)" = Darwin ]; then
    llvm=$(brew --prefix llvm)/bin
    export CC_wasm32_unknown_unknown="$llvm/clang" AR_wasm32_unknown_unknown="$llvm/llvm-ar"
fi
rustup target list --installed | grep -q wasm32-unknown-unknown || rustup target add wasm32-unknown-unknown
if [ "$("$tools/bin/wasm-bindgen" --version 2>/dev/null)" != "wasm-bindgen $version" ]; then
    cargo install wasm-bindgen-cli --version "$version" --locked --root "$tools" --target-dir "$tools/build"
fi
target=${WEB_TARGET:-target}
# Keeps the name of your folder out of the file. This replaces the flags in core/.cargo/config.toml, so they are repeated.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/home --cfg getrandom_backend=\"wasm_js\""
if [ "${1:-}" = quick ]; then profile=dev folder=debug; else profile=web folder=web; fi
cargo build -p core-web --target wasm32-unknown-unknown --profile $profile --target-dir "$target"
"$tools/bin/wasm-bindgen" --target web --out-dir "$out" "$target/wasm32-unknown-unknown/$folder/core_web.wasm"
[ "$profile" = dev ] || node ../web/scripts/shrink.mjs "$out/core_web_bg.wasm"
