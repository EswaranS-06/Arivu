# Stage 1: Build
FROM rust:1.92-bookworm AS builder

WORKDIR /build

COPY Cargo.toml Cargo.lock ./
COPY src ./src

RUN cargo build --release --locked

# Stage 2: Runtime
FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    curl \
    && rm -rf /var/lib/apt/lists/*

RUN groupadd -r arivu && useradd -r -g arivu -d /app -s /sbin/nologin arivu

WORKDIR /app

RUN mkdir -p /app/data/models && chown -R arivu:arivu /app

COPY --from=builder /build/target/release/second-brain /usr/local/bin/second-brain

USER arivu

ENV BIND_ADDR=0.0.0.0:8000 \
    DATA_DIR=/app/data \
    MODEL_CACHE_DIR=/app/data/models

EXPOSE 8000

HEALTHCHECK --interval=30s --timeout=5s --start-period=15s --retries=3 \
    CMD curl -s -o /dev/null http://127.0.0.1:8000/mcp || exit 1

ENTRYPOINT ["second-brain"]
