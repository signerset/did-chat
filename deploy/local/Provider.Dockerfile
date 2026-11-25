FROM rust:1.100.0-bookworm@sha256:1b9dc70890ec494e466c87f5ad41ad544bfb30ea6acc99a3e068c47a4ae3f23e AS build
WORKDIR /src/did-chat
COPY --from=root_auth /Cargo.toml /src/did-root-auth/Cargo.toml
COPY --from=root_auth /crates /src/did-root-auth/crates
COPY --from=root_auth /conformance /src/did-root-auth/conformance
COPY Cargo.toml Cargo.lock ./
COPY integration ./integration
COPY core ./core
COPY ffi ./ffi
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/src/did-chat/target,sharing=locked \
    CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p did-chat-integration --features conformance --bins && \
    install target/debug/did-chat-login target/debug/matrix-conformance /usr/local/bin/

FROM rust:1.100.0-bookworm@sha256:1b9dc70890ec494e466c87f5ad41ad544bfb30ea6acc99a3e068c47a4ae3f23e
COPY --from=build /usr/local/bin/did-chat-login /usr/local/bin/did-chat-login
COPY --from=build /usr/local/bin/matrix-conformance /usr/local/bin/matrix-conformance
ENTRYPOINT ["/usr/local/bin/did-chat-login"]
