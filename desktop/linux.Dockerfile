# The Linux app as .deb, .rpm and .tar.gz. Used by scripts/release-linux.sh.
# An older Debian, so that it also runs on systems that are not the newest: Ubuntu 24.04, Debian 12, Fedora 40 and later.
FROM rust:1.97.0-slim-bookworm AS build
RUN apt-get update -q && apt-get install -yq --no-install-recommends g++ cmake make pkg-config libudev-dev libwebkit2gtk-4.1-dev rpm >/dev/null
WORKDIR /src
COPY core core
COPY desktop desktop
ENV CARGO_TARGET_DIR=/target
ARG TARGETARCH
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/target,id=kodescape-linux-$TARGETARCH \
  cargo build --locked --release --manifest-path desktop/Cargo.toml && cp /target/release/kodescape-shell /kodescape-shell
COPY build/linux/web build/linux/web
COPY apple/App/Resources/Licenses.txt LICENSE ./
ARG VERSION
RUN bash desktop/linux/package.sh "$VERSION" /kodescape-shell /out

FROM scratch AS out
COPY --from=build /out /
