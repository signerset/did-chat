# did-chat — MVP specification

**Status.** The direct sign-in profile has local and issuer-admitted staging evidence. Production qualification is open under D5 (§13.3). The [plan](plan.md#16-completion-record) records results by phase.

## 1. Purpose

did-chat is federated, end-to-end encrypted messaging for humans and AI agents. It works with Matrix. Every participant has its own Matrix account. People and agents sign in with a key identified by a `did:jwk` DID. The staging test used issuer-admitted test accounts. The [personal and agent sign-in contract](#14-signup-and-account-continuity) selects direct MAS → did-login with provider-side signup eligibility.

did-root-auth defines key-based sign-in for any service: the Sign-In with Key protocol (SIWK, `specs/sign-in-with-key.md` there), the did-login service that implements it, and the client sign-in library. The integration through which did-login signs devices in to Matrix accounts is specified in §13 (did-root-auth D17). After sign-in, everything is standard Matrix: access tokens, devices, rooms, end-to-end encryption, cross-signing, verification, push, and federation.

The project is product-independent. It must not depend on any one product's account system, and it may later be governed by OMA3 together with the federation it serves. The client core serves native apps and agent clients. Product-specific behavior, such as application setup synchronization, is built by those products on the generic mechanisms here (§8, §11).

The MVP has five components.

1. **The shared client core**, a Rust library on matrix-rust-sdk with Swift and Kotlin bindings (§4).
2. **The Key Chat CLI** gives agents an encrypted inbox, a Matrix listener and commands for replying (§6–7).
3. **Agent wake-up** uses local detection or, for hosts without a reliable listener, a planned gateway that delivers a signed wake signal (§7).
4. **Deployment configuration** covers local testing, the homeserver and independently selectable mobile and agent push services (§10).
5. **The sign-in integration**, which connects did-root-auth's did-login to Synapse and MAS, through MAS's upstream login, and the did-login image (§13).

**How the pieces fit (D2).**

- **did-root-auth** provides sign-in: SIWK, did-login, and the sign-in library. It knows nothing about Matrix.
- **The Matrix mirror** is the release destination for unmodified upstream images and source. Distribution from that mirror still requires the packaging check in §10.2.
- **did-chat**, this repository, joins them. On the server side it configures unmodified Synapse, the MAS build specified by D5, the did-login image built from did-root-auth's crates, and the settings that make MAS accept did-login (§13.7). The shared client core serves the native bindings and the Key Chat CLI.

A standard Matrix client such as Element opens a browser for sign-in. In this profile, MAS redirects that browser to did-login, which requires a signature from the enrolled key. Opening the page gives the browser no access to the app’s or agent’s signer, so the usual browser flow stops there. The shared client core follows the redirects, asks the enrolled signer to sign the did-login request, and completes the ordinary OAuth code exchange with MAS (§13.1).

**Scope.** The MVP covers the shared client and trust settings (§4–5), agent messaging and wake-up (§6–7), connections (§8), retention and deployment (§9–10), [Matrix sign-in](#13-matrix-sign-in) and [signup and account continuity](#14-signup-and-account-continuity). The [implementation plan](plan.md) records dependencies, acceptance tests and release gates. The CLI has its own [command contract and release gates](../../../cli/spec.md). The iOS integration handoff is in [native-app.md](../../handoffs/native-app.md).

## 2. How to read this spec

Labels (**Decided**, **Verified**, **Proposed**, **Unverified**, **Future work**) and the term **operator** have the meanings of did-root-auth §2.

"did-root-auth §n" means section n of the sign-in specification (`docs/features/mvp/spec.md` in that repository), and "did-root-auth Dn" or "did-root-auth On" one of its decisions or open decisions. "§n" alone means this spec, and "Dn" or "On" alone one of this repository's own decisions or open decisions (§3).

The stock qualification uses matrix-rust-sdk 0.19.1, MAS 1.28.0 and Synapse 1.165.0. Section 10.2 identifies the pins. The [I1 evidence](../../research/i1-stock-mas.md) records observations on those versions.

## 3. Decisions

did-chat numbers its own decisions and open decisions (D1). A number written without a repository name is did-chat's; one of did-root-auth's always names it, as in "did-root-auth D18" or "did-root-auth O16". Until 2026-11-24 the two repositories shared one sequence, because did-chat's specifications were split out of did-root-auth's.

### 3.1 did-chat's decisions

| # | Decision |
|---|---|
| D1 | (2026-11-24) did-chat keeps its own decision and open-decision numbers, separate from did-root-auth's. did-root-auth serves services other than Matrix and may be governed apart from this repository, so it neither records did-chat's decisions nor reserves numbers for them. Open decisions that moved here from did-root-auth (O2, O5 to O9) keep their numbers, O16 and O17 were first recorded here, and new ones continue from O18. References to the other repository's numbers always name it. did-root-auth records the same split as its D25. |
| D2 | Deploy unmodified Synapse and the generic did-login release image. Select the MAS image under D5. |
| D3 | Ordinary MAS refresh preserves the Matrix session. Production requires fresh proof for each reset and a finite bound on access after loss of logout delivery. |
| D4 | (2026-11-24, closes O17) The permanent account ID is the original canonical signup DID (did-root-auth D26). Authorized replacement keys preserve the account, OIDC subject and Matrix user. MAS imports the provider’s stored private 64-character lowercase-hex subject verbatim as localpart. Never lowercase a DID or arbitrary subject. Use `preferred_username` only for display and fail on a localpart collision without linking accounts. Root delegation remains future work. |
| D5 | Approve only the sign-in the client core initiated. Stock MAS is available for development. Production targets the MAS fork until a released upstream MAS passes the same gates with both controls enabled. O19 records the deferred decision on retaining the personal-session design (§13.2). |
| D6 | (2026-12-02, closes O2) All staging and production deployments use `org.oma3.chat.did_login` for discovery. Future did-chat event types use the `org.oma3.chat.` prefix. |
| D7 | (2026-12-04, revises the December 3 broker proposal) MAS uses did-login directly for people and agents. Each operator chooses the decision service for new signups. A future switch to a broker requires an explicit existing-user migration. [Sign-in contract](#14-signup-and-account-continuity) |
| D8 | (2026-12-08) Issuer invitations are for staging and tests only. Production signup requires a positive AuthZEN decision from the operator’s decision service. An installation can start with evaluation or switch to it once. Existing accounts keep their enrollments. |
| D9 | (2026-12-17) Matrix encryption must reach the agent’s own runtime. A remote messaging bridge is a service outside that runtime that acts as the agent’s Matrix client. It could read messages and send as the agent, so encryption would end at the bridge. Use the local CLI or a local MCP interface to the same client. Hosts limited to a remote connector for messaging are unsupported. A remote wake signal is allowed (§7). |
| D10 | (2026-12-17) Include mobile and agent push in the standard deployment distribution. Operators can run either, both or neither. A homeserver operator need not run a gateway for another publisher’s clients (§10.4). |

### 3.2 did-root-auth decisions that apply here

The decisions recorded in did-root-auth §3 apply here. Those that shape this repository:

- did-root-auth D1: a device key replaces the password. Keep the rest of Matrix standard.
- did-root-auth D2: every participant, including each agent, has its own Matrix account.
- did-root-auth D3: each deployment owns its provider accounts. MAS links its own user to the stored subject issued by did-login.
- did-root-auth D6: the dID is only a sign-in credential, except for the statement an agent signs during setup (§8.3); Matrix cross-signing decides which devices to trust.
- did-root-auth D7: key storage and backup are client decisions.
- did-root-auth D10: no company name in repository or protocol names; "Matrix" only as "works with Matrix".
- did-root-auth D11: each did-login operation that signs a device in yields standard Matrix credentials; messaging uses Matrix keys and verification, never dID signatures, except for that setup statement.
- did-root-auth D12: a connection invitation never admits a signup.
- did-root-auth D13: participants authenticate each other with standard Matrix verification. An owner and the agent they set up use the key check in §8.3 instead.
- did-root-auth D14: client behavior is specified separately from the login extension, here.
- did-root-auth D16: messaging is separated from sign-in, in this repository.
- did-root-auth D17: did-root-auth contains no integration with any particular service; the Matrix sign-in integration is in this repository.
- did-root-auth D18: did-login is an OpenID Provider. MAS accepts it as an upstream login and links each MAS user to a did-root-auth account; the possible administrative alternative is documented in §13.2.
- did-root-auth D21: unattended sign-in is each service's choice, so MAS must be configured for it (§13.7). Removing a key stops did-login's tokens at once, but MAS's own sessions end only when MAS acts on the logout or its own limits expire (§13.1). An ID token's `aud` is always MAS's `client_id`. A client's own callback is read, never requested.
- did-root-auth D22, D24, D26: each account permanently uses its original signup DID as `account_id`; authorized replacement keys do not change it. Private, stored subjects stay stable across key changes and client re-registration in the same sector. A new `sub` is a new user, so MAS keeps its host (§13.7). Root delegation remains future work and requires a prior grant from an authorized account key.

## 4. Shared client core

A Rust library built on matrix-rust-sdk. It owns:

- sign-in, through did-root-auth's client sign-in library (did-root-auth §9): the device signer interface, did-login requests, obtaining a Matrix session through the profile selected by trusted discovery (§13, §13.6), and keeping one session across processes (§4.3), after finding did-login through the homeserver (§13.6);
- Matrix sync, encryption, verification, and the SDK's persistent store.

The [CLI contract](../../../cli/spec.md#5-durable-receive-and-acknowledgement) defines the agent inbox, acknowledgements and handling of uncertain sends.

Swift and Kotlin bindings come from the same UniFFI definitions. The Key Chat CLI links the core directly. Swift and Kotlin must not implement a parallel Matrix client or crypto state machine (iOS spec MSG-ARCH-001).

The core builds on the `matrix-sdk` crate with its own, narrower UniFFI surface, not on Element's `matrix-sdk-ffi`. That surface is shaped by the iOS specification's operation groups (iOS spec §9.11).

### 4.1 Signers

The core passes the platform's signer to the sign-in library (did-root-auth §9.1) and never holds an iOS device private key. On iOS the signer is backed by the Secure Enclave. The CLI signer runs in-process and keeps an Ed25519 seed in its private state directory.

### 4.2 Persistent store

The SDK's SQLite store and the sign-in library's state, such as the current token, live together per account and device. Several processes may use one store: the iOS app and its Notification Service Extension, or an agent's `wait` process and the commands a woken turn runs.

**Verified (matrix-rust-sdk 0.19.1):** the SDK's cross-process lock (`enable_cross_process_store_lock`) protects the crypto store. Only one process writes it at a time, and other processes reload crypto state their in-memory caches hold. It does not coordinate access tokens; how processes keep one session is in §4.3.

Every process enables the crypto-store lock. P1-03 and P1-04 exercise concurrent core processes. P6 checks storage and restart behavior on each agent host.

### 4.3 Token renewal

With MAS’s upstream login (§13.1), processes that share one device share one MAS session and use standard OAuth refresh. Only one process refreshes at a time; it stores the returned access/refresh pair atomically, including any rotated refresh token, and other processes reload it. Late responses cannot overwrite newer credentials. Recovery after a lost refresh response follows the pinned MAS/SDK behavior proven in P1-04; if the session cannot be recovered, obtain a fresh session through DID sign-in. A new session or reauthentication also uses DID sign-in. Production also requires the server-enforced bound in §13.3.

**Decided (2026-11-24, operator clarification).** The stock client coordinates MAS refresh across processes in the core. It uses a controlled rebuild of the SDK client when it loads a new credential generation. Stop sync and release the old client’s store, restore the same session and device against the existing store, reattach listeners, and resume sync from the saved position. P1-04 verifies continuity, including encryption keys and pending work, with two processes.

## 5. Trust settings

**Verified (matrix-rust-sdk 0.19.1):** the SDK can share room keys only with cross-signed devices (`CollectStrategy::IdentityBasedStrategy`) and decrypt only from cross-signed devices (`TrustRequirement::CrossSigned`, or `CrossSignedOrLegacy`).

**Verified (matrix-rust-sdk 0.19.1):** `IdentityBasedStrategy` distributes room keys only to devices signed by their own account's identity, and refuses to send from a device that is not signed by its own identity. It says nothing about whether we have verified that account. If a user we did verify replaces their identity, sharing fails with `VerifiedUserChangedIdentity` until the client resolves it.

The shared core enables both by default. This makes Matrix cross-signing, not did-login enrollment, the gate for encrypted content. A client built on the core may change them; that is its decision.

**Trust checks.** Each answers a different question, and none implies another:

| Check | Question | Established by |
|---|---|---|
| Device | Is the sending device signed by its own account's identity? | The SDK settings above |
| Account verification | Have we signed this account's master key with our user-signing key, and has the key not changed since? | Standard Matrix verification through the SDK, or the key check between an owner and their agent (§8.3) |
| Connection | Have both participants accepted a connection for this purpose, such as owner and agent? | The application's own record (§8.1), kept outside Matrix. The application checks this record in addition to cryptographic verification. |

Displaying an encrypted chat message needs only the device check. An application acting on control messages requires all three (§8). did-login enrollment is none of these: it decides who can sign in, not whom to trust.

Rooms created by clients built on the core are encrypted by default.

The core leaves server-side key backup and secret storage disabled by default (P1-08). Applications own their storage decisions under did-root-auth D7.

## 6. Agent client

The [Key Chat CLI](../../../cli/README.md) signs in through did-login (§4.1) and renews the Matrix session under §4.3. Its [agent skill](../../../cli/SKILL.md) ships with the executable. The [CLI contract](../../../cli/spec.md) defines the available commands, room and peer checks, delivery leases, acknowledgements and handling of uncertain sends.

The host must reach the configured services and preserve the agent’s sign-in key, Matrix device keys, session and inbox together on private, durable storage with reliable locking. The agent fetches, decrypts and encrypts messages there. A local MCP interface, if needed, must reuse those same operations, state and trust checks. A remote MCP service may deliver an opaque wake event only (O21). It cannot read or send chat messages on the agent’s behalf.

## 7. Agent wake-up

The host chooses a wake mechanism it has qualified in its own runtime ([P6](plan.md#11-p6--host-qualification)). A wake means there may be work. It grants no authority to join a room, reply or perform an outside action. The host uses its approved room and peer bindings to poll the local inbox and acknowledges only completed work.

| Host capability | How messages reach the agent |
|---|---|
| Supervised process | Run `key-chat listen` using ordinary Matrix long polling. The host starts a worker on a local signal. No gateway is needed. |
| Short-lived job | A hook or independent worker can use the existing one-shot `wait` probe. A timed wait supports quick follow-ups without blocking the main conversation. |
| An external event can start a worker, but a local detector cannot run reliably | P5 targets hosts where the woken worker can reopen the same local Matrix device and store. Demonstrate this before building the gateway. |

### 7.1 Local detection

Use `wait --max-seconds N` for a timed probe. The default stays a one-shot foreground probe. A timed wait in an independent worker or hook uses one deadline, including handoffs and retries. It returns early on eligible work. At expiry it returns the last completed quiet check, including during a slow poll or a foreground handoff. An unresolved read error invalidates that check. Without a confirmed check it returns a timeout. Quiet expiry, command failure and detector contention must be distinguishable.

Only one long-running detector owns a state directory, even across rooms. Both `listen` and timed `wait` claim the same exclusive listener lock before probing. A competing detector exits promptly with a structured busy error and leaves wake state untouched. The owner keeps that lock while yielding the store to foreground commands under CLI C-06. Foreground commands never probe the detector lock. The detector reconciles on resumption. A credential rotation already in progress at expiry retains the store through validation and durable save, within the two 15-second HTTPS timeouts. After expiry, detection stops and a failed renewal is reported. A hook and a worker must coordinate ownership before switching roles.

A one-shot probe still runs as a foreground command. The first serialized probe or detector to record newly eligible work reports it. All use the same durable per-event records and 60-second per-room reminder cooldown (CLI C-19). A new event, including late decryption, can wake immediately. Neither detection nor notification leases or acknowledges work.

### 7.2 Agent push gateway

The agent [registers an HTTP pusher](https://spec.matrix.org/latest/client-server-api/#post_matrixclientv3pushersset) with its homeserver using `event_id_only`, a Key Chat application ID and a unique opaque pushkey per subscription. The gateway looks up an authorized destination and delivery credentials in its own subscription store. Start with operator-provisioned subscriptions. Provision, rotate and revoke them independently of did-login and the homeserver database. Never accept a destination or delivery secret from a push.

On setup or restart, reconcile the intended pusher with the authenticated account’s registrations. Update it without duplicates. On opt-out, remove that pusher and revoke its subscription, including queued wakes. Preserve other devices and mobile registrations. A revoked subscription must stop delivery even if pusher removal needs a retry.

The [Matrix Push Gateway API](https://spec.matrix.org/latest/push-gateway-api/) can expose room and event IDs, counts and device routing data to the gateway. Minimize retention and exclude this metadata from outgoing notifications, logs and traces. Discard unexpected content. The gateway needs no Matrix session, messaging keys or message content. Forward only a fixed availability signal with delivery authentication and an opaque delivery ID. The first planned delivery method is [Standard Webhooks](https://github.com/standard-webhooks/standard-webhooks/blob/main/spec/standard-webhooks.md). O20 covers the implementation choice. Additional transports need evidence that they can wake a worker with access to the local client (O21).

The gateway ignores count-only updates, suppresses duplicate pushes per subscription and event, coalesces bursts and bounds retries. Respect `Retry-After` on rate limits. A successful webhook confirms acceptance only. The host serializes work on the same store and schedules another check if a wake arrives during processing. Push rules, lost notifications and worker failures can delay delivery. The client reconciles from Matrix and the durable inbox on startup, after interruptions and periodically when relying on push alone.

## 8. Connections between participants

These are client conventions on ordinary Matrix rooms. did-login and the homeserver enforce none of them. Onboarding screens, setup text, and the handling of connection requests belong to each client's own spec (did-root-auth D14).

### 8.1 Connection invitations

**Decided (did-root-auth D12).**

- A connection invitation asks two participants, such as an owner and an agent, to connect. An application may issue one more than once and deliver it however it likes, for example as a link or a code.
- A connection exists only after both participants have accepted it.
- Repeated invitations create no additional connections (§8.2).
- An invitation is never a signup credential. What sign-in requires of invitations, including delivering an admission token in the same link, is in did-root-auth §12.1.

### 8.2 Identifying a connection

**Proposed.**

- A connection is between two Matrix accounts, identified by their user IDs. An application keeps at most one connection per pair of accounts, so an owner has at most one connection to a given agent account.
- Current signing-device dIDs never identify a participant in a connection record. did-root-auth retains the original signup DID as its account ID, while these records use the stable Matrix user ID. When a participant adds a device (did-root-auth §7.4), replaces a key, or gets a new Matrix device, it keeps its connections, and no new connection is created.
- An account may be connected to any number of other accounts. dID uniqueness (did-root-auth §5) limits only enrollment on one homeserver, never connections.
- An application that keeps its own identifier for a participant maps it to exactly one Matrix user ID, never to a device dID.

### 8.3 Verification

**Decided (did-root-auth D13).** Each participant verifies the other's account with matrix-rust-sdk's standard verification, emoji comparison (SAS) or QR code, which cross-signs the other account's master key. There is no custom pairing protocol and no pairing secret.

**Decided (2026-12-23): an owner and the agent they set up.** They use a key check in place of emoji or QR. The result is the same: each account's user-signing key signs the other account's master key.

1. The agent's dID key signs a statement of the agent's Matrix user ID and Matrix master public key. The agent publishes it in its Matrix profile under `org.oma3.chat.account_key`.
2. The owner's app gets the agent's dID from the service that issued the setup token. It checks the statement's signature with that dID, the user ID against the invitation's sender, and the master public key against the one from the homeserver.
3. The owner compares a short code, made from the dID, with the one the agent shows in its own app. The check proves the invitation is from whoever used the setup token. The code proves that it is the owner's agent. The owner compares it in every setup, also for an account they have verified before.
4. The agent gets the owner's user ID and Matrix master public key in the setup details that the owner pasted, and checks them against the homeserver. It saves them as its owner's account. An agent follows one such account at a time on its homeserver, and only the owner can change which one, in the agent's own app. Verifying another account never makes it the owner's. Other messaging services that the owner authorized are independent of this ([CLI spec](../../../cli/spec.md) C-41).
5. Each side counts the other as verified only when the homeserver has accepted the signature. A homeserver can report a refused one inside a `200` response.

The app signs only the key that passed the check. The statement format, the short code and every step are in agent onboarding in `mpas-coordination-server` (`docs/features/agent-onboarding-api/spec.md` §2 and §3.6). The client core implements the check once for all clients.

- Client code handles the verification events. An agent's model does not have to take a turn for each event. Confirming a verification is still a trust decision, not an event to handle automatically ([agent-client research](../../research/agent-client.md) §9).
- Accepting a connection (§8.1) is the application's record that both sides agreed to connect. It is not a cryptographic check and never replaces verification (§5).
- If the other account's master key changes, the application treats the connection as unverified until the participants verify again, as standard Matrix clients do.
- **Unverified:** that SAS or QR verification completes in each agent runtime. Neither is relied on in a runtime until tested there; the questions to test are in [agent-client research](../../research/agent-client.md) §9.

Applications that exchange typed control messages over a connection act on them only when all three checks of §5 pass. Design notes for control messages are in [agent-client research](../../research/agent-client.md) §10; product message types belong to the products (§11).

### 8.4 Names

Display names and avatars are presentation only, never identity or authorization. Identity is the Matrix user ID plus cross-signing verification. The iOS specification's shared-profile direction (iOS spec §7.1) applies.

After sync, the client core exposes joined and invited rooms, room-scoped member names and exact IDs, and the SDK encryption state. A joined recipient can send first once the core confirms encryption. The core refuses outbound chat to a plaintext room or a room whose encryption it cannot establish. Persist a local create operation ID across retries and reconcile uncertain outcomes against the synced room IDs. Independent creations retain their individual histories. [Native room contract](../../../packages/native.md#room-state-and-uncertain-operations)

## 9. Privacy and retention

- Message plaintext and decryption keys stay in clients. Servers hold ciphertext, metadata, and queued to-device messages.
- The bundle configures Synapse message retention. Seven days is the default render setting. O6 leaves the production duration open.

**Verified (Synapse docs):**

- Retention is enforced by purge jobs that run periodically, so an event may outlive its window until the next job.
- Synapse never deletes the last event in a room; it only hides it from clients.
- A remote server that receives an event stores it until its own purge job runs.
- Purging deletes database rows but does not return disk space without database maintenance.

In the local P3-06 test, the purge removed an older timeline event. The last event, room state, a queued to-device message, media and its file, and a copy of the event in a pre-purge backup remained. The log retained its event ID. The fixture had no replica or populated push rows. Qualify these and the operator’s backup expiry before making a retention promise. See the [retention measurements](../../research/deployment-evidence.md).

## 10. Repository and deployment

### 10.1 Layout

Native artifacts are built locally.

```text
core/               shared Matrix client and standalone homeserver test client
ffi/                UniFFI interface for the core
cli/                Key Chat executable, command contract, skill and release guide
Package.swift       Swift package using the locally generated XCFramework and wrapper
kotlin/             Kotlin package and consumer
packages/native.md  native package build and consumption instructions
scripts/            build, packaging and validation commands
checks/             phase tests and fixtures
deploy/             bundle, renderer, operator tools, pins and local stack
docs/features/mvp/  specification and implementation plan
docs/research/      research and validation evidence
docs/handoffs/      temporary integration instructions for a consuming client
docs/reviews/       historical review notes
```

Cargo uses the exact-version sign-in library from a sibling did-root-auth checkout. Use the qualified revision in `deploy/did-root-auth.rev` for release builds. See the [native package instructions](../../../packages/native.md) for the local Swift and Kotlin artifacts. Published packages and images have separate release gates.

### 10.2 Upstream components

| Component | Licence | How used |
|---|---|---|
| did-root-auth (provider and sign-in library) | Open decision did-root-auth O4 | Stock provider release build and native client dependency |
| Synapse, MAS | AGPL-3.0 (or Element commercial) | Pinned Synapse mirror and MAS production image under D5 |
| PostgreSQL | PostgreSQL licence | Shared by Synapse, MAS, and did-login with separate databases |
| matrix-rust-sdk | Apache-2.0 | Pinned crate dependency |
| Sygnal | Apache-2.0 at the mobile pin (0.15.1) | Mobile push. Review the exact version, support and licence separately for O20. |
| UniFFI | MPL-2.0 | Native bindings |

Development uses unmodified MAS. The deployment configures the upstream services. The shared client uses their published HTTP interfaces and the pinned consent-page behavior. Conveying their binary images, even unmodified, requires the applicable AGPL notices and access to Corresponding Source under AGPL §6. If this project modifies Synapse or MAS for network use, AGPL §13 additionally requires offering the modified version’s Corresponding Source to its remote users.

**Pins and release inputs.**

- `deploy/images.json` records versions and upstream digests for Synapse, stock MAS, PostgreSQL, nginx and Sygnal. It also records the matching Synapse and MAS source revisions, checksums and build materials.
- Build did-login from the separate source pin in `deploy/did-root-auth.rev`. The mirrored release requires its own published image digest. Local image builds and source packaging are described in the [operator walkthrough](../../../deploy/README.md).
- The Rust workspace fixes crate versions in its manifests and `Cargo.lock`. The bundle renders Synapse and MAS settings from `deploy/`.
- Review each pin change and run the corresponding CI checks. On MAS upgrades rerun the consent, callback, refresh, logout and reset probes.

**Release mirror.** Copy each qualified image to the project registry and preserve the matching Synapse and MAS source. P3-10 verifies the release manifest and access to the matching materials. Local packaging has been exercised. Mirror publication and verification remain open in P3.

| | Mirror | Fork |
|---|---|---|
| Contents | Unmodified copies of the pinned images and source | Upstream plus our own changes |
| Protects against | Removed images or repositories; a licence change in later versions, since the last acceptable version is kept | The same, plus an upstream that refuses a change we need or stops maintaining the project |
| Ongoing cost | Copy each newly pinned version | Merge every upstream release, security fixes included, and resolve conflicts with our changes |
| Upgrades | Upstream releases as published | Delayed until our changes are carried forward |
| AGPL | Conveyed binary images require notices and access to matching Corresponding Source (AGPL §6), even unmodified | The same distribution duties; modified network versions also offer Corresponding Source to remote users (AGPL §13) |
| Licence of what we hold | Released versions keep their licence permanently | The same; our changes take the upstream licence |

For each shipped Synapse/MAS image digest, keep a release manifest identifying its exact source revision, matching Corresponding Source and build materials required by the licence, retained notices, and the source location made available to image recipients. Verify this in packaging before distribution (plan P3-10). Merely preserving a source repository without making the required source access available to recipients is insufficient. See the [MAS AGPL licence](https://github.com/element-hq/matrix-authentication-service/blob/v1.28.0/LICENSE), AGPL §6 and AGPL §13.

Keep Synapse and the MAS upstream base unmodified in the mirror. Build the production MAS image from the project’s MAS patch branch under §13.3. Offer remote users of modified MAS access to its matching Corresponding Source under AGPL §13.

### 10.3 Local environment

`deploy/local` starts Synapse, MAS, PostgreSQL and the generic did-login release on an isolated network. Synapse uses the `C` database locale. A second instance supports federation and audience checks. MAS is the only relying party registered with did-login. The provider holds its own operator and signing credentials. See §13.7.

### 10.4 Production hosting

Each member operates its homeserver. An app publisher or agent service operator can run a gateway for clients on many homeservers. An operator doing both jobs can host the gateways alongside the homeserver. Clients select the gateway through their pusher registration. The MAS production gates in §13.3 apply before launch.

| Component | Operator responsibilities |
|---|---|
| Homeserver | Run Synapse, MAS, did-login, PostgreSQL and a TLS reverse proxy. Allow outbound HTTPS to the registered gateways. Local agent detection works without push. |
| Mobile push | The app publisher supplies the provider credentials and TLS endpoint. The existing Sygnal configuration supports APNs. The app registers, updates and removes its own pusher and verifies delivery on a physical device. |
| Agent push (§7.2) | The gateway operator supplies a TLS endpoint, approved subscriptions and webhook signing secrets. The agent manages its own pusher. P5 qualifies the implementation under O20. |

**Distribution (D10).** Supply both gateways as independently enabled deployment options. Start neither by default. Preserve the operator’s selections across upgrades. Require settings and credentials only for enabled services and fail clearly if they are incomplete. Keep listeners, credentials, state and access separate even if both use the same software. The walkthrough must cover configuration, public HTTPS reachability, certificate renewal, secret rotation, verification and disabling each option independently.

The provider holds its own signing keys, subject secret, operator credential and upstream client registration. It holds no MAS or Synapse admin credential.

**Homeserver bundle.** Each operator runs the containers on its own Linux host using Docker Compose. The walkthrough covers DNS, TLS, private settings, provider initialization and external validation. Federation delegates to port 443 through `/.well-known/matrix/server`.

The staging issuer can bind a four-minute invitation to the exact canonical signup DID supplied by a client. The standalone two-account check uses single-use invitations without a subject because it generates its keys after reading the invitations.

The bundle gives the did-login database role a 24-connection ceiling on its default 100-connection PostgreSQL cluster. Keep capacity for MAS, Synapse and administration. For the direct evaluation profile allow eight signup handlers per provider process and four simultaneous policy decisions across the database. Choose the role budgets and replica count together so that login can still open connections while signup is busy. Verify the role limit after an upgrade or restore. The [operator inventory](../../../deploy/secrets.md) defines ownership, copies, rotation and service checks.

The [operator walkthrough](../../../deploy/README.md) covers per-member provisioning from a domain and certificate, private provider initialization, fresh staging accounts admitted through AuthZEN, certificate renewal and release upgrades that reuse the member’s private settings and persistent data. The member’s private settings include durable render policy for trusted proxies, ingress limits, federation members, message retention, purge interval and the backend subnet. Re-rendering reuses this policy. On the first upgrade from an older bundle, the renderer recovers the installed policy and verifies it before replacing service settings. The five homeserver services use Docker’s `unless-stopped` policy to recover when the daemon starts after a reboot. Before building the standalone client, operators can check public TLS, discovery, published signing keys and admin-route isolation without consuming invitations. Fresh staging uses stock MAS, new deployment credentials and AuthZEN evaluation from the first signup. Before admitting test accounts, verify the independent post-quantum backup of the subject secret and the coordinated backup by restoring both. Under D8 the production bundle uses evaluation exclusively. Before switching a running installation, verify that every required client type can submit a signed signup without an admission object and can be approved by the configured service. After the switch, did-login rejects invitations with HTTP 403 `admission_invalid`. The saved private settings bind the exact HTTPS decision URL, dedicated caller key and optional private CA. Only did-login mounts the evaluation files. At the next coordinated backup of an existing installation, record and independently verify the subject-secret baseline from its provider-private volume. Every member uses `org.oma3.chat.did_login` for discovery. Issuer-mode staging acceptance uses a standalone client against the public names and public CA roots to check two signups, encrypted delivery and effective backchannel logout. The client can run on an external workstation with the release-matched code and two short-lived invitations streamed from the homeserver. Each member operates its own ingress. OMA3 hosts no infrastructure. The first milestone is one homeserver with an empty federation allowlist. Apps must be able to sign in and exchange messages there. The bundle's TLS proxy enforces independent per-address rates and immediate burst allowances for did-login (10 requests/s plus 30 burst), MAS (20/s plus 60), and Matrix (50/s plus 100). MAS’s server-side OIDC requests to did-login and did-login’s signed logout deliveries to MAS must remain available when client budgets are exhausted. nginx identifies these calls by transport peer, destination, method and route. Public callers of the same routes remain limited. It returns 429 on excess. Operators can tune or disable each budget. These starting values require workload qualification.

nginx derives the address from the connecting peer by default. Only explicitly configured proxy addresses may supply a forwarded chain. nginx replaces incoming address headers with the resolved client address, which MAS and Synapse use on private listeners. An operator behind a load balancer must configure and verify its trusted hops. A cloud edge is optional. See the [bundle settings](../../../deploy/README.md#single-server-ingress).

Before admitting another member, give federation and server-key traffic a budget independent of app traffic and qualify it with two homeservers. One peer address can represent many users.

- **PostgreSQL.** The bundled database uses the `C` locale for Synapse. Include databases, private settings and persistent media in the operator’s backup and restore procedure.
- **Capacity.** Size the database and VM for measured workloads. The first milestone exercises one homeserver.

**Federation.** **Decided** (moved from did-root-auth on 2026-11-21, did-root-auth D16): federation is limited to consortium members with Synapse's `federation_domain_whitelist`. Arbitrary public federation is not a launch promise. Each member's did-login binds signatures to itself (did-root-auth §5), so federation needs nothing more from sign-in.

**Server name.** A homeserver's server name is fixed once accounts exist, and every user ID (`@alice:server`) contains it. Delegation lets the machine move between clouds by changing DNS and restoring the database, but a domain cannot be changed. The first production homeserver's server name is open decision O8.

## 11. Dependencies and handoffs

| Where | Change | Needed for |
|---|---|---|
| `did-root-auth` | Provide the generic provider release image and native sign-in library. | Upstream sign-in and enrollment |
| Matrix mirror | Mirror the pinned upstream releases and supply the qualified MAS build under §10.2 and D5. | The homeserver bundle |
| This repository | Build the sign-in integration and the local Matrix environment (§13). | Sign-in, and everything after it |
| `native app` | Apply `docs/handoffs/native-app.md` to the iOS specification, then delete that file. It covers the superseded key binding (did-root-auth D6), separate accounts (did-root-auth D2, D3), connections and standard verification (did-root-auth D12, D13, §8), adding a device (did-root-auth §7.4), token renewal in the app and its extension (§4.3), background signing (did-root-auth §7.3), and signup under the deployment’s admission policy (§14, did-root-auth §7.2). | Client alignment |
| `native app` | Consume the shared core's Swift package and implement the Secure Enclave signer (§4.1, did-root-auth §9.1). | iOS messaging |
| This repository | Qualify the [CLI package](../../../cli/RELEASING.md) and matching skill. | Agent installation |
| the consuming application | Define application setup-synchronization message types on the control-message convention ([agent-client research](../../research/agent-client.md) §10). | Setup after connecting |
| Agent host integrations | Verify supervision, wake delivery and lifecycle recovery in the target runtime ([CLI gates](../../../cli/spec.md#9-verification-and-release-gates)). | Agent wake-up |

## 12. Open decisions

O5–O9 retain their original numbers from did-root-auth. D6 closes O2 and D4 closes O17.

| # | Decision | Recommendation |
|---|---|---|
| O5 | Assertion grant at MAS | Optional enhancement independent of the production gates (§13.3). |
| O6 | Production retention window | Start with the configurable seven-day default and qualify operator backup, replica and push retention (§9). |
| O7 | Enable operator approval at a test deployment? | Use upstream OIDC if selected. I2 verifies that a pending provider account gets no Matrix access. A separate staging fixture exercises issuer invitations. |
| O8 | The server name of the first production homeserver (§10.4). It is permanent and part of every user ID. | Use a domain controlled by the long-term homeserver operator. |
| O9 | Closed 2026-12-23. Which verification method do an owner and an agent use? | The key check and short code in §8.3. Emoji and QR code remain for everyone else. |
| O16 | Production session deadline and effective revocation bound | Select the interval and accept the measured worst case, including cache delay, on the qualified build (§13.3, I1-23). |
| O18 | How quickly does emergency disablement end existing sessions? | Measure direct backchannel logout and emergency MAS lock separately with retained credentials (H3-02). |
| O19 | Retain the admin-API personal-session design as a break-glass option? | Decision deferred. Preserve the full design in §13.2. Enabling or implementing it requires a separate decision and fresh qualification. |
| O20 | Which implementation should deliver agent push? | Evaluate an isolated Sygnal instance with a custom handler first. Compare a dedicated gateway under P5-00. Keep the mobile pin unchanged and defer selection until the feasibility and licence checks are recorded. |
| O21 | Which additional agent interfaces are needed? | Start with the CLI and Standard Webhooks. Require a real host demonstration before adding local MCP tools or another wake transport. D9 applies to every option. |

## 13. Matrix sign-in

In SIWK terms, MAS is the service, did-login the provider, and the shared client core the agent. The bundle uses the generic did-login release image with its own private state, database and operator credentials, admission public keys and TLS trust for back-channel logout.

**Verified (MAS v1.28.0):** MAS's token endpoint handles only `authorization_code`, `refresh_token`, `client_credentials`, and the device-code grant. `jwt-bearer` exists as a type name but is not handled. MAS has no plug-in mechanism for new grants; its Open Policy Agent policies can only allow or deny.

### 13.1 Preferred: MAS upstream login through did-login

The bundle configures did-login as MAS’s only upstream OpenID Connect provider, as specified by did-root-auth D18. MAS uses did-login’s authorization-code flow (did-root-auth §7.12, flow 2). MAS does not handle the JWT-bearer grant (above), so did-login's device token request (flow 1) is not used with Matrix. O5 considers a standard grant for later.

The approved upstream token authentication method is HTTP Basic over TLS. Stock MAS 1.28 addresses client assertions to the token endpoint and omits the client ID form parameter. The pinned provider validates issuer-audience assertions. The static native app uses PKCE and has no client secret.

The operator registers MAS with did-login as a service for the authorization-code flow, and configures MAS with did-login as its upstream provider and no password login (§13.7). The shared client core (§4) then signs in without a browser.

1. The device already has a did-login account (did-root-auth §7.2), and knows its `account_id`.
2. The core starts a standard Matrix OAuth 2.0 login with MAS: authorization code with PKCE, with the scopes `urn:matrix:client:api:*` and `urn:matrix:client:device:<device ID>`, using its own registered native client at MAS. Its static registration uses the HTTPS callback in §13.6 with fragment response mode (SIWK §3.6.1.1). The core establishes the response mode with the request; Matrix requires fragment mode for an HTTPS redirect URI. Native callback query mode and HTTPS fragment mode are tested separately. It follows MAS's redirects itself, with its own HTTP client, only to `https` URLs, keeping the cookies MAS sets for the duration of this sign-in (SIWK §3.6.1).
3. MAS redirects to did-login. The core completes did-login's authorization request by signing it, through the sign-in library (did-root-auth §7.12 and did-root-auth §9), after checking that the response names did-login as `issuer` and MAS as `client_id` (§13.6), and follows `redirect_to` back to MAS.
4. MAS redeems did-login's code, finds the MAS user linked to the account's `sub` or creates one, presents its downstream consent form, then redirects to the core's callback with MAS's own code. The client core approves only its own pending login, binding MAS's grant identifier, native client, callback, scopes, state, PKCE and per-attempt cookies as specified in I1-12. Any unexpected page or transaction ends the attempt. The core recognizes the callback under SIWK §3.6.1.1: query mode preserves its registered query parameters; fragment mode matches everything before the fragment exactly. It rejects unexpected modes, duplicate or ambiguous parameters, and wrong `state`, reads MAS’s code from the expected query or fragment without requesting the callback, exchanges the code at MAS for Matrix tokens, and hands the session to matrix-rust-sdk.

The core derives its stable device ID from the enrolled signing DID and reuses its local encryption store (§13.4). did-login issues no refresh token. MAS issues its own access and refresh tokens, and the core uses standard Matrix OAuth refresh for ordinary renewal (D3). A new session or reauthentication uses the DID sign-in flow.

When a device is removed or an account locked at did-login (did-root-auth §7.5, §7.9), did-login stops issuing tokens for it at once and sends MAS a back-channel logout, and MAS must end the matching sessions. I1 tests the behavior, including refresh tokens and Synapse’s introspection cache. Existing MAS credentials keep working until the server invalidates them or their enforceable lifetime ends.

**Revocation requirement (D3, did-root-auth D21).** A lost logout is bounded only by server-enforced session expiry or reauthentication that requires fresh DID proof. A client discarding refresh tokens or cookies creates no security bound: a compromised client can retain and use them. I1 must measure a finite bound while logout delivery to MAS is blocked and the client actively uses retained refresh tokens and MAS cookies, including attempts to create fresh sessions. An inactivity timeout alone is insufficient. Record the effective maximum and its settings (§13.7); if no finite bound is supported, block production under D5.

A pending account in `approval` mode (did-root-auth §7.2) gets no did-login token, so it never reaches MAS. On this path approval mode needs nothing from MAS (O7).

The direct integration gives did-login no MAS or Synapse admin credential. MAS owns its users, devices and sessions.

**Qualification on the pinned servers.** The [I1 fixture](../../research/i1-stock-mas.md) isolates MAS behavior. [I2](../../research/i2-evidence.md) exercises signed login with real did-login, and [P1](../../research/client-evidence.md) exercises the SDK.

- MAS redirected directly to its sole upstream, skipped localpart confirmation and displayed downstream consent. The core approved the grant it started. Discarding the MAS cookies before the upstream callback interrupted login (HTTP 400).
- The registered private-use and loopback fixtures received query responses. An early real-provider query flow included a trailing empty fragment that the strict parser rejected. The core uses the registered HTTPS fragment callback. It restored the OAuth session in the SDK and synced.
- Two enrollments with the same upstream subject reached one MAS user on distinct devices. Signing in again on an existing device preserved its ID and encryption keys but created another OAuth session. Ordinary refresh rotated the credentials within one session.
- MAS accepted RS256 and ES256 when each was configured independently and rejected invalid upstream tokens. Duplicate display names worked. A conflicting localpart yielded no grant.
- Delivered logout for one `sid` denied that device’s refresh and cookie reauthorization and removed it from the other device’s listing. The second device continued working. Subject-wide logout ended both sessions. The observed denial time is a fixture measurement.
- Stock MAS failed I1-19 and I1-23. A second reset approval could reuse an authenticated session. With logout withheld, active refresh and cookie reauthorization continued beyond the original access token’s lifetime. The production build must pass both gates under §13.3.

### 13.2 Documented fallback, not implemented: admin-API personal sessions

O19 defers the decision on retaining this break-glass option. It would replace the whole upstream OIDC integration with personal sessions and give the integration both MAS and Synapse administrator credentials. A compromise could affect every account. The bundle has no switch for it.

**Verified (MAS v1.28.0):** the MAS admin API can create users (`users/add`), lock and unlock them, and manage personal sessions. A personal session belongs to an actor user, carries a scope that may include a Matrix device (`urn:matrix:client:device:<id>`), and on creation MAS provisions that device on the homeserver. A session's token can be regenerated with a new expiry, which revokes the previous token, and the session can be revoked.

If selected, the integration would use the client-credentials grant with `urn:mas:admin` to manage personal sessions. The table maps did-root-auth’s integration interface (did-root-auth §7.1) to the required Matrix operations.

| Interface operation | Matrix integration |
|---|---|
| Check a username, create an account, find an account by username | MAS admin user lookup and `users/add` |
| Create a session for a new device | A personal session scoped to `urn:matrix:client:api:*` plus that dID's device; MAS provisions the device on the homeserver |
| Find a device's session | List the user's personal sessions by device scope |
| Regenerate a session's token | Regenerate the personal session's token with the configured expiry, which revokes the previous token |
| Revoke a session and remove its device | Revoke the personal session, and delete the Matrix device if Synapse does not |
| Lock, unlock, deactivate, report state | MAS lock, unlock, and deactivate |
| Discovery | Publish the selected profile at the trusted `/.well-known/matrix/client` location. The current bundle advertises only the OIDC mode in §13.6. |
| Integration operation | Require a fresh enrolled-key signature for each cross-signing reset and request a short replacement allowance from Synapse |

This needs no fork of MAS or Synapse.

The candidate accepts localparts of 1–200 lowercase ASCII letters, digits and `.=-_/+`, with no leading underscore. Keep a durable record of each operation and reconcile interrupted account and session changes (did-root-auth §7.11).

O19 remains open. Adopting this option would carry the following costs.

- The integration would hold a MAS admin credential that can mint tokens for any user. The operator would need to keep this privileged component small, isolate it and audit it. The current homeserver gives did-login no Matrix admin credential (§10.4). The provider’s own administrative boundary is described in did-root-auth §14.4.
- Sessions appear in MAS as personal sessions, not OAuth sessions, and have no refresh tokens. A fresh signature replaces refresh.
- Personal sessions are designed for administrator-issued tokens. Using them for routine client sign-in would require the requalification below.

**Requalification if selected.** Use the [personal-session measurements](../../research/i1-evidence.md) and [integration conformance evidence](../../research/i2-evidence.md) as the baseline. Verify ordinary Matrix calls, device-scoped send deduplication, key continuity across regeneration, username and session lookup after lost responses, and explicit device deletion. Measure expiry and cached access with a retained personal token. The measured MAS lock still permitted regeneration, so operator-approval mode would require a separate proof before use. This design also needs its own signed reset and crash-reconciliation checks. The production path and gates in D5 apply unless a new decision selects this complete alternative.

### 13.3 Production MAS fork and upstream path

**Decided (2026-11-30).** The planned production build carries both controls in the project’s fork of MAS. Development uses the pinned stock release while the fork awaits implementation and qualification. If a qualifying upstream release is available before launch, ship that release directly.

Propose two independent, opt-in MAS settings upstream. Open an issue with Element describing both security requirements before developing a patch and submitting a pull request.

- **Fresh authentication for cross-signing reset (I1-19).** Require a new authentication with the upstream provider for each reset approval and bind it to that one approval. An operator can protect this sensitive action at the cost of an extra sign-in when a user resets their encryption identity.
- **Maximum time since upstream authentication (I1-23).** Let the operator set an absolute deadline measured from the last fresh upstream authentication. Both token refresh and authorization through a MAS browser cookie must respect that deadline, even during continuous use. This bounds access if MAS misses a logout. A shorter deadline means more frequent sign-ins and can pause background sync until the user authenticates again.

Both settings should default to disabled on fresh installations and upgrades. Operators who keep the defaults need take no action. Their users keep the existing sign-in, refresh and reset behavior, with no extra prompts. did-chat’s production profile requires both settings enabled and both I1 gates to pass.

An optional standard assertion grant (RFC 7523 or RFC 8693, following settled ID-JAG work) could simplify sign-in. The two security requirements apply independently of the grant used. Account for the contributor license agreement, security-release rebases and distribution of corresponding modified source under the AGPL. Keep the fork’s main branch aligned with unmodified upstream and carry the changes on a patch branch. A fork release identifies the upstream base, exact patched revision, versioned image digest, matching Corresponding Source and passing qualification results (plan P3). Carry the patch forward and requalify each upstream release, prioritizing security releases. Switch to the mirrored upstream image once a released build passes the same production gates and upgrade checks.

**Fresh proof.** For upstream OIDC, MAS requests active authentication (for example, `max_age=0`), validates the ID token and its `auth_time`, and ties the authentication response to the initiating transaction. Each reset consumes its own approval once. Verify with did-root-auth that a new authorization requires the enrolled key to sign after the request starts and that the signed result reports that authentication time. For installations using MAS password login, propose equivalent enforcement using a fresh local authentication. did-chat uses did-login as its only upstream.

**Session deadline.** All access derived from the same authentication inherits its deadline, including browser sessions, OAuth refresh, and MAS legacy Matrix login via `m.login.sso` and `m.login.token`. Cap access-token validity at that deadline. Include any final Synapse introspection-cache delay in the measured upper bound. On enablement, evaluate existing sessions against their original authentication time. An expired session or one without reliable authentication time needs fresh proof before it can grant further access. Measure outstanding credentials during this transition. Before release the operator must select the production interval and accept the measured worst-case time from removal to denial. The fixture’s access-token TTL sets neither value.

### 13.4 Matrix around sign-in

| Item | Scope | Created by | Purpose |
|---|---|---|---|
| Access token | One device session | MAS after upstream sign-in | Bearer credential for the Matrix client APIs, renewed at MAS. |
| Matrix device keys (Ed25519 + Curve25519) | One device | The Matrix SDK, after first sign-in | Standard Matrix encryption identity of the device. |
| Matrix cross-signing keys (master, self-signing, user-signing) | Account | The Matrix SDK, after first sign-in | Standard Matrix account identity and device trust. |
| Room keys | Per room, per sender device | The Matrix SDK | Standard Megolm message encryption. |

**Device lifecycle.**

- Each dID maps to exactly one Matrix device ID for as long as it is enrolled, so a device keeps its encryption store across token renewals. With §13.1 the client requests its stable device ID on each sign-in. P1 exercises renewal against the same encryption store.
- After signup, the client continues with standard Matrix: upload device keys, then set up cross-signing. **Verified (Synapse):** first-time cross-signing upload needs no further authentication (MSC3967), including with MAS.
- With §13.1, a client uses standard MAS refresh (D3), coordinating rotated access/refresh credentials across processes (§4.3). Adding or replacing a signing key leaves the permanent original-DID account ID, its subjects and its Matrix user unchanged. A replacement device still gets its own Matrix device and verification.
- After a device is added (did-root-auth §7.4), standard Matrix verification cross-signs it.
- When MAS receives logout for a removed enrollment, its Matrix device disappears in the pinned stack (§13.1). Key removal at did-login alone does not revoke cached Matrix access or erase previously received room keys.
- An active enrollment authorizes adding a key under did-root-auth §7.4. A MAS browser session grants no did-login enrollment authority. Reading old messages on another device requires the corresponding Matrix room keys (§14.1).

### 13.5 Approving a cross-signing reset

**Verified (Synapse):** with MAS enabled, replacing existing cross-signing keys requires the auth service to first mark the master key as replaceable. Synapse otherwise answers with an approval URL on MAS's account pages. MAS reaches this through Synapse's admin endpoint `_allow_cross_signing_replacement_without_uia`.

Stock MAS has no reset approval meeting I1-19. Initial cross-signing setup stays available. The core returns a typed reset-unavailable error before any replacement request. The owner GraphQL route needs `undocumented_oauth2_access` and accepts repeat approvals without fresh proof. Only the isolated I1 fixture enables it.

The production core requires a supported headless route on MAS that binds fresh owner authentication to one reset (§13.3). Agree the interface with Element before implementing the client. The stock development core continues to return `ResetUnavailable`. First-time setup uses the existing Matrix flow.

### 13.6 Discovery

The core reads the D6 discovery setting from the trusted homeserver’s standard `/.well-known/matrix/client` file:

```json
{
  "m.homeserver": { "base_url": "https://matrix.example.org" },
  "org.oma3.chat.did_login": {
    "base_url": "https://login.example.org",
    "mode": "oidc",
    "client_id": "<MAS's client ID at did-login>",
    "service_did": "did:web:messaging.example.org"
  }
}
```

`mode` must be `oidc`; `client_id` is MAS’s registration at did-login. The static public native client at MAS is `01J00000000000000000000003` with HTTPS fragment callback `<MAS issuer origin>/native/callback`. The `audience` a client signs, and the rule that no link or remote server replaces a homeserver the user already trusts, are in did-root-auth §7.10. With §13.1, the client also signs an authorization request only when MAS's redirect lands on the authorization endpoint named in this did-login's discovery document, and the response names that did-login as `issuer` and this `client_id` (SIWK §3.6.1, did-root-auth §9).

#### Signup authorization discovery

An application that registers personal or sponsored signup permission starts with its own trusted HTTPS homeserver URL. A deployment that supports this registration publishes `service_did` in the same `org.oma3.chat.did_login` object. The operator supplies the exact stable service identifier registered with the decision service, in the form `did:web:<lowercase-domain>` without a path or port. Never construct it from a hostname, the issuer, a caller key or a user's DID. Key rotation preserves the service identifier.

Read the provider's `/.well-known/openid-configuration` at the HTTPS origin of `base_url`. Require the returned `issuer` to equal that origin exactly. Use authenticated HTTPS without redirects for both discovery requests. Bind signup permission to this service DID and issuer for the selected messaging key. If either value is missing, invalid or changes after confirmation, stop registration. Preserve existing accounts and saved permissions. The decision service independently checks the registered service and issuer and authenticates the provider when evaluating signup.

Discovery is public and grants no authority. Omit `service_did` when unconfigured. Its presence does not select an admission mode. Its absence does not prevent sign-in, invitation-based signup or existing clients from using the other fields. The SDK takes the trusted homeserver from its caller and carries no deployment-specific URL or service DID.

### 13.7 Synapse and MAS configuration

- Synapse delegates authentication to MAS (standard MAS setup). Synapse's own password login and registration stay disabled.
- The operator registers MAS as did-login’s only service, for the authorization-code flow, with `client_secret_basic` over TLS, MAS's callback `https://<mas>/upstream/callback/<provider id>` as the redirect URI, MAS's `https://<mas>/upstream/backchannel-logout/<provider id>` as the logout URI, and the `pairwise` subject type, whose sector is MAS’s host (did-root-auth §7.12). The deployment's setting that requires a logout URI at registration is on (did-root-auth §17.1, issue 11). did-login needs no integration and holds no MAS or Synapse administrator credential on the OIDC profile.
- **Decided (did-root-auth D22, D24).** MAS's public host never changes, and MAS's subject type at did-login stays `pairwise`. Pairwise subjects depend on the account and the sector, which is MAS's host, and did-login refuses any registration change that would alter the sector. Re-registering MAS with did-login on the same host therefore keeps every `sub`. A new host would give every account a new `sub`, MAS would create a new Matrix user for each, and Matrix never reuses user IDs. Moving a homeserver to another did-login deployment changes every `iss` and `sub` the same way. Existing users would then need a MAS administrator to link them to their new upstream identities, the service's own recovery (SIWK §5.3; **Unverified** that MAS's admin API can add such links).
- D3 requires a measured, server-enforced maximum duration of Matrix access after key removal when MAS cannot receive logout, including retained refresh tokens/cookies and active use (§13.1). I1-23 tests the selected settings and remains open. If the pinned MAS offers only access-token TTL and inactivity limits, those do not satisfy this requirement; keep production blocked under D5.
- MAS has did-login as its only upstream provider (`upstream_oauth2`): `token_endpoint_auth_method: client_secret_basic`, PKCE, discovery from did-login's issuer, `id_token_signed_response_alg` matching did-login's registration of MAS, the subject from `sub` (MAS's default), the D4 localpart mapping, with `claims_imports.skip_confirmation` and `claims_imports.localpart.on_conflict: fail`, and `on_backchannel_logout: logout_all`. MAS password login and registration are disabled, so MAS sends every sign-in to did-login at once. Together these are what SIWK requires of a service that supports unattended sign-in (SIWK §2.10.1). See the pinned I1 and I2 results.
- Synapse never reuses a user ID, so an abandoned signup's username stays unavailable (did-root-auth §7.11).
- Each homeserver runs its own Synapse, MAS, and did-login, and a dID is enrolled per homeserver (did-root-auth §5). Members' users meet in rooms through ordinary Matrix federation, limited by the allowlist (§10.4).
- Trust settings for clients, and encrypted rooms, are in §5.

### 13.8 Acceptance criteria

The plan cites these Matrix acceptance criteria as AC-1 through AC-10. They originated in did-root-auth §16.

1. The local Matrix environment (§10.3) starts Synapse, MAS, PostgreSQL, and did-login reproducibly from a clean checkout with the upstream OIDC configuration in §13.7.
2. **Feasibility gate.** I1 uses an isolated upstream OIDC fixture and I2 uses real did-login. In each, sign a new and a returning user in to MAS headlessly, approve only the client’s own bound consent request, and use the resulting tokens for standard Matrix calls. Verify device continuity and delivered removal on the pinned stack. Production also requires the finite lost-logout bound and headless reset with fresh proof (§13.3, I1-19, I1-23).
3. The stock did-login binary has no Matrix admin integration or credential.
4. Signing in again, or renewing a token, keeps the Matrix device ID and the device's encryption identity.
5. Delivered logout ends the removed enrollment’s Matrix sessions. I1-23 and I2-18 require a finite bound when delivery fails, including retained refresh tokens and cookies under active use.
6. Two clients built on the shared client core exchange encrypted messages and complete standard Matrix verification with each other, with the trust settings of §5 enforced.
7. A signature for one homeserver's did-login is rejected at another.
8. A second device of the same account signs in to the same Matrix user.
9. With the OIDC profile, re-registering MAS with did-login on the same host, or reapplying the bundle's configuration, leaves every account's `sub` and Matrix user unchanged; a registration change that would move MAS to another host is refused (§13.7).
10. With the OIDC profile, the core signs in to MAS with its own callback read and never requested, and with no request to a non-`https` URL (§13.1).

## 14. Signup and account continuity

D7 selects one sign-in path for people and agents. Eligibility is checked at initial signup. Returning accounts use their existing enrollments even when the decision service is unavailable. The [staging evidence](../../research/deployment-evidence.md) covers issuer invitations. Decision-based signup and isolation have [local fixture evidence](plan.md#direct-profile-evidence-2026-12-04).

### 14.1 Accounts, enrollment and clients

In evaluation mode, an agent signs up with its key once the operator’s admission policy accepts its public DID. The setup client signs each signup attempt afresh and sends no admission evidence. It retries the three matching SIWK admission answers (403 `signup_closed`, 503 `upstream_unavailable`, 409 `operation_in_progress`) for up to 15 minutes using bounded backoff, jitter and the provider’s Retry-After. A caller can cancel pending setup while it waits for admission or completes Matrix sign-in. If did-login has already created the account, the same key can resume through ordinary authentication. The client only approves the MAS grant it initiated, on the existing trusted direct discovery route.

Rust, Swift and Kotlin callers can branch on a sign-in error kind. Transport failures, HTTP 429, HTTP 5xx and explicit OAuth outages return `TemporarilyUnavailable`. A signed signup that receives 503 with the SIWK code `upstream_unavailable` is the sole 503 exception and returns `RefusedForNow`. Discovery, authorization and every other signed operation return `TemporarilyUnavailable` for the same 503. The other temporary refusals are a signed signup’s 403 `signup_closed` and a busy SIWK operation’s 409 `operation_in_progress`.

`Refused` identifies a provider or OAuth refusal of the supplied proof, account or grant, including a removed key. The device signer can report `SignerUnavailable` for a locked key, `SignerCancelled` for a cancelled biometric prompt, or `SignerFailed` for another local callback failure. A bad signer configuration, malformed public key or locally invalid signature returns `Misconfigured`, as do trust and protocol configuration errors. `RandomUnavailable` identifies an OS randomness failure and `LocalStorage` a client store failure. Include the HTTP status, Retry-After and protocol code when available. Cancelling the whole signup, reaching its deadline and encountering unexpected consent each have their own native error.

Only the initial admission loop retries automatically. An ordinary provider outage returns immediately to the caller, including an HTML 503 during signup. To try again, the caller discovers a fresh login handle with the same signer and store. A caller can honor Retry-After without keeping an expired handle or creating another key. The [native binding contract](../../../packages/native.md#sign-in-errors) gives the fields and types.

**Personal client contract, deferred.** The app generates one signup key per personal account. After authenticating to the operator’s admission service, register its public DID with proof of possession. Only a registered key belonging to an enabled person may create that account. The signup key signs the registration and authorizes a target-bound enrollment for a separate device key. The core will need an account-management signer that finishes signup without starting Matrix, plus enrollment and removal calls and a per-device signer for everyday login. Keep both separate from the SDK’s Matrix device keys. On a second phone, the account signer authorizes its fresh device key without depending on the original phone or a new signup decision.

Under this deferred contract, the iOS app places the account key and Matrix cross-signing secrets in the personal account’s synchronizable Keychain items. Each SIWK device key stays in that device’s Secure Enclave. Other clients own their storage decisions. Restricting management to the account key is an app convention: did-login gives every active enrollment equal rights, including removal of the original signup key. Removal ends that key’s authority. Root delegation remains future work.

Bind the homeserver, account and verified full Matrix user ID to the local account record. On first setup establish the association from the initiating key transaction and verified Matrix response. Compare `whoami` with the trusted local association before reopening a store or importing secrets on another device. Reject mismatches, cancelled or superseded transactions. Scope synced items to the account and homeserver.

The future core/native bindings export the three cross-signing secrets for secure storage and import the matching bundle on the new device after login and before first sync. Verify the existing public identity and the new device. Keep server-side key backup and secret storage disabled. Cross-signing establishes trust; historical room decryption still requires the applicable Megolm session keys. Admission registration alone grants no authority over an existing account. If all enrollments are lost, signup with a new key creates a separate Matrix account.

### 14.2 Continuity and production gates

Across a host or cloud move, preserve the public Matrix server name, did-login issuer, MAS upstream provider ID, registration and sector, account reservations, subject mappings, keys and databases (D4, §13.7). Restore and check the existing Matrix users and devices under H2-01. A change of identity namespace requires H2-03 before rollout. Production also requires I1-19 and I1-23 and the corresponding real-provider checks in I2.

## References

- Sign-In with Key (SIWK), the protocol: `did-root-auth/specs/sign-in-with-key.md` (§2.10.1 unattended sign-in, §3.6.1 following redirects and the agent's callback, §5.3 continuity).
- Sign-in specification: `did-root-auth/docs/features/mvp/spec.md` (did-root-auth D17, D18, D21–D24; integration interface §7.1; tokens for services §7.12; implementation choices for SIWK's open issues §17.1).
- RFC 8252, OAuth 2.0 for Native Apps (loopback and private-use callbacks).
- Matrix Client-Server API: [authorization code grant](https://spec.matrix.org/latest/client-server-api/#authorisation-code-grant) (HTTPS fragment response mode) and [refresh token grant](https://spec.matrix.org/latest/client-server-api/#refresh-token-grant) (standard MAS refresh).
- MAS source and documentation: `element-hq/matrix-authentication-service` (`v1.28.0`): admin API, personal sessions, scopes; [configuration reference](https://element-hq.github.io/matrix-authentication-service/reference/configuration.html) (`upstream_oauth2`) and [single sign-on guide](https://element-hq.github.io/matrix-authentication-service/setup/sso.html), read 2026-11-22.
- Synapse source and documentation: `element-hq/synapse`: `rest/client/keys.py` (cross-signing upload), the `_allow_cross_signing_replacement_without_uia` admin endpoint.
- MSC3967 (first-time cross-signing setup without user-interactive authentication).
- matrix-rust-sdk: `matrix-org/matrix-rust-sdk` (`matrix-sdk-0.19.1`).
- Synapse source and documentation: `element-hq/synapse`: `push/httppusher.py`, `docs/message_retention_policies.md`.
- Sygnal [mobile pin](https://github.com/matrix-org/sygnal/tree/v0.15.1), [upstream releases](https://github.com/element-hq/sygnal/releases) and [gateway comparison](../../research/agent-client.md#72-gateway-options).
- MSC4153 (exclude insecure devices).
- Matrix specification: key verification (SAS and QR code methods) and cross-signing.
- Matrix.org Foundation trademark policy.
