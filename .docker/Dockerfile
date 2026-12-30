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
# /build/empty-data seeds /app/data in the runtime stage with its owner and mode.
RUN cargo build --release --locked --bin frammy ${CARGO_BUILD_EXTRA} \
  && strip target/release/frammy \
  && mkdir -p /build/empty-data


# --- runtime: hardened Debian base, nonroot uid/gid 65532 (the image default) ---
# curl for the HEALTHCHECK. chromium-headless-shell + fonts for render_preview.
# bubblewrap, python3 and nodejs are what the agent's bash tool runs inside the
# sandbox; python3-venv because Debian's pip refuses --user installs (PEP 668).
FROM dhi.io/debian-base:trixie-dev

RUN apt-get update \
  && apt-get install -y --no-install-recommends \
    ca-certificates curl \
    chromium-headless-shell fonts-dejavu-core fonts-liberation \
    bubblewrap python3 python3-pip python3-venv nodejs npm \
  && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY --from=builder --chown=65532:65532 /build/target/release/frammy /usr/local/bin/frammy
COPY --from=frontend --chown=65532:65532 /build/dist /app/assets
# Pre-created so a new named volume inherits the owner and mode.
COPY --from=builder --chown=65532:65532 --chmod=0700 /build/empty-data /app/data

# Absolute paths on purpose: the data and asset roots are explicit operator
# paths under /app, independent of the working directory.
ENV HOST=0.0.0.0 \
    PORT=8080 \
    DATA_DIR=/app/data \
    ASSETS_DIR=/app/assets
VOLUME /app/data
EXPOSE 8080
# render_preview runs chromium-headless-shell as this nonroot user with Chrome's
# sandbox enabled; the runtime must allow unprivileged user namespaces.
USER 65532:65532

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD curl -fsS "http://127.0.0.1:${PORT:-8080}/healthcheck" || exit 1

ENTRYPOINT ["/usr/local/bin/frammy"]
