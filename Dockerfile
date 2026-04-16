# syntax=docker/dockerfile:1.6

# ---------- Builder ----------
FROM rust:1.90-alpine AS builder

RUN apk add --no-cache musl-dev

WORKDIR /build

# Cache deps: manifests first.
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src tests && \
    echo 'fn main(){}' > src/main.rs && \
    echo '' > src/lib.rs && \
    cargo build --release && \
    rm -rf src tests

COPY src ./src
COPY tests ./tests

RUN touch src/main.rs src/lib.rs && \
    cargo build --release && \
    cargo test --release

# ---------- Runtime ----------
FROM alpine:3.20

RUN adduser -D -u 1000 logrotate

USER logrotate
WORKDIR /home/logrotate

COPY --from=builder /build/target/release/log-rotate /usr/local/bin/log-rotate

ENTRYPOINT ["/usr/local/bin/log-rotate"]
