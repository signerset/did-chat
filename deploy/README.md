# Matrix deployment

The homeserver bundle uses the full personal-session profile. The operator supplies the permanent server name, a controlled discovery namespace, federation members, TLS credentials and the private service settings. The app-side Sygnal instance has its own push credentials and deployment lifecycle.

The exact upstream pins are in `images.json`. Sygnal v0.15.1 retains the Apache-2.0 licence specified by the MVP. Synapse's image provenance identifies revision `0adca7d1f768f45edf9452e423d32e46d4688767`. MAS's OCI revision label identifies `05745b278d52a4cde1ac6396272f84be875159c3`.

`deploy/package-source .local/recipient-source` retrieves and verifies the full unmodified Synapse and MAS release sources. Keep both archives and `manifest.json` with the corresponding mirrored images. Provide the files to each recipient with the images and link to the same versioned files from the service's source-access page. Mirror population, recipient access and the project's own distribution licence are operator gates.

Back up the three PostgreSQL databases, provider-private volume (subject generation and token signing keys), Synapse media and signing key, MAS encryption/signing secrets, and private service configuration as one recoverable deployment. Quiesce writes or take coordinated snapshots before copying. Retain the original account reservations, enrollment tombstones, stored subjects and grant records. Restore that set together in isolation and check existing subjects and user IDs before returning the service to traffic. Treat backup retention independently from message expiry.

## Rendering the homeserver definition

The renderer currently packages only the complete personal-session profile. An operator must select it explicitly because did-login will hold MAS and Synapse admin credentials. Stock MAS cutover is blocked by the [I1 results](../docs/features/sign-in-integration/i1-stock-mas.md). The flag selects a deployment before account creation. A transition for an existing population requires separate continuity and restore evidence.

Prepare a private settings directory, accessible only to the operator and the named service containers. The following files are inputs. Generate per-deployment credentials using supported service tooling.

| Directory | Contents |
|---|---|
| `pg/` | `admin-password`, `mas-password`, `syn-password`, `provider-password` for first initialization. |
| `synapse/` and `data/` | `synapse.json` with listener on 8008, private MAS and PostgreSQL configuration and signing-key path. Persist signing keys and media in `data/`. |
| `mas/` | `mas.json`, `rsa.pem` and the TLS trust bundle `ca.pem`. Separate the MAS public listener on 8080 from admin on 8081. Register only the public JWK of the provider's private-key-JWT operator client. |
| `provider/` | `integration.json`, MAS client signing key `mas-client.pem`, `trusted-issuers.json`, `operator-credential` and `db-password`. Reference the Synapse operator token in the provider-private volume. Provision and rotate that credential through operator tooling. The disposable-stack bootstrap token has a 24-hour lifetime. |
| `tls/` | `cert.pem` and `key.pem` for the server name and its matrix, mas and op subdomains. |

Set `SERVER_NAME`, `DISCOVERY_NAMESPACE`, `FEDERATION_MEMBERS` (comma separated), `IMAGE_MIRROR` and `DID_LOGIN_IMAGE` (the mirror's versioned `did-login` reference and manifest digest). The renderer uses `RETENTION_WINDOW` when supplied. The default production admission mode is issuer. The bootstrap credentials in the local tester are disposable. `deploy/local/stack prepare` generates example private inputs for that tester only.

```sh
deploy/package-source .local/recipient-source
deploy/render --break-glass-personal-sessions --private-settings "$PRIVATE_SETTINGS" --source-dir .local/recipient-source --output .local/bundle
docker compose --env-file .local/bundle/compose.env -f deploy/compose.yaml config --quiet
```

The same Compose file defines every homeserver service. Only the reverse proxy publishes a port. The deployment publishes matching source at `/source/manifest.json` and the archive paths listed there. Before using the separate app-side `deploy/sygnal.yaml`, render the app-specific settings shown in `sygnal-config.json.example` to `$PUSH_SETTINGS/sygnal.json` and provision the APNs key in that directory. The app-side operator supplies TLS termination for Sygnal's loopback listener.
