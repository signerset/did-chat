# did-chat — MVP implementation plan

D7 selects direct MAS → did-login for people and agents. Development uses stock MAS. Production requires [I1 qualification](#i1-local-matrix-environment-and-feasibility-gates) and the [two MAS controls](spec.md#133-production-mas-fork-and-upstream-path). The [completion record](#13-completion-record) distinguishes local evidence from release gates.

## 1. Scope and stopping point

Implement the shared client core, its Swift and Kotlin packages, the Matrix sign-in integration, the local Matrix environment and the deployment configuration in [spec.md](spec.md), through locally validated code ready for review and integration. Stop before committing, pushing branches, opening pull requests, publishing packages or images, provisioning cloud resources, configuring DNS, or deploying. GitHub and host operations follow did-root-auth's `docs/features/mvp/orchestration.md` until this repository has its own.

[I1–I3](#9-matrix-sign-in-integration) qualify the Matrix integration. [H1–H3](#10-signup-and-account-continuity) cover signup isolation, account continuity and production qualification. The Key Chat CLI has [separate acceptance and release gates](../../../cli/spec.md#9-verification-and-release-gates). The wake gateway, host adapters, MCP and control messages remain [research](../../research/agent-client.md). Connection screens and onboarding belong to the consuming clients. Section 7 lists their conformance checks.

**Entry dependencies.** P1 needs did-root-auth P4, P6A and the generic P7 sign-in library, plus the stock MAS integration in I2. Local SDK tests continue while I1-19 and I1-23 block production.

## 2. Execution contract

As in did-root-auth's plan §2. P identifies client, packaging and deployment tests, I the Matrix integration tests, H the signup and continuity tests, and C the client conformance checks. Section citations in test rows refer to the [MVP specification](spec.md) unless another source is named. AC-1 through AC-10 are its [Matrix acceptance criteria](spec.md#138-acceptance-criteria). `CI` means a deterministic command, written and run locally now, that the CI workflow runs once the code is pushed. `Review` means a check the reviewer performs on the pull request and records in the evidence. `Measure` means a recorded measurement, not a pass or fail. Status vocabulary: `not_started`, `in_progress`, `blocked`, `code_complete`.

## 3. Phase dependencies

| Phase | Work | Depends on | Parallelism |
|---|---|---|---|
| P0 | Workspace, test runners, and CI workflow | None | First; shared files |
| I1 | Local Matrix environment and MAS feasibility gates | P0 | After P0 |
| I2 | Generic did-login release image and stock upstream OIDC | I1 observations, did-root-auth P6A and P7 | Serial |
| P1 | Shared client core | P0, I2 with stock MAS, did-root-auth P4, P6A and applicable P7 work | Serial |
| P2 | Swift and Kotlin bindings and packages | P1 | Serial |
| P3 | Deployment configuration | P0, I1 (local environment and pinned images) and I2 (did-login image) | Alongside P1 and P2 |
| I3 | Matrix acceptance | I2; did-root-auth P8 | Serial |
| H1 | Direct sign-in, signup isolation and retry | I2, P1 and provider-side signup decisions | Personal enrollment and second-device cases are deferred |
| H2 | Deployment continuity and hosted admission | P3, direct sign-in and an authorized operator fixture | Hosted qualification follows local checks |
| H3 | Production reset and revocation bounds | I1-19/I1-23 and real-provider I2-18/I2-20 | Qualify the production MAS candidate |

## 4. P0 — Workspace, test runners, and CI workflow

**Dependencies:** none. **Status:** `code_complete`.

- [x] Establish the Rust workspace for `core`, with `ffi` added in P2. Do not create empty implementations for the agent client or the wake gateway.
- [x] Pin matrix-sdk at the version in spec §2, and record the Rust toolchain. I2 and P1 check the provider and library pins.
- [x] Add formatting, lint, unit, and stack-test runners, documented in the README, each able to select one phase's tests.
- [x] Write `.github/workflows/ci.yml` calling the same runners. Add ignores for credentials, local databases, and build output.

| # | Test | Runs |
|---|---|---|
| P0-01 | From a clean checkout, build, format check, and lint pass with the pinned toolchain. | CI |
| P0-02 | Each runner exists. A runner whose phase has no tests yet reports "no tests", never a pass. | CI |
| P0-03 | matrix-sdk and the Rust toolchain are pinned exactly; a floating version or branch fails the check. §10.2 | CI |
| P0-04 | No credentials in the tree: a secret scan passes, and generated-credential paths are ignored. | CI |
| P0-05 | The CI workflow calls only the documented runners and passes a workflow linter. | CI |

**Exit:** P0-01 to P0-05 pass. **Evidence:** status line with the commands, toolchain, and pinned revisions.

## 5. P1 — Shared client core

**Dependencies:** P0, I2 with stock MAS, and did-root-auth P4, P6A and the applicable P7 sign-in library work. **Status:** `code_complete` for the local stock OIDC client. Tests from did-root-auth's reference clients joined this phase with did-root-auth D17.

**Entry:** the local Matrix environment starts with the sign-in integration, and did-root-auth’s sign-in library signs up and obtains a Matrix session through the selected profile.

- [x] Pin did-root-auth's sign-in library at an exact version or git revision, and add it to P0-03's pin check (spec §10.1).
- [x] Build `core` on the pinned `matrix-sdk` crate. Sign in only through the sign-in library, passing the platform signer through (spec §4, §4.1), and honor the profile in trusted discovery: follow MAS’s OIDC redirects without a browser and approve only the authorization the core started (§13). Reject absent/unknown modes and never switch profiles after an error.
- [x] Keep the library's state and the SDK's store together per account and device, and enable the crypto-store lock in every process (spec §4.2).
- [x] Implement coordinated MAS refresh and record how each SDK client reloads the resulting credential generation (spec §4.3).
- [x] Enable the trust settings by default, create rooms encrypted, and enable no server-side key backup or secret storage (spec §5).
- [x] Expose standard verification, with an explicit confirmation step for the caller, and report device and account-verification state separately (spec §5, §8.3).

| # | Test | Runs |
|---|---|---|
| P1-01 | The core signs up through the sign-in library, obtains a Matrix session through stock upstream OIDC, hands it to the SDK, and syncs. The core follows the MAS redirects and checks bound consent. The core builds no did-login request itself. §4, §13 | CI |
| P1-02 | The core passes a P-256 software signer that returns DER to the library and never asks it for its private key; sign-in succeeds. §4.1 | CI |
| P1-03 | Every process enables the crypto-store lock, and concurrent processes leave the crypto store consistent. Moved from did-root-auth P7-09. §4.2 | CI |
| P1-04 | Two processes sharing one store keep one session. For OIDC, only one refreshes; rotated access/refresh credentials are stored atomically and reloaded by the other. Test concurrent refresh, lost responses, process crashes and stale writers against the pinned MAS/SDK behavior; use fresh DID sign-in only when recovery requires it. For external credential reload, quiesce the old client, release its store, restore the same session and device, reattach listeners, and verify resumed sync, pending work, and encryption keys. Record the handover and the behavior of ordinary SDK-managed refresh (§4.3, operator clarification 2026-11-24). §4.3, did-root-auth §9.3 | CI |
| P1-05 | By default, room keys go only to devices signed by their own account's identity, and messages from devices that are not are not decrypted. §5 | CI |
| P1-06 | When a verified user replaces their identity, sending to them fails with `VerifiedUserChangedIdentity` until the client resolves it. §5 | CI |
| P1-07 | A client can change both trust settings through the core's configuration; the defaults apply when it does not. §5 | CI |
| P1-08 | Rooms the core creates are encrypted, and the core enables no server-side key backup or secret storage by default. §5 | CI |
| P1-09 | Standard verification through the core completes by QR code and by emoji comparison, and cross-signs the other account's master key. Receiving a scan event alone does not trust; the caller's explicit confirmation does. No custom pairing events are sent. §8.3, O9 | CI |
| P1-10 | When a verified account's master key changes, the core reports the account as unverified until it is verified again. §8.3 | CI |
| P1-11 | The core reports the device check and account verification separately; nothing in the core treats an accepted connection as verification. §5, §8.3 | CI |
| P1-12 | The sign-in library is pinned exactly; the pin check fails on a floating version or branch. §10.1 | CI |
| P1-13 | Two independently signed-up clients built on the core exchange encrypted messages. Moved from did-root-auth P7-10. AC-6 (§13.8) | CI |
| P1-14 | A device added through enrollment (did-root-auth §7.4) is cross-signed through verification and then receives room keys. Moved from did-root-auth P7-13. §5, §13.4 | CI |
| P1-15 | The core rejects absent/unknown discovery modes and does not downgrade after failed sign-in. In OIDC mode it refuses an authorization response with the wrong issuer or MAS client ID, repeating the independent I2-17 probe through the real core. §13.6 | CI |
| P1-16 | Two independent device stores. Create once, discover and accept the same invitation, check joined membership and names, send first from the invitee, decrypt both ways and inspect both encrypted wire events. Reopen the device store. Replay a completed and an uncertain create, repeat join, preserve independently created rooms and refuse sends to a plaintext room. | Local P1 stack; physical phones on staging |

**Production client qualification.** Repeat the SDK and native binding checks on the candidate with both controls enabled. Exercise supported reset and reauthentication on the same device in I1-27–29 and I2-20.

**Exit:** P1-01 to P1-16 pass on stock MAS. Record outstanding coverage separately. Real Secure Enclave signing and background execution are an iOS integration gate, not claimed by software-signer tests. **Evidence:** status line with the command and results.

## 6. P2 — Swift and Kotlin bindings and packages

**Dependencies:** P1. **Status:** `code_complete`. Moved from did-root-auth's P9.

- [x] Add the narrow UniFFI interface for the implemented core operations; generate Swift and Kotlin bindings and compile local consumers.
- [x] Prepare local XCFramework, Swift package, and Kotlin build recipes. Validate with local artifacts; do not invent a GitHub Release URL or checksum or publish a package. Platform toolchains unavailable on the implementation host remain explicit packaging blockers.
- [x] Document native signer ownership, async and error handling, storage isolation, token renewal, and discovery for app implementers.

| # | Test | Runs |
|---|---|---|
| P2-01 | Swift and Kotlin bindings generate, and a minimal consumer in each compiles against the implemented API. Moved from did-root-auth P9-01. §4 | CI |
| P2-02 | The bindings are generated from the core's own UniFFI surface, not `matrix-sdk-ffi`, and the Swift and Kotlin packages contain no Matrix client or crypto state machine of their own. §4 | Review |
| P2-03 | `Package.swift` at the repository root resolves against a locally built XCFramework, and the minimal Swift consumer builds with it. §10.1 | CI |
| P2-04 | The artifacts contain no credentials, invented release URLs or checksums, or undeclared runtime dependencies. Moved from did-root-auth P9-03. | CI |

**Exit:** P2-01 to P2-04 pass on the toolchains available. A missing toolchain is recorded as incomplete packaging. H1-06 requires both native consumers to run and the acceptance command exits nonzero if either cannot run. **Evidence:** status line, local checksums, and consumer build logs.

## 7. Client conformance checks

Connections are client conventions (spec §8), so the core does not implement them. Consuming clients include these checks in their implementation plans.

| # | Test | Runs |
|---|---|---|
| C-01 | Accepting a second invitation from the same account reuses the existing connection: one connection per pair of accounts. §8.2 | Client plan |
| C-02 | After a participant adds a device or replaces its key, its connections are unchanged and no new connection is created. §8.2 | Client plan |
| C-03 | The application's own identifier for a participant maps to one Matrix user ID, never to a device dID. §8.2 | Client plan |
| C-04 | A connection exists only after both participants accept it; an invitation alone creates none. §8.1 | Client plan |
| C-05 | A control message is acted on only when the device check, account verification, and the connection all pass; a failure of any one rejects it. §5, §8.3 | Client plan |
| C-06 | Display names and avatars never decide identity or authorization: two accounts with the same display name stay distinct. §8.4 | Client plan |

## 8. P3 — Deployment configuration

**Dependencies:** P0, I1 and I2. **Status:** `blocked` on the project mirror. The stock bundle passed local deployment validation.

**Entry:** the local Matrix environment’s pinned images (I1) and the did-login image (I2) are available.

- [x] Write `deploy/` Compose definitions for the homeserver bundle (Synapse, MAS, did-login, PostgreSQL, reverse proxy) and the app-side services (Sygnal), with production settings as named templates and no real credentials (spec §10.4).
- [x] Route did-login's signed client endpoints through the reverse proxy over HTTPS. Keep did-login's, MAS's, and Synapse's admin APIs off the public routes, and did-login's upstream connections on the private network (spec §10.4).
- [ ] Pin every image by version and digest, pulled from the project's mirror (spec §10.2).
- [x] Configure Synapse's message retention with a configurable window, defaulting to seven days (spec §9, O6).
- [x] Make the server name a required setting with no default (O8).
- [x] Configure the federation allowlist from deployment settings (spec §10.4).
- [x] Measure what remains after a purge (spec §9).

| # | Test | Runs |
|---|---|---|
| P3-01 | Pull every production image by version and digest from the configured registry. Verify the selected MAS image against its release manifest and qualification evidence, and Synapse against its unmodified mirror. §10.2 | CI |
| P3-02 | The bundle starts locally from the production definition using the profile selected by I1. Through HTTPS discovery a client signs up, obtains a Matrix session through that profile and renews it under spec §4.3: standard MAS refresh. §10.4, §13, §13.6 | CI |
| P3-03 | Synapse's database uses the `C` locale, and federation is delegated through `/.well-known/matrix/server` on port 443. §10.4 | CI |
| P3-04 | Starting without a server name fails and names the setting. O8 | CI |
| P3-05 | Message retention is configured, defaults to seven days, and can be changed by configuration. §9, O6 | CI |
| P3-06 | After a purge, record what remains in state events, to-device queues, media, push and notification tables, logs, replicas, and backups. §9 | Measure |
| P3-07 | No credentials in deploy files; Sygnal push credentials, provider signing and subject-derivation secrets, and upstream registration secrets are referenced by name only. Backup configuration preserves account-ID reservations and subject mappings together with provider secrets. §10.4, did-root-auth §7.12 | CI |
| P3-08 | Through the reverse proxy's public routes, did-login's admin API, MAS's admin API, and Synapse's admin endpoints are unreachable, while did-login's signed client endpoints and OAuth endpoints are reachable. did-login reaches PostgreSQL on the private network and holds no Matrix administrator credentials. §10.4, did-root-auth §7.9, §7.12 | CI |
| P3-09 | On the local environment's two-homeserver profile (§10.3), the federation allowlist admits the listed server and refuses others. Moved from did-root-auth P8-06. §10.4 | CI |
| P3-10 | Every shipped Synapse/MAS image digest has a manifest identifying matching Corresponding Source and required build materials, retained licence/notices, and source access for recipients. For patched MAS, build from the recorded upstream base and patch revision, verify the image pin and retrieve matching modified source through the remote-user source offer on the local stack. Repeat on release and security updates. Check the manifest and packaged source locally before publication; this plan publishes nothing. §10.2 | CI |
| P3-11 | Start one rendered homeserver with an explicit empty federation allowlist. Verify the default policies and run two clients directly and through a trusted outer proxy. Check the addresses MAS and Synapse observe, ignoring client-supplied address headers. Exercise 429, burst, per-address isolation and disabled limits across did-login, MAS and Matrix. Repeat with an untrusted outer proxy. Exhaust the ordinary client budgets for the MAS and did-login socket addresses. While those budgets are exhausted, complete real sign-ins and deliver a signed logout that invalidates a retained MAS refresh token. Public traffic to the same routes stays limited. Run alongside P3-02 and the single-server messaging checks. §10.4 | CI |
| P3-12 | Before admitting a second member, size separate federation and server-key limits and test two real homeservers. A listed peer can exchange messages under representative load. Peer throttling leaves app sign-in, sync and messaging available. Repeat P3-09 for member admission. §10.4 | Federation rollout gate |
| P3-13 | Generate operator settings, render public and private CA profiles, start a local provider by immutable image ID, initialize twice, verify the public TLS/discovery, RS256 and admin-route checks before client setup, verify that a fresh-shell re-render preserves all member policy and that the first upgrade imports prior rendered settings or stops before replacing them, confirm the five services have a restart policy of `unless-stopped`, admit two test accounts with unbound operator invitations and exchange an encrypted message. Issue a four-minute invitation with the phone’s exact signup DID as `sub`. Verify that another key is refused and the intended key can still use that token. Serve the renewed certificate after replacing live symlinks and reloading nginx. §10.4 | CI |
| P3-14 | Run the standalone operator client with two invitations. Verify the stored encrypted event, decrypted payload and successful MAS refresh before key removal and `invalid_grant` afterward, retaining the latest token after every rotation. Exercise the same client in CI with the disposable CA. Verify that failed discovery identifies the URL and distinguishes DNS, TLS, HTTP status and a missing discovery key. On each issuer-mode staging installation record a successful client run using public DNS and system trust roots. Hosted evaluation uses H2-02. The hosted check can run from another network. For an upgrade and reboot, verify automatic service recovery and exercise public discovery and the release-matched client externally. Record did-chat and did-root-auth revisions separately for server and client, including older-client compatibility runs. | CI and operator staging gate |

**Exit:** P3-01 to P3-05 and P3-07 to P3-11, P3-13 and the local part of P3-14 pass, and P3-06's measurements are recorded. P3-12 gates the addition of a second member. **Evidence:** status line and the sanitized measurement report.

## 9. Matrix sign-in integration

I1 exercises stock MAS with an isolated OIDC fixture. I2 uses real did-login and its generic sign-in library (did-root-auth P6A and P7). I3 requires did-root-auth P8. Local development can proceed while I1-19 and I1-23 block production.

### I1. Local Matrix environment and feasibility gates

**Dependencies:** P0. **Status:** stock probes executed. Production qualification is `blocked` on I1-19 and I1-23.

**Entry:** local container runtime available; no cloud credentials required.

- [x] Configure and start the isolated stack with pinned Synapse, MAS and PostgreSQL, persistent test volumes, private credentials, readiness checks, the `C` locale and the optional second homeserver.
- [x] Record the exact image versions and digests.
- [x] Exercise repeatable initialization, readiness, start, stop and cleanup of the named disposable volumes.
- [x] Run the isolated OIDC fixture as MAS’s only upstream with password login disabled.
- [x] Run the headless new/returning-user probes and record consent, cookies, callbacks, algorithms, subject and device continuity, refresh, delivered and missed logout, and reset. P1/I2 complete the real SDK handoff. The [I1 results](../../research/i1-stock-mas.md) identify the two failed gates.

| # | Test | Runs |
|---|---|---|
| I1-01 | One command starts Synapse, MAS, and PostgreSQL from a clean checkout, twice in a row, with no manual steps. AC-1 | CI |
| I1-02 | Every image is pinned by version and digest. §10.2 | CI |
| I1-03 | Synapse's database uses the `C` locale. Synapse and MAS password login and registration are disabled. §13.7, §10.3 | CI |
| I1-12 | **Feasibility gate (§13.1):** with the stand-in provider as MAS's only upstream and password login disabled, the client core signs in a new and a returning user headlessly, approving only the pinned MAS consent form for the authorization it started (see below), and the MAS token works for `whoami`, sync, device-key upload, room creation, and sending. AC-2 | CI |
| I1-13 | A second sign-in with the same `sub`, from a second client, reaches the same MAS user. AC-8 | CI |
| I1-14 | A client asking for a device ID it used before gets that device back with its keys, and peers see no new device. AC-4 | CI |
| I1-15 | Sign in devices A and B with one subject, distinct upstream session IDs and separate cookie jars. Deliver logout for A. Test A’s access, retained refresh and cookie reauthorization, verify A’s device is deleted, then refresh B, sync and check its uploaded keys. Repeat with a subject-only logout at account lock and require both devices to lose access. Measure effective rejection including cache delay. AC-5 | CI |
| I1-16 | MAS accepts ID tokens signed with `RS256` and with `ES256` when configured for each, and refuses a wrong `aud`, an expired token, and an unknown `kid`. §13.7 | CI |
| I1-17 | MAS imports the provider’s 64-character lowercase-hex `sub` verbatim as localpart with no page, and imports a suggested name only as display name. Duplicate display names do not affect sign-in; an injected localpart conflict fails closed without linking accounts. Never lowercase an arbitrary subject or DID. §13.7, D4 | CI |
| I1-18 | Standard MAS refresh keeps the device ID and encryption keys. Record access/refresh rotation behavior, crash recovery constraints, and session counts. Separately record fresh DID reauthentication behavior; it is not a substitute for server-enforced revocation. §13.1, O16, AC-4 | CI |
| I1-19 | Use an owner-only, separate reset sign-in. The ordinary Matrix credential cannot call the reset mutation. Require a fresh provider proof for each approval. Replace an existing master key once, then try another replacement and try reopening the allowance with the retained access token, refreshed reset token, and MAS cookie without another proof. Repeat after removal. A timeout or voluntary token revocation does not prove this. Measure the Synapse allowance separately (immediate use and expiry). §13.5 | CI |
| I1-20 | matrix-rust-sdk finishes an OAuth login whose redirects the client followed itself, and the session syncs. Record the SDK calls used. §13.1 | CI |
| I1-21 | Probe native loopback/private-use callbacks in query mode and HTTPS callbacks in fragment mode, recording which forms MAS accepts. At least one usable form must pass; every supported form preserves registered query parameters, validates state and the expected mode, rejects duplicate/ambiguous parameters, and reads the code without requesting the callback or any non-HTTPS URL. §13.1, SIWK §3.6.1.1, AC-10 | CI |
| I1-22 | The upstream sign-in is run with the client's cookie jar on and off; record whether MAS needs its cookies returned. The client discards the cookies after the sign-in. §13.1, SIWK §3.6.1 | CI |
| I1-23 | Block MAS’s receiving back-channel logout endpoint, remove the sign-in at the stand-in provider, and measure Matrix access while a hostile client retains refresh tokens and MAS cookies, continuously refreshes, and attempts to obtain fresh sessions. Prove a finite server-enforced maximum, including any final access-token TTL/cache delay, and record the settings. Inactivity expiry or voluntary credential disposal is not a pass; if no bound is supported, the OIDC profile fails this requirement. §13.1, §13.7, O16 | CI |

**Exit:** Report I1-01–03 and I1-12–23 individually. I1-04–11 remain reserved for the [personal-session prototype results](../../research/i1-evidence.md) associated with O19. Development proceeds with stock MAS; production exit requires I1-19, I1-23 and I1-24–30 below on the candidate build.

**Operator settings and upgrade behavior (§13.3).** Run I1-24–27 with both a stock browser-based Matrix client and the did-chat core. Record the current stock sign-in, refresh and cross-signing reset flows as the baseline.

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

The MAS fork is the planned production path. Open the Element issue before patch development, then submit the changes as pull requests. Record the agreed headless interface and upstream freshness contract as handoffs. Whether to retain personal sessions as a break-glass option remains open under O19.

A client never switches profiles on error. Keep production blocked until the selected build passes qualification. Record the decision and the tested server settings before production release.

### I2. Real provider and MAS integration

**Dependencies:** I1 observations and did-root-auth P6A/P7. Development validation uses the real provider, stock MAS and Synapse. I2-18 and I2-20 remain production gates.

**Entry:** Real did-login image available, I1 findings recorded.

- [x] Use the exact did-root-auth revision in `deploy/did-root-auth.rev` for the evaluation-capable provider and matching conformance sources.
- [x] Register MAS with pairwise subjects and required back-channel logout. Use its approved upstream client authentication and a separate public native client with PKCE. I1-23 remains blocked.
- [x] Serve the provider base URL, `mode: oidc` and upstream client ID through trusted Matrix discovery. Use org.oma3.chat.did_login in every deployment (O2, decided).
- [x] Build the stock provider from the sibling checkout for local tests. Keep provider operator access private.

| # | Test | Runs |
|---|---|---|
| I2-04 | Fetch `/.well-known/matrix/client` over HTTPS through nginx. Verify the homeserver URL, trusted provider base URL, mode `oidc` and MAS’s client ID at did-login. Check discovery-file access and TLS-key protection on fresh and reused fixtures. The signed audience uses the provider origin. §13.6 | CI |
| I2-10 | Build the stock release image from did-root-auth and record the digest. Verify administrator credential isolation and the build checkout against `deploy/did-root-auth.rev`. Require Compose to wait for provider readiness. Verify the installed healthcheck fails while the running provider returns HTTP 503 on loss of database access and passes after access is restored. | CI |
| I2-11 | With the bundle's configuration, did-login has MAS as its only registered service and holds no MAS or Synapse administrator credential. A test client signs up at did-login and signs in to MAS through it without a browser, and its Matrix calls work. §13.1, §13.7, AC-2 | CI |
| I2-12 | Removing a device at did-login ends its MAS session through back-channel logout within the time I1-15 recorded; locking the account ends all of them; neither can sign in again. §13.1, AC-5 | CI |
| I2-13 | A pending account in approval mode gets no did-login token and so cannot reach MAS; once unlocked it signs in. O7 | CI |
| I2-14 | Two devices of one account sign in to the same Matrix user, each with its own device. AC-8 | CI |
| I2-15 | Reapplying the bundle's configuration, and deleting and re-registering MAS with did-login on the same host, leave every account's `sub` and Matrix user unchanged. A registration change that would move MAS's redirect URI to another host, or change its subject type, is refused by did-login, and nothing changes. §13.7, AC-9, did-root-auth D22, D24 | CI |
| I2-16 | With did-login's setting that requires a logout URI on, registering MAS without one is refused. §13.7, did-root-auth §17.1 | CI |
| I2-17 | An independent probe using did-root-auth’s sign-in library refuses an authorization response naming another `client_id` or `issuer`; another service’s sign-in cannot complete as MAS’s. This test does not depend on the shared core, which is built after I2 and repeats the check in P1-15. §13.1, §13.6 | CI |
| I2-18 | Repeat I1-23 against real did-login: block MAS’s receiving logout endpoint, remove a key, and retain/use refresh tokens and MAS cookies continuously, including attempts to create fresh sessions. All Matrix access ends within the server-enforced bound recorded in §13.7. No finite bound means failure, not a documented pass. §13.1, §13.7, AC-5 | CI |
| I2-19 | Discovery and deployment use upstream OIDC for either MAS build. Reject unexpected modes. | CI |
| I2-20 | On the OIDC profile, reset approval works end to end through MAS with fresh signed authentication at real did-login; removed or unenrolled keys cannot approve it. No reset integration/admin credential is installed. §13.5 | CI |

**Exit:** Run I2-18 and I2-20 with real did-login on the qualified production candidate. Report those outcomes separately from development results. Development can pass while production remains blocked. The [I2 evidence](../../research/i2-evidence.md) also preserves the earlier personal-session measurements under O19.

### I3. Matrix acceptance

**Dependencies:** I2; did-root-auth P8. **Status:** `not_started`.

- [ ] Run did-root-auth's sign-up, login, and device scenarios against this integration where they reach Matrix, and record real token timing.
- [ ] Use the local environment's second homeserver for audience separation.

| # | Test | Runs |
|---|---|---|
| I3-01 | Renewing a token after encryption setup keeps the device ID and identity keys; peers see no new device. Moved from did-root-auth P7-14. AC-4 | CI |
| I3-02 | Measure expiry and revocation after sign-in, removal and lock, including introspection caching and a lost logout with retained active credentials. §13, AC-5 | CI |
| I3-03 | Both DID suites sign up through each MVP admission mode, and their tokens work for Matrix calls. did-root-auth AC-3 | CI |
| I3-04 | On the two-homeserver profile, a signature for one homeserver's did-login is rejected at the other. AC-7 | CI |
| I3-05 | Pending upstream accounts cannot sign in. Unlock grants access to the same account (I2-13). O7 | CI |
| I3-06 | For the selected profile, signup key A creates account A, authorized key B enrolls and A is removed. B signs as `did=B, account_id=A` and reaches the same Matrix user with its own device. Removed A cannot sign in or recreate the account through signup. With OIDC, the stored subject also stays unchanged. Exercise continuity through an active enrollment. A MAS browser session alone cannot authorize a new enrollment (§13.4). did-root-auth D26 | CI |

**Exit:** I3-01 to I3-06 pass. Encrypted messaging and verification between clients (AC-6) are proved by P1. **Evidence:** status line and the timing report.

## 10. Signup and account continuity

### H1. Direct signup and client continuity

**Dependencies.** I2, P1 and provider-side decision checks. **Status.** `in_progress`. H1-01, H1-03, H1-04 and H1-06 passed for the direct client on the local stack. H1-02, H1-02a and H1-05 are deferred.

| ID | Test | Runs |
|---|---|---|
| H1-01 | Start new and returning logins with the real provider. In a separate consent check present a form for a different grant, then complete a clean attempt. Require rejection of the first and a bound consent, matching callback state, PKCE code exchange, SDK sync and ordinary MAS refresh on the second. | CI, local I1/I2/P1 |
| H1-02 | With an authenticated personal admission account, try registering a signup key with missing or mismatched possession proof, then with valid proof. Require only the valid registration to succeed. Sign up with the account key. Authorize one device-bound key per phone and sign in to Matrix with that device. Adding the second phone must require neither the first phone nor a new signup decision. | Deferred, admission-service fixture and two phones |
| H1-02a | Start with synced material for one account. Compare the full verified `whoami` and homeserver with the association before opening the store or importing secrets. Try another user or server and a cancelled or superseded callback. Require rejection without opening or modifying either store. The matching active transaction may proceed. | Deferred, core and native app |
| H1-03 | Hold four new signed signup decisions open against one PostgreSQL cluster. While they wait, sign in an existing account, refresh another and send an encrypted event. Require successful decryption and bounded signup concurrency. Repeat with an unavailable evaluator, concurrent attempts and an expired operation. Record handler, decision and database headroom for returning users. | CI, local stack and provider database suite |
| H1-04 | Start agent setup with a denied, unavailable or busy evaluator, then allow it. Check a fresh signature per attempt, bounded backoff with jitter, Retry-After and one shared 15-minute deadline. Cancel during a wait and inject a terminal signer error. Require each to stop promptly, and explicit resumption to reuse the original key. Retry signup with a removed original key and require denial of account reclamation. | CI, core retry tests and real provider |
| H1-05 | Enroll a second phone on the established personal account and verify the existing public cross-signing identity before import and sync. Require one MXID, distinct device keys and a trusted encrypted exchange with an agent. Open an older message with and without its Megolm session. Only the matching key decrypts it. Verify server-side key backup and secret storage remain disabled and that a new account cannot take over the old account or store. | Deferred, two physical phones and an agent-side client |
| H1-06 | Distinguish HTTP 429 and 5xx (including 500), HTML 404, the three SIWK admission answers and provider refusal. Preserve optional status, Retry-After and code. Exercise both signer callbacks, user cancellation, temporary key unavailability, unspecified failure, invalid key or signature output and OS randomness failure. Ordinary outages and local failures stop the attempt. Run both native consumers, check typed fields and verify a missing Java runtime exits nonzero. §14.1 | CI, core and binding tests, P2 consumers |

**Exit.** H1-01, H1-03, H1-04 and H1-06 must pass for the direct implementation, including returning-user isolation and denial of signup by a removed key. Closing the personal contract also requires H1-02, H1-02a and H1-05 on the native implementation, including physical-device evidence.

### H2. Deployment continuity and hosted admission

**Dependencies.** P3, a committed provider revision with evaluation support, and an operator-authorized decision service and test identities. **Status.** `in_progress`. P3-14 qualified hosted issuer invitations. The fresh-bundle restore passed locally. The operator’s staging backup, hosted onboarding and existing-account upgrade rehearsal still need evidence.

| ID | Test | Runs |
|---|---|---|
| H2-01 | Pin the evaluation-capable provider revision, build from clean checkouts and record the resulting digest. Upgrade an isolated copy using its saved render policy and test both new and existing database roles. Restore the provider secrets, registrations, mappings and stores. Require unchanged discovery, account, Matrix user and device, and connection capacity for returning accounts. Exercise the one-way issuer-to-evaluation switch, public and private CA settings and provider-only read-only mounts. Verify that the invitation helper stops issuing, a fresh DID with an outstanding invitation receives 403 `admission_invalid`, and missing evaluation settings stop a re-render. Confirm the existing account keeps its Matrix user and device during a decision-service outage. Record the subject-secret check from the live volume. Verify the independent copy and the coordinated backup using a native post-quantum age recipient, then start the isolated restored bundle. Check the mounted caller key, registered public DID and HTTPS decision target on the authorized installation. | Local upgrade/restore and authorized hosted configuration |
| H2-02 | Provision fresh staging with new secrets, new databases and evaluation enabled before the first signup. After verifying the backups, demonstrate admission without invitations for every required client type. The existing-installation switch and upgrade rehearsal are separate H2-01 checks. From an external network, use public TLS with the authorized hosted decision service. Exercise denied and eligible new signups, sign in two admitted clients and exchange an encrypted message. Remove one enrollment while retaining its credentials. Confirm delivery ends that session, refresh fails and the other client still works. Record retained-credential behavior separately when delivery is withheld under H3-02. | Authorized hosted operator and external client |
| H2-03 | Only if replacing the existing upstream, rehearse on a disposable deployment copy. Map existing identities, exercise a collision, log in on the original devices and roll back. Require identical Matrix users and usable device stores before and after rollback, and refusal to link the colliding user. | Conditional, isolated migration rehearsal |

**Exit.** H2-01 and H2-02 require recorded restore and hosted evaluation results. Run H2-03 before any upstream replacement. Switching signup admission alone preserves existing accounts and requires no staging reset.

### H3. Production MAS qualification

**Dependencies.** A MAS candidate with both §13.3 controls and a real did-login build supporting the agreed freshness contract. **Status.** `blocked`. Stock MAS failed I1-19 and I1-23.

| ID | Test | Runs |
|---|---|---|
| H3-01 | With an existing cross-signing identity and an authenticated MAS session, request two resets through the supported client flow. Require fresh, transaction-bound upstream proof for each, single use and rejection after key removal. Verify ordinary first-time setup. Repeat the applicable settings cases in I1-24–29 and I2-20. | Production candidate, real provider, browser client and core |
| H3-02 | Select an absolute session deadline and run I1-23 and I2-18 with logout withheld after removal and credentials still in active use. Measure the last successful use of refresh, cookie reauthorization, legacy login and outstanding access tokens, including Synapse cache delay. Require denial within the accepted bound across all paths, including existing sessions when enabling the policy. Verify eligible users can sign in again on the same device. Measure delivered logout and emergency MAS lock separately. | Production candidate, real provider, browser client and core |

**Exit.** Close H3 only when both controls pass the I1 settings and upgrade suite and real-provider I2 checks. Record the production interval, measured worst case including cache delay, and emergency-lock timing separately.

### Linux provider startup, 2026-12-15

The [hosted Ubuntu run at `544cffe`](https://github.com/signerset/did-chat/actions/runs/49690448369/job/153062510182) failed during stack startup. Its pre-cleanup output did not identify the provider error. Using that revision, provider `d273590f80c4dfb7f217eba7702036a2455de678` and the generated fixture on a native Linux filesystem reproduced the exit. PostgreSQL was healthy. The provider exited 1 with `OOMKilled=false` and logged `cannot read logout CA`. Its UID was 65532 and the public CA was owned by UID 1001 with mode 0600. Changing only that file to 0444 let the same stack start and pass provider discovery. Returning it to 0600 reproduced the error. Preparing the existing fixture repaired the mode and discovery passed again.

H1 now reports sanitized provider and dependency diagnostics before teardown. `scripts/check unit --phase H1` passed two startup regressions and eight Rust tests. `scripts/check unit --phase I2` passed four manifest regressions. The two H1 and five I2 live stack tests passed locally. In the [hosted run at `22473a0`](https://github.com/signerset/did-chat/actions/runs/49740672887/job/153228328646), unit checks passed, H1 failed during startup with the provider still running, and I2 was skipped.

Docker Compose v2.39.4 reproduced the failure at `22473a0`. The running provider had a disabled healthcheck and `up --wait` exited 1 with `has no healthcheck configured`. With the provider image’s Bash probing `GET /ready`, the same command exited 0 and Docker marked the provider healthy. I2-10 denied the provider access to its disposable database, independently observed HTTP 503, verified the installed probe exited 1 and restored access. The probe then passed again.

On that Compose version, `scripts/check stack --phase H1` passed both live checks and `scripts/check stack --phase I2` passed all five. Both unit suites also passed. **Provider stack acceptance** runs these suites on the pushed commit and records both repository revisions.

The [hosted run at `72e4f182`](https://github.com/signerset/did-chat/actions/runs/49743653024/job/153237985610) passed unit checks, failed H1 and skipped I2. On a Linux filesystem, the pinned nginx image returned HTTP 403 for `/.well-known/matrix/client` and logged a permission denial opening the file. Preparing the same fixture with `tls/` at 0711 and `matrix-client.json` at 0444 produced HTTP 200 with the expected discovery document. The nginx worker (UID 101) could read discovery, could not list the directory and could not open `key.pem` (0600). The enclosing fixture remained 0700.

Removing either the worker’s directory traversal or its file read permission reproduced the 403 independently. Restoring both returned 200. With the repair, the H1 and I2 unit suites passed, including the fresh and reused fixture assertions. The local H1 and I2 stack suites passed all seven live checks with Matrix discovery included in startup.

### Local provider image qualification, 2026-12-15

`scripts/check unit --phase I2` passed the four Docker manifest-pin regressions. `DOCKER_API_VERSION=1.47 scripts/check stack --phase H1` passed both live tests with Docker omitting `Descriptor`. A second H1 run filtered the initial build inspection to model an empty `RepoDigests` list. The registry transfer, digest inspection, container startup and two H1 tests used real services. Both runs measured four occupied decision slots and zero provider database connections during evaluation. `scripts/check stack --phase I2` passed with the normal Docker API and verified the running provider’s digest reference.

The [hosted check for 3e0ec50](https://github.com/signerset/did-chat/actions/runs/49671985266) failed before H1 acceptance. Hosted qualification of the fix requires a new revision and run.

### Two-device room evidence, 2026-12-12

On the `709e0fe` core with provider `d273590`, two disposable device stores completed invitation, join, an encrypted first message from the invitee and an encrypted reply. The original staging invitation error was not captured.

`scripts/check stack --phase P1` passed against a disposable homeserver. P1-16 checked the invited and joined states for the same room ID, the peer's exact user ID and display name, both encrypted events as stored by Synapse, and decryption after reopening the same device store. The final focused `two_phone_room` run also interrupted the local room-ID write after Synapse created the room. After restart the same create operation returned an uncertain outcome. The creator saw the original room plus exactly one new room, and the recipient saw one new invitation. A joined plaintext room refused Send. The Rust workspace library tests (8), Clippy and the development Apple package and Swift consumer passed. The [native app handoff](../../handoffs/native-app.md#rooms-on-the-phone) describes the remaining physical two-phone staging check.

### Fresh staging backup and admission evidence, 2026-12-09

`scripts/check unit --phase P3` passed. A disposable Compose installation used the pinned provider image from the December 8 run, fresh operator-generated settings, empty volumes and evaluation from startup. Before any signup, the walkthrough encrypted the independent subject-secret copy and the cold deployment archive with age 1.4.0. `age-inspect --json` reported only `mlkem768x25519` for both files. The backup procedure rejected a classical recipient. Authenticated decryption rejected damaged ciphertext, and the checker rejected a different 32-byte subject secret.

The independent copy and the copy recovered into a second Compose project both passed `scripts/subject-secret-check verify` against the recorded issuer check. All five restored services started from the recovered settings and volumes. The active public signing key ID matched and the MAS registration validated. Over local HTTPS a decision fixture checked the caller’s signature, denied one new DID with `403 signup_closed` and admitted two other DIDs without invitations. Both projects ran on one disposable Docker host. H2 still requires the operator’s offline restore, intended clients with the hosted decision service, and separate existing-account continuity checks.

### Bundle admission and custody evidence, 2026-12-08

`scripts/check unit --phase P3` passed fresh evaluation provisioning and in-place configuration, canonical Ed25519 and P-256 caller DIDs, system-root configuration and provider-only read-only mounts. The invitation helper refused to issue tokens after evaluation was configured. Removing saved evaluation settings stopped the re-render.

`scripts/check stack --phase P3` used the clean did-root-auth checkout at the [release pin](../../../deploy/did-root-auth.rev), `d273590` in this run. The local provider image ID was `sha256:04a14b5e45a9a9f5169e9658c43344bf30f4e9fe00c8eb9c80e9df866c064533`. The operator switched an issuer installation to a private-CA HTTPS evaluator. Its live subject-secret check matched across provider recreation. A fresh signup with an outstanding invitation received HTTP 403 `admission_invalid`. The existing account retained its Matrix user and device and synced with the decision service offline. The fixture verified the caller’s Ed25519 signature and exercised denial, outage and approval. P3 also exercised issuer signups, encrypted messaging, retained-refresh logout, ingress, renewal, federation and push. `scripts/check stack --phase H1` passed with four occupied evaluation slots, zero provider database connections during the wait, and working returning-client traffic.

The baseline procedure fetched the reviewed checker into a disposable shallow checkout of `24181b2` from a local repository mirror. It recorded and verified a test value with the checkout still at that revision. H2-01 still needs the coordinated offline and snapshot restore and authorized hosted configuration. H2-02 requires the deployment’s real decision service and clients. `scripts/check mirror --phase P3` exited 77 because the operator mirror and provider reference were unavailable.

### Direct-profile evidence, 2026-12-04

`scripts/check ci --phase H1` passed seven core unit checks, one native error conversion check and two live-stack tests with real did-login, MAS 1.28.0, Synapse 1.165.0 and an HTTPS decision fixture. H1-01 rejected consent for another grant in the core and completed new and returning logins, SDK sync and ordinary MAS refresh on the stack.

For H1-03, four of the eight signup handlers waited on four occupied decision slots. PostgreSQL reported zero connections for the provider role at that sample, against a limit of 24. A duplicate signup returned `operation_in_progress` and a fifth distinct applicant received `upstream_unavailable`. With the slots occupied, with one ticket expired, and with the evaluator returning HTTP 503, an existing account signed in on its original device, another rotated its refresh token, and the recipient decrypted the new event. The expired operation’s reply was refused. The decision service’s separate `node scripts/test-local-postgres.mjs evaluation` suite passed both signing algorithms against real did-login and disposable PostgreSQL, including expired-slot reuse across replicas.

The P3 unit and stack runs covered the existing-role change from unlimited to 24 connections, issuer sign-in, retained-refresh rejection after delivered logout, and two-server federation. The I2 and P1 stack runs covered the existing direct-provider and SDK regressions. The [upgrade procedure](../../../deploy/README.md#upgrade-a-running-homeserver) applies the role budget to a running bundle. Hosted decision-based admission, coordinated production restore, I1-19 and I1-23 remain release gates.

### Initial agent setup evidence, 2026-12-04

H1-04 exercised the public setup call through denial, outage and admission. The platform signer received a different signup nonce on every attempt. Cancelling while the subsequent Matrix authorization signature was pending returned `SignupCancelled` within the two-second test limit. Using the same key and directory, the client then resumed and synced while the evaluator was unavailable, without requesting another decision. After enrollment and removal of the original key, that key’s signup returned `account_id_reserved` and the replacement retained the Matrix user. The core unit checks exercised Retry-After, jitter bounds, the shared 15-minute admission deadline and terminal signer errors.

H1-06 verified one signup attempt for an ordinary outage or signer failure. The real provider returned 409 `account_id_reserved` for the removed original key. The binding test checked the optional status, delay (including rounding and zero), and protocol code. With host Java 21, `scripts/check acceptance --phase H1` rebuilt both packages and ran the Swift and Kotlin consumers over loopback HTTPS. They received HTML 429, 500, 501, 502, 503, 504, 599 and 404 with a 13-second delay. Their own public-key and signing callbacks exercised unavailable, cancelled, misconfigured and unspecified failures. Unexpected exceptions and invalid signer output reached the caller with the expected kinds and no HTTP facts or private exception text. The fixture received no signed POST for any local failure. Swift also rejected the untrusted certificate. The Linux Swift consumer passed against the Linux host library. With Java removed from PATH and `JAVA_HOME` unset, the acceptance command exited 1 before packaging. `scripts/check ci --phase P1` and `scripts/check ci --phase I2` passed the existing enrollment, login and renewal cases. `scripts/check ci --phase P3` passed the operator client’s discovery diagnostics and retained-refresh logout check on the disposable bundle.

## 11. Risks

| Risk | Effect | Mitigation |
|---|---|---|
| The crypto-store lock misbehaves between processes | Corrupted crypto state | P1-03 tests it before any agent relies on it |
| A stale client keeps syncing or writing during credential reload | Lost updates or broken encryption continuity | P1-04 checks the controlled handover and shared-store lock |
| did-root-auth's sign-in library changes under the core | The core breaks on update | Exact pins (P0-03, P1-12); each bump is its own change |
| Swift or Kotlin toolchains are unavailable | Packaging incomplete | P2 records it; the core (P1) doesn't depend on it |
| MAS shows a page during the upstream sign-in | Headless clients and agents cannot sign in through §13.1 | I1-12 checks consent binding on each MAS candidate. An unexpected page blocks that build. Consider an identity assertion grant to MAS once SIWK open issue 6 settles (O5) |
| MAS ignores back-channel logout for one `sid`, or the logout is lost | A removed device keeps MAS access until MAS's own limits end it, possibly never with refresh tokens | I1-15/I1-23 and I2-18 prove server-enforced limits despite retained refresh tokens/cookies and active use. Standard refresh remains enabled. If no finite bound exists, keep production blocked under D5 |
| MAS's public host changes, or the homeserver moves to another did-login deployment | Every account gets a new `sub`, so every Matrix user would be new | did-login refuses sector changes (did-root-auth D24); spec §13.7 fixes MAS's host; I2-15. Require the H2-03 migration and rollback rehearsal before changing the upstream identity namespace |
| Introspection caching delays revocation | A removed key keeps Matrix access | Measure delivered logout in I1-15 and I3-02. |
| Delivered logout leaves an account session usable | Account lock is ineffective | I1-15 and I2-12 test each device. |
| did-root-auth’s provider or client contract changes | The integration breaks on update | Exact pins (I2-10); run the stock MAS lifecycle and signed-library tests on each bump |

## 12. Cross-repository work

- **`did-root-auth`:** the sign-in library this plan pins, and the `did-login` crate and conformance tests the sign-in integration pins (spec §11). This repository changes nothing there.
- **This repository:** I1 supplies the local environment and I2 the integrated provider used by P1 and P3.
- **`native app`:** apply `docs/handoffs/native-app.md` to the iOS spec. After P2, the app consumes the Swift package and implements the Secure Enclave signer.
- **Agent hosts** load the [matching CLI skill](../../../cli/SKILL.md) and test wake delivery, restart recovery and reply policy in their runtime. `python3 scripts/check-cli-stack` covers local Matrix delivery and foreground command handoff. Measure host wake latency separately from model execution.

## 13. Completion record

| Phase | Status | Evidence |
|---|---|---|
| P0 | code_complete | 2026-11-24, macOS arm64, Rust 1.100.0. `scripts/check ci --phase P0` passed P0-01–05 with actionlint 1.7.7 and Gitleaks 8.30.1. Also ran `scripts/check build`, `scripts/check fmt`, and `scripts/check lint` in a fresh source-only copy with an empty target directory (unborn branch). Cargo.lock resolves matrix-sdk 0.19.1. Local evidence only. |
| P1 | code_complete (local) | 2026-11-30: `scripts/check ci --phase P1` passed with the real provider. Two-process rotation, crash recovery, changed identity, fresh verification and both upstream binding checks passed. Physical-device checks remain external. The stock source pin is in `deploy/did-root-auth.rev`. [SDK evidence](../../research/client-evidence.md). |
| P2 | code_complete (local packaging) | 2026-11-30: `scripts/check ci --phase P2` built the Apple framework and Kotlin JAR and checked both native consumers. Physical-device integration is external. |
| P3 | blocked (mirror) | 2026-12-02: P3-14 passed locally and on a member staging server with public DNS and a Let’s Encrypt certificate. The operator also confirmed automatic recovery after upgrading to `e38ff31` and rebooting. Public checks and the earlier arm64 Mac client (did-chat `7c2c2da`) passed externally against server `e38ff31`. Both used did-root-auth `24181b2`. A hosted `e38ff31` client run against the rebooted server remains unverified. `scripts/check stack --phase P3` passed for the single-server stock bundle, including operator-generated settings, repeat initialization, issuer invitations, local certificate renewal (P3-13), encrypted messaging, direct and proxied ingress plus sign-in and signed logout under exhausted client budgets (P3-11), retention, the existing federation allowlist regression and the Sygnal smoke. P3-12 is pending for a second member. `scripts/check mirror --phase P3` exited 77. [Deployment results](../../research/deployment-evidence.md). |
| I1 (stock MAS) | blocked | 2026-11-30: `scripts/check stack --phase I1` exited 1; the unused allowance expired at 601.0 s. The supplemental pinned OIDC compatibility suite ran separately. I1-19 and I1-23 failed on the pinned MAS. See [stock MAS probe results](../../research/i1-stock-mas.md). |
| I2 (stock MAS) | blocked (production), local checks passed | `scripts/check stack --phase I2` exercised the two-device lifecycle, account approval/lock and stable subjects after registration changes. I2-18 and I2-20 remain blocked. [Local test results](../../research/i2-evidence.md). |
| I3 | not_started | This phase requires did-root-auth P8 integrated acceptance. I1 and I2 record their own expiry measurements, enrollment tests and outstanding reset gate. |
| H1 | in_progress | H1-01, H1-03, H1-04 and H1-06 passed locally. Personal enrollment and two-phone checks remain deferred. [Direct-profile evidence](#direct-profile-evidence-2026-12-04) and [initial setup evidence](#initial-agent-setup-evidence-2026-12-04). |
| H2 | in_progress | P3-14 records the issuer-invitation profile. The [fresh-bundle restore](#fresh-staging-backup-and-admission-evidence-2026-12-09) passed locally. Hosted evaluation, operator custody and the existing-account upgrade rehearsal remain open under H2-01 and H2-02. |
| H3 | blocked | I1-19 and I1-23 remain open. Repeat the corresponding I2 tests with real did-login. |

The November 24 [I1 feasibility results](../../research/i1-evidence.md) and [I2 conformance results](../../research/i2-evidence.md#personal-session-prototype-2026-11-24) cover the personal-session prototype. Its code was removed on 2026-11-30 in `8eb274d`. [O19](spec.md#12-open-decisions) leaves open whether to retain the design as a break-glass option.
