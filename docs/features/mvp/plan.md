# did-chat — MVP implementation plan

D7 selects direct MAS → did-login for people and agents. Development uses stock MAS. Production requires [I1 qualification](#i1-local-matrix-environment-and-feasibility-gates) and the [two MAS controls](spec.md#133-production-mas-fork-and-upstream-path). The [completion record](#16-completion-record) distinguishes local evidence from release gates.

## 1. Scope and stopping point

Implement the shared client core, its Swift and Kotlin packages, agent messaging and wake-up, the Matrix sign-in integration, the local Matrix environment and the deployment configuration in [spec.md](spec.md), through locally validated code ready for review and integration. Stop before committing, pushing branches, opening pull requests, publishing packages or images, provisioning cloud resources, configuring DNS, or deploying. GitHub and host operations follow did-root-auth's `docs/features/mvp/orchestration.md` until this repository has its own.

[I1–I3](#12-matrix-sign-in-integration) qualify the Matrix integration. [H1–H3](#13-signup-and-account-continuity) cover signup isolation, account continuity and production qualification. [P4–P6](#9-p4--local-agent-delivery) cover agent delivery and host qualification under D9. Keep the [CLI release gates](../../../cli/spec.md#9-verification-and-release-gates). Product onboarding, host-specific setup and connection screens belong to consuming clients. Control messages remain [research](../../research/agent-client.md).

**Entry dependencies.** P1 needs did-root-auth P4, P6A and the generic P7 sign-in library, plus the stock MAS integration in I2. Local SDK tests continue while I1-19 and I1-23 block production.

**Releases.** Keep these apart. A later row never holds up an earlier one.

| Release | Scope |
|---|---|
| Next CLI release (`0.1.0-alpha.2`) | The account key and room fixes in P1-21 and P1-22 and in CLI spec C-28, C-29 and C-42. Waking the agent when someone else tags it (CLI C-43, added 2026-12-27). Recovery after a failure without the owner, and reports of unreadable messages (P1-31, CLI C-18, C-42, C-44 and C-45, added 2026-12-27). Removal of signup polling (H1-04), `login --signup`, `bootstrap` and `verify`. Nothing about a person's account on a new phone. |
| Before production | Synced sign-in key, recovery of a person's account, contacts and connections, finishing an interrupted setup, replacement accounts, and closing a stolen account by the operator: P1-24 to P1-30, I3-07, H1-02, H1-02a, H1-05 and H1-07 to H1-11. Also the MAS gates I1-19 and I1-23. |
| Several devices | Several devices at the same time, finding an existing registration without asking, and a list of devices: H4 and P1-23 |
| Future | A root identity and delegated credentials (spec §14.1, did-root-auth §18), closing an account from the app, and possibly OMATrust revocation. No tests here yet. |

## 2. Execution contract

As in did-root-auth's plan §2. P identifies client, packaging, deployment and host tests, I the Matrix integration tests, H the signup and continuity tests, and C the client conformance checks. Section citations in test rows refer to the [MVP specification](spec.md) unless another source is named. AC-1 through AC-16 are its [Matrix acceptance criteria](spec.md#138-acceptance-criteria). `CI` means a deterministic command, written and run locally now, that the CI workflow runs once the code is pushed. `Review` means a check the reviewer performs on the pull request and records in the evidence. `Measure` means a recorded measurement, not a pass or fail. `Stack` uses the disposable local services. `Host` requires an authorized target runtime. Status vocabulary: `not_started`, `in_progress`, `blocked`, `code_complete`.

## 3. Phase dependencies

| Phase | Work | Depends on | Parallelism |
|---|---|---|---|
| P0 | Workspace, test runners, and CI workflow | None | First; shared files |
| I1 | Local Matrix environment and MAS feasibility gates | P0 | After P0 |
| I2 | Generic did-login release image and stock upstream OIDC | I1 observations, did-root-auth P6A and P7 | Serial |
| P1 | Shared client core | P0, I2 with stock MAS, did-root-auth P4, P6A and applicable P7 work | Serial |
| P2 | Swift and Kotlin bindings and packages | P1 | Serial |
| P3 | Deployment configuration | P0, I1 (local environment and pinned images) and I2 (did-login image) | Alongside P1 and P2 |
| P4 | Local agent delivery and timed wait | P1, existing CLI and I2 stack | Independent of the gateway |
| P5 | Agent pusher and optional gateway | P1, I2, existing CLI, local P3 bundle and the push feasibility check P6-00 | Compare implementations in P5-00 before selecting one. Independent of timed wait. |
| P6 | Qualify each host and wake method | CLI candidate and authorized host fixture | Run P6-00 before P5. P6-01–03 need P4 only for timed wait and P5 only for agent push. |
| I3 | Matrix acceptance | I2; did-root-auth P8 | Serial |
| H1 | Direct sign-in, signup isolation and retry | I2, P1 and provider-side signup decisions | Recovery on a new phone and account replacement are needed before production |
| H2 | Deployment continuity and hosted admission | P3, direct sign-in and an authorized operator fixture | Hosted qualification follows local checks |
| H3 | Production reset and revocation bounds | I1-19/I1-23 and real-provider I2-18/I2-20 | Qualify the production MAS candidate |
| H4 | Several devices at the same time | H1 | Future work. No release needs it yet. |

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
| P1-17 | Added 2026-12-24. After signup and after sign-in, the core publishes an account key statement with exactly the fields in §8.5, for an Ed25519 signer, and for a P-256 signer that returns DER. A second device of the account leaves it byte for byte the same. If it is removed from the profile, either device puts the same one back. After a new Matrix master key, the core publishes a new one that names the same dID. §8.5 | CI |
| P1-18 | Added 2026-12-24. Reading another account's statement returns its dID and short code. The core refuses one with an altered signature, another `alg` or `typ`, a missing or extra field, a noncanonical dID, another account's user ID, or a Matrix master public key that differs from the homeserver's. It reports a failed lookup as a failure to check, not as a missing or refused statement. §8.5 | CI |
| P1-19 | Added 2026-12-24. The core, the Swift binding and the Kotlin binding give the same 12-character code for one fixed Ed25519 dID, one fixed P-256 dID and 1,000 random ones. §8.5 | CI |
| P1-20 | Added 2026-12-24. The core checks any account's statement and signs the master key that passed. It reports the account as verified only after the homeserver accepts the signature. It signs nothing for an account with no valid statement, or if the homeserver gives another key between the check and the signature. After the key changes, sending fails until the caller accepts the new one. §8.3 | CI |
| P1-21 | Added 2026-12-24. The account's profile holds a statement with the right Matrix user ID and master public key, validly signed by an unrelated dID. The core still returns the account's own dID and code, does not save that statement, and replaces it with the account's own. Try it right after signup, after a restart, and on a second device that has a saved copy. A second device without one still returns the account's own dID and code. Looking up the account's own Matrix user ID like any other account never returns the unrelated dID. §8.5 | CI |
| P1-22 | Added 2026-12-24. The homeserver answers the profile request with `503`, refuses it, or does not answer. The same for the key lookup that publishing needs. The account still signs in, syncs, sends and receives. While a request gets no answer, other calls and other processes that use the same store are not held up. The core publishes the statement once the homeserver answers again. §8.5 | CI |
| P1-23 | Added 2026-12-26. Not needed until accounts have several sign-in keys. An account has a second enrolled key. The device with that key makes a new Matrix master key. The account's dID and code stay the same on every device, and that device publishes no statement. Contacts see an account with no valid statement until a device that holds the account's own key signs a new one, which gives the same code as before. §8.5 | CI |
| P1-24 | Revised 2026-12-26. Replacing a device. A second installation signs in with the account item while the first is still signed in. It gets the same Matrix user and its own device ID. Neither ID can be calculated from the dID. It imports the keys before its first sync and exchanges messages with a contact, who sees it as signed by the account and has nothing to compare. Both renew their tokens, also at the same moment, and neither loses its session or its encryption. Then the first is switched off and the second carries on. Repeat with the first switched off before the second signs in. §13.4, §14.1, AC-8, AC-11 | CI |
| P1-25 | Added 2026-12-26. An installation signs in again after a restart, an expired session and a sign-in that stopped partway, and keeps its device ID and encryption keys. After its store is deleted it gets a new device ID, and it can receive new messages. An installation made by an earlier version keeps the device ID it has. §13.4, AC-4 | CI |
| P1-26 | Revised 2026-12-26. The account item and interrupted setups. The core sets up an account with Matrix keys made before signup, and the homeserver's master public key is the saved one. Stop the first installation after each step in the table "Finishing an interrupted setup" (§14.1): after saving the item, after registration, after signup, after Matrix sign-in, before and during the key upload, and after the upload with the reply lost. Each time, a second installation that has only the item finishes the same account with the saved keys. Repeat each step with a timeout, 429, 503, `operation_in_progress` and a web page in place of the answer: the core reports that it could not check, and starts no signup. Let two installations finish the same setup at once: one account results. A homeserver that saved only part of the upload is also covered, and the result recorded. No step makes new keys. §14.1, AC-11, AC-15 | CI |
| P1-27 | Added 2026-12-26. Import refuses a different Matrix user ID, a different homeserver, a master public key that differs from the homeserver's, and private keys that do not match the account's public ones. Each time, nothing is imported or uploaded. With a sign-in key but no Matrix keys, the core reports that they are missing. If the homeserver answers `503` or does not answer, the core tries again. In none of these cases does it make new keys. §14.1, AC-11 | CI |
| P1-28 | Added 2026-12-26. Contacts on a second installation that has never seen them. Cover every row of the contact table in §14.1. The changed contacts are one with a new master key and the same dID, and one with another dID. The core refuses to send to a changed or unaccepted contact until the person accepts it. A record that arrives later and names another key turns an accepted contact into a changed one. A record that was altered, swapped with another contact's or encrypted with another key counts as missing. If the homeserver returns an older key that the person once accepted, the record still wins. A `removed` record that arrives later stops sending, although the signature is still valid. With no record, a contact with the same master key but a statement from another dID is accepted for chat only: the core reports that no code was recorded, and the app is given nothing to save as accepted. When the old record then arrives, the contact counts as changed. §8.3, §14.1, AC-12 | CI |
| P1-29 | Revised 2026-12-26. The operator closes an account with did-login's admin operation. Before that, give the account a second enrolled key, an unused enrollment code, an authorization code that was not redeemed, and an active session for each key. Afterwards both keys are refused with `account_deactivated`, both codes are refused, no new enrollment code can be made by a key or by the operator, both sessions end after the logout, and signing up with the original key fails. Repeat after the thief removed the original enrollment and after removal of the sole key. A removed key may report `key_not_enrolled` instead of `account_deactivated`. It cannot sign in or reclaim the reserved dID. Drop the reply and close again: nothing changes. Stop did-login halfway: it finishes after a restart. Setting the account to active again is refused. Block MAS's logout endpoint: access ends within the I1-23 bound (production candidate only). A replacement account made before or after this has a new dID, code and Matrix user ID, and no contacts or rooms. §14.1, AC-13 | CI |
| P1-30 | Check the exact saved account ID on sign-in. Refuse a different account, known removal, replacement or closure. Only `key_not_enrolled` can lead to a confirmed same-key signup retry after reconciliation. Test `account_id_reserved` with both a concurrent successful signup and a removed key. In the latter case stop. Every outage in P1-26 returns an indeterminate result without signup. §14.1, AC-15, AC-16 | CI |
| P1-31 | Added 2026-12-27. The server ends an installation's session and deletes its device. Do this once with a room key still waiting, and once after messages were exchanged. The installation signs in again by itself with the same device ID. The server has its device keys again, with the account's signature, and one-time keys. Messages that a contact sends from then on can be read, in the old chat and in a new one. The contact compares nothing. Test it for both people in a chat, through the core and the native binding. Queue a decryptable message immediately before revocation. With no subsequent send, require the same event in history and `nextMessage()`, both for a running handle and for recovery during `resume`. Reject the current token separately before master lookup, statement lookup, acceptance and publication. §13.4 | CI |

**Production client qualification.** Repeat the SDK and native binding checks on the candidate with both controls enabled. Exercise supported reset and reauthentication on the same device in I1-27–29 and I2-20.

**Exit:** P1-01 to P1-22 and P1-24 to P1-31 pass on stock MAS. The next CLI release needs P1-31. P1-24 to P1-30 cover recovery, replacement and closing of a person's account. Production needs them, the next CLI release does not. Record outstanding coverage separately. Signing with a real synced key and background execution are an iOS integration gate, not claimed by software-signer tests. **Evidence:** status line with the command and results.

### Account key checks, 2026-12-24

These observations use a disposable local provider, MAS and Synapse. The CLI and native tests
use software signers. The client screens C-07 through C-09 remain client work.

On 2026-12-26 the locked workspace passed 44 tests. The CLI stack passed 21 CLI cases and five
supporting core cases. The new checks cover refusal to publish during setup, retries of the
owner signature upload in all three detection modes, failed joins, failed history reads
and resuming a pending leave after a restart. The H1, I2 and P3 stacks passed locally.

The P0 build, format and lint checks passed. P0-05 rejected the sibling provider checkout
at `fbbc841` because the release pins `a92442d`. Only the MVP specification changed between
those commits. The complete P0 suite passed in an isolated source copy with the pinned provider.
The release pin is unchanged.

Stock MAS still fails I1-19 and I1-23. Retained reset credentials and cookies can
authorize another reset, and the session has no absolute time limit on this version.
The unused reset allowance expired at 601 seconds. Keep production cutover blocked.

| Case | Local evidence | Remaining |
|---|---|---|
| P1-17 | Local P1 stack passed with Ed25519 and DER P-256. Repeated publication, profile restoration and replacement of a master preserve the signup dID. A separate signer restores only a checked statement. | Verify synced signing on a phone before production. |
| P1-18 | The core test suite rejects the wrong signature, header, claim set, canonical form, account and master. Stack tests read the code before joining and distinguish lookup errors from key changes. | Native display and retry states. |
| P1-19 | The local P2 run built the Apple XCFramework and Kotlin package. Swift and Kotlin/JVM checked the same two fixed dIDs and 1,000 random identifiers generated by the Rust reference test. The P-256 fixture yields `JR4R-4J2H-CQVW`. | Recheck with shipped native libraries. |
| P1-20 | The stack changed a real peer master, blocked the old snapshot and sending, accepted the new checked key and delivered a new message. The CLI fault fixture also rejected a signature failure inside HTTP 200. | Native comparison UI and interrupted acceptance on device. |
| P1-21 | Local P1 stack passed. Forged issuer with the correct user and master, invalid cache, restart and a second signer exercise the local account pin. Self-lookup refuses a foreign issuer. | Physical-device recovery is separate. |
| P1-22 | Local P1 stack passed. The proxy refuses, interrupts or stalls profile and key requests during resume. Sync and messaging remain available, another process opens the store during stalls and the worker repairs publication after recovery. | Exercise native background scheduling on device. |
| P1-31 | 2026-12-28, disposable MAS and Synapse, `checks/P1/stack.py`. Four revocations through `reauthorization::session_ends` covered both directions, a queued first key and a previously decrypted message. The running core and a reopened native session each delivered the pre-revocation event from history and `nextMessage()` without another send. Both kept the account and device IDs, restored both device keys with the account signature and a nonempty one-time key pool, then decrypted new messages in both old and new chats. | Rebuild both clients with this core. No native call or record changed. Physical app checks remain open. |

### Recovery feasibility, 2026-12-26

A throwaway test on the local stack checked the design in spec §14.1. It is not in the repository
and it is not evidence for P1-24 to P1-30, which test the finished core. It used software keys and
one contact, on matrix-rust-sdk 0.19.1, Synapse 1.165.0 and MAS 1.28.0.

| Question | Result |
|---|---|
| Can an account start with Matrix keys made before signup? | Yes. Synapse accepted the public keys, the SDK imported the private ones, and the account key statement was published and passed the check. |
| Can a second installation recover the account from the sign-in key and those three keys alone? | Yes. It got the same Matrix user and its own device. The contact stayed verified on both sides and messages worked both ways. |
| Can it finish a setup that stopped before the upload? | Yes. Uploading the same public keys twice was accepted. Uploading others was refused. |
| What happens if an account's only key is removed? | Both installations lost access, sign-in returned `key_not_enrolled` and signup returned `account_id_reserved`. This does not close the account: another enrolled key would still work. Closing is an operator action (spec §14.1, P1-29). The contact could still write to the room and still read a valid statement. |
| Do an old and a new installation work while both are signed in? | Yes, with separate device IDs, also when both renewed at the same moment. With one device ID for both, the second could not read new messages. |

Not tried: real iCloud Keychain, CloudKit, closing an account through the operator, a contact that changed its key, and signing out one of two sessions.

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
| C-06 | Display names and avatars never decide identity or authorization: two accounts with the same display name stay distinct. §8.4 | Client plan |
| C-07 | The client shows the whole short code on the user's own profile, on every invitation and in every chat. An account with no valid statement shows its Matrix user ID and no code. A failed lookup says that the client could not check. §8.5 | Client plan |
| C-08 | When the dID of an account the user has a chat with changes, the client shows the old and the new code. When a new account has the same short code as a saved one but a different dID, the client warns about it. §8.5 | Client plan |
| C-09 | Accepting an invitation from an account with a valid statement, or starting a chat with one, marks it as verified with no emoji or QR code step. An account without a statement can still chat and is not marked as verified. §8.3 | Client plan |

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
| P3-15 | Read a pre-discovery policy without guessing a service DID. Publish a configured `did:web` independent of the provider hostname on both HTTPS Matrix discovery URLs. Check the exact DID and provider issuer, reject missing required or malformed identifiers, and preserve the last valid configuration on render errors. Verify saved policy, legacy recovery, explicit removal, invitation signup and continuity through the local evaluation switch. §13.6 | CI, P3 unit and stack |

**Exit:** P3-01 to P3-05 and P3-07 to P3-11, P3-13, the local part of P3-14 and P3-15 pass, and P3-06's measurements are recorded. P3-12 gates the addition of a second member. **Evidence:** status line and the sanitized measurement report.

**P3-15 local validation (2026-12-19).** `scripts/check unit --phase P3` and `scripts/check stack --phase P3` passed. The disposable bundle initially omitted the field and failed the check requiring it. Both HTTPS discovery URLs then served the configured test DID before and after the evaluation switch. Invitation signup, encrypted delivery, existing-account sign-in and agent setup passed. Hosted registration with a real service DID and client remains part of H2-02.

## 9. P4 — Local agent delivery

**Entry.** Use P1, the existing CLI and the I2 stack. The first target is a host that can run a hook or supervise a listener and start an independent worker. Start P6 for this path without waiting for push.

Implement [§7.1](spec.md#71-local-detection) in the CLI. Keep the one-shot default and JSON result. Add `wait --max-seconds N` for an independent worker or hook. Support a 60-second wait, document valid limits within CLI C-06 and distinguish quiet expiry from failure. Use one deadline across the initial probe, repeated Matrix long polls, retries and handoffs. Update CLI C-06, C-19 and the listener contract, skill, help and executable tests together.

| # | Test | Runs |
|---|---|---|
| P4-01 | Cover the default probe, invalid limits, pending work, quiet expiry, cancellation, transient errors and continuous unrelated traffic. Never restart the deadline, lease work, acknowledge it or print content. Distinguish failed sync from quiet expiry on a slow connection and during a late foreground handoff. Preserve the uncertainty warning for foreground timeouts. | CI + Stack |
| P4-02 | Extend `python3 scripts/check-cli-stack`. Deliver an encrypted follow-up during a 60-second wait and confirm wake before expiry. Exercise delayed keys, changed membership, simultaneous foreground commands and restart. Verify exact-peer delivery, timely store handoff and no duplicate reply. Retain the supervised listener tests. | Stack |
| P4-03 | Race two timed waits, two listeners and both start orders of a listener and a timed wait, including different rooms on one store. The owner alone continues. The loser returns a machine-readable busy error promptly without changing wake records. Repeat during a foreground handoff and while a foreground command awaits a busy store with no detector. Verify independent stores can wait concurrently and cancellation or process death releases ownership. | CI + Stack |
| P4-04 | Run a one-shot probe alongside a long-running detector. Only the first to record a fresh event signals it. Preserve the shared 60-second reminder cooldown across handoff and restart, immediate wake for new or newly decrypted events, and no wake for active leases. Exercise poll, send, ack and token rotation during timed wait. The detector yields under C-06 without resetting its deadline or losing work. Delay a real rotation past expiry with and without a confirmed probe, redeem its saved successor, and exercise a stalled renewal through its transport timeout. | Stack |

The setup commands and the owner's chats (CLI C-29 to C-45) are tested in the agent onboarding plan in `mpas-coordination-server` (`docs/features/agent-onboarding-api/plan.md`, P5-04 to P5-56, P5-66 to P5-78 and Phase 7).

**Exit.** P4-01–04, the existing CLI suite and package checks pass. Record the client and provider revisions and commands. A local pass leaves P6 open.

### Local recovery validation, 2026-12-28

These tests use disposable services and software signers. They make no claim about hosted service, app screens or shipping hardware.

| Check | Local evidence |
|---|---|
| P1-31, C-28 and C-44 | The original probe was timing-dependent. Holding the next sync until the old token returned `401 M_UNKNOWN_TOKEN` reproduced the gap. History contained the event, but the live listener and native subscription both missed it. `renewal_queued_message` now requires the wake, same event ID, acknowledgement and empty next poll. `reauthorization::session_ends` checks both an open handle and recovery during resume. |
| §8.5 and §13.4 | `renewal_direct_key_lookup` ends the session separately before master lookup, statement lookup, acceptance and publication. The old direct lookup failed with `Verification`. The same calls now finish with the checked identity. |
| C-06, C-19 and C-32 | Plain setup `wait` used to exit 1 at 120 seconds. `renewal_plain_setup_deadline` checks a real quiet wait for the full interval. `rejoin_busy_renew` now requires a successful send during a six-second token response. |
| C-07, C-22 and C-44 | `renewal_non_inbox` and `recovery_revoked` exercise five foreground commands against provider outage and removed enrollment. `renewal_last_pin` forces a 503 on the final key check after saving the intent. The old CLI reported uncertainty. The replacement returns a retryable error and a same-key retry yields one event. A crash after re-reserving the key still suppresses replay. |
| C-12, C-18 and C-45 | Reopened a store with delivery and decryption timers one day ahead. Controlled time covered the five-minute key grace, ten-minute lease, hourly retry and stale lease rejection. An acknowledged unreadable notice no longer counts in `inbox.undecryptable`. |
| P1-31 and C-44 | Before repair, a recreated device lacked public keys. Republishing them alone still left the sender using a room session whose first key had been deleted. The core now checks recipient device changes since the previous send and rotates the affected outbound session through the SDK. A fresh grant leaves a durable publication check, including after interruption. Older stores are checked on upgrade. A conflicting device for the same ID stopped both fresh sign-in and upgrade. |
| C-45 | The old build stayed quiet. Withheld keys and controlled inbox timestamps covered 120 and 301 seconds, normal plaintext, an unreadable lease with no authority and late delivery on each side of acknowledgement. Checks also cover messages predating invitation or approval and other senders. History exposes the missing text without attributing authority. |
| C-44 files | The old build created locks on a missing volume and retried corrupt databases forever. With `CHAT_TEST_MISSING_SECONDS=600` the four commands left missing and empty directories untouched. The agent resumed on remount. SQLite page limits produced `SQLITE_FULL` and the original transaction could be retried after lifting the limit. Busy and unreadable files recovered. Six databases were truncated, emptied and given bad headers. Four caches were quarantined and rebuilt. Loss of the inbox or encryption store stopped the command. Explicit reset reported `owner_unavailable` when it could not retain the binding. |
| C-45 after cache rebuild | Under load one first poll returned no text. Diagnostics showed one pending decryption, followed by readable history and a first delivery with the original text. The regression requires either immediate plaintext or evidence of that pending key, a timely wake on the ordinary hook path, plaintext on delivery one, successful acknowledgement and an empty follow-up poll. It does not accept an empty response on its own. |
| C-42 | Malformed and incomplete JSON, redirects and HTML with HTTP 401 in one room were isolated for both join and history. Healthy chats drained and the affected room recovered. |
| C-06 and C-28 | A controlled process clock ran one hour and one day fast, with normal exit and killed listeners. A stale SDK wall-clock lease was also injected. Wait, poll and send worked after correction. The CLI uses its OS lock, while native clients retain the SDK lock. A shared inbox handoff lets `status`, `ack` and `release` preserve detector progress. An additional regression exercised a full handoff immediately after a local command. SDK-using commands still force a full reopen. Continuous contention from those commands remains unqualified. |
| C-32 and C-28 | A ten-second server exceeded the old 120-second setup budget before the invitation. Slow setup could also leave a nearly expired token for verification. `connect` alone has a 600-second ceiling and reserves time on the grant before the invitation. At three and ten seconds per answer plain setup waits woke in 33.28 s and 110.32 s. Polls took 21.18 s and 70.20 s. Both `wait --max-seconds 120` and `listen` delivered on both links. When the timed hook itself had to verify the owner, it timed out before the fix and woke in 110.25 s afterwards. Neither first verification path advances a history cursor. |

**Independent review follow-up, December 28.** The locked build and 54 workspace tests passed, as did formatting, both Clippy configurations, workflow lint and the license inventory. P0 passed with provider pin `a92442d` in an isolated copy. The adjacent provider checkout differed only in documentation. The P1, H1, P2 (Swift and Kotlin), P3 and local I2 suites passed. Both native consumers also passed in the isolated source copy with the release pin. `python3 scripts/check-cli-stack` passed all 78 distinct CLI cases (77 plus the outage test in both logout modes, 79 executions) and five supporting Matrix cases. Workspace tests and lint used a separate Cargo target. Package tests passed on Linux (10) and macOS (8, two platform skips), including the troubleshooting guide. All 21 links across the three agent documents resolved. Stock MAS I1-19 and I1-23 reproduced the reset authorization and absolute session lifetime gaps. These still block production.

**Accepted alpha.2 limits from the earlier review.** A damaged interior database page may escape the initial file checks. Recovery from a deleted session can exceed the wait budget on servers taking roughly eight seconds or more per answer. Continuous foreground sends can delay a detector on a slow server. Upgrading immediately after session loss can leave a retry interval of up to five minutes. These are previous review observations, outside this follow-up.

**Earlier results, December 28.** The locked workspace build, 47 regular tests, formatting, Clippy with and without the stack feature, and actionlint passed. The CLI stack ran in groups on independent disposable stacks with separate Cargo targets for workspace checks. All 73 CLI tests passed, with the outage case run twice for 74 executions, plus five supporting Matrix checks. The groups contained 41 general cases, 26 room and recovery cases, five slow or initial verification cases and two service shutdowns. The second shutdown used `CHAT_TEST_FIRST_KEY_LOGOUT=1`. Run `python3 scripts/check-cli-stack` for the complete set. The separate ten-minute volume check used `CHAT_TEST_MISSING_SECONDS=600`. The process-local clock run used the review's macOS clock fixture via `CHAT_TEST_CLOCK_SHIM`.

P0 passed in a temporary copy with provider pin `a92442d`. P1, P2 including Swift and Kotlin, P3, H1 and local I2 passed. Offline package tests passed nine on Linux and eight on macOS with one Linux-only skip. Stock MAS I1-19 and I1-23 still failed. Retained reset credentials and cookies could open another allowance and the session lacked an absolute lifetime. These remain production gates. No deployment or hosted test was performed.

**Coverage notes.** The previous build failed the added owner message after logout, missing device key check, delayed-key reporting, broken reply isolation, state directory and database checks, renewal contention, future lease and repeated-command probes. Some wider checks were added after reproducing their shared failure, including unlock and the full ten-minute absence. The disk-full check uses a real SQLite page limit. No host disk was filled. The host's one-hour notification and resend policy are instructions for the host, outside the CLI.

### Local recovery validation, 2026-12-27

These are local observations on the disposable HTTPS stack. No hosted account or room was used.

| Check | Evidence |
|---|---|
| C-40, C-42 | The previous binary returned an error on a denied read and missed the drain deadline on `503` and silent rooms. Its listener exited on `403`. Updated polls listed the failed room through a final empty batch with `catchup_pending: false`. The failure time persisted across processes, quiet checks and a healthy timed wake that beat a stalled retry. Pending joins and leaves were excluded. Three simultaneous silent history reads took 15.84 and 15.77 seconds total on consecutive polls. |
| C-42, ten-minute outage | With `CHAT_TEST_OUTAGE_SECONDS=600`, all six one-room and three-room cases passed. For `403`, `503` and no answer respectively, a healthy message woke `listen` in 74 ms, 64 ms and 15.07 s. The first healthy polls took 0.51 s, 0.50 s and 15.50 s. All reached empty with `catchup_pending: false` and a stable `since_ms`. After service returned, all six listeners woke for the recovered room in 7.95–38.30 seconds without restarting. The longer interval included an outstanding silent request and the next retry delay. |
| C-28 | The previous two-second cutoff prevented delivery on both slow links. With every Matrix answer delayed three and ten seconds, first polls completed in 27.23 and 90.27 seconds. Both drained to empty. The timed wait and listener received work. During a slow history read, foreground `status` completed in 78 and 59 ms respectively. |
| C-17, C-18 | The old code lost delivery six. A controlled clock with a store reopen between deliveries exercised expiry of the old fifth lease, the full hour after releasing delivery six, rejection of the released lease and permanent acknowledgement of delivery seven. |
| C-44 | Kills during poll, send, acknowledgement, join, leave and rotating renewal recovered on the original device. The original build already passed that crash sequence. The agent checked history after a lost send response and two consecutive refused sends. A real key removal and a missing seed now have distinct errors alongside decline and pin change. |
| C-44, history | A rejected pagination token stalled every retry on the old build. A new run restarts the affected scan while keeping the last completed history position, messages, leases and acknowledgements. The regression delivered the waiting event. |
| C-44, actual session termination | With a room key on disk, MAS revocation returned `invalid_grant` on refresh. Synapse and did-login were stopped and restarted. The same wait command signed in, the inbox drained and the owner read one reply. |
| C-44, queued first key | Superseded by the December 28 P1-31 and C-45 results. Synapse deletes the queued key with the device. Restoring the device protects later messages. It cannot reconstruct the deleted key. |

**December 27 runs.** The previous suite passed 51 cases and five supporting Matrix checks. At the time the unsynced-key variant was a separate failing probe. The current run includes both logout variants by default. Keep workspace checks in a different Cargo target directory during a stack run.

The locked workspace passed 43 tests, formatting and Clippy with the stack feature. P0 used the provider pin `a92442d`. P1, P2, P3, H1 and local I2 passed, including both native consumers. No native interface changed in this recovery round. Offline packaging passed nine Linux cases and eight macOS cases with the Linux-only case skipped. The stock I1 run still failed I1-19 and I1-23. Retained reset credentials could open a new allowance and the session had no absolute lifetime.

A parallel fixture setup produced a `500` at the MAS token endpoint. Synapse reported `M_NOT_FOUND` during asynchronous user provisioning. The fault fixture now serializes account setup on a shared stack. Concurrent room operations and independent detectors still run together. This is local fixture evidence only.

### Earlier local alpha.2 validation, 2026-12-27

The working tree is based on `9f55600`. The CLI stack uses a disposable registration fixture, a real sign-in provider, stock MAS and Synapse. The provider checkout is `fbbc841`. P0 passed against an isolated copy with the exact provider pin `a92442d`. Stock MAS still fails I1-19 and I1-23. The unused allowance expired at 601 seconds, but repeated reset approval and the absolute session lifetime remain production blockers.

The workspace passed 43 tests, formatting and Clippy with stack features. The alpha.1 inbox upgrade preserved the existing peer, outstanding lease, completed acknowledgement and unread message. Local I2, P3 and H1 passed. The CLI stack passed 36 executable cases and five supporting Matrix cases. P1 passed including P1-09 emoji and QR, account publication, pre-join decryption and outage checks. P2 built the Apple XCFramework and Kotlin JAR and ran both consumers. Both compiled `sendTextWithMentions` and exercised single-attempt `signUp` with signer failures. Both matched the two fixed and 1,000 random code vectors. The Linux package suite passed nine cases. The macOS suite passed eight with one Linux-only skip.

The CLI rejects `bootstrap`, `login --signup` and `verify`. A fresh identity could not create an account via `login`. A subsequent token setup and returning login used one Matrix user. C-28, C-40 and C-42 cover per-room outages, truthful partial results and a listener wake during a leave retry. C-43 covers live and historical encrypted tags, including the 200-tag case and cross-room owner priority. The CLI and native handoff distinguish user tags from authority. Physical-device and hosted tests remain open.

### Local P4 validation, 2026-12-17

Tested the working tree based on did-chat `ea8a7fbe1d8450e04a25529544cd354dd8da17c9` with clean provider `d273590f80c4dfb7f217eba7702036a2455de678` (the deployment pin), Rust 1.100.0 and CLI version `0.1.0-alpha.1`.

| Check | Command and observed result |
|---|---|
| CLI and core | `cargo fmt --all -- --check` and `git diff --check` passed. `cargo test --locked -p did-chat-cli` passed 13 unit and 7 executable tests. `cargo test --locked --workspace` also passed 11 core and 2 FFI unit tests. Clippy passed with `--locked -p did-chat-cli -p did-chat-core --all-targets -- -D warnings` and with `--locked -p did-chat-cli --features test-stack --all-targets -- -D warnings`. |
| P4-01–04 | `python3 scripts/check-cli-stack` passed both native room cases and all six CLI tests on fresh Synapse, MAS and did-login services. The suite verified interactive SAS, supervised listening, delayed room keys, encrypted follow-ups, one decrypted reply, detector contention, handoff and restart. An independent store waited quietly for 60 seconds. The other store reminded only for its unleased item after 66.87 seconds. Cutting a working connection yielded a timeout with empty stdout. The runner removed its containers, volumes and network. |
| Slow link and handoff | With 900 ms added to downstream Matrix traffic during the final poll, a 5-second wait returned quiet at 5.02 seconds. In a 4-second wait, foreground `status` finished at 3.44 seconds and delayed rediscovery was still in progress at quiet expiry (4.02 seconds). A separate send held the store from the final 0.6 seconds through quiet expiry (4.02 seconds). |
| Credential renewal | The disposable service issued a 300-second access token. With a real rotating-grant response held past a 4-second detection limit, the CLI kept detector ownership and saved the successor at 10.06 seconds. The next invocation redeemed it on the same device through a fixture endpoint accepting only refresh grants. With no prior probe, the CLI saved the successor and reported a timeout. With a reply withheld through the HTTPS timeout, a 2-second wait failed at 15.06 seconds with empty stdout and the next probe recovered on the same device. |
| Linux package checks | All six `python3 scripts/test_package_cli.py` regressions passed offline on Linux x86_64. Cross-built with `cargo build --release --locked --no-default-features -p did-chat-cli --target x86_64-unknown-linux-gnu`. Binary SHA-256 was `29bbd09c68b8cfc5e58de3beeafc033287bb6ff8f23fffbccb274a5003c3a990`. A disposable x86_64 container ran `npm pack --offline` and `npm install --offline --ignore-scripts`. The installed binary, licence and skill matched. The CLI exposed the revised help, preserved the dID across two offline inits and returned status. |

`python3 scripts/package-cli` refused the dirty working tree before producing release artifacts. A reviewed clean Linux package, exact-revision CI, publisher/provenance checks and hosted qualification remain [release gates](../../../cli/RELEASING.md). The [host trial prompts](../../research/host-qualification.md) carry forward the earlier observations.

## 10. P5 — Agent pusher and push gateway

**Entry.** Require [P6-00](#11-p6--host-qualification) for a host that needs external wake-up. It uses a real trigger independently of the gateway. If no host passes, defer P5 and continue local delivery. The existing mobile push deployment remains usable.

**Selection (O20).** Compare the [two gateway options](../../research/agent-client.md#72-gateway-options) in P5-00. Prefer a separate Sygnal instance with an isolated Standard Webhooks handler if it meets the checks without a fork. Otherwise document the gaps and evaluate a dedicated gateway against the same checks. Record one choice and its rationale before implementing P5-01–06. If neither works, keep O20 open and stop gateway implementation.

Implement [§7.2](spec.md#72-agent-push-gateway) with operator-provisioned subscriptions. Update [cli/spec.md](../../../cli/spec.md), [cli/SKILL.md](../../../cli/SKILL.md), CLI help and executable tests together for registration, reconciliation, removal and errors. Supply independent mobile and agent deployment options under [D10](spec.md#104-production-hosting). Update the operator walkthrough and secrets inventory with setup, credentials, HTTPS, rotation, verification and teardown for each.

| # | Test | Runs |
|---|---|---|
| P5-00 | Test loading a custom handler on isolated Sygnal without a fork. Document any failure. Require the selected candidate to demonstrate app routing, invalid-key responses and a signed delivery with disposable credentials. Inspect retries, queue durability, secret isolation and redaction including tracing. Compare work still needed for both options, upstream maintenance, version and digest, licensing, source distribution and upgrade tests. Record the choice under O20. | Stack + Review |
| P5-01 | Bind each authorized subscription to an opaque pushkey, application ID and approved HTTPS destination. Verify isolation, rotation, revocation and cancellation of queued deliveries. Reject unknown or revoked keys in the Matrix response. Prevent redirects or address changes from reaching unapproved destinations. Keep delivery secrets out of pusher data, command arguments and logs. | CI |
| P5-02 | Exercise `/_matrix/push/v1/notify` with multiple devices, duplicate and count-only pushes, extra fields and bursts. Counts alone must not start a worker. Verify only an opaque wake reaches the correct receiver. Check Standard Webhooks signatures over the exact bytes, including rejection of tampering and stale timestamps at the test receiver. Inspect outgoing requests, logs and traces for leaks. | CI |
| P5-03 | Restart the gateway with work pending. Simulate connection loss, 429 with `Retry-After`, server errors and permanent rejection. Bound retries, reuse the delivery ID and preserve newer work. Duplicate notifications must not trigger duplicate replies. | CI + Stack |
| P5-04 | Register an `event_id_only` pusher on real Synapse. Send an encrypted message with the agent offline, observe the signed wake and use the original CLI store to decrypt, reply and acknowledge. Suppress a push and recover by sync. Remove the pusher and verify delivery stops without affecting other devices. | Stack |
| P5-05 | Run the CLI against the real stack. Reconcile repeated setup, restart, changed registration and a lost registration response. Check exactly one intended pusher and preserve unrelated pushers. Revoke while a delivery is queued and removal fails, then retry removal safely. Check command output and skill examples against the contract. | Stack |
| P5-06 | Exercise neither service, mobile only, agent only and both, including re-render and upgrade. Check disabled options need no secrets, missing enabled settings fail closed, independent TLS and secret rotation, and disabling either leaves the other and the homeserver working. Retain the existing mobile smoke check. Physical-device delivery belongs to the app’s release checks. | CI + Stack |

**Exit.** P5-00–06 pass with recorded commands, pins and sanitized evidence. A local receiver cannot qualify a hosted agent.

## 11. P6 — Host qualification

**First milestone.** Demonstrate an unattended encrypted conversation with one hosted agent using local detection. Qualify the first webhook host separately. The [candidate order and probe results](../../research/agent-client.md#73-host-trials) guide testing. Record results per runtime and method. A blocked host does not stop the others.

**Early push check.** Run P6-00 independently of P5. Use an authorized test sender and the host’s native webhook trigger. No gateway, timed wait or production credentials are required. P6-00 opens P5 only. P6-01–03 establish end-to-end support for each method.

| # | Test | Runs |
|---|---|---|
| P6-00 | Identify why local detection cannot run reliably. Initialize a disposable Matrix device in one turn. After the host goes idle, send a fresh encrypted test message. Use a real signed webhook with no message data to start a worker. It must run the pinned CLI, reopen the same device and decrypt that message. Record the trigger, client revision and sanitized results. A marker file, dummy database or HTTP 200 alone is insufficient. | Host |
| P6-01 | Prove the actual worker can run the pinned client, reach the intended discovery, sign-in and Matrix endpoints, and reopen private state with working locks across turns and machine replacement. Apply the CLI storage and release gates. Stop qualification if the host cannot preserve the same identity and device. | Host |
| P6-02 | From idle, send an encrypted message and verify an unattended worker starts, polls the intended peer, replies under the approved policy, acknowledges and exits. Test a burst, a lost wake, a crash after send and arrival during shutdown. Verify catch-up without duplicate replies or unauthorized actions. For timed wait, check that another conversation stays responsive throughout a 60-second wait. | Host |
| P6-03 | Measure cold starts and active follow-ups separately. Record sample count, failures, message arrival, detection or push receipt, webhook acceptance if used, first worker command and receipt of the decrypted reply by the peer. | Measure |

**Other interfaces (O21).** If a host needs local MCP, first prove the agent can discover and invoke a local tool. Reuse the same client operations and repeat the safety and delivery tests through that interface. For any additional wake transport, prove a real event starts a worker with the same client state. A remote connector may only signal availability (D9).

**Exit.** Record the host, client revision, method, P6-01–03 evidence and limitations for each supported combination. Require the [CLI release gates](../../../cli/spec.md#9-verification-and-release-gates). A background command, webhook acceptance or synthetic event alone cannot establish support. Keep untested methods open. Production still requires D5.

## 12. Matrix sign-in integration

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
| I3-07 | Added 2026-12-26. An old and a new installation of one account are both signed in with the same key. Sign out the old one: the new one keeps syncing, sending and renewing. Do the same the other way round. Then remove the key at did-login: the sessions of both end within the bound in I3-02, and neither can sign in again. Record what MAS does with two sessions that carry the same `sid`. §13.4, §14.1, AC-5, AC-8, AC-13 | CI |

**Exit:** I3-01 to I3-07 pass. Encrypted messaging and verification between clients (AC-6) are proved by P1. **Evidence:** status line and the timing report.

## 13. Signup and account continuity

### H1. Direct signup and client continuity

**Dependencies.** I2, P1 and provider-side decision checks. **Status.** `in_progress`. H1-01, H1-03 and H1-06 passed for the direct client on the local stack. The revised H1-04 passed locally on December 27. H1-02, H1-02a, H1-05 and H1-07 to H1-11 cover recovery and replacement of a person's account (spec §14.1). They are not started. Production requires them. H1-09 also needs a written operator procedure for closing an account: check who asks, close by the account's dID, and confirm the result.

| ID | Test | Runs |
|---|---|---|
| H1-01 | Start new and returning logins with the real provider. In a separate consent check present a form for a different grant, then complete a clean attempt. Require rejection of the first and a bound consent, matching callback state, PKCE code exchange, SDK sync and ordinary MAS refresh on the second. | CI, local I1/I2/P1 |
| H1-02 | Revised 2026-12-26. With an authenticated personal admission account, try registering a sign-in key with missing or mismatched possession proof, then with valid proof. Require only the valid registration to succeed. Sign up with that key. A second phone finds the account item in synced storage and signs in. That needs neither the first phone, a new registration nor a new signup decision. Repeat with the first phone lost after saving the item but before registration, and after registration but before signup: the second phone registers the same dID if needed, and signs up with the same key. A lookup that fails starts neither. §14.1, AC-15 | Admission-service fixture and two phones |
| H1-02a | Start with the account item of one account. Compare the full Matrix user ID and homeserver with the saved ones before importing. Try another user, another server, another master public key, and a cancelled or superseded callback. Require rejection without opening or modifying either store. The matching active transaction may proceed. §14.1, AC-11 | Core and native app |
| H1-03 | Hold four new signed signup decisions open against one PostgreSQL cluster. While they wait, sign in an existing account, refresh another and send an encrypted event. Require successful decryption and bounded signup concurrency. Repeat with an unavailable evaluator, concurrent attempts and an expired operation. Record handler, decision and database headroom for returning users. | CI, local stack and provider database suite |
| H1-04 | Revised 2026-12-27. Sign up with a denied, unavailable or busy evaluator. Each attempt returns the answer to the caller at once, with any Retry-After, and nothing retries by itself. Then allow signup and try again: the same key signs a fresh request and gets one account. Inject a terminal signer error and require it to end the attempt. Retry signup with a removed original key and require denial of account reclamation. | CI, core tests and real provider |
| H1-05 | Revised 2026-12-26. A lost phone. Set up an account, two contacts and an agent on one phone, then turn that phone off for good. On a second phone, recover the account. Require the same Matrix user ID, dID, short code, rooms, accepted contacts and connections, and new device keys. The agent follows the owner's messages from the second phone with no new setup and no comparison. Messages from before are shown as unreadable, not lost silently. Repeat with the first phone still on and signed in. Verify that server-side key backup and secret storage remain off, and that a new account cannot take over the old account or store. §14.1, AC-8, AC-11 | Two physical phones and an agent |
| H1-06 | Distinguish HTTP 429 and 5xx (including 500), HTML 404, the three SIWK admission answers and provider refusal. Preserve optional status, Retry-After and code. Exercise both signer callbacks, user cancellation, temporary key unavailability, unspecified failure, invalid key or signature output and OS randomness failure. Ordinary outages and local failures stop the attempt. Run both native consumers, check typed fields and verify a missing Java runtime exits nonzero. §14.1 | CI, core and binding tests, P2 consumers |
| H1-07 | Revised 2026-12-26. Synced storage on real phones. (1) Open a second phone before the account item has arrived: it asks, and makes no key and no account. When the item arrives, it recovers the account. (2) The Matrix user ID or the contact records arrive later than the item: recovery still works and nothing is reset. (3) Sign out, reinstall the app and clear its data on one phone: the synced items are still there. (4) Turn iCloud Keychain off before setup: the app has explained what that means, and a second phone finds nothing and asks. (5) Receive a message while the phone is locked and its session has expired. (6) Restore a phone from a device backup: it gets its own Matrix device. (7) Lose the first phone within a minute of signup: the second either recovers the whole account or finds nothing. (8) Stop the first phone at each point in the interrupted setup table: the second finishes the same account once the person confirms. §13.4, §14.1, AC-11, AC-15 | Two physical phones |
| H1-08 | Added 2026-12-26. Contacts after recovery. While the first phone is off, one contact gets a new Matrix master key and another does not. On the second phone, the unchanged contact works at once. Nothing is sent to the changed one until the person accepts it, also when its dID and code are the same. Delete one contact's record: that contact can still be chatted with, and an app connection such as an agent is not assumed. Hold back all the records: a contact whose key the person never signed needs acceptance. Save a contact while the phone is offline, while iCloud has no space left and while the person is not signed in to iCloud: chat works, the app says that contacts are not being saved, and the record is saved once that is fixed. Check in the CloudKit console, from the test account, that nothing shows whom a record is about. Repeat with 5,000 generated records, record how long they take to arrive, and lose none. §14.1, AC-12 | Two physical phones, test contacts and generated records |
| H1-09 | Revised 2026-12-26. Stolen keys. One phone acts as the thief, and adds a second key to the old account. On another phone the person replaces the account, and the operator closes the old one with the written procedure. The thief's phone can no longer sign in with either key, and loses its session within the accepted bound. The replacement has a new code and no contacts. The agent keeps ignoring it until the owner switches the agent in the agent's own app. The replacement also works before the operator has acted. The operator refuses a request from someone who did not register that dID. §14.1, AC-13 | Two physical phones, an agent and the operator |
| H1-10 | Added 2026-12-26. Install the test and the production app on phones with the same Apple Account. Neither finds the other's account item or contact records, and neither offers to recover the other's account. §14.1 | Two physical phones |
| H1-11 | Added 2026-12-26. A replaced account on a new phone. (1) Only the old item has arrived, and the old account is closed, or its registration is withdrawn: the app does not restore it, waits, and uses the replacement when it arrives. (2) Both items are there: it uses the replacement without asking. (3) The admission service cannot be reached: an account that was never replaced is restored as usual, and a phone that already has its account signs in as usual. Repeat with the service reachable but withdrawal pending. Drop any restored old account on discovery of withdrawal, closure or a newer item naming it, without silently switching. Retry failed withdrawal from the replacement item after restart or a lost reply, including on the other phone. (4) The phone is lost at each step of a replacement: the new phone finishes the same replacement, and makes no third account by itself. (5) The old item was lost everywhere, a new account was made, and the old item then turns up: the app shows both codes and asks. §14.1, AC-16 | Two physical phones and an admission service |

**Exit.** H1-01, H1-03, H1-04 and H1-06 must pass for the direct implementation, including returning-user isolation and denial of signup by a removed key. Production also requires H1-02, H1-02a, H1-05 and H1-07 to H1-11 on the native implementation, including physical-device evidence.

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

### H4. Several devices at the same time (future work)

No release needs this yet. The spec has to say more about it first (spec §14.1). These tests moved here from P1-24 and H1-07.

| ID | Test | Runs |
|---|---|---|
| H4-01 | One person uses two phones side by side for a day. Both send, receive, renew and restart, and each reads what the other sent. AC-14 | Two physical phones |
| H4-02 | Two phones are set up for the first time at the same moment. Neither replaces the other's account item, and the person ends up with one account that they chose. | Two physical phones |
| H4-03 | A new phone finds out from the operator's admission service that the signed-in person already has a messaging account, before the account item arrives. | Admission service and a phone |
| H4-04 | The person sees their devices and signs one out. The others keep working. | Two physical phones |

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

### Initial agent setup evidence, 2026-12-27

H1-04 passed on the local did-login, MAS and Synapse stack. Denial and unavailability returned after one signed registration each. On explicit retry the same signer used a third distinct nonce and obtained one account. Resume preserved the user while evaluation was offline. A removed original signer received `account_id_reserved`. The concurrent evaluation test exercised busy and exhausted slots. The binding tests check the admission error kinds and optional retry delays. Signup no longer has a polling deadline or cancellation handle.

H1-06 verified one signup attempt for an ordinary outage or signer failure. The real provider returned 409 `account_id_reserved` for the removed original key. The binding test checked the optional status, delay (including rounding and zero), and protocol code. With host Java 21, `scripts/check acceptance --phase H1` rebuilt both packages and ran the Swift and Kotlin consumers over loopback HTTPS. They received HTML 429, 500, 501, 502, 503, 504, 599 and 404 with a 13-second delay. Their own public-key and signing callbacks exercised unavailable, cancelled, misconfigured and unspecified failures. Unexpected exceptions and invalid signer output reached the caller with the expected kinds and no HTTP facts or private exception text. The fixture received no signed POST for any local failure. Swift also rejected the untrusted certificate. The Linux Swift consumer passed against the Linux host library. With Java removed from PATH and `JAVA_HOME` unset, the acceptance command exited 1 before packaging. `scripts/check ci --phase P1` and `scripts/check ci --phase I2` passed the existing enrollment, login and renewal cases. `scripts/check ci --phase P3` passed the operator client’s discovery diagnostics and retained-refresh logout check on the disposable bundle.

## 14. Risks

| Risk | Effect | Mitigation |
|---|---|---|
| The crypto-store lock misbehaves between processes | Corrupted crypto state | P1-03 tests it before any agent relies on it |
| A stale client keeps syncing or writing during credential reload | Lost updates or broken encryption continuity | P1-04 checks the controlled handover and shared-store lock |
| did-root-auth's sign-in library changes under the core | The core breaks on update | Exact pins (P0-03, P1-12); each bump is its own change |
| Swift or Kotlin toolchains are unavailable | Packaging incomplete | P2 records it; the core (P1) doesn't depend on it |
| MAS shows a page during the upstream sign-in | Headless clients and agents cannot sign in through §13.1 | I1-12 checks consent binding on each MAS candidate. An unexpected page blocks that build. Consider an identity assertion grant to MAS once SIWK open issue 6 settles (O5) |
| MAS ignores back-channel logout for one `sid`, or the logout is lost | A removed device keeps MAS access until MAS's own limits end it, possibly never with refresh tokens | I1-15/I1-23 and I2-18 prove server-enforced limits despite retained refresh tokens/cookies and active use. Standard refresh remains enabled. If no finite bound exists, keep production blocked under D5 |
| MAS's public host changes, or the homeserver moves to another did-login deployment | Every account gets a new `sub`, so every Matrix user would be new | did-login refuses sector changes (did-root-auth D24); spec §13.7 fixes MAS's host; I2-15. Require the H2-03 migration and rollback rehearsal before changing the upstream identity namespace |
| The person's synced keys are stolen or lost everywhere | A thief has the account, or the account is gone | Accepted for launch (spec D12, §14.1). The person replaces the account and the operator closes the stolen one (P1-29, H1-09). A root identity is future work. An application's approval keys stay separate |
| The operator is slow to close a stolen account | The thief keeps reading new messages and writing as the person | The person stops their agents and warns contacts first. A thief may permanently lock the person out by removing their enrollment. This is accepted for launch. Only operator closure disables all access (§14.1). Agree a response time before production |
| A new phone restores an account that was replaced | The person writes from an account that a thief can use | The replacement's item names the old account, and the app checks the registration (spec §14.1, H1-11) |
| The phone is lost before the account item reaches iCloud | The account is lost | All of the keys are one item, so nothing is left half recoverable. The person makes a new account (spec §14.1, H1-07) |
| iCloud Keychain is off, and the app cannot tell | The person believes that the account is safe when it is not | The app never says that the account is backed up. It explains how to check (H1-07) |
| A contact's key changed while the person had no phone | A new phone could trust the wrong key without a warning, because the SDK gives none | Contact records and the person's own signatures (spec §14.1, P1-28, H1-08) |
| iCloud is full, signed out or slow, so contact records are missing on a new phone | App connections, such as an agent, have to be set up again | Chat with accepted contacts still works through the person's own signatures. The app says when contacts are not being saved (spec §14.1, H1-08) |
| An app deletes or replaces a synced key by mistake | Every device of the account loses it | The rules for synced items in spec §14.1, tested in H1-07 |
| Introspection caching delays revocation | A removed key keeps Matrix access | Measure delivered logout in I1-15 and I3-02. |
| Delivered logout leaves an account session usable | Account lock is ineffective | I1-15 and I2-12 test each device. |
| did-root-auth’s provider or client contract changes | The integration breaks on update | Exact pins (I2-10); run the stock MAS lifecycle and signed-library tests on each bump |

## 15. Cross-repository work

- **`did-root-auth`:** the sign-in library this plan pins, and the `did-login` crate and conformance tests the sign-in integration pins (spec §11). This repository changes nothing there.
  - Its MVP spec (§5, D30) and the Sign-In with Key terminology now allow a sign-in key that a person's devices share through synced storage. Written 2026-12-26, not committed yet. Wording only.
  - **Not needed for launch:** any code or protocol change for closing accounts. The admin operation in its MVP spec §7.9 does it (spec §14.1).
- **This repository:** I1 supplies the local environment and I2 the integrated provider used by P1 and P3.
- **`native app`:** apply `docs/handoffs/native-app.md` to the iOS spec. After P2, the app consumes the Swift package and implements the signer, the synced key storage and the contact records (spec §14.1).
- **Agent hosts** follow P6 and load the [matching CLI skill](../../../cli/SKILL.md) and test wake delivery, restart recovery and reply policy in their runtime. `python3 scripts/check-cli-stack` covers local Matrix delivery and foreground command handoff. Measure host wake latency separately from model execution.

## 16. Completion record

| Phase | Status | Evidence |
|---|---|---|
| P0 | code_complete | 2026-11-24, macOS arm64, Rust 1.100.0. `scripts/check ci --phase P0` passed P0-01–05 with actionlint 1.7.7 and Gitleaks 8.30.1. Also ran `scripts/check build`, `scripts/check fmt`, and `scripts/check lint` in a fresh source-only copy with an empty target directory (unborn branch). Cargo.lock resolves matrix-sdk 0.19.1. Local evidence only. |
| P1 | code_complete (local) | 2026-11-30: `scripts/check ci --phase P1` passed with the real provider. Two-process rotation, crash recovery, changed identity, fresh verification and both upstream binding checks passed. Physical-device checks remain external. The stock source pin is in `deploy/did-root-auth.rev`. [SDK evidence](../../research/client-evidence.md). The local candidate adds P1-17 through P1-22. See [account key checks](#account-key-checks-2026-12-24). P1-23 is deferred. P1-24 through P1-30 are production work. |
| P2 | code_complete (local packaging) | 2026-11-30: `scripts/check ci --phase P2` built the Apple framework and Kotlin JAR and checked both native consumers. Physical-device integration is external. |
| P3 | blocked (mirror) | 2026-12-02: P3-14 passed locally and on a member staging server with public DNS and a Let’s Encrypt certificate. The operator also confirmed automatic recovery after upgrading to `e38ff31` and rebooting. Public checks and the earlier arm64 Mac client (did-chat `7c2c2da`) passed externally against server `e38ff31`. Both used did-root-auth `24181b2`. A hosted `e38ff31` client run against the rebooted server remains unverified. `scripts/check stack --phase P3` passed for the single-server stock bundle, including operator-generated settings, repeat initialization, issuer invitations, local certificate renewal (P3-13), encrypted messaging, direct and proxied ingress plus sign-in and signed logout under exhausted client budgets (P3-11), retention, the existing federation allowlist regression and the Sygnal smoke. P3-12 is pending for a second member. `scripts/check mirror --phase P3` exited 77. [Deployment results](../../research/deployment-evidence.md). |
| P4 | code_complete | [P4-01–04 passed locally](#local-p4-validation-2026-12-17), including the CLI and Linux package checks. Release and hosted gates remain open. |
| P5 | blocked | Entry requires P6-00. The real signed trigger has yet to wake a worker that decrypts a fresh message on its original device. P5-00 and O20 remain open. |
| P6 | blocked | [Trial prompts, fixtures and measurement procedure](../../research/host-qualification.md) prepared using the [prior host results](../../research/agent-client.md#73-host-trials). Awaiting the approved client, hosted disposable device/peer and authorized trigger for the live trials. P6-00 and P6-01–03 remain open. |
| I1 (stock MAS) | blocked | 2026-11-30: `scripts/check stack --phase I1` exited 1; the unused allowance expired at 601.0 s. The supplemental pinned OIDC compatibility suite ran separately. I1-19 and I1-23 failed on the pinned MAS. See [stock MAS probe results](../../research/i1-stock-mas.md). |
| I2 (stock MAS) | blocked (production), local checks passed | `scripts/check stack --phase I2` exercised the two-device lifecycle, account approval/lock and stable subjects after registration changes. I2-18 and I2-20 remain blocked. [Local test results](../../research/i2-evidence.md). |
| I3 | not_started | This phase requires did-root-auth P8 integrated acceptance. I1 and I2 record their own expiry measurements, enrollment tests and outstanding reset gate. |
| H1 | in_progress | H1-01, H1-03, H1-04 and H1-06 passed locally. H1-02, H1-02a, H1-05 and H1-07 to H1-11 are not started and block production. [Direct-profile evidence](#direct-profile-evidence-2026-12-04) and [initial setup evidence](#initial-agent-setup-evidence-2026-12-27). |
| H2 | in_progress | P3-14 records the issuer-invitation profile. The [fresh-bundle restore](#fresh-staging-backup-and-admission-evidence-2026-12-09) passed locally. Hosted evaluation, operator custody and the existing-account upgrade rehearsal remain open under H2-01 and H2-02. |
| H3 | blocked | I1-19 and I1-23 remain open. Repeat the corresponding I2 tests with real did-login. |

The November 24 [I1 feasibility results](../../research/i1-evidence.md) and [I2 conformance results](../../research/i2-evidence.md#personal-session-prototype-2026-11-24) cover the personal-session prototype. Its code was removed on 2026-11-30 in `8eb274d`. [O19](spec.md#12-open-decisions) leaves open whether to retain the design as a break-glass option.
