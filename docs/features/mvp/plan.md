# did-chat — MVP implementation plan

Production MAS selection follows the [I1 qualification gates and fork decision](../sign-in-integration/plan.md#3-i1--local-matrix-environment-and-feasibility-gates). Existing client and stack completion records apply to the profile they tested.


Date: 2026-11-21. Moved from did-root-auth's plan (its P7 crypto-store test and P9 bindings and packaging) when messaging was separated from sign-in (did-root-auth D16), and extended to cover every requirement in [spec.md](spec.md). Updated on 2026-11-22 for did-root-auth D17: its Matrix reference-client tests joined P1, and the sign-in integration has its own plan. Updated 2026-11-24 for the selected complete deployment profile, standard refresh, stable account identity and source-distribution checks (D3, D4).
Status: See the completion record for local validation and external gates.

D7 selects the optional brokered profile. Its [feasibility and integration plan](../human-agent-sign-in/plan.md) tracks broker logout under O18 and preserves the I1-19 and I1-23 production gates. The evidence below covers the existing direct profile.

## 1. Scope and stopping point

Implement the shared client core, its Swift and Kotlin packages, and the deployment configuration in [spec.md](spec.md), through locally validated code ready for review and integration. Stop before committing, pushing branches, opening pull requests, publishing packages or images, provisioning cloud resources, configuring DNS, or deploying. GitHub and host operations follow did-root-auth's `docs/features/mvp/orchestration.md` until this repository has its own.

The sign-in integration and the local Matrix environment are planned in [../sign-in-integration/plan.md](../sign-in-integration/plan.md). The agent client, the wake gateway, host adapters, message handling, and control messages are not planned yet. Their spec and plan are written from the research notes first (spec §6, §7, §11). Connection screens and onboarding belong to each client's own spec; §7 lists the connection checks those clients' plans must include.

**Entry dependencies.** P1 needs did-root-auth P4, P6A and the generic P7 sign-in library, plus the stock MAS integration in I2. Local SDK tests continue while I1-19 and I1-23 block production.

## 2. Execution contract

As in did-root-auth's plan §2. Every test has an ID (`P<phase>-<nn>`) and cites what it proves; citations are to this spec unless marked did-root-auth. `CI` means a deterministic command, written and run locally now, that the CI workflow runs once the code is pushed. `Review` means a check the reviewer performs on the pull request and records in the evidence. `Measure` means a recorded measurement, not a pass or fail. Status vocabulary: `not_started`, `in_progress`, `blocked`, `code_complete`.

## 3. Phase dependencies

| Phase | Work | Depends on | Parallelism |
|---|---|---|---|
| P0 | Workspace, test runners, and CI workflow | None | First; shared files |
| P1 | Shared client core | P0; did-root-auth P4 and applicable P7; stock sign-in integration I2 and did-root-auth P6A | Serial |
| P2 | Swift and Kotlin bindings and packages | P1 | Serial |
| P3 | Deployment configuration | P0; sign-in integration I1 (local environment and pinned images) and I2 (did-login image) | Alongside P1 and P2 |

## 4. P0 — Workspace, test runners, and CI workflow

**Dependencies:** none. **Status:** `code_complete`.

- [x] Establish the Rust workspace for `core`, with `ffi` added in P2. Do not create empty implementations for the agent client or the wake gateway.
- [x] Pin matrix-sdk at the version in spec §2, and record the Rust toolchain. The did-root-auth pins wait until its crates exist: the sign-in integration's I2 and this plan's P1 add them.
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

**Dependencies:** P0; did-root-auth P4 and applicable sign-in library work in P7; stock sign-in integration I2 and did-root-auth P6A. **Status:** `code_complete` for the local stock OIDC client. Tests from did-root-auth's reference clients joined this phase with did-root-auth D17.

**Entry:** the local Matrix environment starts with the sign-in integration, and did-root-auth’s sign-in library signs up and obtains a Matrix session through the selected profile.

- [x] Pin did-root-auth's sign-in library at an exact version or git revision, and add it to P0-03's pin check (spec §10.1).
- [x] Build `core` on the pinned `matrix-sdk` crate. Sign in only through the sign-in library, passing the platform signer through (spec §4, §4.1), and honor the profile in trusted discovery: follow MAS’s OIDC redirects without a browser and approve only the authorization the core started (sign-in integration spec §4). Reject absent/unknown modes and never switch profiles after an error.
- [x] Keep the library's state and the SDK's store together per account and device, and enable the crypto-store lock in every process (spec §4.2).
- [x] Implement coordinated MAS refresh and record how each SDK client reloads the resulting credential generation (spec §4.3).
- [x] Enable the trust settings by default, create rooms encrypted, and enable no server-side key backup or secret storage (spec §5).
- [x] Expose standard verification, with an explicit confirmation step for the caller, and report device and account-verification state separately (spec §5, §8.3).

| # | Test | Runs |
|---|---|---|
| P1-01 | The core signs up through the sign-in library, obtains a Matrix session through stock upstream OIDC, hands it to the SDK, and syncs. The core follows the MAS redirects and checks bound consent. The core builds no did-login request itself. §4, sign-in integration §4 | CI |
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
| P1-13 | Two independently signed-up clients built on the core exchange encrypted messages. Moved from did-root-auth P7-10. Sign-in integration AC-6 | CI |
| P1-14 | A device added through enrollment (did-root-auth §7.4) is cross-signed through verification and then receives room keys. Moved from did-root-auth P7-13. §5, sign-in integration §5 | CI |
| P1-15 | The core rejects absent/unknown discovery modes and does not downgrade after failed sign-in. In OIDC mode it refuses an authorization response with the wrong issuer or MAS client ID, repeating the independent I2-17 probe through the real core. Sign-in integration §7 | CI |

**Production client qualification.** Repeat the SDK and native binding checks on the candidate with both controls enabled. Exercise supported reset and reauthentication on the same device under sign-in I1-27–29 and I2-20.

**Exit:** P1-01 to P1-15 pass on stock MAS. Record outstanding coverage separately. Real Secure Enclave signing and background execution are an iOS integration gate, not claimed by software-signer tests. **Evidence:** status line with the command and results.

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

**Exit:** P2-01 to P2-04 pass on the toolchains available. A missing toolchain is recorded as incomplete packaging, not as a failure of the core. **Evidence:** status line, local checksums, and consumer build logs.

## 7. Client conformance checks

Connections are client conventions (spec §8), so the core does not implement them. Each client's own plan, starting with the iOS app's and the agent client's, includes these tests.

| # | Test | Runs |
|---|---|---|
| C-01 | Accepting a second invitation from the same account reuses the existing connection: one connection per pair of accounts. §8.2 | Client plan |
| C-02 | After a participant adds a device or replaces its key, its connections are unchanged and no new connection is created. §8.2 | Client plan |
| C-03 | The application's own identifier for a participant maps to one Matrix user ID, never to a device dID. §8.2 | Client plan |
| C-04 | A connection exists only after both participants accept it; an invitation alone creates none. §8.1 | Client plan |
| C-05 | A control message is acted on only when the device check, account verification, and the connection all pass; a failure of any one rejects it. §5, §8.3 | Client plan |
| C-06 | Display names and avatars never decide identity or authorization: two accounts with the same display name stay distinct. §8.4 | Client plan |

## 8. P3 — Deployment configuration

**Dependencies:** P0; sign-in integration I1 and I2. **Status:** `blocked` on the project mirror. The stock bundle passed local deployment validation.

**Entry:** the local Matrix environment's pinned images and the did-login image (sign-in integration I1, I2) are available.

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
| P3-02 | The bundle starts locally from the production definition using the profile selected by I1. Through HTTPS discovery a client signs up, obtains a Matrix session through that profile and renews it under spec §4.3: standard MAS refresh. §10.4, sign-in integration §4, §7 | CI |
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
| P3-13 | Generate operator settings, render public and private CA profiles, start a local provider by immutable image ID, initialize twice, verify the public TLS/discovery, RS256 and admin-route checks before client setup, verify that a fresh-shell re-render preserves all member policy and that the first upgrade imports prior rendered settings or stops before replacing them, confirm the five services have a restart policy of `unless-stopped`, admit two test accounts with operator-issued tokens, exchange an encrypted message, and serve the renewed certificate after replacing live symlinks and reloading nginx. §10.4 | CI |
| P3-14 | Run the standalone operator client with two invitations. Verify the stored encrypted event, decrypted payload and successful MAS refresh before key removal and `invalid_grant` afterward, retaining the latest token after every rotation. Exercise the same client in CI with the disposable CA. Verify that failed discovery identifies the URL and distinguishes DNS, TLS, HTTP status and a missing discovery key. On each hosted installation record a successful client run using public DNS and system trust roots. The hosted check can run from another network. For an upgrade and reboot, verify automatic service recovery and exercise public discovery and the release-matched client externally. Record did-chat and did-root-auth revisions separately for server and client, including older-client compatibility runs. | CI and operator staging gate |

**Exit:** P3-01 to P3-05 and P3-07 to P3-11, P3-13 and the local part of P3-14 pass, and P3-06's measurements are recorded. P3-12 gates the addition of a second member. **Evidence:** status line and the sanitized measurement report.

## 9. Risks

| Risk | Effect | Mitigation |
|---|---|---|
| The crypto-store lock misbehaves between processes | Corrupted crypto state | P1-03 tests it before any agent relies on it |
| A stale client keeps syncing or writing during credential reload | Lost updates or broken encryption continuity | P1-04 checks the controlled handover and shared-store lock |
| did-root-auth's sign-in library changes under the core | The core breaks on update | Exact pins (P0-03, P1-12); each bump is its own change |
| Swift or Kotlin toolchains are unavailable | Packaging incomplete | P2 records it; the core (P1) doesn't depend on it |

## 10. Cross-repository work

- **`did-root-auth`:** the sign-in library this plan pins, and the `did-login` crate and conformance tests the sign-in integration pins (spec §11). This repository changes nothing there.
- **This repository:** the sign-in integration's plan, which P1 and P3 depend on.
- **`native app`:** apply `docs/handoffs/native-app.md` to the iOS spec. After P2, the app consumes the Swift package and implements the Secure Enclave signer.
- **This repository, later:** the agent client's spec and plan in `docs/features/agent-client/`.

## 11. Completion record

| Phase | Status | Evidence |
|---|---|---|
| P0 | code_complete | 2026-11-24, macOS arm64, Rust 1.100.0. `scripts/check ci --phase P0` passed P0-01–05 with actionlint 1.7.7 and Gitleaks 8.30.1. Also ran `scripts/check build`, `scripts/check fmt`, and `scripts/check lint` in a fresh source-only copy with an empty target directory (unborn branch). Cargo.lock resolves matrix-sdk 0.19.1. Local evidence only. |
| P1 | code_complete (local) | 2026-11-30: `scripts/check ci --phase P1` passed with the real provider. Two-process rotation, crash recovery, changed identity, fresh verification and both upstream binding checks passed. The source revision pin and physical-device checks remain external. [SDK evidence](client-evidence.md). |
| P2 | code_complete (local packaging) | 2026-11-30: `scripts/check ci --phase P2` built the Apple framework and Kotlin JAR and checked both native consumers. Physical-device integration is external. |
| P3 | blocked (mirror) | 2026-12-02: P3-14 passed locally and on Wivity staging with public DNS and a Let’s Encrypt certificate. The operator also confirmed automatic recovery after upgrading to `e38ff31` and rebooting. Public checks and the earlier arm64 Mac client (did-chat `7c2c2da`) passed externally against server `e38ff31`. Both used did-root-auth `24181b2`. A hosted `e38ff31` client run against the rebooted server remains unverified. `scripts/check stack --phase P3` passed for the single-server stock bundle, including operator-generated settings, repeat initialization, issuer invitations, local certificate renewal (P3-13), encrypted messaging, direct and proxied ingress plus sign-in and signed logout under exhausted client budgets (P3-11), retention, the existing federation allowlist regression and the Sygnal smoke. P3-12 is pending for a second member. `scripts/check mirror --phase P3` exited 77. [Deployment results](deployment-evidence.md). |
