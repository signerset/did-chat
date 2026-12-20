FROM rust:1.100.0-bookworm@sha256:1b9dc70890ec494e466c87f5ad41ad544bfb30ea6acc99a3e068c47a4ae3f23e AS build
WORKDIR /src/did-chat
COPY --from=provider Cargo.toml /src/did-root-auth/Cargo.toml
COPY --from=provider crates /src/did-root-auth/crates
COPY Cargo.toml Cargo.lock ./
COPY core ./core
COPY ffi ./ffi
COPY cli ./cli
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/src/did-chat/target,sharing=locked \
    CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -j 2 -p did-chat-core --example check-homeserver && \
    install -s target/debug/examples/check-homeserver /usr/local/bin/check-homeserver

FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=build /usr/local/bin/check-homeserver /usr/local/bin/check-homeserver
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/check-homeserver"]
