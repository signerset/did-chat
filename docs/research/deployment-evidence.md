# Deployment validation

## Subject-bound staging invitations, 2026-12-05

P3-13 exercised `deploy/operator invite --subject` with did-login `b8fb2e9` on the disposable TLS bundle. A fresh P-256 key signed a signup using another P-256 key’s invitation and received HTTP 403 `admission_invalid`. The intended key then signed with the same invitation and received its own canonical DID as the account ID. The ordinary two-invitation client also signed up both accounts, exchanged an encrypted message and observed `invalid_grant` after key removal.

`scripts/check ci --phase P3` passed. Its unit checks covered exact Ed25519 and P-256 subject encoding, omitted subjects, the four-minute lifetime, and rejection of malformed or noncanonical inputs. The phone walkthrough’s shell block also ran against disposable operator settings. Hosted phone signup remains a physical-device check.

## Standalone operator client, 2026-12-02

P3-14 ran the Docker-distributed client against a disposable bundle using normal container DNS and the fixture root mounted as the client image’s CA bundle. Two distinct operator invitations produced two accounts. The client matched the recipient's decrypted message to the sender, room, event ID and body, then read the same event from Synapse and verified its wire type was `m.room.encrypted`. A replacement key removed the recipient's original key. A retained, working MAS refresh token subsequently received `invalid_grant`, with each intervening successful rotation carried forward. The deployment and SDK checks use `org.oma3.chat.did_login`. CI and operator builds read the qualified provider revision from `deploy/did-root-auth.rev`.

**Hosted P3-14 passed on a member staging server on 2026-12-02 (operator report).** The standalone client ran with public DNS and a Let’s Encrypt certificate. The client, MAS and did-login used their built-in public roots. The operator observed both success lines:

```text
Two accounts signed in and the recipient decrypted the sender's message.
After key removal, MAS rejected the retained refresh token with invalid_grant.
```

The deployed revisions were did-chat `7c2c2da` and did-root-auth `24181b2`. The upstream bundle images used the [release’s pinned digests](https://github.com/signerset/did-chat/blob/7c2c2da7f8df6407c0ff64b7f2fe7b29b71fecab/deploy/images.json). This closes the hosted gate for this installation. Each new installation runs its own public check.

## Hosted upgrade and reboot, 2026-12-02 (operator report)

The staging server advanced from did-chat `7c2c2da` to `e38ff31` with `git pull`, `dc up -d --wait` and an nginx reload. Both releases pin did-root-auth `24181b2`. After `sudo reboot` the homeserver came back automatically. From outside the VM, `deploy/check-public` passed every check. The operator then ran the previously built arm64 Mac `check-homeserver` client from a home network. Its build used did-chat `7c2c2da` and did-root-auth `24181b2`. The rebooted server ran did-chat `e38ff31` and did-root-auth `24181b2`. Both success lines above appeared. This verifies encrypted delivery and retained-token logout across the upgrade with the earlier client. A hosted run using an `e38ff31` client against that server remains unverified.

## Saved member policy, 2026-12-02 (local)

`scripts/check unit --phase P3` verified that all eight settings survive a fresh shell and a new render directory. Explicit edits updated only the selected fields. Conflicting upgrade overrides, invalid values, incomplete policy files and unrecognized legacy settings failed before replacing the installed service configuration.

A separate migration rehearsal used `git archive e38ff31 deploy` to run the previous operator and renderer with default settings, custom trusted proxies and federation peers with mixed limits and retention overrides, and all three ingress limits disabled. The new renderer imported each installation with `--saved-policy` in a clean policy environment, then rendered it a second time. The saved values matched the old settings and all six rendered service, discovery and Compose files were byte-for-byte identical in each case.

`scripts/check ci --phase P3` passed on the disposable Docker stack. The live ingress checks re-rendered with `--saved-policy` and no policy environment variables before checking direct and forwarded client addresses, 429 isolation and disabled limits. A separate concurrent-render check retained four distinct policy edits. `scripts/check mirror --phase P3` exited 77 because the operator mirror coordinates and mirrored provider digest were unavailable.

## Local release upgrade rehearsal, 2026-12-02

A disposable bundle started with the `7c2c2da` Compose files, a flat recipient-source directory and a fixture CA. Using `e38ff31`, the rehearsal packaged source under the full new revision, re-rendered with the existing private settings, then ran `dc config --quiet`, `dc up -d --wait --force-recreate`, and the nginx config test and reload. The TLS container mounted the new directory and read its manifest. The old archives and manifest kept their SHA-256 hashes, the active provider signing key ID and Synapse signing key persisted, and MAS’s registration was present at did-login. All public endpoint checks passed using the fixture root. The hosted reboot and home-network sign-in above were reported separately by the operator.

`scripts/check stack --phase P3` also passed. `scripts/check mirror --phase P3` exited 77 because the operator mirror coordinates and mirrored provider digest were unavailable.

## Walkthrough regression, 2026-12-02

`scripts/check stack --phase P3` passed on a disposable local bundle. Compose resolved `restart: unless-stopped` for all five homeserver services. After repeat initialization, `deploy/check-public` verified TLS with the fixture root, Matrix discovery on the apex and Matrix host, both issuers, the RS256 public key, delegated auth metadata and three blocked admin routes. The standalone client identified the attempted URL and cause for DNS failure, an untrusted certificate, HTTP 404 and the missing discovery key. It then completed encrypted delivery and retained-token logout on the valid deployment. P3-13 verified the renewed certificate actually served by nginx after reload. The hosted result above predates these walkthrough changes.

`scripts/check ci --phase P1`, `scripts/check fmt` and `scripts/check lint` passed. The README shell blocks parsed with `/bin/sh -n`. Isolated shell checks confirmed that a wrong revision or dirty checkout stops the build block before Docker runs, and that the documented hook selects only its own lineage and requests an nginx config test before reload. The local run used fixture certificates and left the host daemon running. A Debian reboot and a live Certbot renewal were outside that run. `scripts/check mirror --phase P3` exited 77 because the registry coordinates and mirrored provider digest were unavailable.

## Operator provisioning, 2026-12-01

`scripts/check stack --phase P3` started the bundle from operator-generated private settings and a locally built did-login image addressed by image ID. Initialization ran twice. Two clients used separate four-minute invitations, the configured staging discovery namespace, real MAS sign-in and encrypted messaging. The existing P3-11 load and logout checks ran on those accounts. A separate local preparation with an independently supplied issuer installed only its public configuration. Re-running preparation on an existing directory failed and preserved its original keys.

The public-CA render used the image trust store for MAS and omitted the custom CA variable for did-login. Inspection found 148 public CA certificates in the pinned MAS image. HTTPS sign-ins used a disposable private root. The renewal check used the Certbot live/archive directory layout, atomically changed both live symlinks on Linux, tested and reloaded nginx, and compared the certificate received over TLS against the renewed PEM. Hosted DNS, public certificate issuance and native app configuration are staging checks. The production security and registry gates remain open.

## Single-server ingress, 2026-12-01

`scripts/check stack --phase P3` exercised the rendered Compose bundle with an empty federation allowlist, pinned local images and verified cached source archives. Two independently admitted SDK clients signed in through did-login and MAS on the same homeserver. After a MAS refresh, the sender created an encrypted DM and the recipient joined and received the message.

P3-11 checked the rendered default rates and bursts, then used low limits to reach 429 on all three services. A second client with a different socket address continued to receive 200 on each service. MAS and Synapse request logs showed the client address both directly and through an explicitly trusted second nginx proxy. With that proxy outside the trust list, the services recorded its socket address. Client-supplied address headers did not control the result. Disabling the limits admitted all six requests in each test burst. Invalid rates, a trust-all CIDR and an undersized backend subnet were rejected.

P3-11 also ran benign requests from the MAS and did-login network namespaces until their ordinary per-address budgets returned 429. With that traffic continuing, two SDK clients signed in and exchanged an encrypted DM. The recipient successfully rotated its MAS refresh token. Locking that account through did-login’s private operator interface triggered a signed logout to MAS. Attempts to keep refreshing, retaining the latest token after every rotation, received `invalid_grant` within the ten-second test window. Public POST bursts to the same token and logout endpoints received 429 directly and through a trusted proxy, including when that proxy reported a client address equal to the reserved service address.

These checks used local container addresses and a real second nginx instance. The operator still needs to verify client addressing on the deployed host and tune the rates for actual workload. Hosted edge services were outside this run. P3-12's dedicated federation budget and peer-load qualification gate the second member. `scripts/check mirror --phase P3` exited 77 because the operator mirror coordinates and mirrored provider digest were unavailable.

## Stock OIDC, 2026-11-30

`scripts/check stack --phase P3` passed on loopback with the generic did-login release and digest-pinned stock peers. An issuer-admitted device signed up and synced through the real provider and MAS, renewed its session, and kept its Matrix device. The public proxy served verified source archives and rejected operator routes. Signed federation returned 200 for a listed server and 403 for an unlisted server. Sygnal loaded its isolated configuration with zero push recipients.

The fifteen-second retention test removed the older event and kept the last event, seven room state rows, one to-device entry, one media record and its backing file. The backup retained the purged event. The log contained its event ID and omitted the message body. Replication peers, push actions and push summaries all counted zero. `scripts/check mirror --phase P3` exited 77 because the mirror coordinates and mirrored provider digest were unavailable.

## Historical deployment runs

On 2026-11-24, `scripts/check stack --phase P3` started the production Compose definition on loopback with private TLS, issuer admission, the full personal-session integration and disposable databases. The equivalent upstream image digests were pulled directly and the locally built provider ran by manifest digest. Pulling all versioned digests from the project's registry still requires that registry and its contents.

| Test | Observation |
|---|---|
| P3-02–05 | TLS client and federation discovery succeeded. Federation delegation advertised port 443. A P-256 client registered with a signed admission JWT and renewed through SIWK, preserving Matrix user and device. PostgreSQL reported `C/C`. Rendering without a server name failed. Rendering first used the seven-day default, then applied the fifteen-second measurement window. |
| P3-07, 08, 10 | Public admin requests returned 404. OIDC discovery, signed endpoints and the private PostgreSQL/MAS/Synapse integrations worked. The public source manifest and both full archives were downloaded through the local reverse proxy and their SHA-256 values verified. Operator backup inputs and source delivery are documented in `deploy/README.md`. |
| P3-09 | Two local homeservers exchanged normal federation requests signed with their actual server keys. The listed origin received 200. The unlisted origin received 403 `M_FORBIDDEN`. |

The separate Sygnal Compose smoke loaded the private APNs configuration and correctly rejected an unconfigured application identifier over the local Matrix push API. No notification was sent. `scripts/check mirror --phase P3` returned 77 with no operator mirror configured.

On 2026-11-28, `scripts/check stack --phase P3` passed again using the cached, checksum-verified source archives and the local break-glass image. The renderer rejected an implicit personal-session selection; the explicitly selected bundle passed the deployment and Sygnal checks. The final P3 run also returned `400 invalid_request` for an unsupported Matrix username and then accepted the same admission for a valid signup. The mirror gate is still pending.

## P3-06 retention

The production definition set a fifteen-second window and two-second purge interval. A disposable room contained two timeline messages and an uploaded media object. A to-device event was left unconsumed. A pre-purge PostgreSQL dump included the earlier timeline event.

| After Synapse purged the older event | Count or observation |
|---|---|
| Older timeline event JSON | 0 |
| Final room event JSON | 1 |
| Current room state rows | 7 |
| To-device inbox rows for the user | 1 |
| Local media metadata and backing files | 1 each |
| Push actions and push summaries for the room | 0 each. The deployment had no registered consumer pusher. |
| Synapse logs | The event ID remained in the logs. The synthetic message body did not appear. |
| PostgreSQL replication connections | 0. Replica retention remains unmeasured. |
| Pre-purge logical backup | The earlier event remained in the backup. |

These are observations for this stack. Backup expiry and replica retention depend on operations outside the homeserver's purge job.
