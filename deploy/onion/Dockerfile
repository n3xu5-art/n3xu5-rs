# Tor for n3xu5's onion address (docs/RUNBOOK-onion.md). Debian 12, like everything else on the box.
FROM docker.io/library/debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends tor \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --uid 10002 --home-dir /var/lib/onion --no-create-home onion
USER onion
ENTRYPOINT ["tor", "-f", "/etc/onion/torrc"]
