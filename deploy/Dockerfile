# The n3xu5d runtime image for the private test deployment (docs/TEST-DEPLOY.md).
# Debian 12, to match the VPS. `just image` builds the binaries in a rust:bookworm container
# first, into target/bookworm/release/, then this image around them.
FROM docker.io/library/debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates libssl3 \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home-dir /app --no-create-home n3xu5d
COPY target/bookworm/release/n3xu5d target/bookworm/release/n3x /usr/local/bin/
COPY static /app/static
WORKDIR /app
USER n3xu5d
EXPOSE 8080
# /app/config.toml, /data (database and objects) and /keys (read-only) are mounted at run time.
ENTRYPOINT ["n3xu5d", "--config", "/app/config.toml"]
