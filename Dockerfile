# Static musl build of the bridge, shipped in an empty (scratch) image.
FROM rust:1.99-alpine AS chef
RUN apk add --no-cache musl-dev && cargo install cargo-chef --locked
WORKDIR /build

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /build/recipe.json recipe.json
RUN cargo chef cook --release --target x86_64-unknown-linux-musl --recipe-path recipe.json
COPY . .
RUN cargo build --release --target x86_64-unknown-linux-musl --bin wowchat \
 && cp target/x86_64-unknown-linux-musl/release/wowchat /wowchat

FROM alpine:3.23 AS certs
RUN apk add --no-cache ca-certificates && mkdir -p /rootfs/tmp && chmod 1777 /rootfs/tmp

FROM scratch
COPY --from=certs /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=certs --chown=10001:10001 --chmod=1777 /rootfs/tmp /tmp
COPY --from=builder /wowchat /wowchat
WORKDIR /app

USER 10001:10001
STOPSIGNAL SIGTERM
HEALTHCHECK --interval=60s --timeout=5s --start-period=120s --retries=3 CMD ["/wowchat", "--healthcheck"]
ENTRYPOINT ["/wowchat"]
