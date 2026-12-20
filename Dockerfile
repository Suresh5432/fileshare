FROM rust:1.89-bookworm AS builder

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY apps ./apps
COPY scripts/build-web-link.sh ./scripts/build-web-link.sh

RUN rustup target add wasm32-unknown-unknown \
    && cargo build --release -p sharely-server \
    && scripts/build-web-link.sh

FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl libssl3 \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /src/target/release/sharely-server /usr/local/bin/sharely-server
COPY --from=builder /src/apps/web-link/dist /srv/web-link

ENV SHARELY_WEB_LINK_DIR=/srv/web-link

EXPOSE 8080
ENTRYPOINT ["sharely-server"]
