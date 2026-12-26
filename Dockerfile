FROM rust:1.89-bookworm AS builder

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY apps ./apps

RUN rustup target add wasm32-unknown-unknown \
    && cargo build --release -p sharely-server \
    && cargo build --release -p sharely-link-wasm --target wasm32-unknown-unknown

# The web pages; the same steps as scripts/build-web-link.sh.
FROM node:22-bookworm-slim AS web

WORKDIR /web
COPY apps/web-link/package.json apps/web-link/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY apps/web-link ./
COPY --from=builder /src/target/wasm32-unknown-unknown/release/sharely_link_wasm.wasm ./public/sharely_link.wasm
RUN npm run build

FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl libssl3 \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /src/target/release/sharely-server /usr/local/bin/sharely-server
COPY --from=web /web/dist /srv/web-link

ENV SHARELY_WEB_LINK_DIR=/srv/web-link

EXPOSE 8080
ENTRYPOINT ["sharely-server"]
