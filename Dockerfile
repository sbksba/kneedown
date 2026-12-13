# Self-contained image: web-app (WASM front + API) and the ingest CLI.
#   docker build -t motogp-stints .      (or: podman build -t motogp-stints .)
#   docker run -p 8000:8000 -v motogp-data:/data -e IMPORT_TOKEN=change-me-to-a-long-secret motogp-stints
# Works the same with Podman, rootless included. See docs/DEPLOY.md.
# Base images are fully qualified (docker.io/...) so Podman needs no short-name lookup.

# ── build ──────────────────────────────────────────────────────────────────
FROM docker.io/library/rust:1-slim AS build
RUN rustup target add wasm32-unknown-unknown
RUN cargo install --locked trunk
WORKDIR /src
# wasm-bindgen-cli must match the wasm-bindgen version in Cargo.lock.
COPY Cargo.lock .
RUN WB=$(grep -A1 '^name = "wasm-bindgen"$' Cargo.lock | sed -n 's/^version = "\(.*\)"/\1/p') \
 && cargo install --locked wasm-bindgen-cli --version "$WB"
COPY . .
RUN cargo build --release --locked -p motogp-api -p motogp-ingest
RUN cd front && trunk build --release --locked

# ── runtime ────────────────────────────────────────────────────────────────
FROM docker.io/library/debian:stable-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates poppler-utils \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home /app motogp \
 && mkdir -p /data && chown motogp /data
WORKDIR /app
COPY --from=build /src/target/release/motogp-api /src/target/release/motogp-ingest /usr/local/bin/
COPY --from=build /src/front/dist /app/static
COPY circuits /app/circuits
COPY examples /app/examples
COPY --chmod=755 docker/entrypoint.sh /usr/local/bin/entrypoint.sh
ENV MOTOGP_DB=/data/motogp.db \
    STATIC_DIR=/app/static \
    CIRCUITS_DIR=/app/circuits \
    PORT=8000 \
    LIVE_SOURCE=pulselive \
    SEED_DEMO=false \
    SEED_TRIBUTE=false
USER motogp
VOLUME /data
EXPOSE 8000
ENTRYPOINT ["entrypoint.sh"]
CMD ["motogp-api"]
