# The hub as one file that runs on every Linux: nothing in it depends on the C library of the server.
# Used by scripts/build-hub.sh. The same version as in rust-toolchain.toml.
FROM rust:1.97.0-alpine AS build
ARG TARGETARCH
RUN apk add --no-cache build-base perl cmake clang linux-headers
WORKDIR /src
COPY . .
ENV CARGO_TARGET_DIR=/target CARGO_PROFILE_RELEASE_LTO=fat
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/target,id=hub-$TARGETARCH \
  t="$(uname -m)-unknown-linux-musl" && RUSTFLAGS="-C target-feature=+crt-static" cargo build --locked --release -p hub --no-default-features --features plain-sqlite --target "$t" \
  && strip -o /hub "/target/$t/release/hub"
RUN if readelf -lW /hub | grep -q INTERP; then echo 'the hub needs libraries of the system'; exit 1; fi; gzip -9n /hub

FROM scratch
COPY --from=build /hub.gz /
