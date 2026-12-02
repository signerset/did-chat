# Matrix deployment

The homeserver bundle uses stock upstream OIDC for development. The operator supplies the permanent server name, TLS credentials and the private service settings. The app-side Sygnal instance has its own push credentials and deployment lifecycle.

The exact upstream pins are in `images.json`. Sygnal v0.15.1 retains the Apache-2.0 licence specified by the MVP. Synapse's image provenance identifies revision `0adca7d1f768f45edf9452e423d32e46d4688767`. MAS's OCI revision label identifies `05745b278d52a4cde1ac6396272f84be875159c3`.

`deploy/package-source .local/recipient-source` retrieves and verifies the full unmodified Synapse and MAS release sources. Keep both archives and `manifest.json` with the corresponding mirrored images. Provide the files to each recipient with the images and link to the same versioned files from the service's source-access page. Mirror population, recipient access and the project's own distribution licence are operator gates.

Back up the three PostgreSQL databases, provider-private volume (subject generation and token signing keys), Synapse media and signing key, MAS encryption/signing secrets, and private service configuration as one recoverable deployment. Quiesce writes or take coordinated snapshots before copying. Retain the original account reservations, enrollment tombstones, stored subjects and grant records. Restore that set together in isolation and check existing subjects and user IDs before returning the service to traffic. Treat backup retention independently from message expiry.

## Start a staging homeserver on Debian

Run the following as the deployment user with Docker access. The examples assume this did-chat checkout is at `/opt/did-chat`, the matching did-root-auth checkout is at `/opt/did-root-auth`, and Docker Engine, Compose v2, Buildx, Python 3, OpenSSL 3, Git and curl are installed. Use a staging VM for test accounts. Stock MAS still fails production requirements I1-19 and I1-23. [I1 results](../docs/features/sign-in-integration/i1-stock-mas.md)

On a fresh VM, place the release checkouts on disk first. With read access to the repositories, run the following once as the deployment user. Select the did-chat release containing this walkthrough.

```sh
sudo install -d -m 755 -o "$(id -u)" -g "$(id -g)" /opt/did-chat /opt/did-root-auth
git clone https://github.com/signerset/did-chat.git /opt/did-chat
git clone https://github.com/signerset/did-root-auth.git /opt/did-root-auth
git -C /opt/did-root-auth checkout --detach "$(cat /opt/did-chat/deploy/did-root-auth.rev)"
```

**1. Choose the identity and storage.** Point the server name and its `matrix.`, `mas.` and `op.` names to the VM. Allow incoming TCP 443 and keep the Certbot renewal challenge working. Obtain one certificate covering all four names with a lineage named for the server. The server name becomes part of every Matrix user ID.

```sh
cd /opt/did-chat
export SERVER_NAME=chat.example.org
export STATE=/var/lib/did-chat-bundle
sudo install -d -m 700 -o "$(id -u)" -g "$(id -g)" "$STATE"
```

Substitute your own server for `chat.example.org`. Configure clients with `https://matrix.chat.example.org` and discovery namespace `org.oma3.chat`. The discovery key is `org.oma3.chat.did_login` for every member.

**2. Build the provider and prepare source.** Use the did-root-auth revision qualified with your did-chat release. The release pin is in `deploy/did-root-auth.rev`. Obtain that checkout from `signerset/did-root-auth`. Run from a clean provider checkout. Local-image mode runs the locally built provider and downloads the other images at their upstream pins.

```sh
test "$(git -C /opt/did-root-auth rev-parse HEAD)" = "$(cat /opt/did-chat/deploy/did-root-auth.rev)" &&
test -z "$(git -C /opt/did-root-auth status --porcelain)" &&
docker buildx build --load -t did-login:staging -f /opt/did-root-auth/deploy/Dockerfile /opt/did-root-auth &&
DID_LOGIN_IMAGE=$(docker image inspect --format '{{.Id}}' did-login:staging) && export DID_LOGIN_IMAGE
deploy/package-source "$STATE/source"
```

Use a dedicated public source directory for each release. For the registry profile, the release process builds that same Dockerfile for the target platform, tags the result as `$IMAGE_MIRROR/did-login:<version>`, pushes it to the member's registry and records the returned registry manifest digest. Mirror the other pinned images as described above. Set `DID_LOGIN_IMAGE` to the versioned mirror name followed by `@sha256:<manifest digest>` and omit `--local-images` when rendering.

For example, the registry release job can publish the provider using the following commands with authenticated registry access and its own `IMAGE_MIRROR` and `TARGET_PLATFORM` values. The build metadata supplies the registry digest used by Compose.

```sh
version=$(cat deploy/did-root-auth.rev)
ref="$IMAGE_MIRROR/did-login:$version"
test "$(git -C /opt/did-root-auth rev-parse HEAD)" = "$version" &&
test -z "$(git -C /opt/did-root-auth status --porcelain)" &&
docker buildx build --platform "$TARGET_PLATFORM" -t "$ref" --push --metadata-file "$STATE/provider-build.json" -f /opt/did-root-auth/deploy/Dockerfile /opt/did-root-auth
digest=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["containerimage.digest"])' "$STATE/provider-build.json")
export DID_LOGIN_IMAGE="$ref@$digest"
```

**3. Generate credentials once.** The command creates the PostgreSQL passwords, Synapse and MAS settings, MAS signing and encryption keys, shared service secrets, provider operator credential, and MAS registration. Synapse generates its homeserver signing key in persistent data at startup. Back up this directory and the service volumes together.

```sh
deploy/operator prepare --private-settings "$STATE/private" --server-name "$SERVER_NAME" --test-accounts 25
deploy/render --certbot --local-images --private-settings "$STATE/private" --output "$STATE/bundle" --source-dir "$STATE/source"
```

The staging option creates an Ed25519 issuer private key outside every service mount and authorizes its public key for up to 25 accounts. Issuer admission stays enabled. For an independently managed issuer, use `--trusted-issuers /secure/issuers.json` in place of `--test-accounts`. Obtain the public verification key and issuer identifier from the authority that will sign admission JWTs, agree its key ID and quota, and supply a JSON array of entries with `issuer`, `kid`, `alg` (`EdDSA` or `ES256`), `public_pem` and positive `limit`. Keep the authority's signing key with the issuer.

**4. Start the bundle and initialize did-login.** Use the same Compose project and rendered environment for subsequent operations.

```sh
dc() { docker compose -p did-chat --env-file "$STATE/bundle/compose.env" -f deploy/compose.yaml -f deploy/compose.certbot.yaml "$@"; }
dc config --quiet
dc up -d --wait
deploy/operator initialize --env-file /var/lib/did-chat-bundle/bundle/compose.env --private-settings /var/lib/did-chat-bundle/private
dc ps
```

Initialization defaults to Compose project `did-chat` in any shell. For another project use `--project-name NAME` and the same `-p NAME` on Compose commands. Initialization publishes and activates an RS256 signing key and registers MAS through did-login’s private listener. The command can be rerun with the same settings. Only nginx publishes a port. Public certificates use the images' public CA roots. For a private PKI using a shared root, provide that root certificate in PEM format at `private/mas/ca.pem` before rendering. For operator-managed TLS files, omit `--certbot` and the Certbot Compose override and place the full chain and its key at `private/tls/cert.pem` and `private/tls/key.pem`.

**5. Test the public homeserver.** From the did-chat checkout, build the standalone client before issuing invitations. It uses the same SDK as the native bindings. The default invocation uses DNS and the public CA store. It needs two fresh accounts and creates a third device on one of those accounts to exercise key removal.

```sh
docker buildx build --load --build-context provider=/opt/did-root-auth -f deploy/check-client.Dockerfile -t did-chat-check:local .
```

In a fresh SSH session, substitute your deployed domain and run the following. The two invitation JWTs go directly to the client's standard input. Each is single-use and valid for four minutes. With an independent issuer, supply two JWTs from that issuer instead.

```sh
cd /opt/did-chat
server=chat.example.org
state=/var/lib/did-chat-bundle
started=$(date -u +%Y-%m-%dT%H:%M:%SZ)
{ deploy/operator invite --private-settings "$state/private" && deploy/operator invite --private-settings "$state/private"; } |
  docker run --rm -i did-chat-check:local "$server"
```

A successful run exits zero after the recipient decrypts the test message, the client reads the matching encrypted event from the server, and MAS returns `invalid_grant` for a previously working refresh token following removal of the recipient’s original key. Every successful rotation replaces the token used for the next attempt. The two test accounts persist and count toward the issuer quota. The container discards its temporary device keys on exit.

For public-certificate acceptance, use the public-CA bundle from step 4 and retain the successful MAS backchannel POST from the same run. The provider delivers the signed logout to the registered HTTPS URL using its own trust store. Confirm an HTTP 200 or 204 response for that route in the following output. Record the deployed image digests, time and result.

```sh
docker compose -p did-chat --env-file "$state/bundle/compose.env" -f deploy/compose.yaml logs --since "$started" mas | grep '/upstream/backchannel-logout/'
```

**6. Reload after renewal and upgrades.** The Certbot override mounts only this lineage's live and archive directories read-only. Certbot can replace its symlinks while the container runs. Install an executable deploy hook under `/etc/letsencrypt/renewal-hooks/deploy/` with the following contents, substituting your lineage and paths. For example, save it as `reload-did-chat` and run `sudo install -m 0755 reload-did-chat /etc/letsencrypt/renewal-hooks/deploy/70-did-chat`. Certbot runs it after successful renewal.

```sh
#!/bin/sh
set -eu
[ "$RENEWED_LINEAGE" = /etc/letsencrypt/live/chat.example.org ] || exit 0
cd /opt/did-chat
dc() { docker compose -p did-chat --env-file /var/lib/did-chat-bundle/bundle/compose.env -f deploy/compose.yaml -f deploy/compose.certbot.yaml "$@"; }
dc exec -T tls nginx -t -c /config/nginx.conf
dc exec -T tls nginx -c /config/nginx.conf -s reload
```

With manually managed certificates, replace both files inside the mounted directory and perform the same config test and reload. After recreating or upgrading backend services, run `dc up -d --wait`, then run those two nginx commands again so nginx resolves the current container addresses. Repeat the discovery and sign-in checks. Retain the original private settings, databases and volumes across upgrades.


The same Compose file defines every homeserver service. Only the reverse proxy publishes a port. The deployment publishes matching source at `/source/manifest.json` and the archive paths listed there. Before using the separate app-side `deploy/sygnal.yaml`, render the app-specific settings shown in `sygnal-config.json.example` to `$PUSH_SETTINGS/sygnal.json` and provision the APNs key in that directory. The app-side operator supplies TLS termination for Sygnal's loopback listener.

## Single-server ingress

Every member operates its own bundle. OMA3 provides no shared ingress. For one homeserver, leave `FEDERATION_MEMBERS` empty or unset. This renders an explicit empty Synapse federation allowlist. Apps can sign in, sync and message other users on the same server.

nginx applies independent limits per client IP to each proxied service. A burst can pass immediately. Further excess requests receive HTTP 429. Discovery files served directly by nginx and the source archives do not consume a service budget. These are starting values for the first server, including clients sharing a NAT address.

| Render setting | Default (requests per second:burst) | Applies to |
|---|---|---|
| `INGRESS_PROVIDER` | `10:30` | did-login public routes |
| `INGRESS_MAS` | `20:60` | MAS public routes, including browser sign-in |
| `INGRESS_MATRIX` | `50:100` | Proxied Matrix routes, including app sync and messaging |

MAS and did-login also use the public HTTPS names for their server-to-server calls. nginx excludes MAS's discovery, key lookup, token exchange and UserInfo calls at did-login, and did-login's signed POST to the registered MAS logout endpoint, from client budgets. The exception requires the originating service's reserved socket address, destination service, method and path. Public clients using those endpoints still consume their normal budget. Forwarded addresses do not grant an exception.

Set any of these to a positive integer pair such as `15:45`, or to `off` to disable that service's ingress quota. Address forwarding and service-level safeguards remain active. Re-render and recreate the affected services to apply changes.

- **Direct internet connection.** Leave `TRUSTED_PROXY_CIDRS` unset. nginx uses the socket peer, replaces incoming address headers, and sends a single address to MAS and Synapse. Only nginx publishes a port. Keep the Compose backend private to trusted bundle services. The bundle reserves private addresses for nginx, MAS and did-login. MAS trusts nginx's address for client forwarding. If `172.29.240.0/24` overlaps an existing network, choose an unused private IPv4 subnet with at least 16 addresses through `BUNDLE_BACKEND_SUBNET` before creating the stack. Give concurrent bundles different subnets.
- **Behind an HTTPS load balancer.** Set `TRUSTED_PROXY_CIDRS` to the comma-separated addresses or CIDRs of trusted proxies. nginx reads X-Forwarded-For only from a trusted socket peer and walks the chain from the right past trusted hops. Configure the balancer to overwrite that header with the verified client address or append the actual connecting address. Include any verified proxy hops it appends after the client. Never trust client networks. Verify the header chain produced by your load balancer and restrict origin access to it before relying on its edge controls. Confirm the service-observed addresses using two clients after installation, especially if the host or container runtime performs source NAT.
- **Before adding a second homeserver.** Configure the explicit member allowlist. Qualify a separate per-address budget for server-to-server federation and server-key requests under representative peer load. Verify that a busy peer leaves app sign-in and messaging available. Independent federation limits and this two-server load test are requirements for that rollout.
