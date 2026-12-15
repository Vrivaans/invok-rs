# syntax=docker/dockerfile:1

FROM rust:1.93-slim-bookworm AS builder
WORKDIR /build

COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY assets ./assets
COPY schema.sql ./schema.sql

RUN cargo build --release

FROM gcr.io/distroless/cc-debian12:nonroot
WORKDIR /app

COPY --from=builder /build/target/release/invok-rs /app/invok-rs
COPY static/browser /app/static/browser

ENV INVOK_HOST=0.0.0.0 \
    INVOK_PORT=8080 \
    INVOK_STATIC_DIR=/app/static/browser \
    INVOK_LOG_FORMAT=json

EXPOSE 8080

ENTRYPOINT ["/app/invok-rs"]
