# Stage 1: Build React/Vite frontend
FROM node:22-alpine AS frontend-builder
WORKDIR /web
COPY frontend/package.json ./
RUN npm install
COPY frontend/ ./
RUN npm run build

# Stage 2: Build Rust Axum backend
FROM rust:1-bookworm AS backend-builder
WORKDIR /app
COPY backend/Cargo.toml backend/Cargo.lock* ./
RUN mkdir src && echo "fn main() {}" > src/main.rs && cargo build --release && rm -rf src
COPY backend/src ./src
RUN touch src/main.rs && cargo build --release

# Stage 3: Minimal runtime image
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libssl3 tzdata 7zip \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=backend-builder /app/target/release/romvault /app/romvault
COPY --from=frontend-builder /web/dist /app/static

RUN mkdir -p /data /roms && chmod 777 /data /roms

ENV PORT=4567
ENV DATA_DIR=/data
ENV ROMS_DIR=/roms
ENV STATIC_DIR=/app/static
ENV RUST_LOG=romvault=info,tower_http=info

EXPOSE 4567

CMD ["/app/romvault"]
