# did-chat CLI package

Packaging scaffold; not a published or qualified release. The proposed
`@oma3/did-chat-cli` scope requires OMA3 ownership confirmation before publication.

The package bundles a Linux x86_64 Rust binary. Installation needs no Rust toolchain,
postinstall download, credentials, or network access beyond npm's package fetch.
`did-chat` is exposed in the install prefix's `node_modules/.bin` directory.
Always pin the exact version. Keep `--state-dir` outside the package directory.

Checksums detect corruption, not publisher identity. Release signing/provenance
must be independently qualified before publishing production setup prompts.
See `cli/README.md` in the source repository for commands and limitations.
