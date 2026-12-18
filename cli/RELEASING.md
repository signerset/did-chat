# Releasing `@oma3/key-chat`

A maintainer publishes the exact Linux x86_64 tarball that passed inspection
and install tests. The build script and CI never publish. Run the commands
below from the **repository root** in Bash. Keep the reviewed checkout and
the output directory together through verification.

## First release only

- Use an individual npm account with 2FA for authorization and writes.
  Prefer a passkey. Ask an OMA3 administrator for package creation or write
  access with your npm username, OMA3 email, requested role and reason.
- Check `npm whoami` and `npm view @oma3/key-chat` against the public npm
  registry. Confirm the name is available or belongs to the expected OMA3
  publisher. Investigate access, registry or network errors separately.
- Confirm the Apache-2.0 license, distribution rights and OMA3's artifact
  signing or provenance procedure. Keep credentials out of the repository.

## 1. Prepare the version

Use `0.1.0-alpha.N` for an alpha. Set `VERSION` to the exact next unused
version. Check `npm view @oma3/key-chat versions --json` for subsequent releases.
For a first release the files may already name the intended version.

Update the package version in `cli/Cargo.toml` and `npm/cli/package.json`.
Run `cargo check -p did-chat-cli` to refresh the workspace `Cargo.lock`.
Review the lockfile for unrelated changes. Update [the skill](SKILL.md) and
[command contract](spec.md) with any interface changes. The skill ships in
the same release as the binary.

Have the version changes committed and reviewed before building. Use a clean
Linux x86_64 checkout of that revision and a clean sibling `../did-root-auth`
checkout at the provider pin. Install Docker with Compose, Python 3.9+, OpenSSL,
Git, Node.js 20+ with npm, a C toolchain, CMake, and the Rust toolchain in
`rust-toolchain.toml` including rustfmt and Clippy.

## 2. Check the reviewed revision

Require the Linux CLI workflow to pass for the reviewed revision. Stop on
any failed or skipped required check. An alpha can be published for testing
on the target host once these checks and the publisher and artifact checks
below pass. These local checks use disposable data.
The stack test needs Docker. It exercises encrypted conversations, listener
and timed-wait handoff, delayed keys, restart recovery and interactive
verification. It also checks quiet expiry with a slow link or late foreground
command and the saved credential after a renewal crosses the wait deadline.

```bash
: "${VERSION:?Set the exact reviewed version}"
(
  set -euo pipefail
  test "$(uname -sm)" = "Linux x86_64"
  test "$(git -C ../did-root-auth rev-parse HEAD)" = "$(cat deploy/did-root-auth.rev)"
  test "$(node -p "require('./npm/cli/package.json').version")" = "$VERSION"
  cargo fmt --all -- --check
  cargo test --locked -p did-chat-cli
  cargo clippy --locked -p did-chat-cli --all-targets -- -D warnings
  cargo clippy --locked -p did-chat-cli --features test-stack --all-targets -- -D warnings
  python3 scripts/test_package_cli.py
  python3 scripts/check-cli-stack
)
```

## 3. Build and inspect the package

`scripts/package-cli` clears the generated `.local/cli-release` directory.
Keep hand-managed files elsewhere. It verifies clean source and provider
revisions before and after building. It builds without the fixture-only
`test-stack` feature. Never distribute a test binary.

```bash
python3 scripts/package-cli
```

After a successful build, identify the exact tarball and inspect its contents.

```bash
OUT="$PWD/.local/cli-release"
TARBALL="$OUT/$(cat "$OUT/npm-tarball.txt")"
(
  set -euo pipefail
  test -f "$TARBALL"
  test "$("$OUT/key-chat-linux-x86_64" --version)" = "key-chat $VERSION"
  (cd "$OUT" && sha256sum --check SHA256SUMS)
  cat "$OUT/provenance.json"
  tar -tzf "$TARBALL" | sort
  sha256sum "$TARBALL"
)
```

The only files under `package/` should be `package.json`, `README.md`,
`LICENSE`, `SKILL.md`, `run.cjs`, `SHA256SUMS` and `bin/key-chat`. Stop on
any unexpected file, missing skill, private state, credential or key. Compare
the recorded source and provider revisions with the reviewed commits.
Record the tarball digest and complete the agreed publisher provenance or
signing checks. A checksum alone cannot authenticate the publisher.

## 4. Test the tarball outside the checkout

Run this block in the same shell. It installs only the recorded tarball.
The temporary identity stays offline and is removed when the block exits.

```bash
(
  set -euo pipefail
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  export npm_config_cache="$tmp/cache"
  npm install --offline --ignore-scripts --prefix "$tmp/install" "$TARBALL"
  package="$tmp/install/node_modules/@oma3/key-chat"
  chat="$tmp/install/node_modules/.bin/key-chat"
  cmp cli/SKILL.md "$package/SKILL.md"
  cmp LICENSE "$package/LICENSE"
  cmp "$OUT/key-chat-linux-x86_64" "$package/bin/key-chat"
  cd "$tmp"
  test "$("$chat" --version)" = "key-chat $VERSION"
  "$chat" listen --help
  "$chat" --state-dir "$tmp/state" wait --help | grep -F -- --max-seconds
  "$chat" --state-dir "$tmp/state" init > first.json
  "$chat" --state-dir "$tmp/state" init > second.json
  cmp first.json second.json
  "$chat" --state-dir "$tmp/state" status
)
```

## 5. Publish the approved alpha

Only the authorized publisher performs this step. Confirm the registry,
identity, approved source revision and recorded tarball digest again.
Publish the [tested tarball](https://docs.npmjs.com/cli/v11/commands/npm-publish/)
with the `alpha` tag. Do not run a directory publish from `npm/cli`, which
contains only the packaging inputs.

```bash
npm config get registry
npm login --auth-type=web
npm whoami
sha256sum "$TARBALL"
```

Once verified, publish that same file.

```bash
npm publish "$TARBALL" --access public --tag alpha
```

If OMA3 has designated this alpha as the default for the prerelease period,
also move `latest` to it, as for the other OMA3 CLI packages. Check the
current tags first. Do not replace a stable default with an alpha.

```bash
npm dist-tag ls @oma3/key-chat
npm dist-tag add "@oma3/key-chat@$VERSION" latest
```

For a stable release use a stable version in step 1 and publish with
`--tag latest` in place of `--tag alpha`. Production onboarding requires the
[qualification checks](spec.md#9-verification-and-release-gates).

## 6. Verify the registry release

```bash
(
  set -euo pipefail
  npm dist-tag ls @oma3/key-chat
  spec="@oma3/key-chat@$VERSION"
  test "$(npm view "$spec" version)" = "$VERSION"
  integrity="sha512-$(openssl dgst -sha512 -binary "$TARBALL" | openssl base64 -A)"
  test "$(npm view "$spec" dist.integrity)" = "$integrity"
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  npm install --cache "$tmp/cache" --prefix "$tmp" --save-exact "$spec"
  cmp cli/SKILL.md "$tmp/node_modules/@oma3/key-chat/SKILL.md"
  test "$("$tmp/node_modules/.bin/key-chat" --version)" = "key-chat $VERSION"
  "$tmp/node_modules/.bin/key-chat" listen --help
)
```

Confirm the intended [dist-tag](https://docs.npmjs.com/cli/v11/commands/npm-dist-tag/)
points to the reviewed version. Record the version, both commits, CI run,
digest and verification result. Supply the exact version to agent hosts.
If publication is uncertain, check the registry before retrying. A published
version cannot be reused.
