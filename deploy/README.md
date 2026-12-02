# Matrix deployment

The homeserver bundle uses stock upstream OIDC for development. The operator supplies the permanent server name, a controlled discovery namespace, TLS credentials and the private service settings. The app-side Sygnal instance has its own push credentials and deployment lifecycle.

The exact upstream pins are in `images.json`. Sygnal v0.15.1 retains the Apache-2.0 licence specified by the MVP. Synapse's image provenance identifies revision `0adca7d1f768f45edf9452e423d32e46d4688767`. MAS's OCI revision label identifies `05745b278d52a4cde1ac6396272f84be875159c3`.

`deploy/package-source .local/recipient-source` retrieves and verifies the full unmodified Synapse and MAS release sources. Keep both archives and `manifest.json` with the corresponding mirrored images. Provide the files to each recipient with the images and link to the same versioned files from the service's source-access page. Mirror population, recipient access and the project's own distribution licence are operator gates.

Back up the three PostgreSQL databases, provider-private volume (subject generation and token signing keys), Synapse media and signing key, MAS encryption/signing secrets, and private service configuration as one recoverable deployment. Quiesce writes or take coordinated snapshots before copying. Retain the original account reservations, enrollment tombstones, stored subjects and grant records. Restore that set together in isolation and check existing subjects and user IDs before returning the service to traffic. Treat backup retention independently from message expiry.

## Rendering the homeserver definition

Stock upstream OIDC is the sole development profile. Production is blocked by I1-19 and I1-23. See [I1 results](../docs/features/sign-in-integration/i1-stock-mas.md).

Prepare a private settings directory, accessible only to the operator and the named service containers. The following files are inputs. Generate per-deployment credentials using supported service tooling.

| Directory | Contents |
|---|---|
| `pg/` | `admin-password`, `mas-password`, `syn-password`, `provider-password` for first initialization. |
| `synapse/` and `data/` | `synapse.json` with listener on 8008, private MAS and PostgreSQL configuration and signing-key path. Persist signing keys and media in `data/`. |
| `mas/` | MAS configuration, signing key and private TLS trust chain. Register the public native client and configure did-login as the sole upstream via PKCE and client_secret_basic over TLS. |
| `provider/` | Database password, provider operator credential and trusted admission issuers. Persist the signing and subject secrets in the provider volume. The private operator initializes an active RS256 key and the MAS pairwise authorization-code registration including its exact callback and logout URI. |
| `tls/` | `cert.pem` and `key.pem` for the server name and its matrix, mas and op subdomains. |

Set `SERVER_NAME`, `DISCOVERY_NAMESPACE`, `IMAGE_MIRROR` and `DID_LOGIN_IMAGE` (the mirror's versioned `did-login` reference and manifest digest). The renderer uses `RETENTION_WINDOW` when supplied. The default production admission mode is issuer. The bootstrap credentials in the local tester are disposable. `deploy/local/stack prepare` generates example private inputs for that tester only.

```sh
deploy/package-source .local/recipient-source
deploy/render --private-settings "$PRIVATE_SETTINGS" --source-dir .local/recipient-source --output .local/bundle
docker compose --env-file .local/bundle/compose.env -f deploy/compose.yaml config --quiet
```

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
