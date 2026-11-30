# Deployment validation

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
