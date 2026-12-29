# Source this file in Bash from the did-chat root. Sourcing it only defines
# functions. Only publish_key_chat_release can upload a package to npm.
# All persistent changes made by preparation stay in a new release directory,
# apart from normal tool caches and the disposable Docker stack.
_key_chat_docker() {
  # Use the local engine even if a remote Buildx builder was selected.
  unset BUILDX_BUILDER
  export DOCKER_BUILDKIT=1
  if [[ "$(uname -s)" = Darwin ]]; then
    export DOCKER_CONTEXT=desktop-linux
  fi
  local endpoint
  endpoint=$(docker context inspect --format '{{.Endpoints.docker.Host}}')
  [[ "$endpoint" = unix://* ]] || { echo "Select a local Docker engine first." >&2; return 1; }
  docker info --format 'Docker ready: {{.ServerVersion}}'
}

_key_chat_sources() {
  local changes
  test "$(git remote get-url origin)" = git@github.com:signerset/did-chat.git
  test "$(git rev-parse HEAD)" = "$sha"
  git merge-base --is-ancestor "$sha" origin/main
  test "$(git -C ../did-root-auth rev-parse HEAD)" = "$provider"
  test "$(cat deploy/did-root-auth.rev)" = "$provider"
  changes=$(git status --porcelain)
  test -z "$changes" || { echo "Release copy of did-chat changed" >&2; return 1; }
  changes=$(git -C ../did-root-auth status --porcelain)
  test -z "$changes" || { echo "Release copy of did-root-auth changed" >&2; return 1; }
  test -f cli/npm/package.json || { echo "Check the SHA. This commit lacks cli/npm/package.json." >&2; return 1; }
  test "$(node -p "require('./cli/npm/package.json').version")" = "$version" || {
    echo "The version does not match the approved commit." >&2
    return 1
  }
  out="$PWD/.local/cli-release"
  tarball="$out/oma3-key-chat-$version.tgz"
  spec="@oma3/key-chat@$version"
  tag="cli-v$version"
  ref="refs/tags/$tag"
  channel=alpha
  if [[ "$version" != *-alpha.* ]]; then channel=latest; fi
}

# Use the same offline Linux installation test before and after publication.
# The container sees only the build output, guides and archive, all read-only.
check_key_chat_install() (
  set -euo pipefail
  _key_chat_docker
  docker run --rm -i --platform linux/amd64 --network none \
    --mount "type=bind,src=$1,dst=/input/key-chat.tgz,readonly" \
    --mount "type=bind,src=$out,dst=/expected,readonly" \
    --mount "type=bind,src=$PWD/cli/skills,dst=/input/skills,readonly" \
    --mount "type=bind,src=$PWD/cli/SKILL.md,dst=/input/SKILL.md,readonly" \
    --mount "type=bind,src=$PWD/cli/TROUBLESHOOTING.md,dst=/input/TROUBLESHOOTING.md,readonly" \
    node:22-bookworm@sha256:a9d1a8d55c021ed343f07bf360b214da01a663c00e1ea1ab925e64b296611a31 \
    bash -s -- "$version" <<'LINUX'
set -euo pipefail
test "$(uname -sm)" = "Linux x86_64"
npm install --offline --ignore-scripts --prefix /tmp/install /input/key-chat.tgz
package=/tmp/install/node_modules/@oma3/key-chat
chat=/tmp/install/node_modules/.bin/key-chat
cmp /input/skills/key-chat-wake/SKILL.md "$package/skills/key-chat-wake/SKILL.md"
cmp /input/SKILL.md "$package/SKILL.md"
cmp /input/TROUBLESHOOTING.md "$package/TROUBLESHOOTING.md"
for item in LICENSE THIRD_PARTY_NOTICES.txt RUST-COPYRIGHT.html MPL-SOURCES; do
  diff -r "/expected/$item" "$package/$item"
done
cmp /expected/key-chat-linux-x86_64 "$package/bin/key-chat"
test "$("$chat" --version)" = "key-chat $1"
"$chat" listen --help
"$chat" --state-dir /tmp/state wait --help | grep -F -- --max-seconds
"$chat" --state-dir /tmp/state init >/tmp/first.json
"$chat" --state-dir /tmp/state init >/tmp/second.json
cmp /tmp/first.json /tmp/second.json
"$chat" --state-dir /tmp/state status
echo "Linux x86_64 installation and identity checks passed"
LINUX
)

_key_chat_build() (
  set -euo pipefail
  local sha=$1 version=$2 provider recipe
  recipe="$PWD/scripts/cli-release.Dockerfile"
  test -f "$recipe" || { echo "Run from the did-chat repository root."; exit 1; }
  _key_chat_docker
  docker compose version
  docker buildx version
  node -e 'if (Number(process.versions.node.split(".")[0]) < 20) throw Error("Node 20+ required")'
  if ! command -v cargo >/dev/null && [[ -x "$PWD/.local/rust/cargo/bin/cargo" ]]; then
    export CARGO_HOME="$PWD/.local/rust/cargo" RUSTUP_HOME="$PWD/.local/rust/rustup"
    export PATH="$CARGO_HOME/bin:$PATH"
  fi
  cargo --version
  cd "$key_chat_dir"
  git clone --no-tags --single-branch --branch main git@github.com:signerset/did-chat.git did-chat
  git -C did-chat merge-base --is-ancestor "$sha" origin/main || {
    echo "The supplied commit is not on signerset/did-chat main." >&2
    exit 1
  }
  git -C did-chat checkout --detach "$sha"
  provider=$(cat did-chat/deploy/did-root-auth.rev)
  [[ "$provider" =~ ^[0-9a-f]{40}$ ]] || { echo "Invalid provider pin"; exit 1; }
  git clone --no-tags --no-checkout git@github.com:signerset/did-root-auth.git did-root-auth
  git -C did-root-auth checkout --detach "$provider"
  cd did-chat
  _key_chat_sources
  cmp LICENSE ../did-root-auth/LICENSE

  # Build before running anything that writes local test state in the clones.
  docker build --platform linux/amd64 --file "$recipe" \
    --output "type=local,dest=$out" "$key_chat_dir"
  test "$(cat "$out/npm-tarball.txt")" = "oma3-key-chat-$version.tgz"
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
  integrity="sha512-$(openssl dgst -sha512 -binary "$tarball" | openssl base64 -A)"
  check_key_chat_install "$tarball"

  # Run Compose on the host. The build container never needs a Docker socket.
  cargo check --locked -p key-chat
  cargo fmt --all -- --check
  cargo test --locked -p key-chat
  cargo clippy --locked -p key-chat --all-targets -- -D warnings
  cargo clippy --locked -p key-chat --features test-stack --all-targets -- -D warnings
  python3 scripts/cli_licenses.py --inventory | diff -u cli/licenses/reviewed.txt -
  python3 scripts/check-cli-stack
  _key_chat_sources
  test "$integrity" = "sha512-$(openssl dgst -sha512 -binary "$tarball" | openssl base64 -A)"
  tar -tzf "$tarball" | sort
  printf '%s %s %s %s\n' "$version" "$sha" "$provider" "$integrity" > ../key-chat.txt
  printf 'Ready for inspection: %s\nRelease directory: %s\n' "$tarball" "$key_chat_dir"
)

prepare_key_chat_release() {
  if [[ ! "${1:-}" =~ ^[0-9a-f]{40}$ || ! "${2:-}" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-alpha\.[0-9]+)?$ ]]; then
    echo "Supply the full 40-character main SHA and the exact version from step 3." >&2
    return 1
  fi
  key_chat_dir=$(mktemp -d "$HOME/key-chat-release.XXXXXXXX") || return 1
  printf 'Release directory: %s\n' "$key_chat_dir"
  _key_chat_build "$1" "$2"
}

# Call in a subshell with set -euo pipefail. Read the saved values as data.
load_key_chat_release() {
  cd "${key_chat_dir:?Restore the release directory from step 4}/did-chat"
  read -r version sha provider integrity < ../key-chat.txt
  [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-alpha\.[0-9]+)?$ ]] || return 1
  [[ "$sha" =~ ^[0-9a-f]{40}$ && "$provider" =~ ^[0-9a-f]{40}$ ]] || return 1
  _key_chat_sources
  test -f "$tarball"
  test "$integrity" = "sha512-$(openssl dgst -sha512 -binary "$tarball" | openssl base64 -A)" || {
    echo "The tested archive has changed. Stop and investigate." >&2
    return 1
  }
  test "$(npm config get registry)" = https://registry.npmjs.org/ || {
    echo "Check the default npm registry" >&2
    return 1
  }
  scope_registry=$(npm config get @oma3:registry)
  [[ "$scope_registry" = undefined || "$scope_registry" = https://registry.npmjs.org/ ]] || {
    echo "Check the @oma3 registry override" >&2
    return 1
  }
  printf '%s (%s) from %s\n' "$spec" "$channel" "$sha"
}

login_key_chat_npm() (
  set -euo pipefail
  load_key_chat_release
  npm login --auth-type=web --registry=https://registry.npmjs.org/
  npm whoami --registry=https://registry.npmjs.org/
)

# Use the packaging run on main for this exact source revision.
_key_chat_ci() {
  curl --fail --silent --show-error --max-time 30 \
    "https://api.github.com/repos/signerset/did-chat/actions/workflows/cli.yml/runs?branch=main&event=push&head_sha=$sha" |
    node -e '
      const runs = JSON.parse(require("fs").readFileSync(0, "utf8")).workflow_runs
      const run = runs.find(r => r.head_sha === process.argv[1] &&
        r.head_branch === "main" && r.event === "push" && r.conclusion === "success")
      if (!run || !Number.isSafeInteger(run.id)) {
        console.error("No successful CLI packaging run on main for " + process.argv[1])
        process.exit(1)
      }
      console.log("https://github.com/signerset/did-chat/actions/runs/" + run.id)
    ' "$sha"
}

check_key_chat_upload() {
  local existing result
  git fetch --no-tags origin main
  git merge-base --is-ancestor "$sha" FETCH_HEAD
  existing=$(git ls-remote --refs origin "$ref")
  test -z "$existing" || { echo "Remote tag already exists: $tag"; return 1; }
  if git show-ref --verify --quiet "$ref"; then echo "Tag already exists: $tag"; return 1; fi
  if result=$(npm view "$spec" version --prefer-online --registry=https://registry.npmjs.org/ 2>&1); then
    echo "$spec is already published. Run verify_key_chat_release."
    return 1
  fi
  [[ "$result" == *E404* ]] || { printf '%s\n' "$result" >&2; return 1; }
}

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
  echo "Verification timed out. Check the registry and run verify_key_chat_release." >&2
  return 1
}

verify_key_chat_download() (
  set -euo pipefail
  local tmp downloaded
  wait_for_key_chat "$channel"
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  npm pack "$spec" --ignore-scripts --prefer-online --registry=https://registry.npmjs.org/ \
    --cache "$tmp/cache" --pack-destination "$tmp"
  downloaded="$tmp/oma3-key-chat-$version.tgz"
  cmp "$tarball" "$downloaded"
  check_key_chat_install "$downloaded"
)

# Keep the exact, installable npm archive locally. The Git tag carries its
# record, so no generated binary or follow-up commit goes into main.
_archive_key_chat_release() {
  node - "$archive_dir" "$tarball" "$spec" "$integrity" "$sha" "$provider" "$ci_url" <<'JS'
const fs = require("node:fs")
const path = require("node:path")
const crypto = require("node:crypto")
const [dir, file, spec, integrity, source, provider, ci] = process.argv.slice(2)
const build = path.dirname(file)
const provenance = JSON.parse(fs.readFileSync(path.join(build, "provenance.json"), "utf8"))
const sha256 = crypto.createHash("sha256")
  .update(fs.readFileSync(path.join(build, "key-chat-linux-x86_64"))).digest("hex")
if (provenance.source !== source || provenance.provider !== provider ||
    provenance.target !== "x86_64-unknown-linux-gnu" || provenance.sha256 !== sha256)
  throw Error("Build information does not match the tested executable")
const archive = fs.readFileSync(file)
if ("sha512-" + crypto.createHash("sha512").update(archive).digest("base64") !== integrity)
  throw Error("The tested archive changed")
const record = {package: spec, source, provider, target: provenance.target, sha256, integrity, ci}
fs.mkdirSync(dir, {recursive: true})
function save(name, bytes) {
  const dest = path.join(dir, name)
  try {
    fs.writeFileSync(dest, bytes, {flag: "wx"})
  } catch (e) {
    if (e.code !== "EEXIST" || !fs.lstatSync(dest).isFile() || !fs.readFileSync(dest).equals(bytes))
      throw e
  }
}
save(path.basename(file), archive)
save("release.json", Buffer.from(JSON.stringify(record, null, 2) + "\n"))
JS
}

prepare_key_chat_tag() {
  local message
  message=$(printf '%s %s\n\n' "$spec" "$integrity"; cat "$archive_dir/release.json")
  remote=$(git ls-remote --refs origin "$ref")
  if [[ -n "$remote" ]]; then
    git fetch --no-tags origin "$ref:$ref"
  elif ! git show-ref --verify --quiet "$ref"; then
    git tag -a "$tag" "$sha" -m "$message"
  fi
  test "$(git cat-file -t "$ref")" = tag
  test "$(git rev-parse "$ref^{commit}")" = "$sha"
  test "$(git for-each-ref --format='%(contents)' "$ref")" = "$message"
}

_finish_key_chat_release() {
  local archive_dir="$release_root/releases/key-chat/$version" remote
  verify_key_chat_download
  _archive_key_chat_release
  prepare_key_chat_tag
  if [[ -z "$remote" ]]; then git push origin "$ref"; fi
  test "$(git ls-remote origin "$ref^{}" | cut -f1)" = "$sha"
  cp ../key-chat.txt ../verified.txt
  echo "Release files: $archive_dir"
  echo "Verified $spec: key-chat $version runs on Linux x86_64."
}

# Each public entry point reloads and checks the exact archive from step 4.
# Keep the caller in the original checkout even if a check fails.
publish_key_chat_release() (
  set -euo pipefail
  local release_root="$PWD" ci_url
  load_key_chat_release
  check_key_chat_upload
  ci_url=$(_key_chat_ci)
  printf '%s\n' "$ci_url" > ../cli-run.txt
  if ! npm publish "$tarball" --access public --tag "$channel" --registry=https://registry.npmjs.org/; then
    echo "npm did not confirm the upload. Checking the registry without uploading again." >&2
  fi
  _finish_key_chat_release
)

verify_key_chat_release() (
  set -euo pipefail
  local release_root="$PWD" ci_url
  load_key_chat_release
  if [[ -f ../cli-run.txt ]]; then
    read -r ci_url < ../cli-run.txt
    [[ "$ci_url" =~ ^https://github\.com/signerset/did-chat/actions/runs/[0-9]+$ ]]
  else
    ci_url=$(_key_chat_ci)
  fi
  _finish_key_chat_release
)
