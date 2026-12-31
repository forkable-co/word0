# syntax=docker/dockerfile:1
# word0 — self-contained server image.
# Multi-stage: build the SPA (React + the word0-wasm engine compiled to wasm),
# then compile the server, then ship a slim runtime with the binary + the built
# SPA. The server serves the SPA from WEB_DIST at runtime (it is not embedded).

# --- Stage 1: build the web SPA (needs the Rust+wasm toolchain for build:wasm) ---
FROM rust:1-bookworm AS web
WORKDIR /src
ENV PNPM_HOME=/pnpm PATH=/pnpm:$PATH
RUN rustup target add wasm32-unknown-unknown \
 && cargo install wasm-bindgen-cli --version 0.2.127 --locked \
 && apt-get update \
 && apt-get install -y --no-install-recommends curl brotli git \
 && curl -fsSL https://deb.nodesource.com/setup_22.x | bash - \
 && apt-get install -y --no-install-recommends nodejs \
 && rm -rf /var/lib/apt/lists/* \
 && corepack enable && corepack prepare pnpm@10 --activate
# Copy the whole context: word0-wasm is its own workspace but path-deps word0-fonts,
# which inherits edition/version from the root workspace manifest — so the root
# Cargo.toml + its members must be present for `build:wasm` to resolve. .dockerignore
# keeps target/, node_modules/ and dist/ out of the context.
COPY . .
WORKDIR /src/web
# Embed the shared 0-i18n catalogs at the pinned rev (.0-i18n-ref). Without a
# 0-i18n checkout the SPA builds English-only; I18N_STRICT makes that a hard
# error so a release image can never silently ship without translations.
RUN git clone --quiet https://github.com/forkable-co/0-i18n /0-i18n \
 && git -C /0-i18n checkout --quiet "$(cat .0-i18n-ref)"
ENV ZERO_I18N_DIR=/0-i18n I18N_STRICT=1
RUN pnpm install --frozen-lockfile && pnpm build

# --- Stage 2: build the server ---------------------------------------------------
FROM rust:1-bookworm AS build
WORKDIR /src
RUN apt-get update \
 && apt-get install -y --no-install-recommends build-essential pkg-config \
 && rm -rf /var/lib/apt/lists/*
COPY . .
RUN cargo build --release -p word0-server

# --- Stage 3: runtime ------------------------------------------------------------
FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 word0
COPY --from=build /src/target/release/word0-server /usr/local/bin/word0-server
COPY --from=web   /src/web/dist /app/web/dist
USER word0
EXPOSE 8099
# DATABASE_URL has no default (a secret; naming.md §8) — provide it at runtime,
# pointed at the NOSUPERUSER app role so RLS is enforced.
ENV BIND_ADDR=0.0.0.0:8099 \
    WEB_DIST=/app/web/dist \
    MAX_CONNECTIONS=10
ENTRYPOINT ["word0-server"]
