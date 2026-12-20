# Build context: the repository root (see Dockerfile.dockerignore).
FROM rust:1.95.0-trixie AS build

RUN apt-get update \
    && apt-get install -y --no-install-recommends libheif-dev libpq-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src
# rust-toolchain.toml decides the version; this image only has to match it.
COPY rust-toolchain.toml /tmp/rust-toolchain.toml
RUN grep -qF "channel = \"$(rustc --version | cut -d' ' -f2)\"" /tmp/rust-toolchain.toml

# The dependencies alone, with empty sources, so that a change to the code reuses this layer.
COPY apps/firstout/backend/Cargo.toml apps/firstout/backend/Cargo.lock ./
COPY apps/firstout/backend/schema/Cargo.toml ./schema/
RUN mkdir -p src/bin schema/src \
    && touch src/lib.rs schema/src/lib.rs \
    && for bin in src/main.rs src/bin/release.rs src/bin/operator.rs; do echo 'fn main() {}' > "$bin"; done \
    && cargo build --release --locked --bins

COPY apps/firstout/backend/build.rs ./
COPY apps/firstout/backend/db ./db
COPY apps/firstout/backend/schema/src ./schema/src
COPY apps/firstout/backend/src ./src
COPY apps/firstout/backend/data/playground_data/ ./data/playground_data/
# Cargo compares times, and a copied file keeps its old one.
RUN find build.rs src schema/src -name '*.rs' -exec touch {} + \
    && cargo build --release --locked --bin firstout-backend --bin release --bin operator


FROM debian:trixie-slim

# libpq for the database; libheif with its HEIC (libde265) and AVIF (dav1d) decoders for photos.
RUN apt-get update \
    && apt-get install -y --no-install-recommends libheif-plugin-dav1d libheif-plugin-libde265 libheif1 libpq5 \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 1000 app \
    && useradd --uid 1000 --gid 1000 --no-create-home --shell /usr/sbin/nologin app

ARG SOURCE_COMMIT
ENV SOURCE_COMMIT=$SOURCE_COMMIT
LABEL org.opencontainers.image.source="https://github.com/F0rge/f0rge" \
      org.opencontainers.image.revision=$SOURCE_COMMIT \
      org.opencontainers.image.title="Firstout API"

WORKDIR /app
COPY --from=build /src/target/release/firstout-backend /src/target/release/release /src/target/release/operator ./
COPY apps/firstout/backend/data/playground_photos ./data/playground_photos
# Where STORAGE_DIR points without a bucket. The rest of /app stays root's.
RUN install -d -o app -g app storage

USER app
EXPOSE 8000
# Always port 8000: Railway sets a PORT of its own, and the service's domain points at 8000.
CMD ["/usr/bin/env", "PORT=8000", "/app/firstout-backend"]
