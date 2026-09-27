FROM rust:1.88-bookworm AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock* ./
COPY src ./src
# sqlx::migrate! resolves this directory while compiling, not only at runtime.
COPY migrations ./migrations
RUN cargo build --release

FROM debian:bookworm-slim
RUN useradd --system --uid 10001 --create-home app
COPY --from=build /app/target/release/global-data-service /usr/local/bin/global-data-service
USER app
ENV RUST_LOG=global_data_service=info
EXPOSE 8080
CMD ["/usr/local/bin/global-data-service"]
