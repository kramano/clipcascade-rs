# syntax=docker/dockerfile:1
FROM rust:1.100.0-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY server/ server/
RUN cargo build --release --locked -p clipcascade-rs \
    && mkdir /dependency-licenses \
    && find /usr/local/cargo/registry/src -type f \( -iname 'LICENSE*' -o -iname 'COPYING*' -o -iname 'COPYRIGHT*' \) \
       -exec cp --parents '{}' /dependency-licenses/ \;

FROM debian:bookworm-slim AS runtime
ARG VCS_REF=unknown
ARG VERSION=local
LABEL org.opencontainers.image.source="https://github.com/kramano/clipcascade-rs" \
      org.opencontainers.image.revision=$VCS_REF \
      org.opencontainers.image.version=$VERSION \
      org.opencontainers.image.licenses="GPL-3.0-only"
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl gosu libgcc-s1 \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 clipcascade \
    && useradd --uid 10001 --gid 10001 --no-create-home --home-dir /data clipcascade \
    && install -d -o 10001 -g 10001 -m 0700 /data /run/clipcascade
COPY --from=build /src/target/release/clipcascade-rs /usr/local/bin/clipcascade-rs
# Assets and SQL migrations are embedded in the executable by Rust/SQLx.
COPY --from=build /dependency-licenses/ /usr/share/doc/clipcascade-rs/dependencies/
COPY server/LICENSE server/THIRD_PARTY_NOTICES.md server/assets/js-sha3.LICENSE /usr/share/doc/clipcascade-rs/
COPY --chmod=755 deploy/compose/entrypoint.sh /usr/local/bin/clipcascade-entrypoint
ENV CLIPCASCADE_BIND=0.0.0.0:8080 \
    CLIPCASCADE_DATABASE_URL=sqlite:///data/clipcascade.sqlite
EXPOSE 8080
STOPSIGNAL SIGTERM
HEALTHCHECK --interval=15s --timeout=3s --start-period=30s --retries=5 \
    CMD curl --fail --silent --max-time 2 http://127.0.0.1:8080/health || exit 1
ENTRYPOINT ["/usr/local/bin/clipcascade-entrypoint"]
CMD ["clipcascade-rs"]
