# The hub as one file that runs on every Linux: nothing in it depends on the C library of the server.
# Used by scripts/build-hub.sh. The same version as in rust-toolchain.toml.
FROM rust:1.97.0-alpine AS build
ARG TARGETARCH
# SQLCipher links the shared library if there is one, whatever OPENSSL_STATIC says.
RUN apk add --no-cache build-base perl cmake clang linux-headers pkgconf openssl-dev openssl-libs-static \
  && rm /usr/lib/libcrypto.so /usr/lib/libssl.so
WORKDIR /src
COPY . .
ENV OPENSSL_STATIC=1 OPENSSL_LIB_DIR=/usr/lib OPENSSL_INCLUDE_DIR=/usr/include CARGO_TARGET_DIR=/target
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/target,id=hub-$TARGETARCH \
  t="$(uname -m)-unknown-linux-musl" && RUSTFLAGS="-C target-feature=+crt-static -C link-args=-Wl,-Bstatic,-lcrypto,-lc,-lgcc" cargo build --locked --release -p hub --target "$t" \
  && strip -o /hub "/target/$t/release/hub"
RUN if readelf -lW /hub | grep -q INTERP; then echo 'the hub needs libraries of the system'; exit 1; fi; gzip -9n /hub

FROM scratch
COPY --from=build /hub.gz /
