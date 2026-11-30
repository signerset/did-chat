# I1 local feasibility, 2026-11-24

Historical prototype, retired 2026-11-30. The current stock MAS measurements are in [i1-stock-mas.md](i1-stock-mas.md).

Historical decision for the 2026-11-24 run. The [2026-11-28 stock MAS results](i1-stock-mas.md) supersede the consent-page stopping point and establish the current break-glass policy.

**Selected profile: `personal_sessions`.** The native OIDC sign-in reached an interactive consent page on the pinned MAS after successful upstream sign-in. The personal-session path passed the applicable runtime checks. Approval-mode signup is disabled for this integration (O7).

The unmodified peers were MAS 1.28.0, Synapse 1.165.0, PostgreSQL 17.7 and nginx 1.28.0. Exact manifests are in `deploy/local/compose.yaml`. The stand-in is a disposable RS256 OIDC provider with S256 PKCE. Its sole account, client secret, TLS material and signing keys exist only inside the local fixture. The MAS upstream imports the hexadecimal subject verbatim with conflict policy `fail`. Password login and password registration are disabled.

| Checks | Local observations |
| --- | --- |
| I1-01–03 | `scripts/check stack --phase I1` started the stack twice, checked all image digests and both servers' registration/password configuration, and read live Synapse database collation and character classification as `C,C`. `deploy/local/stack up --second` and readiness passed with separate credentials and databases. |
| I1-04–06, I1-09 | The MAS client-credentials grant with `urn:mas:admin` created a user and a device-scoped personal session. Synapse returned the expected user/device on whoami, accepted sync and signed device keys, created a room and accepted a send. The same transaction ID under the regenerated bearer returned the same event ID. Username and actor/device-scope lookups found the same service objects. |
| I1-07 | After regeneration, Synapse returned the original device and public encryption keys. Repeated whoami calls with the retained old credential first failed after about 120 seconds. The pinned Synapse introspection cache uses a two-minute maximum in `synapse/api/auth/mas.py`. |
| I1-08 | The probe retained a five-second personal token, issued no renewal or revocation for it, and called whoami twice per second. The first rejection occurred at approximately 5.1 seconds. For explicit removal a separate Synapse admin delete was needed on the recorded run. After confirmed device deletion, the previously usable token was rejected on the first check. Use the configured personal-token lifetime plus the 120-second cache allowance as the conservative access bound after loss of revocation. |
| I1-10 | Immediately after a MAS account lock, cached whoami still returned 200 and the MAS regeneration endpoint returned 201. This fails the approval-mode contract. |
| I1-11 | A short-lived personal session for a separate synthetic operator carrying `urn:matrix:client:api:*` and `urn:synapse:admin:*` reached the Synapse admin endpoint for cross-signing replacement. After initial master-key upload it returned a future replacement deadline. The MAS admin credential is separate. |
| I1-12 | `deploy/local/stack probe --feasibility --suite oidc` stopped before the native query-mode callback, with the cookie jar enabled. MAS authorization, login, and upstream authorize redirected; the provider returned a code; MAS’s callback and upstream link redirected to `/consent/<grant>`, which returned HTTP 200. MAS 1.28.0's router directs a post-authentication authorization grant to consent. The same stop occurred on a subsequent run for the existing upstream identity. |
| I1-13–23 | The preferred profile failed I1-12. Its downstream session, callback completion, reset, SDK handoff and retained-cookie/refresh bound are unproven. No OIDC-profile acceptance is claimed. |

These probes exercised disposable upstream peers. The complete fallback image, durable integration handling, encryption-client acceptance, and I3 revocation measurements with actual DID removal depend on subsequent phases.
