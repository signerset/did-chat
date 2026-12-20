# Matrix deployment

The homeserver bundle uses stock upstream OIDC for development. The operator supplies the permanent server name, TLS credentials and the private service settings. The app-side Sygnal instance has its own push credentials and deployment lifecycle.

The exact upstream pins are in `images.json`. Sygnal v0.15.1 retains the Apache-2.0 licence specified by the MVP. Synapse's image provenance identifies revision `0adca7d1f768f45edf9452e423d32e46d4688767`. MAS's OCI revision label identifies `05745b278d52a4cde1ac6396272f84be875159c3`.

`deploy/package-source .local/recipient-source` retrieves and verifies the full unmodified Synapse and MAS release sources. Keep both archives and `manifest.json` with the corresponding mirrored images. Provide the files to each recipient with the images and link to the same versioned files from the service's source-access page. Mirror population, recipient access and the project's own distribution licence are operator gates.

Back up the three PostgreSQL databases, provider-private volume (subject generation and token signing keys), Synapse media and signing key, MAS encryption/signing secrets, and private service configuration as one recoverable deployment. Quiesce writes or take coordinated snapshots before copying. Retain the original account reservations, enrollment tombstones, stored subjects and grant records. Restore that set together in isolation and check existing subjects and user IDs before returning the service to traffic. Treat backup retention independently from message expiry.

The [secrets inventory and rotation procedures](secrets.md) cover the homeserver, provider, decision service and app-operated push gateway.

Fresh staging uses the production signup flow. From the first request, did-login consults the operator’s AuthZEN decision service for every new account. The [issuer-invitation test](#optional-issuer-mode-test) is a separate fixture. Existing installations can [prepare and register the caller while invitations still work](#register-the-caller-before-switching) ahead of the [upgrade](#upgrade-a-running-homeserver) and [one-way admission switch](#switch-to-decision-based-signup).

## Start a staging homeserver on Debian

Use a fresh VM or isolated Docker host, a staging-only server identity and clean client profiles. Arrange an authorized staging decision endpoint, a client that can sign up without an invitation, and an offline backup custodian. Keep the decision policy closed to new DIDs until the backup has been restored and checked in step 5. Stock MAS still fails production requirements I1-19 and I1-23. The commands assume Debian, a local Docker Engine, and a deployment user who can use Docker **without sudo**. [Stock MAS results](../docs/research/i1-stock-mas.md)

Install the [backup tools and prepare the offline recipient](secrets.md#post-quantum-backup-recipient) before provisioning. **Before starting**, check the tools, daemon access and available build space as the deployment user. Run the parenthesized blocks as written. An error stops the block and leaves the SSH shell open.

```sh
(
  set -eu
  for tool in docker python3 openssl git curl certbot age; do
    command -v "$tool" || { echo "Install $tool before continuing." >&2; exit 1; }
  done
  docker info --format 'Docker Engine {{.ServerVersion}}' ||
    { echo 'Enable Docker daemon access for this user, reconnect, and retry without sudo.' >&2; exit 1; }
  docker compose version
  docker compose up --help | grep -q -- '--wait ' ||
    { echo 'Install a Compose version with up --wait support.' >&2; exit 1; }
  docker buildx version
  python3 --version
  openssl version
  case "$(openssl version)" in
    "OpenSSL 3."*) ;;
    *) echo 'Install OpenSSL 3 before continuing.' >&2; exit 1 ;;
  esac
  age --version
  certbot --version
  free -h
  df -h /var/lib
  docker info --format 'Docker data directory: {{.DockerRootDir}}'
  docker system df
)
```

Use Compose v2 with `up --wait`, Buildx, Python 3 and OpenSSL 3. If access is managed through the `docker` group, an administrator grants membership and the user starts a new login session. Ensure Docker starts at boot (`systemctl is-enabled docker` on a standard Debian Engine installation).

A staging VM with **2 vCPUs, 4 GB of RAM and 4 GB of swap** successfully built both did-login (step 2) and the standalone issuer-test client. Build one image at a time. For a cold build on a small VM, budget about 30 GiB free on Docker's filesystem and an hour or more as planning estimates. Peak memory use, disk use and elapsed build time are still unmeasured. Check the filesystem containing the Docker data directory if it is on a separate mount. A persistent terminal session such as `tmux` lets you reconnect to a running build.

With read access to both repositories, install the checkouts once. Select the did-chat release you intend to run before checking out its pinned provider revision.

```sh
(
  set -eu
  sudo install -d -m 755 -o "$(id -u)" -g "$(id -g)" /opt/did-chat /opt/did-root-auth
  git clone https://github.com/signerset/did-chat.git /opt/did-chat
  git clone https://github.com/signerset/did-root-auth.git /opt/did-root-auth
)
```

### Session setup

Run this block at the start of each SSH session on the VM, including after a disconnect. It restores the working directory, storage path and Compose shortcut. The project name and files are the same for every operation.

```sh
cd /opt/did-chat
export STATE=/var/lib/did-chat-bundle
dc() { docker compose -p did-chat --env-file "$STATE/bundle/compose.env" -f /opt/did-chat/deploy/compose.yaml -f /opt/did-chat/deploy/compose.certbot.yaml "$@"; }
```

### 1. Choose the identity, storage and certificate

The permanent server name appears in every Matrix user ID. Point that name and its `matrix.`, `mas.` and `op.` names to the staging VM and allow inbound TCP 443. Run this block **once for a new installation**. It checks the state directory, project containers and volumes before writing anything. If a prior installation is present, use a clean host for this run. Preserve the old instance separately if you need it for an upgrade rehearsal. Use distinct DNS names if both will be reachable. Reusing a staging name for a fresh installation requires an approved cutover with the old server isolated and fresh client profiles. After a disconnect, resume the current installation at its last completed step.

```sh
(
  set -eu
  projects=$(docker ps -aq --filter label=com.docker.compose.project=did-chat)
  volumes=$(docker volume ls -q)
  if [ -e "$STATE" ] || [ -n "$projects" ] || printf '%s\n' "$volumes" | grep -Eq '^did-chat_(pgdata|provider_private)$'; then
    echo 'Existing deployment state found. Use a clean staging host.' >&2
    exit 1
  fi
  printf 'Permanent staging Matrix server DNS name: '
  IFS= read -r site
  python3 -c 'import re,sys; s=sys.argv[1]; sys.exit(0 if len(s)<=253 and "." in s and all(re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", x) for x in s.split(".")) else "Invalid bare DNS name")' "$site"
  sudo install -d -m 700 -o "$(id -u)" -g "$(id -g)" "$STATE"
  printf '%s\n' "$site" > "$STATE/server-name"
)
```

For a new public certificate, the following standalone HTTP-01 example requests one certificate with all four names and the exact lineage name the bundle mounts. Allow inbound TCP 80 to the VM for issuance **and future renewals**. Certbot needs that port free each time. The bundle listens on 443. If port 80 is unavailable, use your DNS provider's automated Certbot DNS-01 plugin with the same `--cert-name` and four names. A webroot inside the bundle cannot answer HTTP-01. [Certbot certificate and renewal guide](https://eff-certbot.readthedocs.io/en/stable/using.html)

```sh
(
  set -eu
  site=$(cat "$STATE/server-name")
  sudo certbot certonly --standalone --cert-name "$site" \
    -d "$site" -d "matrix.$site" -d "mas.$site" -d "op.$site"
)
```

If you already have that certificate, skip issuance. In either case run `sudo certbot certificates`. Check that all four names are listed and the full chain and key are at `/etc/letsencrypt/live/<server-name>/fullchain.pem` and `privkey.pem`. Check your Certbot installation's renewal timer or scheduler.

### 2. Build did-login and package the release source

On the first install, select the qualified revision with `git -C /opt/did-root-auth checkout --detach "$(cat deploy/did-root-auth.rev)"`. Use a clean provider checkout. The build reports a wrong revision or a dirty tree before invoking Docker.

```sh
(
  set -eu
  revision=$(cat deploy/did-root-auth.rev)
  actual=$(git -C /opt/did-root-auth rev-parse HEAD)
  changes=$(git -C /opt/did-root-auth status --porcelain)
  [ "$actual" = "$revision" ] || { echo "Expected did-root-auth $revision, found $actual." >&2; exit 1; }
  [ -z "$changes" ] || { echo 'did-root-auth has local changes. Use a clean checkout.' >&2; exit 1; }
  docker buildx build --load -t "did-login:$revision" -f /opt/did-root-auth/deploy/Dockerfile /opt/did-root-auth
  docker image inspect --format '{{.Id}}' "did-login:$revision"
)
```

After reconnecting, `docker image inspect --format '{{.Id}}' "did-login:$(cat deploy/did-root-auth.rev)"` recovers the immutable local image ID. If it succeeds, continue with the source command. If the build was interrupted before the tag was created, rerun the build block to reuse its cache. With an already rendered bundle, `( . "$STATE/bundle/compose.env" && docker image inspect --format '{{.Id}}' "$DID_LOGIN_IMAGE" )` retrieves the installed local image ID even if the original tag was `did-login:staging`. For a build made under the older tag before rendering, inspect `did-login:staging` and, if it was built from this release’s qualified revision, tag that image ID as `did-login:$(cat deploy/did-root-auth.rev)` for step 3.

```sh
deploy/package-source "$STATE/source/$(git rev-parse HEAD)"
```

The remaining steps use `--local-images` to run the local provider and pull the other images at their upstream pins.

<details>
<summary>Registry release alternative for members operating a mirror</summary>

The release job needs registry access, `IMAGE_MIRROR` and `TARGET_PLATFORM`. Build from the qualified checkout, publish the versioned image and save its registry manifest digest.

```sh
(
  set -eu
  version=$(cat deploy/did-root-auth.rev)
  actual=$(git -C /opt/did-root-auth rev-parse HEAD)
  changes=$(git -C /opt/did-root-auth status --porcelain)
  [ "$actual" = "$version" ] || { echo "Expected did-root-auth $version, found $actual." >&2; exit 1; }
  [ -z "$changes" ] || { echo 'Use a clean did-root-auth checkout.' >&2; exit 1; }
  ref="$IMAGE_MIRROR/did-login:$version"
  docker buildx build --platform "$TARGET_PLATFORM" -t "$ref" --push --metadata-file "$STATE/provider-build.json" -f /opt/did-root-auth/deploy/Dockerfile /opt/did-root-auth
  digest=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["containerimage.digest"])' "$STATE/provider-build.json")
  printf '%s@%s\n' "$ref" "$digest" > "$STATE/provider-ref"
)
```

Mirror the other pinned images too. Supply the saved reference to the deployment. In the render block in step 3, replace the local image lookup with `DID_LOGIN_IMAGE=$(cat "$STATE/provider-ref")`, export `IMAGE_MIRROR` and omit `--local-images`.

</details>

### 3. Prepare credentials once, then render

On the staging VM, generate a dedicated Ed25519 caller key and prepare the evaluation profile. Use the exact HTTPS endpoint supplied by the decision-service operator. For a private decision-service CA, enter the path to its verified PEM root at the second prompt. A blank answer uses system trust roots.

```sh
(
  set -eu
  umask 077
  test ! -e "$STATE/private" || { echo 'Settings already exist. Resume with the saved caller and settings.' >&2; exit 1; }
  printf 'Exact staging AuthZEN evaluation URL: '
  IFS= read -r url
  printf 'Decision-service CA file (press Return for public TLS): '
  IFS= read -r ca
  key=$(mktemp "$STATE/caller.XXXXXX")
  trap 'rm -f "$key"' EXIT
  openssl genpkey -algorithm ED25519 -out "$key"
  set -- --evaluation-url "$url" --caller-key "$key"
  if [ -n "$ca" ]; then set -- "$@" --evaluation-ca "$ca"; fi
  deploy/operator prepare --private-settings "$STATE/private" --server-name "$(cat "$STATE/server-name")" "$@" > "$STATE/evaluation-caller.txt"
  cat "$STATE/evaluation-caller.txt"
)
```

Register the **public caller DID** in `$STATE/evaluation-caller.txt` with the decision-service operator for action `signup`, resource type `siwk-provider` and resource ID `https://op.<server-name>` at that exact endpoint. This authorizes did-login to ask for decisions. Eligibility of each applicant’s signup DID is a separate policy decision. The caller’s private key stays in `$STATE/private/evaluation/caller.pem`. On reconnect, reuse the saved settings and public DID.

Preparation generates new staging database passwords, MAS encryption and signing keys, service secrets and the provider operator credential. Synapse and did-login initialize their own signing keys and did-login’s subject secret in fresh storage. Keep these credentials specific to this installation.

The operator-owned `$STATE/private/render-policy.json` holds the messaging service DID, backend subnet, trusted proxy CIDRs, all three ingress limits, federation members, retention window and purge interval. Review it before the first render and back it up with the private settings. Each value is a JSON string. Empty proxy and federation lists trust no proxies and allow no federation members. An empty purge interval uses the Synapse default schedule. For manually prepared private settings on a new installation, copy the [default policy](render-policy.default.json) into the private directory as `render-policy.json` with mode 0600, then edit it.

For clients that register personal or sponsored signup permission, set `MESSAGING_SERVICE_DID` in that file to the exact **service DID** assigned to this provider in the decision service's registry. Use a lowercase domain such as `did:web:messaging.example.org` without a path or port. Ask the registry operator for the value. The `did:jwk` printed in step 3 identifies the caller key and can rotate independently. Leave the setting empty only when clients do not need service discovery. See [Messaging service discovery](#messaging-service-discovery) for existing installations.

Edit the file for deliberate policy changes and re-render. The ordinary render command also accepts explicitly set policy environment variables, validates them and saves the changed values. Unsetting a variable in the shell preserves its saved value. The upgrade command below uses `--saved-policy` to reject conflicting shell values.

```sh
(
  set -eu
  SERVER_NAME=$(cat "$STATE/server-name")
  DID_LOGIN_IMAGE=$(docker image inspect --format '{{.Id}}' "did-login:$(cat deploy/did-root-auth.rev)")
  export SERVER_NAME DID_LOGIN_IMAGE
  deploy/render --certbot --local-images --private-settings "$STATE/private" --output "$STATE/bundle" --source-dir "$STATE/source/$(git rev-parse HEAD)"
)
```

### 4. Start, initialize and check the public endpoints

Initialization publishes and activates an RS256 key and registers MAS through did-login's private listener. It can be rerun with the same settings.

```sh
(
  set -eu
  dc config --quiet
  dc up -d --wait
  deploy/operator initialize --env-file "$STATE/bundle/compose.env" --private-settings "$STATE/private"
  dc ps
)
```

Check the public endpoints from a machine that can reach all four public names. To check from the VM, run the following command.

```sh
( set -eu; . "$STATE/bundle/compose.env"; deploy/check-public "$SERVER_NAME" )
```

If the VM cannot connect back to its own public address, run `deploy/check-public` from another network with the bare server name as its argument. Expect an `OK` line for each URL and exit status zero. This checks certificate trust and hostnames on all four public names, Matrix discovery, the published RS256 key, MAS metadata and HTTP 404 on the three admin routes. Clients discover the provider at `org.oma3.chat.did_login` on `https://matrix.<server-name>`. The sign-in and message check follows in step 5.

Initialization defaults to Compose project `did-chat`. For a different project, pass `--project-name NAME` and use the same `-p NAME` for Compose and the renewal hook. Public certificates use each image's built-in roots. For a private PKI, provide the shared root in PEM format at `private/mas/ca.pem` before rendering and configure the checking machine's trust store. For operator-managed TLS files, omit `--certbot` and the Certbot Compose override and place the full chain and key at `private/tls/cert.pem` and `private/tls/key.pem`.

#### Messaging service discovery

Both the bare server name and the Matrix host serve `/.well-known/matrix/client`. Under `org.oma3.chat.did_login`, clients read `service_did` and `base_url`, then verify the provider's OpenID issuer as specified in [§13.6](../docs/features/mvp/spec.md#136-discovery). No decision endpoint or caller key is published here. The public DID can be advertised while the provider still requires invitations. Publishing it does not switch admission or grant signup.

**Existing installations.** A policy from before this field was introduced still works and omits the DID. After upgrading the deployment scripts, add `"MESSAGING_SERVICE_DID": "did:web:messaging.example.org"` to `$STATE/private/render-policy.json`, substituting the registered value. When the file is absent, follow the [first upgrade procedure](#upgrade-a-running-homeserver) before editing. Use [Session setup](#session-setup), then run this block for the walkthrough's Certbot and local-image profile. It reuses the installed settings and the running proxy's mounted directory.

```sh
(
  set -eu
  . "$STATE/bundle/compose.env"
  export SERVER_NAME DID_LOGIN_IMAGE
  deploy/render --saved-policy --certbot --local-images --private-settings "$PRIVATE_SETTINGS" --output "$OUTPUT" --source-dir "$SOURCE_DIR"
)
```

**Verify fresh and upgraded installations.** From a checkout of this release, run the following with the bare server name and the exact service DID from the registry. Replace both examples. The check requires the same DID on both discovery URLs and verifies the provider's issuer. Keep the same DID when rotating caller keys.

```sh
deploy/check-public chat.example.org --service-did did:web:messaging.example.org
```

### 5. Test sign-in, encrypted messaging and logout

#### Verify recovery before opening signup

Confirm `dc exec -T op printenv DID_LOGIN_SIGNUP_MODES` prints exactly `evaluation`. Keep signup closed at the decision service. Follow the [subject-secret baseline and post-quantum restore procedure](secrets.md#subject-secret-baseline) for this new generation. Record the independent check, encrypt the separate secret copy and coordinated deployment backup, and verify both on an isolated restore. Proceed when both checks pass and the restored deployment can start with its saved settings. Record the backup IDs and result without recording secrets.

#### Verify AuthZEN onboarding

From outside the VM, use the intended application or agent with a fresh staging profile. Its signed signup must omit `admission`. The standalone `check-homeserver` client consumes issuer invitations and belongs to the [separate issuer test](#optional-issuer-mode-test). If the intended client only accepts invitations or its eligibility-registration flow is unavailable, record that client as blocked and keep evaluation enabled.

1. Submit a signed signup for a fresh DID the decision service denies. Confirm `403 signup_closed` and no account created. For an agent that automatically retries, cancel that attempt while the DID is still denied.
2. Use the intended onboarding flow for two eligible test identities, each with its own new signup DID. Confirm the real decision service approves each DID for this issuer, both signups complete and the clients receive distinct Matrix user IDs. Exchange a message in an encrypted room and confirm the recipient decrypts it.
3. With a disposable enrollment, verify its MAS refresh token works, remove the enrollment through another authorized key and confirm the latest retained refresh token gets `invalid_grant` after logout delivery. The other account should still sync. Record the client and server revisions and sanitized results.
4. Keep a working test account, its device store and the encrypted room for the **next** release. Record its full Matrix user and device IDs. A later upgrade rehearsal checks that the same device can sign in and read the earlier message. Fresh provisioning ends independently of that rehearsal.

### 6. Install and test the renewal hook

If you reconnected to the VM, run [Session setup](#session-setup) first. The Certbot override mounts this lineage's live and archive directories read-only so nginx sees renewed symlinks. Paste the entire block to write the hook file and make it executable. The quoted heredoc keeps the hook's commands inside the file.

```sh
sudo install -d -m 0755 /etc/letsencrypt/renewal-hooks/deploy
sudo tee /etc/letsencrypt/renewal-hooks/deploy/70-did-chat >/dev/null <<'HOOK'
#!/bin/sh
set -eu
state=/var/lib/did-chat-bundle
site=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["server_name"])' "$state/bundle/synapse/synapse.json")
[ "${RENEWED_LINEAGE:-}" = "/etc/letsencrypt/live/$site" ] || exit 0
cd /opt/did-chat
dc() { docker compose -p did-chat --env-file "$state/bundle/compose.env" -f deploy/compose.yaml -f deploy/compose.certbot.yaml "$@"; }
dc exec -T tls nginx -t -c /config/nginx.conf
dc exec -T tls nginx -c /config/nginx.conf -s reload
HOOK
sudo chmod 0755 /etc/letsencrypt/renewal-hooks/deploy/70-did-chat
```

With the bundle running, test the installed hook and then rehearse renewal for this lineage. The dry run uses Let's Encrypt's test service. With `--run-deploy-hooks`, Certbot reloads the current live certificate after successful validation.

```sh
(
  set -eu
  . "$STATE/bundle/compose.env"
  sudo env RENEWED_LINEAGE="/etc/letsencrypt/live/$SERVER_NAME" /etc/letsencrypt/renewal-hooks/deploy/70-did-chat
  sudo certbot renew --cert-name "$SERVER_NAME" --dry-run --run-deploy-hooks
)
```

Repeat the public endpoint check from step 4 on a network that can reach the server. For manually managed certificates, replace both files in their mounted directory. After replacing those files, run `dc exec -T tls nginx -t -c /config/nginx.conf` and `dc exec -T tls nginx -c /config/nginx.conf -s reload`. For a new release, follow [Upgrade a running homeserver](#upgrade-a-running-homeserver).

All five homeserver services use Docker's `unless-stopped` restart policy. After the next VM reboot, run [Session setup](#session-setup), then `dc ps` and the public endpoint check from step 4. Services deliberately stopped remain stopped until you start them again. [Docker restart policies](https://docs.docker.com/engine/containers/start-containers-automatically/)

The same Compose file defines every homeserver service. Only the reverse proxy publishes a port. The deployment publishes matching source at `/source/manifest.json` and the archive paths listed there. Before using the separate app-side `deploy/sygnal.yaml`, render the app-specific settings shown in `sygnal-config.json.example` to `$PUSH_SETTINGS/sygnal.json` and provision the APNs key in that directory. The app-side operator supplies TLS termination for Sygnal's loopback listener.

## Optional issuer-mode test

Use this profile on a separate test installation or an existing issuer-mode staging server. For a new issuer fixture, substitute the following preparation for step 3’s evaluation setup and continue with the ordinary render and initialization. Establish and verify its own backup before admitting test accounts.

```sh
deploy/operator prepare --private-settings "$STATE/private" --server-name "$(cat "$STATE/server-name")" --test-accounts 25
```

This staging issuer can admit up to 25 accounts. Its Ed25519 private key stays outside every service mount. For an independently managed **staging or test** issuer, use `--trusted-issuers /secure/issuers.json` in place of `--test-accounts`. Obtain the public key and issuer identifier from the authority that signs admission JWTs, agree its key ID and quota, and supply a JSON array with `issuer`, `kid`, `alg` (`EdDSA` or `ES256`), `public_pem` and positive `limit`. The authority keeps its signing key.

This two-account test requires issuer-mode staging or test accounts. For the issuer test, use a workstation on another network to exercise the same public path as an app, or use the VM if its network routes traffic back to its public address. Both paths use the same client, public CA roots and two single-use invitations. Each invitation expires four minutes after issuance. Build the client before issuing either invitation. With an independent test issuer, pipe two fresh JWTs from that issuer to the client instead.

### From another network

The workstation needs Git, Python 3, Docker with Buildx, and SSH access as the VM’s deployment user. Start in a dedicated, clean did-chat checkout with a clean did-root-auth checkout beside it at `../did-root-auth`. The block selects the VM checkout’s release and its pinned provider on the workstation. Run it after the VM is serving that release. A local Docker builder can build and run the client on an arm64 Mac.

```sh
(
  set -eu
  printf 'Deployment SSH destination (user@host or SSH alias): '
  IFS= read -r host
  release=$(ssh -nT "$host" 'git -C /opt/did-chat rev-parse HEAD')
  site=$(ssh -nT "$host" '. /var/lib/did-chat-bundle/bundle/compose.env && printf "%s\n" "$SERVER_NAME"')
  for repo in . ../did-root-auth; do
    changes=$(git -C "$repo" status --porcelain)
    [ -z "$changes" ] || { echo "Use a clean checkout at $repo." >&2; exit 1; }
    git -C "$repo" fetch origin
  done
  git checkout --detach "$release"
  git -C ../did-root-auth checkout --detach "$(cat deploy/did-root-auth.rev)"
  deploy/check-public "$site"
  docker buildx build --load --build-context provider=../did-root-auth -f deploy/check-client.Dockerfile -t "did-chat-check:$release" .
  ssh -nT "$host" '
    set -eu
    . /var/lib/did-chat-bundle/bundle/compose.env
    /opt/did-chat/deploy/operator invite --private-settings "$PRIVATE_SETTINGS"
    /opt/did-chat/deploy/operator invite --private-settings "$PRIVATE_SETTINGS"
  ' | docker run --rm -i "did-chat-check:$release" "$site"
)
```

SSH streams both invitations from the VM into the client’s standard input. The admission key stays on the VM. For a native build, pipe the same SSH output to `target/debug/examples/check-homeserver "$site"`. An earlier client build can also test compatibility across an upgrade. Record the did-chat and did-root-auth revisions for the client and server separately. To retry after expiration, use fresh invitations.

### From the VM

Run [Session setup](#session-setup) in a fresh SSH session. Use the provider checkout from step 2. This block takes the server name and private directory from the running deployment’s rendered settings.

```sh
(
  set -eu
  . "$STATE/bundle/compose.env"
  docker buildx build --load --build-context provider=/opt/did-root-auth -f deploy/check-client.Dockerfile -t did-chat-check:local .
  { deploy/operator invite --private-settings "$PRIVATE_SETTINGS" && deploy/operator invite --private-settings "$PRIVATE_SETTINGS"; } |
    docker run --rm -i did-chat-check:local "$SERVER_NAME"
)
```

### Expected result

From either location, a successful test prints both lines and exits zero.

```text
Two accounts signed in and the recipient decrypted the sender's message.
After key removal, MAS rejected the retained refresh token with invalid_grant.
```

The client also checks that Synapse stored the encrypted event and that the refresh token worked before key removal. It keeps the latest token after each rotation. This completes the hosted sign-in test. Both accounts persist and count toward the issuer quota. The container discards its temporary device keys on exit.

### Issue a staging invitation for a phone

For first signup on an issuer-mode staging server, prepare the messaging key in the native app and copy the full public `did:jwk:` it displays. Preserve its case. On the VM, run [Session setup](#session-setup), then paste the DID when prompted. This command uses the local issuer created by `deploy/operator prepare --test-accounts`.

```sh
(
  set -eu
  . "$STATE/bundle/compose.env"
  printf 'Signup DID displayed by the app: '
  IFS= read -r signup_did
  deploy/operator invite --private-settings "$PRIVATE_SETTINGS" --subject "$signup_did"
)
```

Give the printed JWT privately to the tester. Paste it into the app’s staging invitation field and submit within four minutes. The signed `sub` claim binds the invitation to that exact key. If the token expires, issue a fresh one for the same DID. A returning account uses **Resume** with its existing key and store.

If an independent issuer manages admission, ask it to set `sub` to the same public DID. The standalone two-account check above generates its keys after it reads the invitations, so its commands omit `--subject` and issue single-use tokens without that claim.

## Upgrade a running homeserver

For a rehearsal, use an isolated copy of an existing installation with a known account, device store and room. At the end, verify that the original device can read its pre-upgrade message.

Open a fresh SSH session as the original deployment user and run [Session setup](#session-setup). Schedule a short service interruption. Record the running did-chat revision and provider image ID, retain the release’s source archives for its recipients, and take the coordinated backup described above, including the existing private and rendered settings. Keep the same Compose project, server name, databases and volumes. Use the existing admission and signing keys throughout the upgrade.

For an existing installation without a subject-secret baseline, record it from the verified running generation at this coordinated backup. Make the independent offline copy and compare it with the trusted check before the upgrade. See [Subject secret baseline](secrets.md#subject-secret-baseline).

**Select the release.** For a deployment tracking a release branch, fast-forward its clean checkout:

```sh
(
  set -eu
  changes=$(git status --porcelain)
  [ -z "$changes" ] || { echo 'The did-chat checkout has local changes.' >&2; exit 1; }
  . "$STATE/bundle/compose.env"
  printf 'Current provider image: %s\n' "$DID_LOGIN_IMAGE"
  git rev-parse HEAD
  git pull --ff-only
  git rev-parse HEAD
)
```

For a deployment pinned to a tag or commit, fetch and check out the chosen release instead. Read its release notes for migration instructions before changing the running services.

**Prepare the release and render.** This block follows the walkthrough’s Certbot and local-image profile. The upgrade uses the saved member policy, including the existing backend subnet. No policy exports are needed. Restore separate Compose overrides such as `HTTPS_BIND` in the session used for `dc`.

**First upgrade from an older installation.** Run the block against the existing render directory with the original TLS profile. If `render-policy.json` is absent, the renderer reads the subnet from `compose.env`, the advertised service DID if present from `proxy/client.json`, trusted proxies and rate limits from `proxy/nginx.conf`, and federation and retention settings from `synapse/synapse.json`. It saves the recovered policy only after it can reproduce the installed nginx configuration and Synapse policy. Missing, inconsistent or unrecognized settings stop the render before replacement.

To recover, restore the original rendered files from backup or use the [default file](render-policy.default.json) as a list of fields and populate **every value** from the operator’s verified configuration. For the three ingress settings, pair each named nginx zone’s `rate` with its route’s `burst`, or use `off` for an unthrottled route. Synapse’s `federation_domain_whitelist`, `retention.default_policy.max_lifetime` and optional `retention.purge_jobs` describe the installed federation and retention policy. Install the reviewed file at `$STATE/private/render-policy.json` with mode 0600. A previous deployment’s settings must be established before using a new output directory.

```sh
(
  set -eu
  . "$STATE/bundle/compose.env"
  release=$(git rev-parse HEAD)
  pin=$(cat deploy/did-root-auth.rev)
  provider=/opt/did-root-auth
  changes=$(git -C "$provider" status --porcelain)
  [ -z "$changes" ] || { echo 'The did-root-auth checkout has local changes.' >&2; exit 1; }
  git -C "$provider" fetch origin
  git -C "$provider" checkout --detach "$pin"
  if ! docker image inspect "did-login:$pin" >/dev/null 2>&1; then
    docker buildx build --load -t "did-login:$pin" -f "$provider/deploy/Dockerfile" "$provider"
  fi
  DID_LOGIN_IMAGE=$(docker image inspect --format '{{.Id}}' "did-login:$pin")
  export SERVER_NAME DID_LOGIN_IMAGE
  source_dir="$STATE/source/$release"
  deploy/package-source "$source_dir"
  deploy/render --saved-policy --certbot --local-images --private-settings "$PRIVATE_SETTINGS" --output "$OUTPUT" --source-dir "$source_dir"
)
```

A changed pin selects a different provider image. An image already built from that exact pin can be reused. If a legacy installation only has the `did-login:staging` tag, step 2 explains how to reuse its image ID when its provenance is known. The packager creates the release subdirectory even when the previous installation served its manifest and archives directly from `$STATE/source`. Leave those older files in place. The next Compose run mounts the new subdirectory at `/source`.

For a registry deployment, use the release’s mirrored digests and render as in the registry alternative in step 2. For manually managed certificates, keep the original TLS profile. An upgrade reuses the private settings from step 3.

**Apply the provider connection budget.** New databases initialize the `didlogin` role with a 24-connection limit. On an existing bundle run this once against the running database before recreating services. Repeat the query after restoring a database. The cap covers all provider replicas. With the bundle default of 100 connections, 76 remain outside that role’s maximum, including PostgreSQL’s reserved connections. Review aggregate role budgets before adding replicas or changing the cluster maximum.

```sh
dc exec -T postgres psql -X -U postgres -d postgres -v ON_ERROR_STOP=1 \
  -c "ALTER ROLE didlogin CONNECTION LIMIT 24" \
  -c "SELECT rolconnlimit FROM pg_roles WHERE rolname = 'didlogin'"
```

**Apply and verify.** With the same Compose files and project as the running installation, validate the new configuration and recreate the services. Recreation makes MAS and Synapse reread their bind-mounted settings even when their image pins stay the same.

```sh
(
  set -eu
  dc config --quiet
  dc up -d --wait --force-recreate
  dc exec -T tls nginx -t -c /config/nginx.conf
  dc exec -T tls nginx -c /config/nginx.conf -s reload
  dc ps
)
```

Use an existing enrollment to verify sign-in returns the same full Matrix user ID with its device store intact. With issuer admission, run the [external workstation test](#from-another-network) for encrypted delivery and logout. With evaluation, run the [AuthZEN onboarding checks](#verify-authzen-onboarding) with the registered staging decision service. At the next planned reboot, check `dc ps` before starting anything manually and repeat the public checks from outside the VM.

## Register the caller before switching

Use this procedure for an existing invitation installation. A [fresh installation](#3-prepare-credentials-once-then-render) already prints the caller DID during preparation. The caller key authenticates did-login to the decision service. It is separate from the service's stable `did:web`, the invitation issuer key and each applicant's key.

**1. Get the public caller DID.** On the protected VM, run [Session setup](#session-setup) with a checkout that includes `deploy/operator caller-did`. The block below creates a dedicated Ed25519 key once. It reuses an existing `pending-evaluation/caller.pem` and prints only the public `did:jwk:…`. It leaves invitations and running services unchanged.

```sh
(
  set -eu
  umask 077
  deploy/operator caller-did --help >/dev/null
  private="$STATE/private"
  if [ ! -f "$private/provider/trusted-issuers.json" ] || [ -e "$private/evaluation" ]; then
    echo 'Expected an existing invitation installation. Check the state directory.' >&2
    exit 1
  fi
  pending="$private/pending-evaluation"
  if [ ! -e "$pending" ]; then
    mkdir "$pending"
    openssl genpkey -algorithm ED25519 -out "$pending/caller.pem"
  fi
  deploy/operator caller-did --caller-key "$pending/caller.pem"
)
```

If you already keep a dedicated unencrypted PKCS#8 Ed25519 or P-256 key elsewhere, skip the block and run `deploy/operator caller-did --caller-key /secure/operator/caller.pem` with its actual path. Use that same path at the switch. If a saved key is missing or unreadable, check the path and protected backup before proceeding.

**2. Register the public DID.** Give the decision-service operator the printed DID, action `signup`, resource type `siwk-provider` and the provider's exact issuer URL (`https://op.<server-name>` in this deployment). Confirm the exact HTTPS evaluation endpoint and that the operator has registered this DID for that issuer. Keep the private key on the VM and include it in the protected backup. For clients that register signup permission, also confirm the [messaging service DID](#messaging-service-discovery).

**Stop here to keep issuing invitations.** Registration gives the provider permission to ask for decisions. The [switch](#switch-to-decision-based-signup) is a separate operation.

## Switch to decision-based signup

**Before switching, confirm which clients can create a new account.** On an isolated evaluation deployment, exercise every app and agent type you intend to admit with a new test DID and its intended policy. Each client must be able to sign a signup with `admission` omitted, and the decision service must recognize and approve its DID. Include a denied DID. A client that always sends an invitation receives HTTP 403 `admission_invalid`, even with an unexpired invitation. If a required client can only use invitations, keep the installation on staging until its evaluation flow works.

**The switch is one-way.** Once the provider runs evaluation, outstanding invitations cannot admit an account and the optional invitation-based two-account check stops working. A missing saved evaluation configuration stops a re-render and must be restored. Existing enrollments keep their account, Matrix user and device. A decision-service outage prevents new signups and existing users can still sign in.

For an existing installation, complete the [upgrade](#upgrade-a-running-homeserver), including the provider role budget, using this release’s `deploy/did-root-auth.rev`. Keep the server name, project, volumes and roles. Record an existing test account’s Matrix user and device ID and verify its sign-in before cutover.

**The next command stops new invitations.** Complete [caller registration](#register-the-caller-before-switching) first. Run [Session setup](#session-setup) on the protected VM. Use the same key file and enter the public DID confirmed by the decision-service operator. The command checks the copied key against that DID before installing any settings. A mismatch leaves invitations enabled.

```sh
(
  set -eu
  key="$STATE/private/pending-evaluation/caller.pem"
  printf 'Registered public caller DID (did:jwk:…): '
  IFS= read -r registered
  printf 'Exact AuthZEN evaluation URL: '
  IFS= read -r url
  printf 'Decision-service CA file (press Return for public TLS): '
  IFS= read -r ca
  set -- --evaluation-url "$url" --caller-key "$key" --expected-caller-did "$registered"
  if [ -n "$ca" ]; then set -- "$@" --evaluation-ca "$ca"; fi
  deploy/operator configure-evaluation --private-settings "$STATE/private" "$@"
)
```

On success, the invitation helper stops issuing and the command prints the installed public DID. Back up the saved `$STATE/private/evaluation/` settings and key. The running provider changes admission when you recreate it below.

For an **existing** installation, apply the switch with the release’s image and TLS profile. The walkthrough’s Certbot/local-image profile uses:

```sh
(
  set -eu
  . "$STATE/bundle/compose.env"
  export SERVER_NAME DID_LOGIN_IMAGE
  deploy/render --saved-policy --certbot --local-images --private-settings "$PRIVATE_SETTINGS" --output "$OUTPUT" --source-dir "$SOURCE_DIR"
  dc config --quiet
  dc up -d --no-deps --force-recreate op
  deploy/operator initialize --private-settings "$PRIVATE_SETTINGS" --env-file "$OUTPUT/compose.env"
  dc exec -T tls nginx -t -c /config/nginx.conf
  dc exec -T tls nginx -c /config/nginx.conf -s reload
)
```

**Verify evaluation from another network.** First sign in with the existing account and check its recorded Matrix user and device. Then run the [AuthZEN onboarding, messaging and logout checks](#verify-authzen-onboarding) with new test DIDs. During an authorized outage test, verify refusal of a new signup and continued sign-in for an enrolled account. Switching admission alone requires no staging reset.

The renderer reuses the saved decision URL, caller key and CA choice on subsequent upgrades. To rotate the caller, register the replacement public DID, install the new PKCS#8 file as `evaluation/caller.pem` with mode 0444 inside the operator-only directory, then re-render and recreate `op` before withdrawing the old trust. Only did-login mounts the evaluation files, read-only.

## Single-server ingress

Every member operates its own bundle. OMA3 provides no shared ingress. For one homeserver, use an empty `FEDERATION_MEMBERS` string in the saved policy. This renders an explicit empty Synapse federation allowlist. Apps can sign in, sync and message other users on the same server.

nginx applies independent limits per client IP to each proxied service. A burst can pass immediately. Further excess requests receive HTTP 429. Discovery files served directly by nginx and the source archives do not consume a service budget. These are starting values for the first server, including clients sharing a NAT address.

| Render setting | Default (requests per second:burst) | Applies to |
|---|---|---|
| `INGRESS_PROVIDER` | `10:30` | did-login public routes |
| `INGRESS_MAS` | `20:60` | MAS public routes, including browser sign-in |
| `INGRESS_MATRIX` | `50:100` | Proxied Matrix routes, including app sync and messaging |

MAS and did-login also use the public HTTPS names for their server-to-server calls. nginx excludes MAS's discovery, key lookup, token exchange and UserInfo calls at did-login, and did-login's signed POST to the registered MAS logout endpoint, from client budgets. The exception requires the originating service's reserved socket address, destination service, method and path. Public clients using those endpoints still consume their normal budget. Forwarded addresses do not grant an exception.

Set any of these to a positive integer pair such as `15:45`, or to `off` to disable that service's ingress quota. Address forwarding and service-level safeguards remain active. Re-render and recreate the affected services to apply changes.

- **Direct internet connection.** Use an empty `TRUSTED_PROXY_CIDRS` string in the saved policy. nginx uses the socket peer, replaces incoming address headers, and sends a single address to MAS and Synapse. Only nginx publishes a port. Keep the Compose backend private to trusted bundle services. The bundle reserves private addresses for nginx, MAS and did-login. MAS trusts nginx's address for client forwarding. If `172.29.240.0/24` overlaps an existing network, choose an unused private IPv4 subnet with at least 16 addresses through `BUNDLE_BACKEND_SUBNET` before creating the stack. Give concurrent bundles different subnets.
- **Behind an HTTPS load balancer.** Set `TRUSTED_PROXY_CIDRS` to the comma-separated addresses or CIDRs of trusted proxies. nginx reads X-Forwarded-For only from a trusted socket peer and walks the chain from the right past trusted hops. Configure the balancer to overwrite that header with the verified client address or append the actual connecting address. Include any verified proxy hops it appends after the client. Never trust client networks. Verify the header chain produced by your load balancer and restrict origin access to it before relying on its edge controls. Confirm the service-observed addresses using two clients after installation, especially if the host or container runtime performs source NAT.
- **Before adding a second homeserver.** Configure the explicit member allowlist. Qualify a separate per-address budget for server-to-server federation and server-key requests under representative peer load. Verify that a busy peer leaves app sign-in and messaging available. Independent federation limits and this two-server load test are requirements for that rollout.
