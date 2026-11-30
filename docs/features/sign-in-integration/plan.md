# did-chat — Sign-in integration implementation plan

Date: 2026-11-22. Moved from did-root-auth's plan (its Matrix stack and feasibility gate, P1, and the Matrix parts of P3 to P8) when the Matrix integration moved here (did-root-auth D17), and extended to cover every requirement in [spec.md](spec.md). Revised the same day for did-root-auth D18: MAS's upstream login first, personal sessions as the fallback. Revised on 2026-11-24 for Sign-In with Key (did-root-auth D20–D24): the core's callback, MAS's session bound after a lost logout, stable subjects, and the `client_id` check. The same-day follow-up makes gates conditional on the complete selected profile and tests retained-credential revocation, canonical signup-DID account continuity, and query/fragment callbacks.
Status: The 2026-11-24 run qualified the full personal-session profile. On 2026-11-28 I1 reopened for stock MAS. Personal sessions are available only as an explicit operator break-glass decision. The earlier I2 results cover that profile only. I3 remains outstanding.

## 1. Scope and stopping point

Implement the sign-in integration in [spec.md](spec.md) and the local Matrix environment (MVP spec §10.3), through locally validated code ready for review and integration. The stopping point and the execution contract are those of the [MVP plan](../mvp/plan.md) (§1, §2). Test IDs are `I<phase>-<nn>`, to keep them apart from the MVP plan's.

**External dependencies.** I1 needs nothing from did-root-auth: it probes MAS's upstream login with a stand-in OpenID provider, and MAS's personal sessions, so it runs first, and its gates should pass before anything is built on assumptions about MAS. Once did-root-auth's early OIDC proof (its P2B) passes, that early did-login may replace the stand-in for the upstream-login probes. I2 needs did-root-auth’s P6A for the OIDC profile; the full personal-session profile needs its integration interface/conformance tests (P1), persistence (P3), signed operations (P5), and admin/reconciliation code (P6). Tests that do not apply to the selected profile are reported as not applicable, never as passed.

## 2. Phase dependencies

| Phase | Work | Depends on | Parallelism |
|---|---|---|---|
| I1 | Local Matrix environment and MAS feasibility gates | MVP P0 | First |
| I2 | The did-login image, MAS's upstream login, and the fallback integration if needed | I1; did-root-auth P6A for OIDC, or P1, P3, P5, P6 for personal sessions | Serial |
| I3 | Matrix acceptance | I2; did-root-auth P8 | Serial |

The MVP plan's P1 (shared client core) depends on I2, and its P3 (deployment) on I1 and I2.

## 3. I1 — Local Matrix environment and feasibility gates

**Dependencies:** MVP P0. **Status:** see the completion record for each profile. Moved from did-root-auth's P1.

**Entry:** local container runtime available; no cloud credentials required.

- [ ] Write `deploy/local` for pinned, unmodified Synapse, MAS, and PostgreSQL, with isolated databases, supported locale and settings, persistent test volumes, health checks, and generated disposable credentials. Configure Synapse and MAS as spec §8 requires. Include the optional second homeserver profile (MVP spec §10.3); I3 and MVP P3-09 test it.
- [ ] Pin exact supported image versions and digests. The spec's reference to Synapse `develop` is evidence context, not a reproducible deployment pin.
- [ ] Implement repeatable initialization, readiness, start and stop, and explicit test-volume cleanup. Cleanup must target only this test stack.
- [ ] Configure MAS with a pinned stand-in OpenID provider, test only, as its only upstream and with password login disabled, as spec §8 describes for did-login.
- [ ] Build an executable probe of the upstream login (spec §4.1) by a client that follows redirects itself, for a new and a returning user. Record every page MAS shows. Also probe linking by `sub`, device-ID reuse, back-channel logout for one `sid`, the ID token algorithms, the localpart choice (O17), standard MAS refresh and reauthentication (O16), approving a cross-signing reset after an upstream sign-in, and finishing the login in matrix-rust-sdk. Also probe which callback forms MAS accepts from a native Matrix client, whether the upstream flow needs MAS's cookies returned, and which MAS settings bound a session after a lost logout (spec §4.1, §8).
- [ ] For the fallback (spec §4.2), build an executable probe using MAS admin HTTP APIs: create synthetic users, issue device-scoped personal sessions, introspect and use tokens, regenerate them, and revoke them.
- [ ] Confirm lookup by username and by personal-session device scope, for recovery from lost upstream responses. Record device deletion behavior and whether a separate Synapse admin call is needed.
- [ ] Probe locked-account behavior for O7 and cross-signing reset authorization, including which Synapse admin credential and scope is required. Do not assume the MAS admin credential automatically authorizes every Synapse admin endpoint.

| # | Test | Runs |
|---|---|---|
| I1-01 | One command starts Synapse, MAS, and PostgreSQL from a clean checkout, twice in a row, with no manual steps. AC-1 | CI |
| I1-02 | Every image is pinned by version and digest. MVP §10.2 | CI |
| I1-03 | Synapse's database uses the `C` locale. Synapse and MAS password login and registration are disabled. §8, MVP §10.3 | CI |
| I1-04 | The MAS admin API creates a user and a personal session scoped to a device, and Synapse provisions that device. §4 | CI |
| I1-05 | **Fallback gate (§4.2):** the personal-session token works for `whoami`, sync, device-key upload, room creation, and sending. AC-2 | CI |
| I1-06 | Synapse sees the session's device ID, so it deduplicates sends per device, not per token. §4 | CI |
| I1-07 | Regenerating the token after device keys are uploaded rejects the old token, and keeps the device ID and its keys. Record how long the old token keeps working (introspection caching). AC-4, §4 | CI |
| I1-08 | Revoking the personal session rejects its token. Verify device deletion, including a separate Synapse admin call if needed. With revocation temporarily unavailable and no fresh signed renewal allowed, the token still stops working by the configured expiry plus measured introspection-cache delay. Record the finite bound. AC-5, §4 | CI |
| I1-09 | The admin API finds a user by username and lists the user's personal sessions with their scopes. §4 | CI |
| I1-10 | A locked MAS user's existing token is rejected and its regeneration refused. The result decides O7. §4 | CI |
| I1-11 | Synapse's `_allow_cross_signing_replacement_without_uia` admin endpoint works with the credential did-login would hold for the fallback; record which credential and scope it needs. §6 | CI |
| I1-12 | **Feasibility gate (§4.1):** with the stand-in provider as MAS's only upstream and password login disabled, OxRunner signs in a new and a returning user headlessly, approving only the pinned MAS consent form for the authorization it started (see below), and the MAS token works for `whoami`, sync, device-key upload, room creation, and sending. AC-2 | CI |
| I1-13 | A second sign-in with the same `sub`, from a second client, reaches the same MAS user. AC-8 | CI |
| I1-14 | A client asking for a device ID it used before gets that device back with its keys, and peers see no new device. AC-4 | CI |
| I1-15 | Sign in devices A and B with one subject, distinct upstream session IDs and separate cookie jars. Deliver logout for A. Test A’s access, retained refresh and cookie reauthorization, verify A’s device is deleted, then refresh B, sync and check its uploaded keys. Repeat with a subject-only logout at account lock and require both devices to lose access. Measure effective rejection including cache delay. AC-5 | CI |
| I1-16 | MAS accepts ID tokens signed with `RS256` and with `ES256` when configured for each, and refuses a wrong `aud`, an expired token, and an unknown `kid`. §8 | CI |
| I1-17 | MAS imports the provider’s 64-character lowercase-hex `sub` verbatim as localpart with no page, and imports a suggested name only as display name. Duplicate display names do not affect sign-in; an injected localpart conflict fails closed without linking accounts. Never lowercase an arbitrary subject or DID. §8, O17 | CI |
| I1-18 | Standard MAS refresh keeps the device ID and encryption keys. Record access/refresh rotation behavior, crash recovery constraints, and session counts. Separately record fresh DID reauthentication behavior; it is not a substitute for server-enforced revocation. §4.1, O16, AC-4 | CI |
| I1-19 | Use an owner-only, separate reset sign-in. The ordinary Matrix credential cannot call the reset mutation. Require a fresh provider proof for each approval. Replace an existing master key once, then try another replacement and try reopening the allowance with the retained access token, refreshed reset token, and MAS cookie without another proof. Repeat after removal. A timeout or voluntary token revocation does not prove this. Measure the Synapse allowance separately (immediate use and expiry). §6 | CI |
| I1-20 | matrix-rust-sdk finishes an OAuth login whose redirects the client followed itself, and the session syncs. Record the SDK calls used. §4.1 | CI |
| I1-21 | Probe native loopback/private-use callbacks in query mode and HTTPS callbacks in fragment mode, recording which forms MAS accepts. At least one usable form must pass; every supported form preserves registered query parameters, validates state and the expected mode, rejects duplicate/ambiguous parameters, and reads the code without requesting the callback or any non-HTTPS URL. §4.1, SIWK §3.6.1.1, AC-10 | CI |
| I1-22 | The upstream sign-in is run with the client's cookie jar on and off; record whether MAS needs its cookies returned. The client discards the cookies after the sign-in. §4.1, SIWK §3.6.1 | CI |
| I1-23 | Block MAS’s receiving back-channel logout endpoint, remove the sign-in at the stand-in provider, and measure Matrix access while a hostile client retains refresh tokens and MAS cookies, continuously refreshes, and attempts to obtain fresh sessions. Prove a finite server-enforced maximum, including any final access-token TTL/cache delay, and record the settings. Inactivity expiry or voluntary credential disposal is not a pass; if no bound is supported, the OIDC profile fails this requirement. §4.1, §8, O16 | CI |

**Exit:** I1-01 to I1-03 pass. Select `oidc` only when I1-12 to I1-23 establish all required results: headless login and reset, stable account/device identity, usable refresh, scoped logout with device removal, and a finite server-enforced lost-logout bound. Callback support and cookie requirements are recorded; at least one callback form must work. If any mandatory result fails, stop the OIDC cutover. Record failed and unrun probes separately. Compare the two options below before an operator or project owner selects either one. I1-04 to I1-09 and I1-11 qualify the complete break-glass implementation; I1-10 gates approval mode. I2 repeats the selected profile's gates with real DID proofs, including I1-15, I1-19 and I1-23.

**Consent boundary (I1-12).** OxRunner starts the authorization using the trusted MAS, its own registered native client, callback, exact purpose-specific scopes, fresh state and PKCE. Keep one isolated cookie jar for this attempt. Bind the grant identifier from MAS's response to that initial request. Approve once, only after the expected upstream step, only at that grant's HTTPS consent URL on the same MAS, with its expected form and anti-forgery token. Reject an unsolicited link, another grant or client, extra scope, changed form action or callback, or unexpected page. Verify callback state and redeem with the original verifier. App code never approves a form or receives a cookie.

**Operator decision after stock MAS fails**

| Option | Benefit | Cost and gates |
|---|---|---|
| Patch MAS | Keeps MAS and Synapse admin credentials out of did-login and the standard Matrix session interface for apps. | A grant can simplify login. The patch must also address each failed logout, absolute session lifetime and fresh reset-proof gate. Maintain a patched authentication server, release/security rebases, source packaging and upstream review. Agree on issuer, audience, single use and client binding before implementing any new grant. Rerun all OIDC gates. |
| Full personal sessions (break-glass) | Already exercised locally with pinned, unmodified peers. Signed renewals and expiring sessions provide an independent bound; signed reset opens the Synapse allowance. | did-login holds MAS and Synapse admin credentials. Protect and rotate both; operate durable reconciliation and device deletion. Approval mode is unavailable on the tested pin. Explicitly select the complete profile before creating accounts. For existing accounts require a separately tested transition preserving Matrix users, devices, keys and rooms. |

Pin the exact did-root-auth revision containing the UserInfo and callback changes after the maintainer commits it. Record the image digest and rerun the selected profile from clean checkouts before distribution.

A client never switches profiles on error. A failed test does not authorize a fork, a reset-only hybrid, or a live migration. Record the decision and the tested server settings before packaging a normal OIDC deployment.

## 4. I2 — The did-login image, MAS's upstream login, and the fallback integration

**Dependencies:** I1; did-root-auth P6A for OIDC, or P1, P3, P5, and P6 for personal sessions. **Status:** `code_complete` for break-glass. Stock OIDC is blocked at I1.

**Entry:** I1 selects and proves one complete profile. The did-root-auth dependencies for that profile are available. Do not require upstream OIDC tests to pass for a personal-session deployment, or construct a reset-only hybrid.

- [ ] Pin did-root-auth's `did-login` crate and its conformance tests at an exact version or git revision, under the MVP plan's pin check (P0-03).
- [ ] OIDC profile only: configure the bundle for the upstream login (spec §4.1, §8): register MAS with did-login as a `pairwise` service with its logout URI, turn on did-login's setting that requires a logout URI, configure MAS's upstream provider and the session limits I1-23 recorded, all from templates with no credentials.
- [ ] Fallback only, if I1 requires it: implement `crates/did-login-integration` on did-root-auth's integration interface (did-root-auth §7.1), with typed MAS and Synapse admin clients and bounded requests (spec §4).
- [ ] Serve discovery in `/.well-known/matrix/client` under `<ns>.did_login`, with `base_url`, the selected `mode`, and MAS’s `client_id` at did-login only for `oidc`, and a clearly marked test namespace until O2 (spec §7).
- [ ] Fallback only: add the cross-signing reset as an integration operation (spec §6).
- [ ] Build did-login as a pinned image, with the integration compiled in only if the fallback is used, and add it to the local environment. Keep any MAS or Synapse credential in did-login's configuration only.

| # | Test | Runs |
|---|---|---|
| I2-01 | did-root-auth's integration conformance tests pass against this integration with real Synapse and MAS. AC-3 | CI |
| I2-02 | With a crash injected after each MAS step succeeds and before did-login records it, resuming yields one MAS user, one personal session, and one Matrix device. §4, did-root-auth §7.11 | CI |
| I2-03 | When the response creating a personal session is lost, the retry finds the session by device scope and regenerates its token: one session, one device. §4, did-root-auth §16.1 Signup: lost response | CI |
| I2-04 | Discovery serves `<ns>.did_login` with trusted `base_url` and selected `mode`; `client_id` is required for `oidc` and omitted for `personal_sessions`. The expected signed audience is the base URL’s origin. §7 | CI |
| I2-05 | In the personal-session profile, MAS and any required Synapse admin credential are supplied only to did-login, and appear in no other container, log, or error. §4, MVP §10.3 | CI |
| I2-06 | After `allow-reset` from an enrolled dID, the client replaces its cross-signing keys within the window. Without it, or after the window, Synapse asks for approval instead. §6 | CI |
| I2-07 | `allow-reset` from a dID not enrolled gets `key_not_enrolled`, and one with a `type` other than `AllowCrossSigningResetRequest` gets `invalid_request`; neither makes a Synapse admin call. §6, did-root-auth §7.6 | CI |
| I2-08 | Removal revokes the personal session and deletes the Matrix device, and the removed dID can no longer sign in; an interrupted removal's reconciliation deletes the device. AC-5, did-root-auth §16.1 Removal | CI |
| I2-09 | A signup abandoned past its expiry leaves its personal session revoked and its MAS user locked, and the username stays unavailable. §8, did-root-auth §7.11 | CI |
| I2-10 | The did-login image builds, with the integration only if the fallback is used, and is pinned by digest; did-root-auth's crates are pinned exactly; the image contains no credentials. MVP §10.2 | CI |
| I2-11 | With the bundle's configuration, did-login has MAS as its only registered service and holds no MAS or Synapse credential. A test client signs up at did-login and signs in to MAS through it without a browser, and its Matrix calls work. §4.1, §8, AC-2 | CI |
| I2-12 | Removing a device at did-login ends its MAS session through back-channel logout within the time I1-15 recorded; locking the account ends all of them; neither can sign in again. §4.1, AC-5 | CI |
| I2-13 | A pending account in approval mode gets no did-login token and so cannot reach MAS; once unlocked it signs in. O7 | CI |
| I2-14 | Two devices of one account sign in to the same Matrix user, each with its own device. AC-8 | CI |
| I2-15 | Reapplying the bundle's configuration, and deleting and re-registering MAS with did-login on the same host, leave every account's `sub` and Matrix user unchanged. A registration change that would move MAS's redirect URI to another host, or change its subject type, is refused by did-login, and nothing changes. §8, AC-9, did-root-auth D22, D24 | CI |
| I2-16 | With did-login's setting that requires a logout URI on, registering MAS without one is refused. §8, did-root-auth §17.1 | CI |
| I2-17 | An independent probe using did-root-auth’s sign-in library refuses an authorization response naming another `client_id` or `issuer`; another service’s sign-in cannot complete as MAS’s. This test does not depend on the shared core, which is built after I2 and repeats the check in MVP P1-15. §4.1, §7 | CI |
| I2-18 | Repeat I1-23 against real did-login: block MAS’s receiving logout endpoint, remove a key, and retain/use refresh tokens and MAS cookies continuously, including attempts to create fresh sessions. All Matrix access ends within the server-enforced bound recorded in §8. No finite bound means failure, not a documented pass. §4.1, §8, AC-5 | CI |
| I2-19 | The image, discovery and configuration consistently select one complete profile. OIDC loads no integration or admin credentials; personal sessions load the full integration. Incompatible mixed/reset-only configuration is rejected at startup. §4, §7 | CI |
| I2-20 | On the OIDC profile, reset approval works end to end through MAS with fresh signed authentication at real did-login; removed or unenrolled keys cannot approve it. No reset integration/admin credential is installed. §6 | CI |

**Exit:** common tests I2-04, I2-10 and I2-19 pass. For `oidc`, I2-11 to I2-18 and I2-20 pass. For `personal_sessions`, I2-01 to I2-03 and I2-05 to I2-09 pass. Unselected-profile tests are marked not applicable with the I1 decision cited. **Evidence:** status line, and, for the fallback, the conformance run against real Synapse and MAS.

## 5. I3 — Matrix acceptance

**Dependencies:** I2; did-root-auth P8. **Status:** `not_started`.

- [ ] Run did-root-auth's sign-up, login, and device scenarios against this integration where they reach Matrix, and record real token timing.
- [ ] Use the local environment's second homeserver for audience separation.

| # | Test | Runs |
|---|---|---|
| I3-01 | Renewing a token after encryption setup keeps the device ID and identity keys; peers see no new device. Moved from did-root-auth P7-14. AC-4 | CI |
| I3-02 | Record actual expiry and revocation timing for the selected profile, including introspection caching and back-channel logout where applicable, after sign-in, removal and locking. In the personal-session profile, block the admin revocation endpoint after did-login marks a key removed: renewal is refused, and retained tokens expire within the configured bound even before reconciliation succeeds. §4, AC-5 | CI |
| I3-03 | Both DID suites sign up through each MVP admission mode, and their tokens work for Matrix calls. did-root-auth AC-3 | CI |
| I3-04 | On the two-homeserver profile, a signature for one homeserver's did-login is rejected at the other. AC-7 | CI |
| I3-05 | With the upstream login, approval mode works (I2-13). With the fallback, if I1-10 passed, the account stays pending until unlocked and its tokens are rejected meanwhile; otherwise configuring the mode fails at startup. O7 | CI |
| I3-06 | For the selected profile, signup key A creates account A, authorized key B enrolls and A is removed. B signs as `did=B, account_id=A` and reaches the same Matrix user with its own device. Removed A cannot sign in or recreate the account through signup. With OIDC, the stored subject also stays unchanged. Test current enrollment/recovery, without implementing future root delegation. did-root-auth D26 | CI |

**Exit:** I3-01 to I3-06 pass. Encrypted messaging and verification between clients (AC-6) are proved by the MVP plan's P1 tests. **Evidence:** status line and the timing report.

## 6. Risks

| Risk | Effect | Mitigation |
|---|---|---|
| MAS shows a page during the upstream sign-in | Headless clients and agents cannot sign in through §4.1 | I1-12 tests consent binding first; compare both alternatives above if it fails. Consider an identity assertion grant to MAS once SIWK open issue 6 settles (O5) |
| MAS ignores back-channel logout for one `sid`, or the logout is lost | A removed device keeps MAS access until MAS's own limits end it, possibly never with refresh tokens | I1-15/I1-23 and I2-18 prove server-enforced limits despite retained refresh tokens/cookies and active use. Standard refresh remains enabled. If no finite bound exists, stop the cutover and compare both alternatives above |
| MAS's public host changes, or the homeserver moves to another did-login deployment | Every account gets a new `sub`, so every Matrix user would be new | did-login refuses sector changes (did-root-auth D24); spec §8 fixes MAS's host; I2-15. Relinking by a MAS administrator is the only recovery |
| Personal sessions don't support ordinary Matrix access or keep the device (O5) | The fallback fails | I1 tests it; if the upstream gate also failed, stop and decide O5 before I2 |
| Introspection caching keeps revoked tokens working for a while | Removal and lock take effect late | Measure in I1-07 and I3-02; document the bound |
| The MAS admin API changes between versions | The integration breaks on upgrade | Pinned versions; each upgrade reruns I1's probe |
| A locked account's tokens still work | Approval mode can't be offered with Matrix (O7) | I1-10 decides; other admission modes are unaffected |
| did-root-auth's interface changes under the integration | The integration breaks on update | Exact pins (I2-10); each bump is its own change, and the conformance tests run on it |

## 7. Completion record

| Phase | Status | Evidence |
|---|---|---|
| I1 (stock MAS, reopened) | blocked | I1-19 and I1-23 failed on the pinned MAS. See [stock MAS probe results](i1-stock-mas.md). |
| I1 (break-glass, 2026-11-24) | code_complete | `scripts/check stack --phase I1` passed the applicable fallback gate. I1-12 stopped at MAS consent; I1-10 excludes approval mode. Full `personal_sessions` selected. [Commands, failures, bounds and skipped OIDC cases](i1-evidence.md). |
| I2 (break-glass) | code_complete | Selected profile passed real MAS/Synapse integration conformance, crash recovery, image and credential checks, two-device continuity and the full ten-minute reset window. [Local evidence and commands](i2-evidence.md). I2-11–18 and I2-20 are inapplicable to the selected fallback (I2-14 continuity was also exercised). |
| I3 | not_started | I2 passed. This phase requires did-root-auth P8 integrated acceptance. I1’s measured expiry and I2’s reset/recovery tests remain recorded under their own phases. |
