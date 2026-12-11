# Againpage engine, headless. One small image: the server binary and CA certs.
#   docker build -t againpage-engine engine-rs
#   docker run -v /path/to/notes:/vault:ro -v againpage-data:/data -p 127.0.0.1:8000:8000 againpage-engine
FROM rust:1.96-slim AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY examples ./examples
RUN cargo build --release --bin againpage-server && strip target/release/againpage-server

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates tzdata && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/againpage-server /usr/local/bin/againpage-server
ENV AGAINPAGE_DATA=/data AGAINPAGE_BIND=0.0.0.0:8000
VOLUME /data
EXPOSE 8000
HEALTHCHECK --interval=30s --timeout=5s CMD ["againpage-server", "health"]
CMD ["againpage-server"]
