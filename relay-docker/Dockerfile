# Self-hosted stateless samp.my relay for open.mp / SA-MP 0.3.7 server owners
# 100% open-source & auditable: forwards encrypted RakNet UDP bytes between
# the player's browser (samp_proto.wasm) and your fixed game server target.
#
# Build:
#   docker build -t samp-my-relay .

FROM rust:1.85-bookworm AS builder
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config libssl-dev && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY Cargo.toml ./
COPY src ./src
RUN cargo build --release

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libssl3 && rm -rf /var/lib/apt/lists/* \
 && useradd -r -u 10001 -s /usr/sbin/nologin samprelay
COPY --from=builder /src/target/release/samp-my-relay /usr/local/bin/samp-my-relay
USER samprelay

ENV SAMP_LISTEN=127.0.0.1:8789
ENV SAMP_FIXED_TARGET=127.0.0.1:7777
ENV SAMP_ALLOWED_ORIGINS=https://samp.my
ENV SAMP_RTC_LISTEN=0.0.0.0:8791
# Set SAMP_RTC_PUBLIC=<YOUR_SERVER_PUBLIC_IPV4>:8791 to enable WebRTC UDP DataChannel
ENV SAMP_RTC_PUBLIC=
ENV SAMP_MAX_CLIENTS=5000
ENV SAMP_MAX_PER_IP=8

EXPOSE 8789/tcp 8791/udp

ENTRYPOINT ["/usr/local/bin/samp-my-relay"]
