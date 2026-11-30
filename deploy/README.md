# Matrix deployment

The homeserver bundle uses stock upstream OIDC for development. The operator supplies the permanent server name, a controlled discovery namespace, federation members, TLS credentials and the private service settings. The app-side Sygnal instance has its own push credentials and deployment lifecycle.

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

Set `SERVER_NAME`, `DISCOVERY_NAMESPACE`, `FEDERATION_MEMBERS` (comma separated), `IMAGE_MIRROR` and `DID_LOGIN_IMAGE` (the mirror's versioned `did-login` reference and manifest digest). The renderer uses `RETENTION_WINDOW` when supplied. The default production admission mode is issuer. The bootstrap credentials in the local tester are disposable. `deploy/local/stack prepare` generates example private inputs for that tester only.

```sh
deploy/package-source .local/recipient-source
deploy/render --private-settings "$PRIVATE_SETTINGS" --source-dir .local/recipient-source --output .local/bundle
docker compose --env-file .local/bundle/compose.env -f deploy/compose.yaml config --quiet
```

The same Compose file defines every homeserver service. Only the reverse proxy publishes a port. The deployment publishes matching source at `/source/manifest.json` and the archive paths listed there. Before using the separate app-side `deploy/sygnal.yaml`, render the app-specific settings shown in `sygnal-config.json.example` to `$PUSH_SETTINGS/sygnal.json` and provision the APNs key in that directory. The app-side operator supplies TLS termination for Sygnal's loopback listener.
