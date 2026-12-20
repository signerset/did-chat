# Releasing `@oma3/key-chat`

**First publication?** Check [ownership and access](#ownership-and-access)
once. For `0.1.0-alpha.1`, if both manifests and the lockfile already have
that version and the changes are staged, go to [Already staged?](#already-staged)
in step 2. Skip the version bump and staging commands.

**Preparing a new version?** Start at [step 1](#1-set-the-version). Commit
the version change, get it reviewed on `signerset/did-chat` main and wait
for CI on the resulting commit.

**Already on main with green CI?** Start at [step 4](#4-build-and-test-the-approved-commit)
on Linux x86_64. Have the full green commit SHA ready.

**Already published or unsure whether npm accepted the upload?** Keep the
original release directory. [Restore the session](#load-or-restore-the-release-session)
if necessary, then run [step 6](#6-verify-and-tag). Do not rebuild or publish again
while waiting for npm.

Agents install `@oma3/key-chat` and run `key-chat`. Publish just the tested
`.tgz` file. The directory `cli/npm/` contains only packaging inputs. There
is no separate Cargo release. CI and the build script never publish.

## Ownership and access

- Use your own npm account with write access to `@oma3/key-chat` and
  [two-factor authentication](https://docs.npmjs.com/configuring-two-factor-authentication/)
  for writes. Confirm you can use your passkey. Keep credentials, login
  links, recovery codes and tokens out of agent sessions, logs and release
  records.
- For a new package, confirm permission to create public packages under
  `@oma3`. If needed, send an organization admin your npm username, OMA3
  email, requested role and reason. Confirm name availability with the
  admin. An npm `E404` alone only tells you the package isn't visible.
- Confirm OMA3's distribution rights for the [Apache-2.0 project](../LICENSE),
  the pinned provider, the bundled skill and [dependencies](licenses/README.md).
  Check that both provider libraries declare Apache-2.0 at the pinned commit.
  Review changes to these inputs on each release. Agree on the publisher
  signing or provenance evidence to check before uploading. A checksum
  identifies a file and cannot authenticate a publisher.
- The Linux publisher needs read access to both GitHub repositories and
  permission to push a release tag to `signerset/did-chat`. The examples use
  GitHub SSH. Configure the publisher's Git identity for annotated tags.

## 1. Set the version

Start in Bash at the did-chat repository root on the release branch.
For the first publication, an `E404` is expected if the package is new.
For an existing package, confirm ownership and choose an unused higher
version. Stop on unexpected registry or permission errors.

```sh
npm view @oma3/key-chat versions --json --prefer-online --registry=https://registry.npmjs.org/
```

Set the same `0.1.0-alpha.N` in [cli/Cargo.toml](Cargo.toml) and
[cli/npm/package.json](npm/package.json). Leave the core and native versions
alone. For a stable release use `X.Y.Z`. Update [SKILL.md](SKILL.md) and
[the CLI contract](spec.md) when the shipped interface changes.

If upgrading did-root-auth, land that change first and set
`deploy/did-root-auth.rev` to its full approved SHA. Use that checkout in
`../did-root-auth`. Refresh the lockfile before committing.

```sh
(
  set -euo pipefail
  cargo check -p key-chat
  cargo test --locked -p key-chat
  python3 scripts/cli_licenses.py --inventory | diff -u cli/licenses/reviewed.txt -
)
```

Review any inventory differences using the [license review procedure](licenses/README.md).

## 2. Review and commit

For a version-only change, stage the following files. Include any other
reviewed release changes separately. For the initial release, check the
launcher move, provider pin, scripts, notices, tests and CI changes too.

```sh
git add -- cli/Cargo.toml cli/npm/package.json Cargo.lock
```

### Already staged?

Start here for the staged `0.1.0-alpha.1` release. Run these commands at
the did-chat repository root in Bash. On a Mac using zsh, run `bash` first.
Review the index and confirm the version, the provider pin and the absence
of unrelated changes.

```sh
git status --short --untracked-files=all
git diff --cached --check
git diff --cached
```

Commit once. Skip this command if the reviewed version is already committed.

```sh
(
  set -euo pipefail
  version=$(node -p "require('./cli/npm/package.json').version")
  git commit -m "Release @oma3/key-chat ${version:?Missing version}"
)
```

## 3. Land the change on main and wait for CI

Push the reviewed changes through the repository's normal review process.
If using a PR, wait for the merge. Record the **full SHA on
`signerset/did-chat` main** and the URL of the successful **Agent CLI and
npm packaging** run for that SHA. Check all required CI. A squash merge
creates a new SHA. Stop if the approved commit or its green run is missing.

## 4. Build and test the approved commit

Use a trusted Linux x86_64 host with Bash, Git, Docker with Compose,
Python 3.9+, OpenSSL, Node.js 20+ with npm, a C toolchain, CMake and the
Rust toolchain in `rust-toolchain.toml` with rustfmt and Clippy. Use the
standard Cargo registry cache. If connecting from a Mac, keep Bash on
Linux. Open npm's login URL on your Mac to approve with your passkey.

Use a fresh Bash session. Replace `PASTE_FULL_MAIN_SHA` with the 40-character
SHA from step 3 and set `version` to the version already committed.
This block creates fresh sibling checkouts. **Save the printed directory
path.** Keep it until verification and tagging finish. Stop on any failure.

```sh
key_chat_dir=$(mktemp -d "$HOME/key-chat-release.XXXXXXXX")
(
  set -euo pipefail
  sha=PASTE_FULL_MAIN_SHA
  version=0.1.0-alpha.1
  [[ "$sha" =~ ^[0-9a-f]{40}$ ]] || { echo "Enter the full main SHA"; exit 1; }
  [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-alpha\.[0-9]+)?$ ]] || { echo "Check the version"; exit 1; }
  test "$(uname -sm)" = "Linux x86_64"
  cd "${key_chat_dir:?Could not create release directory}"
  printf 'Release directory: %s\n' "$PWD"
  git clone --no-tags --single-branch --branch main git@github.com:signerset/did-chat.git did-chat
  git -C did-chat merge-base --is-ancestor "$sha" origin/main
  git -C did-chat checkout --detach "$sha"
  provider=$(cat did-chat/deploy/did-root-auth.rev)
  [[ "$provider" =~ ^[0-9a-f]{40}$ ]] || { echo "Invalid provider pin"; exit 1; }
  git clone --no-tags --no-checkout git@github.com:signerset/did-root-auth.git did-root-auth
  git -C did-root-auth checkout --detach "$provider"
  cd did-chat
  test "$(git rev-parse HEAD)" = "$sha"
  test "$(git -C ../did-root-auth rev-parse HEAD)" = "$provider"
  test -z "$(git status --porcelain)"
  test -z "$(git -C ../did-root-auth status --porcelain)"
  cmp LICENSE ../did-root-auth/LICENSE
  test "$(node -p "require('./cli/npm/package.json').version")" = "$version"
  cargo check --locked -p key-chat
  cargo fmt --all -- --check
  cargo test --locked -p key-chat
  cargo clippy --locked -p key-chat --all-targets -- -D warnings
  cargo clippy --locked -p key-chat --features test-stack --all-targets -- -D warnings
  python3 scripts/cli_licenses.py --inventory | diff -u cli/licenses/reviewed.txt -
  python3 scripts/test_package_cli.py
  python3 scripts/check-cli-stack
  python3 scripts/package-cli
  out="$PWD/.local/cli-release"
  tarball="$out/$(cat "$out/npm-tarball.txt")"
  test "$tarball" = "$out/oma3-key-chat-$version.tgz"
  python3 scripts/cli_licenses.py --verify "$tarball"
  (cd "$out" && sha256sum --check SHA256SUMS)
  node - "$out/provenance.json" "$sha" "$provider" <<'JS'
const [file, source, provider] = process.argv.slice(2);
const p = JSON.parse(require("fs").readFileSync(file, "utf8"));
if (p.source !== source || p.provider !== provider || p.target !== "x86_64-unknown-linux-gnu")
  throw Error("Unexpected release provenance");
JS
  tar -xOf "$tarball" package/package.json | node -e '
    const pkg = JSON.parse(require("fs").readFileSync(0, "utf8"))
    if (pkg.name !== "@oma3/key-chat" || pkg.version !== process.argv[1]) process.exit(1)
  ' "$version"
  cat "$out/provenance.json"
  tar -tzf "$tarball" | sort
  integrity="sha512-$(openssl dgst -sha512 -binary "$tarball" | openssl base64 -A)"
  printf '%s %s %s %s\n' "$version" "$sha" "$provider" "$integrity" | tee ../key-chat.txt
)
```

The disposable stack checks encrypted conversations, listener handoff,
timed waits, delayed keys, restart recovery, verification and credential
renewal. The release binary excludes the fixture-only `test-stack` feature.
The build clears `.local/cli-release/` inside the fresh clone. Keep the
license, notices, Rust copyright and MPL sources alongside any separately
distributed executable.

Inspect the listing. Expect only `package.json`, `README.md`, `LICENSE`,
`SKILL.md`, `run.cjs`, `SHA256SUMS`, `bin/key-chat`, `THIRD_PARTY_NOTICES.txt`,
`RUST-COPYRIGHT.html` and the reviewed `MPL-SOURCES/*.crate` files under
`package/`. Check for unexpected content, private state or credentials.
Save the two SHAs, version and SHA-512 integrity outside the build directory.
Complete the agreed signing or provenance checks.

### Load or restore the release session

**Run this block once in every Bash session**, including the first. If you
opened a new shell on the Linux build host, first set
`key_chat_dir='/absolute/path/printed/in/step-4'` using the saved path.
In the original shell, keep the value from step 4. The helper reads
`key-chat.txt` and checks both checkouts and the tarball before each step.
The npm registry must be `https://registry.npmjs.org/`. Any `@oma3`
override must point there too. Compare the printed values with your saved
record.

```sh
load_key_chat_release() {
  cd "${key_chat_dir:?Missing release directory}/did-chat"
  read -r version sha provider integrity < ../key-chat.txt
  [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-alpha\.[0-9]+)?$ ]] || return 1
  [[ "$sha" =~ ^[0-9a-f]{40}$ && "$provider" =~ ^[0-9a-f]{40}$ ]] || return 1
  test "$(git remote get-url origin)" = git@github.com:signerset/did-chat.git
  test "$(git rev-parse HEAD)" = "$sha"
  git merge-base --is-ancestor "$sha" origin/main
  test "$(git -C ../did-root-auth rev-parse HEAD)" = "$provider"
  test "$(cat deploy/did-root-auth.rev)" = "$provider"
  test -z "$(git status --porcelain)"
  test -z "$(git -C ../did-root-auth status --porcelain)"
  test "$(node -p "require('./cli/npm/package.json').version")" = "$version"
  out="$PWD/.local/cli-release"
  tarball="$out/oma3-key-chat-$version.tgz"
  test -f "$tarball"
  test "$integrity" = "sha512-$(openssl dgst -sha512 -binary "$tarball" | openssl base64 -A)"
  test "$(npm config get registry)" = https://registry.npmjs.org/ || {
    echo "Check the default npm registry" >&2
    return 1
  }
  scope_registry=$(npm config get @oma3:registry)
  [[ "$scope_registry" = undefined || "$scope_registry" = https://registry.npmjs.org/ ]] || {
    echo "Check the @oma3 registry override" >&2
    return 1
  }
  spec="@oma3/key-chat@$version"
  tag="cli-v$version"
  ref="refs/tags/$tag"
  channel=alpha
  if [[ "$version" != *-alpha.* ]]; then channel=latest; fi
  printf '%s %s %s %s %s\n' "$spec" "$sha" "$provider" "$integrity" "$channel"
}
( set -euo pipefail; load_key_chat_release )
```

If you have already attempted publication, go directly to [step 6](#6-verify-and-tag).
Otherwise, test the local tarball offline. The following block uses a
temporary identity. It records the successful check outside the checkout.

```sh
(
  set -euo pipefail
  load_key_chat_release
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  npm install --offline --ignore-scripts --cache "$tmp/cache" --prefix "$tmp/install" "$tarball"
  package="$tmp/install/node_modules/@oma3/key-chat"
  chat="$tmp/install/node_modules/.bin/key-chat"
  cmp cli/SKILL.md "$package/SKILL.md"
  for item in LICENSE THIRD_PARTY_NOTICES.txt RUST-COPYRIGHT.html MPL-SOURCES; do
    diff -r "$out/$item" "$package/$item"
  done
  cmp "$out/key-chat-linux-x86_64" "$package/bin/key-chat"
  test "$("$chat" --version)" = "key-chat $version"
  "$chat" listen --help
  "$chat" --state-dir "$tmp/state" wait --help | grep -F -- --max-seconds
  "$chat" --state-dir "$tmp/state" init > "$tmp/first.json"
  "$chat" --state-dir "$tmp/state" init > "$tmp/second.json"
  cmp "$tmp/first.json" "$tmp/second.json"
  "$chat" --state-dir "$tmp/state" status
  cp ../key-chat.txt ../offline-tested.txt
  echo "Offline installation and identity checks passed"
)
```

## 5. Publish with your security key

For an **integration-test alpha**, target-host testing can follow publication.
For a **stable version**, complete all six [qualification checks](spec.md#9-verification-and-release-gates)
on this exact candidate first. These checks also apply before publishing
production onboarding prompts.

Use your authorized npm account. Start [npm's browser login](https://docs.npmjs.com/accessing-npm-using-2fa/),
approve it with your passkey and confirm the username. Compare the printed
SHA with green main CI and the integrity with your record from step 4.

```sh
(
  set -euo pipefail
  load_key_chat_release
  cmp ../key-chat.txt ../offline-tested.txt
  npm login --auth-type=web --registry=https://registry.npmjs.org/
  npm whoami --registry=https://registry.npmjs.org/
)
```

**Public upload. Run once.** The block checks main and the Git tag, then
continues only if npm reports `E404` for the exact version. Confirm access
and name availability before running it. An integration-test alpha uses
`alpha`. A qualified stable version uses `latest`. Check the package,
version and channel before approving npm's [2FA prompt](https://docs.npmjs.com/requiring-2fa-for-package-publishing-and-settings-modification/).

```sh
(
  set -euo pipefail
  load_key_chat_release
  cmp ../key-chat.txt ../offline-tested.txt
  git fetch --no-tags origin main
  git merge-base --is-ancestor "$sha" FETCH_HEAD
  existing=$(git ls-remote --refs origin "$ref")
  test -z "$existing" || { echo "Remote tag already exists: $tag"; exit 1; }
  if git show-ref --verify --quiet "$ref"; then echo "Tag already exists: $tag"; exit 1; fi
  if result=$(npm view "$spec" version --prefer-online --registry=https://registry.npmjs.org/ 2>&1); then
    echo "$spec is already published. Go to step 6."
    exit 1
  fi
  [[ "$result" == *E404* ]] || { printf '%s\n' "$result" >&2; exit 1; }
  npm publish "$tarball" --access public --tag "$channel" --registry=https://registry.npmjs.org/
)
```

Proceed to step 6 even if the upload times out or the result is unclear.

## 6. Verify and tag

**Do not republish after a timeout or temporary 404.** npm may show the
version before the channel updates. In a new shell, [restore the session](#load-or-restore-the-release-session)
first. Run the entire block. It checks up to 30 times, with 10 seconds
between attempts. An integrity mismatch stops immediately.

After npm confirms the exact archive and channel, this installs that version
with a fresh cache and compares it with the local build. It then creates an
annotated `cli-v<version>` Git tag on the tested main commit. The push sends
only that tag to `signerset/did-chat`. This records the release SHA and npm
integrity even if the uploaded tarball has no `gitHead`.

```sh
wait_for_key_chat() {
  local wanted=$1 attempt published current
  local -a opts=(--registry=https://registry.npmjs.org/ --prefer-online --fetch-retries=0 --fetch-timeout=10000)
  for ((attempt=1; attempt<=30; attempt++)); do
    if published=$(npm view "$spec" dist.integrity "${opts[@]}") && [[ -n "$published" ]]; then
      if [[ "$published" != "$integrity" ]]; then
        echo "STOP: npm integrity differs from the tested archive." >&2
        return 1
      fi
      if current=$(npm view "@oma3/key-chat@$wanted" version "${opts[@]}") && [[ "$current" == "$version" ]]; then
        echo "Verified $spec and the $wanted dist-tag."
        return 0
      fi
    fi
    if ((attempt < 30)); then
      echo "Waiting for $spec and $wanted ($attempt/30). Checking again in 10 seconds."
      sleep 10
    fi
  done
  echo "Verification timed out. Check the registry and repeat only step 6." >&2
  return 1
}
(
  set -euo pipefail
  load_key_chat_release
  wait_for_key_chat "$channel"
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  npm install --ignore-scripts --prefer-online --registry=https://registry.npmjs.org/ \
    --cache "$tmp/cache" --prefix "$tmp" --save-exact "$spec"
  package="$tmp/node_modules/@oma3/key-chat"
  cmp cli/SKILL.md "$package/SKILL.md"
  cmp "$out/key-chat-linux-x86_64" "$package/bin/key-chat"
  for item in LICENSE THIRD_PARTY_NOTICES.txt RUST-COPYRIGHT.html MPL-SOURCES; do
    diff -r "$out/$item" "$package/$item"
  done
  test "$("$tmp/node_modules/.bin/key-chat" --version)" = "key-chat $version"
  "$tmp/node_modules/.bin/key-chat" listen --help

  message="$spec $integrity"
  remote=$(git ls-remote --refs origin "$ref")
  if [[ -n "$remote" ]]; then
    git fetch --no-tags origin "$ref:$ref"
  elif ! git show-ref --verify --quiet "$ref"; then
    git tag -a "$tag" "$sha" -m "$message"
  fi
  test "$(git cat-file -t "$ref")" = tag
  test "$(git rev-parse "$ref^{commit}")" = "$sha"
  test "$(git for-each-ref --format='%(contents:subject)' "$ref")" = "$message"
  if [[ -z "$remote" ]]; then
    git push origin "$ref"
  fi
  test "$(git ls-remote origin "$ref^{}" | cut -f1)" = "$sha"
  npm dist-tag ls @oma3/key-chat
  cp ../key-chat.txt ../verified.txt
  echo "Verified $spec and $tag on $sha"
)
```

If verification times out, the install fails or a tag push is interrupted,
keep the release directory and repeat **only step 6** after investigating.
An existing matching tag is safe to reuse. Never move a conflicting tag.
If npm still shows no version, confirm the upload failed with the publisher
before considering a retry. A published name and version cannot be reused.

Record the version, both commits, CI run, SHA-512 integrity, Git tag,
publisher evidence and verification result. Give test hosts the exact
`@oma3/key-chat@<version>` and [installation instructions](npm/README.md).
To trace a release, fetch the official tag, run `git show cli-v0.1.0-alpha.1`
with the desired version and compare its message with npm's `dist.integrity`.

## Optional default version

**Skip this for alpha.1 unless OMA3 explicitly wants it as the default.**
Only after step 6 succeeds, an approved alpha can also become `latest` for
unversioned installs. Leave an existing stable default in place. In a new
session restore the release and rerun step 6 first.

```sh
(
  set -euo pipefail
  load_key_chat_release
  test "$channel" = alpha
  cmp ../key-chat.txt ../verified.txt
  wait_for_key_chat alpha
  npm view "$spec" dist-tags --json --prefer-online | node -e '
    const tags = JSON.parse(require("fs").readFileSync(0, "utf8"))
    if (tags.alpha !== process.argv[1] || (tags.latest && !tags.latest.includes("-")))
      throw Error("Check the current alpha and stable default before proceeding")
  ' "$version"
  npm dist-tag add "$spec" latest
  wait_for_key_chat latest
)
```

If this check times out, retry just the `latest` verification in the same session.

```sh
( set -euo pipefail; load_key_chat_release; wait_for_key_chat latest )
```
