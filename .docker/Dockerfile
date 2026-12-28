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


# --- runtime: CA certs for HTTPS (TLS is statically linked), curl for the
# --- HEALTHCHECK, and chrome-headless-shell + fonts for render_preview ---
FROM debian:trixie-slim

# Chrome for Testing stable, used by the design studio screenshot tool.
ARG CHROME_HEADLESS_SHELL_VERSION=159.0.8154.112
# Fixed nonroot account; container data must be owned by this uid/gid.
ARG FRAMMY_UID=10001
ARG FRAMMY_GID=10001

RUN apt-get update \
  && apt-get install -y --no-install-recommends \
    ca-certificates curl unzip passwd \
    fonts-dejavu-core fonts-liberation \
    libasound2t64 libatk-bridge2.0-0t64 libatk1.0-0t64 libcairo2 libcups2t64 \
    libdbus-1-3 libdrm2 libexpat1 libgbm1 libglib2.0-0t64 libnspr4 libnss3 \
    libpango-1.0-0 libx11-6 libxcb1 libxcomposite1 libxdamage1 libxext6 \
    libxfixes3 libxkbcommon0 libxrandr2 \
  && case "$(uname -m)" in \
       aarch64|arm64) platform=linux-arm64 ;; \
       *) platform=linux64 ;; \
     esac \
  && curl -fsSL "https://storage.googleapis.com/chrome-for-testing-public/${CHROME_HEADLESS_SHELL_VERSION}/${platform}/chrome-headless-shell-${platform}.zip" -o /tmp/chrome-headless-shell.zip \
  && unzip -q /tmp/chrome-headless-shell.zip -d /opt \
  && ln -s "/opt/chrome-headless-shell-${platform}/chrome-headless-shell" /usr/local/bin/chrome-headless-shell \
  && rm /tmp/chrome-headless-shell.zip \
  && groupadd --gid "${FRAMMY_GID}" frammy \
  && useradd --uid "${FRAMMY_UID}" --gid "${FRAMMY_GID}" --create-home \
       --home-dir /home/frammy --shell /usr/sbin/nologin frammy \
  && apt-get remove -y unzip \
  && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY --from=builder /build/target/release/frammy /usr/local/bin/frammy
COPY --from=frontend /build/dist ./assets

RUN mkdir -p /app/data \
  && chown "${FRAMMY_UID}:${FRAMMY_GID}" /app/data \
  && chmod 0700 /app/data \
  && chmod -R a+rX /app/assets

# Absolute paths on purpose: the data and asset roots are explicit operator
# paths under /app, independent of the working directory.
ENV HOST=0.0.0.0 \
    PORT=8080 \
    DATA_DIR=/app/data \
    ASSETS_DIR=/app/assets \
    HOME=/home/frammy
VOLUME /app/data
EXPOSE 8080
# render_preview runs chrome-headless-shell as this nonroot user with Chrome's
# sandbox enabled; the runtime must allow unprivileged user namespaces.
USER ${FRAMMY_UID}:${FRAMMY_GID}

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD curl -fsS "http://127.0.0.1:${PORT:-8080}/healthcheck" || exit 1

ENTRYPOINT ["/usr/local/bin/frammy"]
