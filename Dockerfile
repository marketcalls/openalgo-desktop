# The OpenAlgo server image, ghcr.io/marketcalls/openalgo-server
# (docs/server-build.md, W10). Three stages on Debian 13 (trixie), as the
# web's image, with a distroless runtime:
#
#   frontend    the React app and the OpenScript runner bundle (npm ci,
#               npm run build)
#   backend     openalgo-server, the app with no window, the app embedded
#   production  distroless cc: glibc, libgcc_s, libstdc++ (the bundled
#               DuckDB is C++) and CA certificates; no shell, no package
#               manager, no setuid file
#
# Every base image is pinned by digest; Dependabot moves the digests. The
# Rust image's version must equal rust-toolchain.toml's (server.yml checks).
# No build argument, ENV or file carries a secret, and the app reads none
# from the environment: settings live in its database in /data.
#
#   docker build -t openalgo-server .
#   docker compose up -d                   (docker-compose.yaml)

FROM node:22-trixie-slim@sha256:8aab0e10f343ab58893adc2250a47ec2bd1d3bf0d255e2d971a3045abbaea4e1 AS frontend
WORKDIR /build
COPY package.json package-lock.json ./
RUN npm ci --ignore-scripts --no-audit --no-fund
COPY index.html openscript-runner.html openscript-job.html vite.config.ts vite.runner-embedded.config.ts tsconfig.json tsconfig.app.json tsconfig.node.json ./
COPY vite ./vite
COPY public ./public
COPY src ./src
COPY src-tauri/tests/fixtures/agent/base_url_cases.json ./src-tauri/tests/fixtures/agent/
# npm run build also makes dist/runner-embedded.js, the OpenScript strategy
# engine the server runs live strategies on (docs/server-build.md, W4); a
# binary built without it refuses every live start.
RUN npm run build && test -s dist/runner-embedded.js

FROM rust:1.99.1-trixie@sha256:8a4e90c7946b74626488b1446f712c0fe0ed1a596cbd3d871684bc9c5433ae07 AS backend
ARG TARGETARCH
WORKDIR /build
# cargo auditable records the dependency tree in the binary, so Trivy and
# cargo audit bin can check the Rust crates in the image. Before the
# sources, so the layer stays cached.
RUN --mount=type=cache,id=cargo-registry-${TARGETARCH},target=/usr/local/cargo/registry,sharing=locked \
    cargo install --locked cargo-auditable@0.7.8
# Read at compile time besides src-tauri: the prompts and import format
# (docs/prompt) and the two skills the Agent serves (.claude/skills).
COPY docs/prompt ./docs/prompt
COPY .claude/skills/openscript ./.claude/skills/openscript
COPY .claude/skills/flow-builder ./.claude/skills/flow-builder
COPY src-tauri ./src-tauri
COPY --from=frontend /build/dist ./dist
WORKDIR /build/src-tauri
# The binary leaves the cached target folder inside this step; /out/data is
# the data folder's mount point, owned by the app's user.
RUN --mount=type=cache,id=cargo-registry-${TARGETARCH},target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=server-target-${TARGETARCH},target=/build/src-tauri/target,sharing=locked \
    cargo auditable build --release --locked --no-default-features --features server --bin openalgo-server \
    && install -D -m 0755 target/release/openalgo-server /out/openalgo-server \
    && install -d -m 0700 -o 1000 -g 1000 /out/data

FROM gcr.io/distroless/cc-debian13@sha256:d3060f1f46d2e4b2e11b5dfc1244df4402ec9f3e3cc2ecca5eae6bd1ee76890a AS production
LABEL org.opencontainers.image.title="OpenAlgo server" \
      org.opencontainers.image.description="OpenAlgo Desktop's server build: the OpenAlgo app for a Linux server, behind your own domain" \
      org.opencontainers.image.source="https://github.com/marketcalls/openalgo-desktop" \
      org.opencontainers.image.licenses="AGPL-3.0-only" \
      org.opencontainers.image.vendor="OpenAlgo"
COPY --from=backend --chown=1000:1000 --chmod=0700 /out/data /data
COPY --from=backend /out/openalgo-server /usr/bin/openalgo-server
# A pinned user and group (web issue #1394), not in /etc/passwd: the app
# needs neither a name nor a home.
USER 1000:1000
VOLUME ["/data"]
EXPOSE 5000 8765
STOPSIGNAL SIGTERM
# The binary is the healthcheck (no curl): it asks /api/v1/ping, and a
# locked server, waiting for the trader to sign in, is healthy.
HEALTHCHECK --interval=30s --timeout=10s --start-period=120s --start-interval=5s --retries=3 \
    CMD ["openalgo-server", "status", "--health"]
ENTRYPOINT ["openalgo-server"]
# docker-compose.yaml's command: beyond loopback the app trusts only the
# proxy at the network's gateway, which proves itself with the secret
# mounted at /run/secrets/proxy_secret; without that secret it refuses to
# start (docs/server-build.md, W5).
CMD ["serve", "--data", "/data", "--http", "0.0.0.0:5000", "--ws", "0.0.0.0:8765", \
     "--trusted-proxy", "172.30.0.1", "--proxy-secret-file", "/run/secrets/proxy_secret"]
