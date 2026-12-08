# SteuerWork container image: one static set of files on a distroless base.
#
# Templates, assets and migrations are compiled into the binary, so the
# runtime image holds the binary and nothing else: no shell and no package
# manager. Base images are pinned by digest; Dependabot proposes updates.
#
#   podman build -t localhost/steuerwork:dev .
#   docker build -t localhost/steuerwork:dev .

# Keep the Rust version equal to rust-toolchain.toml (a test checks this).
FROM docker.io/library/rust:1.98.1-trixie@sha256:a8a5f0a1e5fe7dfe1d352591e4a1c7dd2c08fd70475cae872cf3458ba0df0546 AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock build.rs ./
COPY src src
COPY templates templates
COPY static static
COPY migrations migrations
COPY knowledge knowledge
RUN cargo build --release --locked

FROM gcr.io/distroless/cc-debian13:nonroot@sha256:29ee70762214fe8190cea04ef1c0a84a8365879e047ce8f911ae5a5ab2355fa2
ARG REVISION=unknown
LABEL org.opencontainers.image.title="SteuerWork" \
      org.opencontainers.image.description="German-first, self-hosted tax preparation workbench" \
      org.opencontainers.image.source="https://github.com/steuerwork/steuerwork" \
      org.opencontainers.image.revision="${REVISION}" \
      org.opencontainers.image.licenses="AGPL-3.0-only"
COPY --from=build /src/target/release/steuerwork /steuerwork
# The container's loopback is unreachable from the host, so listen on all
# its interfaces. Publish the port on the host's loopback only.
ENV STEUERWORK_IN_CONTAINER=true \
    STEUERWORK_LISTEN=0.0.0.0:8080
EXPOSE 8080
USER 65532:65532
ENTRYPOINT ["/steuerwork"]
CMD ["serve"]
