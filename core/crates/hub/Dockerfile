# The hub with the web page. Build from the top folder: docker build -f core/crates/hub/Dockerfile -t hub .
# The same version as in rust-toolchain.toml.
FROM rust:1.97.0-slim-trixie AS core
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config make perl gcc g++ clang cmake nodejs npm
WORKDIR /src
COPY . .
RUN cd web && npm ci && npm run core && cd ../core && cargo build --release -p hub

FROM node:24-slim AS web
COPY --from=core /src /src
RUN cd /src/web && npm run build

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates iputils-ping && rm -rf /var/lib/apt/lists/* \
  && useradd --system --home /data hub && mkdir /data && chown hub /data
COPY --from=core /src/core/target/release/hub /usr/local/bin/hub
COPY --from=web /src/web/dist /web
USER hub
VOLUME /data
ENV HUB_DATA=/data HUB_WEB=/web HUB_LISTEN=0.0.0.0:8484
EXPOSE 8484
CMD ["hub"]
