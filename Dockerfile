# Stage 1: Build React/Vite frontend
FROM node:22-alpine AS frontend-builder
WORKDIR /web
COPY frontend/package.json ./
RUN npm install
COPY frontend/ ./
RUN npm run build

# Stage 2: Build Rust Axum backend
FROM rust:1-trixie AS backend-builder
WORKDIR /app
COPY backend/Cargo.toml backend/Cargo.lock* ./
RUN mkdir src && echo "fn main() {}" > src/main.rs && cargo build --release && rm -rf src
COPY backend/src ./src
RUN touch src/main.rs && cargo build --release

# Stage 3: Minimal runtime image
FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates libssl3t64 tzdata 7zip mame-tools dolphin-emu \
    && if [ -x /usr/games/dolphin-tool ]; then ln -sf /usr/games/dolphin-tool /usr/local/bin/dolphin-tool; fi \
    && rm -rf /var/lib/apt/lists/*

ARG ROMVAULT_VERSION=0.1.0
ARG ROMVAULT_GIT_SHA=local
ARG ROMVAULT_BUILD_TIME=unknown

WORKDIR /app
COPY --from=backend-builder /app/target/release/romvault /app/romvault
COPY --from=frontend-builder /web/dist /app/static

RUN mkdir -p /data /roms && chmod 777 /data /roms

ENV PORT=4567
ENV DATA_DIR=/data
ENV ROMS_DIR=/roms
ENV STATIC_DIR=/app/static
ENV RUST_LOG=romvault=info,tower_http=info
ENV ROMVAULT_VERSION=${ROMVAULT_VERSION}
ENV ROMVAULT_GIT_SHA=${ROMVAULT_GIT_SHA}
ENV ROMVAULT_BUILD_TIME=${ROMVAULT_BUILD_TIME}

EXPOSE 4567

CMD ["/app/romvault"]
