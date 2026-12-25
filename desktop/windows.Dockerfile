# The Windows app and its installer, made without Windows. Used by scripts/release-windows.sh.
# The same version as in core/rust-toolchain.toml.
FROM rust:1.97.0-slim-trixie AS build
RUN apt-get update -q && apt-get install -yq --no-install-recommends gcc-mingw-w64-x86-64-posix g++-mingw-w64-x86-64-posix cmake make nsis >/dev/null \
  && rustup target add x86_64-pc-windows-gnu
WORKDIR /src
COPY core core
COPY desktop desktop
ENV CARGO_TARGET_DIR=/target AWS_LC_SYS_PREBUILT_NASM=1 CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc-posix \
  CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc-posix CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++-posix
# The compiler's own library goes into the program, so that nobody has to have it.
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/target,id=kodescape-windows \
  RUSTFLAGS="-C link-args=-static-libgcc -C link-args=-static-libstdc++" cargo build --locked --release --target x86_64-pc-windows-gnu --manifest-path desktop/Cargo.toml \
  && mkdir -p /app && cp /target/x86_64-pc-windows-gnu/release/kodescape-shell.exe "/app/Kodescape Shell.exe" \
  && cp /usr/local/cargo/registry/src/*/webview2-com-sys-*/x64/WebView2Loader.dll /app/
RUN x86_64-w64-mingw32-objdump -p "/app/Kodescape Shell.exe" | sed -n 's/.*DLL Name: //p' | sort -u | tee /app/needs.txt
COPY build/windows/web /app/web
COPY apple/App/Resources/Licenses.txt LICENSE /app/
ARG VERSION
RUN rm /app/needs.txt && mkdir /out && makensis -V2 -DVERSION=$VERSION -DAPP=/app -DOUT=/out/Kodescape-Shell-$VERSION-Setup.exe desktop/installer.nsi

FROM scratch AS out
COPY --from=build /out /
COPY --from=build /app /app
