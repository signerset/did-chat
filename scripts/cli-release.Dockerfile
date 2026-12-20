# Build with --platform linux/amd64. The context contains only the two
# fresh sibling clones prepared in cli/RELEASING.md, including their Git data.
FROM node:22-bookworm@sha256:a9d1a8d55c021ed343f07bf360b214da01a663c00e1ea1ab925e64b296611a31 AS node
FROM rust:1.100.0-bookworm@sha256:1b9dc70890ec494e466c87f5ad41ad544bfb30ea6acc99a3e068c47a4ae3f23e AS build
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules/npm /usr/local/lib/node_modules/npm
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm && \
    test "$(uname -sm)" = "Linux x86_64" && node --version && npm --version && \
    rustup component add rustfmt clippy
WORKDIR /src/did-chat
COPY did-root-auth/ /src/did-root-auth/
COPY did-chat/ ./
ENV CARGO_BUILD_JOBS=3
RUN --mount=type=cache,id=key-chat-release-registry,target=/usr/local/cargo/registry,sharing=locked \
    python3 scripts/package-cli && \
    python3 scripts/cli_licenses.py --verify ".local/cli-release/$(cat .local/cli-release/npm-tarball.txt)"
RUN --network=none python3 scripts/test_package_cli.py && \
    cd .local/cli-release && sha256sum --check SHA256SUMS
FROM scratch
COPY --from=build /src/did-chat/.local/cli-release/ /
