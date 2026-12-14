# syntax=docker/dockerfile:1
# Build from the repository root:
#   docker build -f crates/pled-harness-relay/Dockerfile -t ghcr.io/tridtsatx/pled-relay:dev .
FROM rust:1.100-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/pled-harness-relay crates/pled-harness-relay
COPY crates/pled-harness-relay-wire crates/pled-harness-relay-wire
COPY crates/pled-harness-telemetry-wire crates/pled-harness-telemetry-wire
COPY crates/pled-harness-sys crates/pled-harness-sys
COPY crates/pled-harness-types crates/pled-harness-types
COPY crates/pled-harness-workspace-hack crates/pled-harness-workspace-hack
# The workspace has many members and the pgpui fork next door that the relay does not need: keep the
# relay as the only member and drop the pgpui path dependencies and the [patch] pins. Cargo.lock
# is kept, so the relay's dependencies stay at the locked versions. The cargo-hakari workspace-hack
# unifies features for the whole workspace; the relay builds against it emptied, like the crates.io stub.
RUN sed -i -e '/^members = \[/,/^\]/c\members = ["crates/pled-harness-relay", "crates/pled-harness-relay-wire", "crates/pled-harness-telemetry-wire", "crates/pled-harness-sys", "crates/pled-harness-types", "crates/pled-harness-workspace-hack"]' \
           -e '/^gpui\(_platform\)\? = /d' \
           -e '/^\[patch.crates-io\]/,$d' Cargo.toml \
 && sed -i '/^### BEGIN HAKARI SECTION/,/^### END HAKARI SECTION/{//!d}' crates/pled-harness-workspace-hack/Cargo.toml
RUN cargo build --release -p pled-harness-relay \
 && strip target/release/pled-relay

FROM scratch
COPY --from=build /src/target/release/pled-relay /pled-relay
USER 65532:65532
EXPOSE 8080
ENV PLED_RELAY_BIND=0.0.0.0:8080
HEALTHCHECK --interval=30s --timeout=3s --start-period=2s --retries=3 CMD ["/pled-relay", "healthcheck"]
ENTRYPOINT ["/pled-relay"]
