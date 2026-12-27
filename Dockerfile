# Dream Agent 1.0.0 — container image.
#
# Multi-stage build: compile the `dream` binary in a Rust image,
# then ship only the binary (plus the tools the agent needs at
# runtime) in a slim Debian image.
#
#   docker build -t dream-agent:1.0.0 .
#   docker run --rm -p 8080:8080 dream-agent:1.0.0
#   # then open http://localhost:8080
#
# Notes, stated honestly:
# - The build downloads crates from crates.io, so it needs network
#   at build time. It was NOT built in the Phase 8 VM (no Docker
#   there); build it on a machine with Docker and report the result.
# - The image has never been pushed to any registry; there is no
#   official published image.
# - `dream serve` inside the container binds 0.0.0.0:8080 and is
#   REFUSED without DREAM_API_TOKEN (non-loopback bind fails
#   closed); set DREAM_API_TOKEN before running, or pass
#   --i-understand-the-risk to expose it unauthenticated.
# - Bubblewrap is installed so the sandbox backend works inside
#   the container when it is run privileged enough for user
#   namespaces; otherwise the restricted-process fallback applies
#   and `dream doctor` says so.

FROM rust:1.100-bookworm AS builder
WORKDIR /build
COPY Cargo.toml Cargo.lock rustfmt.toml ./
COPY apps core memory providers tools agents runtimes protocols skills workflows plugins benchmarks docs ./
RUN cargo build --release -p dream-cli

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates git curl bubblewrap \
    && rm -rf /var/lib/apt/lists/*
COPY --from=builder /build/target/release/dream /usr/local/bin/dream
# Non-root runtime user; owns only its workspace + data dir.
RUN useradd --create-home --uid 10001 dream \
    && mkdir -p /workspace /home/dream/.local/share/dream-agent \
    && chown -R dream:dream /workspace /home/dream
# The workspace the agent works in. Its data directory is
# ~/.local/share/dream-agent inside the container (override with
# --data-dir); there is no DREAM_DATA_DIR variable.
WORKDIR /workspace
USER dream
EXPOSE 8080
# Requires DREAM_API_TOKEN (see header note).
HEALTHCHECK --interval=30s --timeout=3s CMD curl -fs http://127.0.0.1:8080/health || exit 1
CMD ["dream", "serve", "--addr", "0.0.0.0:8080"]
