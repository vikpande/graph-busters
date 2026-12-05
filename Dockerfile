FROM rust:1.90-bookworm AS builder

WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY static ./static
COPY sample-data ./sample-data
RUN cargo build --locked --release --bin graphbusters

FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/graphbusters /usr/local/bin/graphbusters

EXPOSE 3000
CMD ["graphbusters", "web"]
