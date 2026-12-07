# syntax=docker/dockerfile:1.7

# Keep in sync with rust-toolchain.toml
ARG RUST_VERSION=1.99.0

# --- frontend: build the Vue SPA ---
FROM node:22-trixie AS frontend

WORKDIR /build

# Prime the dependency cache before the source copy.
COPY frontend/package.json frontend/pnpm-lock.yaml frontend/pnpm-workspace.yaml ./
RUN corepack enable && pnpm install --frozen-lockfile

COPY frontend ./
RUN pnpm run build


# --- builder: release binary ---
FROM rust:${RUST_VERSION}-trixie AS builder

WORKDIR /build

# Prime the dependency cache with an empty main.rs so cargo fetches/builds
# crates without re-running on every source change.
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
RUN <<'EOF2'
set -eu
mkdir -p src
echo 'fn main() {}' > src/main.rs
cargo build --release --locked --bin frammy
rm -rf src target/release/frammy target/release/deps/frammy-*
EOF2

COPY src ./src
# migrations are embedded into the binary at compile time (include_str!)
COPY migrations ./migrations

ARG CARGO_BUILD_EXTRA=""
RUN cargo build --release --locked --bin frammy ${CARGO_BUILD_EXTRA} \
  && strip target/release/frammy


# --- runtime: CA certs for HTTPS (TLS is statically linked) ---
FROM debian:trixie-slim

RUN apt-get update \
  && apt-get install -y --no-install-recommends ca-certificates \
  && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY --from=builder /build/target/release/frammy /usr/local/bin/frammy
COPY --from=frontend /build/dist ./assets

# Relative paths on purpose: safe_path() normalizes absolute inputs against
# the working directory, so everything lives under /app.
ENV HOST=0.0.0.0 \
    PORT=8080 \
    DATA_DIR=./data \
    ASSETS_DIR=./assets
VOLUME /app/data
EXPOSE 8080

ENTRYPOINT ["/usr/local/bin/frammy"]
