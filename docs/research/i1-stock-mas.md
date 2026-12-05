# Stock MAS feasibility

**Stock MAS failed two production gates at I1.** Stock MAS satisfied the headless consent and delivered device logout checks. I1-19 failed because the owner could grant a second cross-signing replacement without a new upstream authentication. I1-23 failed because active refresh and the MAS browser session continued authorizing Matrix access after upstream removal with logout delivery unavailable. See the [production MAS decision](../features/mvp/spec.md#133-production-mas-fork-and-upstream-path) and the [I1 qualification plan](../features/mvp/plan.md#i1-local-matrix-environment-and-feasibility-gates).

## 2026-11-30 rerun

`scripts/check stack --phase I1` ran the stock OIDC and unused-allowance suites on MAS 1.28.0 and Synapse 1.165.0. Delivered device logout denied access on the first sample (0.019 s), rejected refresh, and left the other enrolled device working. Both refreshes were refused on account lock. With logout delivery withheld, refresh and cookie reauthorization still worked at 60.2 s with a 60 s access token. The reset credential and cookie could approve another reset without new proof. The unused Synapse allowance expired at 601.0 s. The aggregate returned 1, as required for the two failed production gates.

I1-20 also passed through the real Rust core in P1/I2 using matrix-rust-sdk’s OAuth session restoration and a successful sync. The implemented client uses the statically registered HTTPS fragment callback. MAS appended a literal empty fragment to the query-mode response in the early real-provider test. The SIWK parser rejects that response. The historical Python loopback probe reads the query and does not distinguish a trailing empty fragment.

The additional `checks/I1/compatibility.py` suite passed all fourteen cases with the live MAS and disposable upstream. With RS256 and ES256 configured separately, the native client reached the expected user and surviving device keys after a fresh sign-in. MAS refused wrong-audience, expired and unknown-key ID tokens at its upstream callback (HTTP 500). Discarding cookies during authorization prevented completion (400). A pre-existing conflicting localpart yielded a MAS page without a grant. The registered private-use and loopback fixtures received a query response. The implemented client uses the independently verified HTTPS fragment response. Multiple fixture accounts imported the same suggested display name without a localpart collision. For both algorithms, signup plus ordinary refresh added one active MAS OAuth session. Another fresh sign-in with the same device added a second active OAuth session, although the Matrix device and keys remained the same. This rules out treating reauthentication as revocation of the earlier session. P1 covers coordinated rotating refresh and recovery after losing the response.

| I1 checks | Local result |
|---|---|
| 01–03 | Repeated startup, pinned images, C locale and disabled passwords/registration passed. |
| 04–11 | Reserved personal-session prototype cases (O19). |
| 12–15 | Headless consent, stable subject and device keys, and delivered logout passed. |
| 16–17 | Both configured signing algorithms passed, with negative token cases, verbatim localpart import, duplicate display names and a collision refusal. |
| 18 | MAS rotated both tokens. One active session remained after refresh. A fresh sign-in added a session while preserving the device. See the P1 crash-recovery and cross-process tests. |
| 19 | Failed fresh proof per approval. First use and the independent ten-minute expiry measurement passed. |
| 20–22 | The real SDK completed the HTTPS fragment flow. The fixture measured native query callbacks and confirmed that dropping MAS cookies interrupts sign-in. Only the HTTPS fragment callback is registered for the shipped core. |
| 23 | Failed to demonstrate a finite server-enforced bound with ongoing credential use after loss of logout delivery. |

## Local setup and reproduction

Pinned MAS 1.28.0, Synapse 1.165.0, PostgreSQL 17.7 and nginx 1.28.0 ran on an isolated Compose network. The upstream I1 test provider signs real RS256 OIDC tokens for synthetic enrollments. Each probe has its own subject, native S256 PKCE requests and cookie jars. Removing or locking an identity at the fixture denies fresh upstream authorization. These tests exercise live MAS and Synapse; real DID-signature acceptance belongs to I2.

From the did-chat checkout, set a fresh test instance and a free loopback port. The full I1 runner also allocates a fresh project, runs the stock OIDC and reset-window suites, and reports a nonzero result for a blocked gate.

```sh
export DID_CHAT_STACK_INSTANCE=revision-n28b DID_CHAT_STACK_PORT=18872
deploy/local/stack up --feasibility
scripts/check unit --phase I1
deploy/local/stack probe --feasibility --suite oidc
deploy/local/stack probe --feasibility --suite reset-window
deploy/local/stack clean --feasibility
```

For just the feasibility fixture the MAS GraphQL listener permits bearer access and the access-token TTL is 60 seconds. Passwords are disabled. The real pinned owner mutation calls Synapse. The OIDC account owner grants its own reset. The receiver's ingress can return HTTP 503 for a signed test logout before forwarding it to MAS. The normal delivery control uses the same endpoint.

| Check | Observed outcome |
|---|---|
| I1-12/13 | New and returning sign-ins reached the native query callback after one bound consent submission. MAS's original redirect supplied the grant ID. The cancellation link matched the callback and state, and the code was redeemed using the original verifier. Two enrollments reached one Matrix user with distinct devices. Synapse accepted whoami, sync, key upload, room creation and send. Four unit tests with negative cases rejected changed grants, origins, callbacks, states, scopes and form controls. |
| I1-15, delivered device logout | MAS rejected A's refresh with HTTP 400, its cookie reached the login page without issuing a grant, and Synapse rejected A's access at the first post-delivery sample (0.02 seconds on the final run). B refreshed, synced and retained its uploaded device keys. A disappeared from B's device listing. This observation measures the fixture, not a general worst-case cache delay. |
| I1-15, account lock | A newly attempted upstream login was denied for the locked account. One subject-only signed logout ended both independent test sessions. Both refreshes returned HTTP 400, both access tokens returned HTTP 401 on the first sample, and neither saved cookie obtained another grant. |
| I1-19, scope and one use | An ordinary Matrix token could not approve a reset. A fresh owner login obtained the separate GraphQL credential. Synapse required approval to replace an existing master key, permitted one replacement, then required approval again. |
| I1-19, unused allowance | A separate owner approved a reset and left the allowance unused. The probe kept refreshing its ordinary Matrix session. At 601.0 seconds whoami still succeeded and Synapse required fresh approval for key replacement (HTTP 401). The standalone `reset-window` suite exited 0. |
| I1-19, repeated approval | The same still-valid owner token opened a second allowance. With removal in force and delivery returning 503, the refreshed owner token and the retained MAS cookie could each open another allowance. After successful delivery the retained reset credential was rejected. The server-side fresh-proof requirement failed. |
| I1-23, failed delivery | A new upstream login for removed B was refused. Its logged-in client continued rotating refresh tokens and successfully calling whoami at 60.2 seconds after removal with a 60-second access-token TTL. Its retained cookie authorized a fresh session on another Matrix device without reaching the upstream provider. |
| Stock server settings | MAS source revision `05745b278d52a4cde1ac6396272f84be875159c3`, `crates/config/src/sections/experimental.rs`, exposes access TTL and inactive-session expiry. `crates/handlers/src/graphql/mod.rs` validates a live session, owner eligibility and GraphQL scope; `graphql/mutations/user.rs` authorizes the owner reset without consuming a fresh provider proof. The run established no finite server-enforced bound under continuing use. |

The personal-session prototype was rerun separately. It preserved device keys on renewal and rejected the old token after 120.3 seconds of polling. An actively used five-second token expired after 5.1 seconds with no revocation. Device removal needed the separate Synapse admin delete. The bare MAS lock still allowed regeneration and a cached whoami, so the prototype could not support approval mode. The runner obtained fresh fixture management credentials when a measurement outlasted the short I1 access TTL.

The November 24 [feasibility results](i1-evidence.md) and [conformance results](i2-evidence.md#personal-session-prototype-2026-11-24) record the prototype tests with disposable device stores. [O19](../features/mvp/spec.md#12-open-decisions) leaves open whether to retain this option.
