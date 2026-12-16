# syntax=docker/dockerfile:1

ARG RUST_VERSION=1-slim-trixie
ARG TAILWIND_VERSION=v4.2.0

# -----------------------------------------------------------------------------
# Stage 1: Build toolchain (Rust + Tailwind CSS v4 standalone CLI)
# -----------------------------------------------------------------------------
FROM rust:${RUST_VERSION} AS toolchain

ARG TAILWIND_VERSION

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        build-essential \
        ca-certificates \
        curl \
        pkg-config \
    && rm -rf /var/lib/apt/lists/*

# Fetch the native Tailwind CSS v4 standalone CLI (supports aarch64/arm64 and x86_64/amd64)
RUN case "$(uname -m)" in \
        aarch64|arm64) TW_ARCH="arm64" ;; \
        x86_64|amd64)  TW_ARCH="x64" ;; \
        *) echo "Unsupported architecture: $(uname -m)" >&2; exit 1 ;; \
    esac \
    && curl -fsSL \
        "https://github.com/tailwindlabs/tailwindcss/releases/download/${TAILWIND_VERSION}/tailwindcss-linux-${TW_ARCH}" \
        -o /usr/local/bin/tailwindcss \
    && chmod +x /usr/local/bin/tailwindcss

ENV TAILWIND_CLI=/usr/local/bin/tailwindcss

# -----------------------------------------------------------------------------
# Stage 2: Compile release binary and bundle hashed Topcoat assets
# -----------------------------------------------------------------------------
FROM toolchain AS builder

ARG TARGETARCH

WORKDIR /build

COPY Cargo.toml Cargo.lock build.rs styles.css ./
COPY migrations ./migrations
COPY l10n ./l10n
COPY src ./src
COPY tools ./tools

# Build release binary + offline asset bundler, bundle hashed assets beside binary
RUN --mount=type=cache,id=cargo-registry,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=cargo-git,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,id=mediarr-target-${TARGETARCH},target=/build/target,sharing=locked \
    cargo build --release --locked -p mediarr -p bundle-assets \
    && mkdir -p /out/app/assets /out/config /out/data \
    && /build/target/release/bundle-assets /build/target/release/mediarr /out/app/assets \
    && cp /build/target/release/mediarr /out/app/mediarr \
    && chmod 0755 /out/app /out/app/mediarr /out/config /out/data \
    && chmod -R a+rX,go-w /out/app/assets

# -----------------------------------------------------------------------------
# Stage 3: Minimal distroless runtime (glibc/libgcc + CA certs, no shell, non-root)
# -----------------------------------------------------------------------------
FROM gcr.io/distroless/cc-debian13:nonroot AS runtime

LABEL org.opencontainers.image.title="Mediarr" \
      org.opencontainers.image.description="Self-hosted media manager and request portal built with Rust and Tokio Topcoat" \
      org.opencontainers.image.source="https://github.com/boscovn/mediarr" \
      org.opencontainers.image.licenses="MIT"

WORKDIR /

COPY --from=builder /out/app /app
COPY --from=builder --chown=65532:65532 /out/config /config
COPY --from=builder --chown=65532:65532 /out/data /data

ENV MEDIARR_CONFIG=/config/config.toml \
    RUST_LOG=mediarr=info,topcoat=info,sqlx=warn

EXPOSE 3000

VOLUME ["/config", "/data"]

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD ["/app/mediarr", "healthcheck"]

ENTRYPOINT ["/app/mediarr"]
