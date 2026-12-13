# Stage 1: Build
FROM rust:1-slim-bookworm AS builder
WORKDIR /app

COPY Cargo.toml Cargo.lock* ./
COPY src ./src
COPY tests ./tests

RUN cargo build --release

# Stage 2: Minimal Runtime
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    git \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/new-personal-mcp /usr/local/bin/new-personal-mcp

EXPOSE 8080
ENTRYPOINT ["new-personal-mcp"]
CMD ["serve", "--stdio"]
