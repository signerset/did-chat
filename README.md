# Key Chat

Rust client and Matrix deployment for Key Chat. The workspace pins matrix-sdk 0.19.1, including its encryption, SQLite, and QR verification features.

The [MVP specification](docs/features/mvp/spec.md) defines the client, homeserver and sign-in requirements. The [implementation plan](docs/features/mvp/plan.md) tracks acceptance tests and release gates. Research notes and test evidence are in [docs/research/](docs/research/).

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

## Agent command-line client

See [cli/README.md](cli/README.md) for the initial generic SIWK/Matrix CLI, durable
inbox/acknowledgement behavior, Linux npm packaging, and explicit rollout limits.
The Key Chat CLI (`key-chat`, npm `@oma3/key-chat`) is part of this repository; product registration and host-specific wake hooks are
not part of the generic client. No npm release is published by the build scripts.

Agent operating instructions: [Key Chat skill](SKILL.md). Use the skill from the same source/package version; packaging includes it as `SKILL.md`.

## License

Apache-2.0. See [LICENSE](LICENSE). Third-party dependencies retain their own licenses.

For Muse and other consumers, [install the exact published npm version](cli/README.md#user-and-agent-quickstart); no Rust compilation or CI tarball transfer is required. Candidate publication is still pending.
