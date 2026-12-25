# Build from the `core` folder: docker build -f crates/server/Dockerfile -t account-server .
# The same version as in rust-toolchain.toml.
FROM rust:1.97.0-slim-trixie AS build
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config make perl gcc g++ cmake
WORKDIR /src
COPY . .
RUN cargo build --release -p server

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
  && useradd --system --home /data server && mkdir /data && chown server /data
COPY --from=build /src/target/release/server /usr/local/bin/server
USER server
VOLUME /data
ENV DATABASE=/data/server.db LISTEN=0.0.0.0:8080
EXPOSE 8080
CMD ["server"]
