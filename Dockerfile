FROM rust:1.85-bookworm AS builder

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY bindings ./bindings
COPY apps ./apps

RUN cargo build --release -p sharely-server

FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl libssl3 \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /src/target/release/sharely-server /usr/local/bin/sharely-server

EXPOSE 8080
ENTRYPOINT ["sharely-server"]
