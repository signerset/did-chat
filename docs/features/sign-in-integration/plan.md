# did-chat — Sign-in integration implementation plan

Date: 2026-11-22. Moved from did-root-auth's plan (its Matrix stack and feasibility gate, P1, and the Matrix parts of P3 to P8) when the Matrix integration moved here (did-root-auth D17), and extended to cover every requirement in [spec.md](spec.md). Revised the same day for did-root-auth D18: MAS's upstream login first, personal sessions as the fallback. Revised on 2026-11-24 for Sign-In with Key (did-root-auth D20–D24): the core's callback, MAS's session bound after a lost logout, stable subjects, and the `client_id` check. The same-day follow-up makes gates conditional on the complete selected profile and tests retained-credential revocation, canonical signup-DID account continuity, and query/fragment callbacks.
Status: Development uses stock MAS upstream OIDC. Production targets the MAS fork until a released upstream build qualifies under §4.3 of the sign-in integration spec. I1-19 and I1-23 remain open production gates.

The proposed brokered profile has a [separate feasibility and integration plan](../human-agent-sign-in/plan.md). The evidence below covers the existing did-login profile.

## 1. Scope and stopping point

Implement the sign-in integration in [spec.md](spec.md) and the local Matrix environment (MVP spec §10.3), through locally validated code ready for review and integration. The stopping point and the execution contract are those of the [MVP plan](../mvp/plan.md) (§1, §2). Test IDs are `I<phase>-<nn>`, to keep them apart from the MVP plan's.

**External dependencies.** I1 exercises stock MAS using an isolated OIDC fixture. I2 uses the real provider and its generic sign-in library (did-root-auth P6A and P7). Local work may proceed with the two production gates explicitly blocked.

## 2. Phase dependencies

| Phase | Work | Depends on | Parallelism |
|---|---|---|---|
| I1 | Local Matrix environment and MAS feasibility gates | MVP P0 | First |
| I2 | Generic did-login release image and stock upstream OIDC | I1 observations, did-root-auth P6A and P7 | Serial |
| I3 | Matrix acceptance | I2; did-root-auth P8 | Serial |

The MVP plan's P1 (shared client core) depends on I2, and its P3 (deployment) on I1 and I2.

## 3. I1 — Local Matrix environment and feasibility gates

**Dependencies:** MVP P0. **Status:** see the completion record for stock MAS. Moved from did-root-auth's P1.

**Entry:** local container runtime available; no cloud credentials required.

- [ ] Write `deploy/local` for pinned, unmodified Synapse, MAS, and PostgreSQL, with isolated databases, supported locale and settings, persistent test volumes, health checks, and generated disposable credentials. Configure Synapse and MAS as spec §8 requires. Include the optional second homeserver profile (MVP spec §10.3); I3 and MVP P3-09 test it.
- [ ] Pin exact supported image versions and digests. The spec's reference to Synapse `develop` is evidence context, not a reproducible deployment pin.
- [ ] Implement repeatable initialization, readiness, start and stop, and explicit test-volume cleanup. Cleanup must target only this test stack.
- [ ] Configure MAS with a pinned stand-in OpenID provider, test only, as its only upstream and with password login disabled, as spec §8 describes for did-login.
- [ ] Build an executable probe of the upstream login (spec §4.1) by a client that follows redirects itself, for a new and a returning user. Record every page MAS shows. Also probe linking by `sub`, device-ID reuse, back-channel logout for one `sid`, the ID token algorithms, the localpart choice (O17), standard MAS refresh and reauthentication (O16), approving a cross-signing reset after an upstream sign-in, and finishing the login in matrix-rust-sdk. Also probe which callback forms MAS accepts from a native Matrix client, whether the upstream flow needs MAS's cookies returned, and which MAS settings bound a session after a lost logout (spec §4.1, §8).

| # | Test | Runs |
|---|---|---|
| I1-01 | One command starts Synapse, MAS, and PostgreSQL from a clean checkout, twice in a row, with no manual steps. AC-1 | CI |
| I1-02 | Every image is pinned by version and digest. MVP §10.2 | CI |
| I1-03 | Synapse's database uses the `C` locale. Synapse and MAS password login and registration are disabled. §8, MVP §10.3 | CI |
| I1-12 | **Feasibility gate (§4.1):** with the stand-in provider as MAS's only upstream and password login disabled, the client core signs in a new and a returning user headlessly, approving only the pinned MAS consent form for the authorization it started (see below), and the MAS token works for `whoami`, sync, device-key upload, room creation, and sending. AC-2 | CI |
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

**Exit:** Report I1-01–03 and I1-12–23 individually. I1-04–11 are retired historical fallback tests. Development proceeds with stock MAS; production exit requires I1-19, I1-23 and I1-24–30 below on the candidate build.

**Operator settings and upgrade behavior (§4.3).** Run I1-24–27 with both a stock browser-based Matrix client and the did-chat core. Record the current stock sign-in, refresh and cross-signing reset flows as the baseline.

| ID | MAS configuration | Required outcome |
|---|---|---|
| I1-24 | Neither setting configured | Test a fresh installation and an upgrade with the existing configuration untouched. Sign-in, refresh and reset match the baseline without additional prompts. Include a browser session and refresh token issued before the upgrade. |
| I1-25 | Fresh reset authentication only | I1-19 passes. Routine sign-in and refresh match the baseline. |
| I1-26 | Session deadline only | I1-23 passes at the configured deadline. Before it, ordinary refresh and reset match the baseline. |
| I1-27 | Both enabled | Both gates pass together. After a valid user signs in again at the deadline, the client resumes on the same Matrix device with its existing encryption keys. This is the configuration required for did-chat production. |

| ID | Production qualification |
|---|---|
| I1-28 | Enable the deadline on existing sessions with recent, expired and unknown authentication times. Exercise OAuth, browser reauthorization and legacy Matrix SSO/token login. Measure denial of access with a token issued just before expiry, including cache delay, and record the selected interval and effective bound. |
| I1-29 | Verify fresh upstream proof and transaction binding with real did-login, including an already signed-in user. Exercise the supported headless reset in the core, single-use approval, removed keys and ordinary first-time setup. With the password-enabled MAS fixture, verify equivalent fresh local authentication for reset and deadline expiry. |
| I1-30 | Rehearse upgrading an existing deployment to the candidate, preserving account links, devices and encryption keys. Repeat for the return from patched MAS to a released upstream candidate before switching the production pin. |

**Consent boundary (I1-12).** The client core starts the authorization using the trusted MAS, its own registered native client, callback, exact purpose-specific scopes, fresh state and PKCE. Keep one isolated cookie jar for this attempt. Bind the grant identifier from MAS's response to that initial request. Approve once, only after the expected upstream step, only at that grant's HTTPS consent URL on the same MAS, with its expected form and anti-forgery token. Reject an unsolicited link, another grant or client, extra scope, changed form action or callback, or unexpected page. Verify callback state and redeem with the original verifier. App code never approves a form or receives a cookie.

The MAS fork is the planned production path. Open the Element issue before patch development, then submit the changes as pull requests. Record the agreed headless interface and upstream freshness contract as handoffs. Personal sessions remain documentation only.

Pin the exact did-root-auth revision containing the UserInfo and callback changes after the maintainer commits it. Record the image digest and rerun the selected profile from clean checkouts before distribution.

A client never switches profiles on error. Keep production blocked until the selected build passes qualification. Record the decision and the tested server settings before packaging a normal OIDC deployment.

## 4. I2 — Real provider and MAS integration

**Dependencies:** I1 observations and did-root-auth P6A/P7. Development validation uses the real provider, stock MAS and Synapse. I2-18 and I2-20 remain production gates.

**Entry:** Real did-login image available, I1 findings recorded.

- [ ] Pin did-root-auth's `did-login` crate and its conformance tests at an exact version or git revision, under the MVP plan's pin check (P0-03).
- [x] Register MAS with pairwise subjects and required back-channel logout. Use its approved upstream client authentication and a separate public native client with PKCE. I1-23 remains blocked.
- [x] Serve the provider base URL, `mode: oidc` and upstream client ID through trusted Matrix discovery. Use org.oma3.chat.did_login in every deployment (O2, decided).
- [x] Build the stock provider from the sibling checkout for local tests. Keep provider operator access private.

| # | Test | Runs |
|---|---|---|
| I2-04 | Discovery serves the trusted provider base URL, mode `oidc` and MAS’s client ID at did-login. The signed audience uses the provider origin. §7 | CI |
| I2-10 | Build the stock release image from did-root-auth and record the digest. Test administrator credential isolation. Pin its source revision when supplied. | CI |
| I2-11 | With the bundle's configuration, did-login has MAS as its only registered service and holds no MAS or Synapse administrator credential. A test client signs up at did-login and signs in to MAS through it without a browser, and its Matrix calls work. §4.1, §8, AC-2 | CI |
| I2-12 | Removing a device at did-login ends its MAS session through back-channel logout within the time I1-15 recorded; locking the account ends all of them; neither can sign in again. §4.1, AC-5 | CI |
| I2-13 | A pending account in approval mode gets no did-login token and so cannot reach MAS; once unlocked it signs in. O7 | CI |
| I2-14 | Two devices of one account sign in to the same Matrix user, each with its own device. AC-8 | CI |
| I2-15 | Reapplying the bundle's configuration, and deleting and re-registering MAS with did-login on the same host, leave every account's `sub` and Matrix user unchanged. A registration change that would move MAS's redirect URI to another host, or change its subject type, is refused by did-login, and nothing changes. §8, AC-9, did-root-auth D22, D24 | CI |
| I2-16 | With did-login's setting that requires a logout URI on, registering MAS without one is refused. §8, did-root-auth §17.1 | CI |
| I2-17 | An independent probe using did-root-auth’s sign-in library refuses an authorization response naming another `client_id` or `issuer`; another service’s sign-in cannot complete as MAS’s. This test does not depend on the shared core, which is built after I2 and repeats the check in MVP P1-15. §4.1, §7 | CI |
| I2-18 | Repeat I1-23 against real did-login: block MAS’s receiving logout endpoint, remove a key, and retain/use refresh tokens and MAS cookies continuously, including attempts to create fresh sessions. All Matrix access ends within the server-enforced bound recorded in §8. No finite bound means failure, not a documented pass. §4.1, §8, AC-5 | CI |
| I2-19 | Discovery and deployment use upstream OIDC for either MAS build. Reject unexpected modes. | CI |
| I2-20 | On the OIDC profile, reset approval works end to end through MAS with fresh signed authentication at real did-login; removed or unenrolled keys cannot approve it. No reset integration/admin credential is installed. §6 | CI |

**Exit:** Run I2-18 and I2-20 with real did-login on the qualified production candidate. Report those outcomes separately from development results. Development can pass while production remains blocked. Preserve the historical fallback records below.

## 5. I3 — Matrix acceptance

**Dependencies:** I2; did-root-auth P8. **Status:** `not_started`.

- [ ] Run did-root-auth's sign-up, login, and device scenarios against this integration where they reach Matrix, and record real token timing.
- [ ] Use the local environment's second homeserver for audience separation.

| # | Test | Runs |
|---|---|---|
| I3-01 | Renewing a token after encryption setup keeps the device ID and identity keys; peers see no new device. Moved from did-root-auth P7-14. AC-4 | CI |
| I3-02 | Measure expiry and revocation after sign-in, removal and lock, including introspection caching and a lost logout with retained active credentials. §4, AC-5 | CI |
| I3-03 | Both DID suites sign up through each MVP admission mode, and their tokens work for Matrix calls. did-root-auth AC-3 | CI |
| I3-04 | On the two-homeserver profile, a signature for one homeserver's did-login is rejected at the other. AC-7 | CI |
| I3-05 | Pending upstream accounts cannot sign in. Unlock grants access to the same account (I2-13). O7 | CI |
| I3-06 | For the selected profile, signup key A creates account A, authorized key B enrolls and A is removed. B signs as `did=B, account_id=A` and reaches the same Matrix user with its own device. Removed A cannot sign in or recreate the account through signup. With OIDC, the stored subject also stays unchanged. Test current enrollment/recovery, without implementing future root delegation. did-root-auth D26 | CI |

**Exit:** I3-01 to I3-06 pass. Encrypted messaging and verification between clients (AC-6) are proved by the MVP plan's P1 tests. **Evidence:** status line and the timing report.

## 6. Risks

| Risk | Effect | Mitigation |
|---|---|---|
| MAS shows a page during the upstream sign-in | Headless clients and agents cannot sign in through §4.1 | I1-12 checks consent binding on each MAS candidate. An unexpected page blocks that build. Consider an identity assertion grant to MAS once SIWK open issue 6 settles (O5) |
| MAS ignores back-channel logout for one `sid`, or the logout is lost | A removed device keeps MAS access until MAS's own limits end it, possibly never with refresh tokens | I1-15/I1-23 and I2-18 prove server-enforced limits despite retained refresh tokens/cookies and active use. Standard refresh remains enabled. If no finite bound exists, keep production blocked under D5 |
| MAS's public host changes, or the homeserver moves to another did-login deployment | Every account gets a new `sub`, so every Matrix user would be new | did-login refuses sector changes (did-root-auth D24); spec §8 fixes MAS's host; I2-15. Relinking by a MAS administrator is the only recovery |
| Introspection caching delays revocation | A removed key keeps Matrix access | Measure delivered logout in I1-15 and I3-02. |
| Delivered logout leaves an account session usable | Account lock is ineffective | I1-15 and I2-12 test each device. |
| did-root-auth’s provider or client contract changes | The integration breaks on update | Exact pins (I2-10); run the stock MAS lifecycle and signed-library tests on each bump |

## 7. Completion record

| Phase | Status | Evidence |
|---|---|---|
| I1 (stock MAS, reopened) | blocked | 2026-11-30: `scripts/check stack --phase I1` exited 1; the unused allowance expired at 601.0 s. The supplemental pinned OIDC compatibility suite ran separately. I1-19 and I1-23 failed on the pinned MAS. See [stock MAS probe results](i1-stock-mas.md). |
| I2 (stock MAS) | blocked (production), local checks passed | `scripts/check stack --phase I2` exercised the two-device lifecycle, account approval/lock and stable subjects after registration changes. I2-18 and I2-20 remain blocked. [Local test results](i2-evidence.md). |
| I1 (historical personal sessions) | retired | [2026-11-24 prototype evidence](i1-evidence.md). |
| I2 (historical personal sessions) | retired | [2026-11-24 prototype evidence](i2-evidence.md). |
| I3 | not_started | This phase requires did-root-auth P8 integrated acceptance. I1’s measured expiry and I2’s reset/recovery tests remain recorded under their own phases. |
