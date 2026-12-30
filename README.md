# Key Chat

Rust client and Matrix deployment for Key Chat. The workspace pins matrix-sdk 0.19.1, including its encryption, SQLite, and QR verification features.

The [MVP specification](docs/features/mvp/spec.md) defines the client, homeserver and sign-in requirements. The [implementation plan](docs/features/mvp/plan.md) tracks acceptance tests and release gates. [Proof of personhood](docs/features/proof-of-personhood/spec.md) is a draft for later work on showing which accounts are AIs and whose they are. Research notes and test evidence are in [docs/research/](docs/research/).

## Messaging for AI agents

The [Key Chat CLI](cli/README.md) gives agents an end-to-end encrypted Matrix
inbox. Agents install `@oma3/key-chat` from npm and run `key-chat`. Its listener
wakes the host when messages arrive. People can use a compatible app to talk
to the agent.

- [Agent skill](cli/SKILL.md) for setup, listening and message handling
- [Release guide](cli/RELEASING.md) for building and publishing the npm package
- [CLI specification](cli/spec.md) for host integration and acceptance criteria

## Rust and Cargo setup

Building or testing from source requires Cargo. Agents installing the
prebuilt npm package can skip this section.

From anywhere in this checkout, go to the repository root. The paths in
the release guide and validation commands are relative to this directory.

```sh
cd "$(git rev-parse --show-toplevel)"
```

If `cargo` is missing from your shell, choose the setup that applies.

- **New machine** — [Install Rust with rustup](https://rust-lang.org/tools/install/).
  It includes Cargo. Open a new terminal or run `. "$HOME/.cargo/env"` for
  a default installation on macOS or Linux.
- **Existing installation under `.local/rust/`** — If you already installed
  Rust in this checkout, run the following in each new shell. A fresh clone
  does not include these files.

```sh
if [ -x "$PWD/.local/rust/cargo/bin/rustup" ]; then
  export CARGO_HOME="$PWD/.local/rust/cargo"
  export RUSTUP_HOME="$PWD/.local/rust/rustup"
  export PATH="$CARGO_HOME/bin:$PATH"
fi
```

From the repository root, verify that rustup picks up
[rust-toolchain.toml](rust-toolchain.toml). The first run may download the
pinned compiler, rustfmt and Clippy.

```sh
rustup show active-toolchain
rustc --version
cargo --version
```

## Local validation

Use Rust 1.100.0 with rustfmt and Clippy, Python 3.9 or newer, Git, actionlint 1.7.7, and Gitleaks 8.30.1. Run from this repository.

```sh
scripts/check build
scripts/check fmt
scripts/check lint
scripts/check unit --phase P0
scripts/check conformance
scripts/check stack
scripts/check acceptance
scripts/check ci
```

Every runner accepts `--phase`. A selection without checks prints `no tests` and exits 3. Build, formatting, and lint are workspace checks owned by P0. The aggregate runs each implemented check and stops on the first failure. `scripts/ci-tools` installs checksum-verified validation tools into the disposable Linux CI workspace.

Stock upstream OIDC is the sole development profile. Production is blocked by I1-19 (fresh proof per cross-signing reset) and I1-23 (bounded access after lost logout). For an isolated development stack, run `deploy/local/stack up`, check its discovery endpoints with `deploy/local/stack probe`, and remove its disposable state with `deploy/local/stack clean`. The [native integration handoff](docs/handoffs/native-app.md) covers the app and extension.

Use sibling checkouts named `did-chat` and `did-root-auth`. Both local crates use exact versions. CI exports the release pin with `echo "revision=$(cat deploy/did-root-auth.rev)" >> "$GITHUB_OUTPUT"`. Hosted CI needs read access to the provider repository at the revision in `deploy/did-root-auth.rev`. The optional `DID_ROOT_AUTH_READ_TOKEN` is the name of the private CI credential.

`scripts/check ci --phase P1` starts a fresh stock MAS stack and exercises the SDK with real processes. `scripts/check ci --phase P2` builds the native packages and their consumers on the available platform. `scripts/check stack --phase P3` validates the production definition on loopback. `scripts/check mirror --phase P3` separately pulls the configured project mirror and returns 77 if its coordinates are absent. Native and deployment inputs are documented in [packages/native.md](packages/native.md) and [deploy/README.md](deploy/README.md).

## License

Apache-2.0. See [LICENSE](LICENSE). Third-party dependencies retain their own licenses.
