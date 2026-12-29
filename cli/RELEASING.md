# Releasing `@oma3/key-chat`

## Start here

Publish `@oma3/key-chat` from your Mac. The package includes the Linux
x86_64 executable. Installing it with npm gives the user the `key-chat`
command without a Rust build or a second download.

Use **one Terminal window** for the whole release. Docker Desktop builds
and tests the package. You approve the upload with your npm passkey.

In Terminal, start anywhere inside your `did-chat` checkout. Type `bash`
and press Return once. Then run this block to go to the repository root.

```sh
cd "$(git rev-parse --show-toplevel)"
pwd
ls cli/Cargo.toml scripts/cli_licenses.py
git status --short --branch
git log -1 --oneline
```

Check that the path ends in `/did-chat`. Run the rest of the commands here.
If you already tried to publish, go to [Recovery](#recovery).

### Before you start

- Use an npm account with permission to publish `@oma3/key-chat` and
  [two-factor authentication](https://docs.npmjs.com/configuring-two-factor-authentication/)
  for writes. For the first release, confirm the name and access with the
  `@oma3` admin. Keep login links, tokens and passkeys private.
- Check that you can read both repositories over GitHub SSH and push a tag
  to `signerset/did-chat`. Configure your Git name and email.
- Confirm OMA3 can distribute the [project](../LICENSE), the pinned
  Apache-2.0 provider libraries, both skills and [dependencies](licenses/README.md).
  The build includes the licenses, notices and required sources automatically.

## 1. Set the version

Prepare the version on your release branch. If the release commit already
exists, continue at [step 3](#3-land-the-change-on-main).

### Check that Cargo is available

This block also finds Cargo installed under `.local/rust/` in this checkout.

```sh
cd "$(git rev-parse --show-toplevel)"
if ! command -v cargo >/dev/null && [ -x "$PWD/.local/rust/cargo/bin/cargo" ]; then
  export CARGO_HOME="$PWD/.local/rust/cargo"
  export RUSTUP_HOME="$PWD/.local/rust/rustup"
  export PATH="$CARGO_HOME/bin:$PATH"
fi
if command -v cargo >/dev/null; then
  cargo --version
else
  echo "Cargo unavailable. Follow Rust and Cargo setup in README.md."
fi
```

If no version prints, stop and follow [Rust and Cargo setup](../README.md#rust-and-cargo-setup).

### Choose the release number

Run this command to see which versions are already on npm.

```sh
npm view @oma3/key-chat versions --json --prefer-online --registry=https://registry.npmjs.org/
```

- **First publication.** If npm reports `E404`, confirm [name availability and
  access](#before-you-start) with the organization admin. The first
  planned version is `0.1.0-alpha.1`.
- **Next alpha.** Confirm you own the package. Increase the last number
  to the next unused one. For example, if the highest published alpha is
  `0.1.0-alpha.1`, the next one is `0.1.0-alpha.2`.
- **Stable release.** Use the approved version without the alpha suffix,
  for example `0.1.0`. Check the [stable release requirements](#5-publish-with-your-security-key).

Stop on unexpected registry or permission errors. Never reuse a published version.

### Edit two files

The executable and the npm package each have a version number. They must
match. Open these files in your editor and replace just the text between
the quotes on the indicated lines. Save both files. The example shows
how to prepare **alpha.2** after alpha.1 has been published.

| File | Find | Example after editing |
| --- | --- | --- |
| [`cli/Cargo.toml`](Cargo.toml) | The `version` line under `[package]`, just below `name = "key-chat"` | `version = "0.1.0-alpha.2"` |
| [`cli/npm/package.json`](npm/package.json) | The `"version"` line just below `"name": "@oma3/key-chat"` | `"version": "0.1.0-alpha.2",` |

Keep the comma in the JSON file. If a line already has the intended
version, leave it alone. The top-level `Cargo.toml` sets the version for
other parts of the project. Leave it and the dependency versions unchanged.

For a version-only release, those are the only two manual edits. If this
release also changes a command, flag or output, describe the new behavior in
[`cli/SKILL.md`](SKILL.md) for agents and [`cli/spec.md`](spec.md) for developers.

### Check which copy of did-root-auth the build will use

Key Chat uses sign-in code from a second repository, `did-root-auth`.
Its folder must sit next to `did-chat` in the same parent directory.
[`deploy/did-root-auth.rev`](../deploy/did-root-auth.rev) records the exact
commit to use. **Leave this file alone for a normal CLI release.**

From `did-chat/`, run this read-only check.

```sh
cat deploy/did-root-auth.rev
git -C ../did-root-auth rev-parse HEAD
git -C ../did-root-auth status --short
```

Expect two identical 40-character commit IDs and no file names. If they
match and the folder is clean, continue below. If the folder is missing,
the IDs differ, files are listed or you intend to upgrade the sign-in code,
follow [Set up or update did-root-auth](#set-up-or-update-did-root-auth) first.

### Let Cargo update the lockfile and run the checks

Stay in `did-chat/`. The first Cargo command updates [`Cargo.lock`](../Cargo.lock),
the generated record of package versions used by the build. Never edit it
by hand. The tests check that the executable and npm versions agree.

```sh
(
  set -euo pipefail
  cd "$(git rev-parse --show-toplevel)"
  cargo check -p key-chat
  cargo test --locked -p key-chat
  python3 scripts/cli_licenses.py --inventory | diff -u cli/licenses/reviewed.txt -
  git diff -- cli/Cargo.toml cli/npm/package.json Cargo.lock
  echo "Checks passed. Review the changes before step 2."
)
```

For a version change, expect the same new number in both files and in the
`key-chat` entry in `Cargo.lock`. An unchanged file produces no diff. If the
success message is missing, stop at the failed check. For a license inventory
difference, follow the [license review procedure](licenses/README.md).

## 2. Review and commit

Stage the version changes. Include any other reviewed release changes
separately. For the initial release, check the launcher move, provider pin,
scripts, notices, tests and CI changes too.

```sh
git add -- cli/Cargo.toml cli/npm/package.json Cargo.lock
```

If you deliberately changed `deploy/did-root-auth.rev`, run
`git add -- deploy/did-root-auth.rev` from `did-chat/` as well.

Review the staged files. Confirm the version and provider pin and check for
unrelated changes.

```sh
git status --short --untracked-files=all
git diff --cached --check
git diff --cached
```

Commit the reviewed changes.

```sh
(
  set -euo pipefail
  cd "$(git rev-parse --show-toplevel)"
  version=$(node -p "require('./cli/npm/package.json').version")
  git commit -m "Release @oma3/key-chat ${version:?Missing version}"
)
```

## 3. Land the change on main

Check the commit and its package version.

```sh
git log -1 --oneline --decorate
git show HEAD:cli/npm/package.json | grep '"version"'
```

1. Push the commit through the repository’s normal review process.
2. On GitHub, open the approved release commit on `signerset/did-chat`
   `main`. Copy its **full 40-character SHA**. A squash merge changes the SHA.
3. You can build while CI runs. The publish command checks the
   **Agent CLI and npm packaging** result for this commit automatically.

## 4. Build and test the approved commit

Start Docker Desktop and wait for the engine to start. Keep it running
through step 6. The build works on Apple silicon.

### Check your tools

You need Git with GitHub SSH access to both repositories, Python 3.9+,
Node.js 20+ with npm, curl, OpenSSL and Docker Desktop with Compose and Buildx.
The local tests also use [Rust and Cargo](../README.md#rust-and-cargo-setup)
with rustfmt, Clippy and a C compiler. On macOS, install the Xcode Command
Line Tools if `cc` is missing.

```sh
cd "$(git rev-parse --show-toplevel)"
git --version
python3 --version
node --version
npm --version
curl --version
openssl version
cc --version
docker version
docker compose version
docker buildx version
```

Check that Docker printed a **Server** section. The Mac or Docker engine
may say `arm64`. The build selects `linux/amd64` for the package. If a
command fails, fix that tool before continuing.

### Build the package

Replace `PASTE_FULL_MAIN_SHA` with the 40-character commit ID you saved in
step 3. Use the version from that same commit. Run both lines together.
The second line can take a while on Apple silicon.

```sh
source scripts/cli-release.sh
prepare_key_chat_release PASTE_FULL_MAIN_SHA 0.1.0-alpha.2
```

The [helper](../scripts/cli-release.sh) checks out clean copies of both
repositories, runs the tests and installs the archive in [Docker](../scripts/cli-release.Dockerfile).
It verifies that `key-chat` runs and that repeated setup keeps the same identity.

Wait for **`Ready for inspection`**. Keep Docker Desktop running and leave
the printed release directory in place. The helper saves the version, both
commits and the checksum there in `key-chat.txt`. You don’t need to copy them.

### Inspect the package

Compare the `package/` lines in Terminal with the list below. For
`0.1.0-alpha.2`, you should see exactly these 18 files.

```text
package/LICENSE
package/MPL-SOURCES/as_variant-1.3.0.crate
package/MPL-SOURCES/eyeball-0.8.8.crate
package/MPL-SOURCES/eyeball-im-0.9.1.crate
package/MPL-SOURCES/imbl-7.0.2.crate
package/MPL-SOURCES/imbl-sized-chunks-0.2.0.crate
package/MPL-SOURCES/readlock-0.1.11.crate
package/MPL-SOURCES/readlock-tokio-0.1.6.crate
package/README.md
package/RUST-COPYRIGHT.html
package/SHA256SUMS
package/SKILL.md
package/THIRD_PARTY_NOTICES.txt
package/TROUBLESHOOTING.md
package/bin/key-chat
package/package.json
package/run.cjs
package/skills/key-chat-wake/SKILL.md
```

**Stop if any file is missing or unexpected, or if you see private state
or credentials.** For later releases, check the `MPL-SOURCES/` filenames
and versions against the [reviewed dependencies](licenses/reviewed.txt).

## 5. Publish with your security key

Confirm all required CI checks passed for the commit from step 3.
Investigate any failed job before uploading.

**For an integration-test alpha such as `0.1.0-alpha.1`, continue to sign-in.**
You can test the published package on the intended host afterward.

<details>
<summary>Six checks required before a stable release or production onboarding</summary>

Record the results for the exact version you plan to use.

1. Install on the intended Linux host. Confirm `key-chat` runs and a second
   `init` preserves the same identity.
2. Confirm publisher access and distribution rights. Document how you
   verified the package’s origin and any signing decision.
3. Test denied and approved signup, sign-in and session recovery with the
   same dID, and trust verification without a reset or bypass.
4. Exchange encrypted messages with the approved peer. Check the invitation,
   first message, delayed keys and recovered history.
5. Test crashes during message handling, recovery on a replacement host
   and the host’s time limit for hooks.
6. Get the user’s approval for when the agent may run and reply. Confirm
   how the host protects stored messages and keys.

See [section 9 of the CLI specification](https://github.com/signerset/did-chat/blob/main/cli/spec.md#9-verification-and-release-gates)
for the full acceptance criteria.

</details>

### Sign in

Run both lines. Approve the browser login with your passkey and confirm
the last line shows the npm username authorized to publish this package.

```sh
source scripts/cli-release.sh
login_key_chat_npm
```

### Publish once

**This command publishes to npm, verifies the installation and pushes
the version tag to GitHub.** Check the package name and version before
approving the upload. An alpha uses `alpha`. A stable release uses `latest`.

```sh
publish_key_chat_release
```

## 6. Verify the installation

**This runs automatically.** The command waits for npm to list the version
and channel, downloads the package, compares it with the tested archive,
then installs it in a clean Linux container and runs `key-chat --version`.
A temporary `404` is normal while npm updates.

After the test passes, the command saves two files under
`releases/key-chat/<version>/` in your original checkout.

- The `.tgz` is the installable npm package, including the executable.
- `release.json` lists the version, both commits, Linux target, checksums
  and CI run URL.

The command also puts the record in the annotated `cli-v<version>` tag on
`origin`. Git ignores the local copies. Nothing needs to be committed.

You’re done when you see this line for your version.

```text
Verified @oma3/key-chat@0.1.0-alpha.2: key-chat 0.1.0-alpha.2 runs on Linux x86_64.
```

Give the host the exact version and the [installation instructions](npm/README.md).

---

## Recovery

### Publication or verification stopped

**Do not repeat the upload.** If you attempted to publish and the final
success line is missing, check the error and run the following command.
It retries verification and tagging without uploading to npm.

```sh
verify_key_chat_release
```

Verification checks npm up to 30 times at 10-second intervals. If the
version still does not appear, confirm the upload failed before retrying
publication. Never replace a conflicting archive or tag.

### Terminal closed after the build

From the original `did-chat/` checkout, start Bash as described in
[Start here](#start-here). Use the `Release directory` printed by the
build, the folder containing `key-chat.txt`.

```sh
source scripts/cli-release.sh
key_chat_dir='/absolute/path/printed/in/step-4'
```

After any upload attempt, run `verify_key_chat_release`. If you have never
attempted the upload, resume at [step 5](#5-publish-with-your-security-key).

## Separate maintenance tasks

<details>
<summary>Make a verified alpha the default version with explicit OMA3 approval</summary>

Leave `latest` alone for a normal alpha release. Only run this after step 6
succeeds and OMA3 approves changing the default for unversioned installs.
Keep an existing stable default in place.

```sh
(
  set -euo pipefail
  source scripts/cli-release.sh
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

If this check times out, retry only the `latest` verification.

```sh
( set -euo pipefail; source scripts/cli-release.sh; load_key_chat_release; wait_for_key_chat latest )
```

</details>

### Set up or update did-root-auth

**Only use this section if the [step 1 check](#check-which-copy-of-did-root-auth-the-build-will-use)
failed or this release needs new sign-in code.** Run the commands from
`did-chat/` on your computer.

**If you are deliberately upgrading the sign-in code**, first get the
change reviewed and merged into `signerset/did-root-auth` on GitHub.
Open the resulting commit on `main` and copy its full 40-character ID
(also called the SHA). Replace the single line in `deploy/did-root-auth.rev`
with that ID and save it. For a local folder mismatch, keep the recorded ID.

**If the folder is missing**, this block creates it beside `did-chat/`
and selects the recorded commit. It stops if the folder already exists.

```sh
(
  set -euo pipefail
  test ! -e ../did-root-auth
  git clone --no-checkout git@github.com:signerset/did-root-auth.git ../did-root-auth
  git -C ../did-root-auth switch --detach "$(cat deploy/did-root-auth.rev)"
)
```

**If the folder exists but the IDs differ**, check for work in progress.
If the status check listed files or someone is using this folder, stop
and use a separate pair of checkouts. Otherwise, the following block
switches the existing `did-root-auth` folder to the recorded commit.
It leaves its branches in place and prints the previous branch or commit
so you can return to it later.

```sh
(
  set -euo pipefail
  previous=$(git -C ../did-root-auth rev-parse --abbrev-ref HEAD)
  if [ "$previous" = HEAD ]; then previous=$(git -C ../did-root-auth rev-parse HEAD); fi
  echo "Previous branch or commit: $previous"
  changes=$(git -C ../did-root-auth status --short)
  test -z "$changes" || { echo "Stop. The folder has local changes."; exit 1; }
  git -C ../did-root-auth fetch origin
  git -C ../did-root-auth switch --detach "$(cat deploy/did-root-auth.rev)"
)
```

Repeat the [step 1 check](#check-which-copy-of-did-root-auth-the-build-will-use)
before running Cargo.
