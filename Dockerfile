# syntax=docker/dockerfile:1

FROM rust:1-bookworm AS builder
WORKDIR /app

RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake pkg-config libssl-dev \
    && rm -rf /var/lib/apt/lists/*

COPY . .

ENV CARGO_BUILD_JOBS=1
RUN cargo build --release -p forexpro-server

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libssl3 \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/forexpro-server /usr/local/bin/forexpro-server

ENV SERVER_HOST=0.0.0.0
ENV SERVER_PORT=10000
ENV STORAGE_MODE=memory
ENV TRADING_ENV=DEMO

EXPOSE 10000
CMD ["forexpro-server"]
