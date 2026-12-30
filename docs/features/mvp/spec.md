# did-chat — MVP specification

**Status.** The direct sign-in profile has local and issuer-admitted staging evidence. Production qualification is open under D5 (§13.3). The local candidate pins the account's own dID, repairs profile publication in the background and checks other accounts before displaying their codes. Native screens and device qualification remain open. The [plan](plan.md#16-completion-record) records results by phase.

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
| D11 | (2026-12-24) Every account has a short code that people can recognize it by, calculated from its dID. To make that possible, every account publishes its dID in a signed account key statement in its Matrix profile (§8.5). The short code replaces emoji and QR code verification (§8.3). The Matrix user ID stays the private, opaque subject of D4. Using the short code as the Matrix user ID was considered and rejected. The code would then depend on did-login instead of the account's own key, and two accounts could be given the same one. |
| D12 | (2026-12-26) A person's account has one sign-in key. It signs signup, every sign-in and the account key statement. Before signup, the app makes it together with the account's three Matrix cross-signing keys and saves all four as one item in the platform's synced key storage, so that the account survives a lost phone (§14.1). Each installation is its own Matrix device, with its own random device ID (§13.4). This replaces the earlier design of one synced account key plus a separate key for each device. For launch, a person uses one device at a time and can replace it. Using several at the same time is future work. Recovery must work before production. For launch we rely on the platform to protect synced keys. If they are stolen, the person makes a replacement account and the operator closes the old one for good. |

### 3.2 did-root-auth decisions that apply here

The decisions recorded in did-root-auth §3 apply here. Those that shape this repository:

- did-root-auth D1: a device key replaces the password. Keep the rest of Matrix standard.
- did-root-auth D2: every participant, including each agent, has its own Matrix account.
- did-root-auth D3: each deployment owns its provider accounts. MAS links its own user to the stored subject issued by did-login.
- did-root-auth D6: the dID is only a sign-in credential, except for the account key statement (§8.5); Matrix cross-signing decides which devices to trust.
- did-root-auth D7: key storage and backup are client decisions.
- did-root-auth D10: no company name in repository or protocol names; "Matrix" only as "works with Matrix".
- did-root-auth D11: each did-login operation that signs a device in yields standard Matrix credentials; messaging uses Matrix keys and verification, never dID signatures, except for that statement.
- did-root-auth D12: a connection invitation never admits a signup.
- did-root-auth D13: participants authenticate each other with the key check and short code in §8.3, which end in standard Matrix cross-signatures.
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

The core passes the platform's signer to the sign-in library (did-root-auth §9.1) and never holds an app's private sign-in key. On iOS the signer uses a P-256 key in iCloud Keychain (§14.1). It cannot be a Secure Enclave key, because such a key never leaves the phone that made it. The CLI signer runs in-process and keeps an Ed25519 seed in its private state directory.

**A key only for messaging (recommended).** A client SHOULD create a new sign-in key for its messaging account and SHOULD NOT use that key for an account with another login provider. The account's dID is public in its Matrix profile, so using it elsewhere shows that both accounts belong to the same person or agent (§9). A separate key also means that a stolen messaging key exposes only that account. Services that share one did-login can use the same account, because by default did-login gives services run by different parties different private subjects (did-root-auth §7.12).

### 4.2 Persistent store

The SDK's SQLite store and the sign-in library's state, such as the current token, live together per account and device. The Matrix device ID is saved with them (§13.4). Several processes may use one store: the iOS app and its Notification Service Extension, or an agent's `wait` process and the commands a woken turn runs.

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
| Account verification | Have we signed this account's master key with our user-signing key, and has the key not changed since? | The account key check, and the person's acceptance of the account (§8.3) |
| Connection | Have both participants accepted a connection for this purpose, such as owner and agent? | The application's own record (§8.1), kept outside Matrix. The application checks this record in addition to cryptographic verification. |
| Agent's owner | May this account instruct the agent? | The agent's own record of its owner. Only the owner can change it, in the agent's own app (§8.3). Recovering an account never changes it. |

Displaying an encrypted chat message needs only the device check. An agent takes instructions only from the account in the fourth. did-login enrollment is none of these: it decides who can sign in, not whom to trust.

Rooms created by clients built on the core are encrypted by default.

The core leaves server-side key backup and secret storage disabled by default (P1-08). Applications own their storage decisions under did-root-auth D7.

## 6. Agent client

The [Key Chat CLI](../../../cli/README.md) signs in through did-login (§4.1) and renews the Matrix session under §4.3. Its [agent skill](../../../cli/SKILL.md) ships with the executable. The [CLI contract](../../../cli/spec.md) defines the available commands, room and peer checks, delivery leases, acknowledgements and handling of uncertain sends.

The host must reach the configured services and preserve the agent’s sign-in key, Matrix device keys, session and inbox together on private, durable storage with reliable locking. The agent fetches, decrypts and encrypts messages there. A local MCP interface, if needed, must reuse those same operations, state and trust checks. A remote MCP service may deliver an opaque wake event only (O21). It cannot read or send chat messages on the agent’s behalf.

## 7. Agent wake-up

The host chooses a wake mechanism it has qualified in its own runtime ([P6](plan.md#11-p6--host-qualification)). A wake means there may be work. It grants no authority to join a room, reply or perform an outside action. The host polls the rooms and peers it approved, or every chat with the agent's saved owner (CLI C-42), and acknowledges only completed work.

| Host capability | How messages reach the agent |
|---|---|
| Supervised process | Run `key-chat listen` using ordinary Matrix long polling. The host starts a worker on a local signal. No gateway is needed. |
| Short-lived job | A hook or independent worker can use the existing one-shot `wait` probe. A timed wait supports quick follow-ups without blocking the main conversation. |
| An external event can start a worker, but a local detector cannot run reliably | P5 targets hosts where the woken worker can reopen the same local Matrix device and store. Demonstrate this before building the gateway. |

### 7.1 Local detection

Use `wait --max-seconds N` for a timed probe. Without it, `wait` is a one-shot foreground probe. The exception is agent setup: until the owner is verified, a plain `wait` waits up to 120 seconds (CLI C-32). A timed wait in an independent worker or hook uses one deadline, including handoffs and retries. It returns early on eligible work. At expiry it returns the last completed quiet check, including during a slow poll or a foreground handoff. An unresolved read error invalidates that check. Without a confirmed check it returns a timeout. Quiet expiry, command failure and detector contention must be distinguishable.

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

- A connection is between two Matrix accounts, identified by their user IDs. An application keeps at most one connection per pair of accounts, so an owner has at most one connection to a given agent account. One connection can have several rooms.
- Current signing-device dIDs never identify a participant in a connection record. did-root-auth retains the original signup DID as its account ID, while these records use the stable Matrix user ID. When a participant adds a device (did-root-auth §7.4), replaces a key, or gets a new Matrix device, it keeps its connections, and no new connection is created.
- An account may be connected to any number of other accounts. dID uniqueness (did-root-auth §5) limits only enrollment on one homeserver, never connections.
- An application that keeps its own identifier for a participant maps it to exactly one Matrix user ID, never to a device dID.

### 8.3 Verification

**Decided (2026-12-24, D11).** Everyone uses the account key statement and the short code (§8.5). There is no emoji or QR code step.

1. The app checks the other account's statement by itself. This proves that the Matrix master key from the homeserver belongs to the dID behind the short code.
2. The app shows the person the short code.
3. When the person accepts the invitation, or starts a chat with that account, the app signs the master key that passed the check with their user-signing key. This is standard Matrix cross-signing. If the homeserver later gives another key for that account, sending fails (§5) until the app has checked the new statement and the person accepts the account again. This holds even if the dID and the code are the same as before.

This records which key the person accepted. It does not prove who the other person is (§8.5, “What the code proves”).

An account from another Matrix app may have no statement. The app shows its Matrix user ID, says that it has no code, and does not mark it as verified. The core keeps standard Matrix verification, by emoji comparison (SAS) or QR code, for such accounts. Clients do not have to offer it.

**An owner and the agent they set up.** Both sides know in advance which key to expect, so they check more:

1. The agent publishes its account key statement (§8.5).
2. The owner's app gets the agent's dID from the service that issued the setup token. It checks that the statement names that dID and is signed with its key, the user ID against the invitation's sender, and the master public key against the one from the homeserver.
3. The owner compares the agent's short code (§8.5) with the one the agent shows in its own app. The check proves the invitation is from whoever used the setup token. The code proves that it is the owner's agent. The owner compares it in every setup, also for an account they have verified before.
4. The agent gets the owner's user ID and Matrix master public key in the setup details that the owner pasted, and checks them against the homeserver. It saves them as its owner's account. An agent follows one such account at a time on its homeserver, and only the owner can change which one, in the agent's own app. Verifying another account never makes it the owner's. Other messaging services that the owner authorized are independent of this ([CLI spec](../../../cli/spec.md) C-41).
5. Each side counts the other as verified only when the homeserver has accepted the signature. A homeserver can report a refused one inside a `200` response.

The app signs only the key that passed the check. Every step is in agent onboarding in `mpas-coordination-server` (`docs/features/agent-onboarding-api/spec.md` §2).

**For everyone.** The client core implements the check once for all clients.

- Accepting a connection (§8.1) is the application's record that both sides agreed to connect. It is not a cryptographic check and never replaces verification (§5).
- If the other account's master key changes, the application treats the connection as unverified until the person accepts the account again.

### 8.4 Names

Display names and avatars are presentation only, never identity or authorization. Identity is the Matrix user ID plus cross-signing verification. People recognize an account by its short code (§8.5). The [proof of personhood draft](../proof-of-personhood/spec.md) proposes a label identifying an AI account and its owner. The iOS specification's shared-profile direction (iOS spec §7.1) applies.

After sync, the client core exposes joined and invited rooms, room-scoped member names and exact IDs, and the SDK encryption state. A joined recipient can send first once the core confirms encryption. The core refuses outbound chat to a plaintext room or a room whose encryption it cannot establish. Persist a local create operation ID across retries and reconcile uncertain outcomes against the synced room IDs. Independent creations retain their individual histories. [Native room contract](../../../packages/native.md#room-state-and-uncertain-operations)

### 8.5 Short codes

**Decided (2026-12-24, D11).** Every account has a short code, such as `K7QM-2XRD-9FHT`, for people and agents alike. It does the job of a phone number in other messaging apps: it is how people recognize an account. Anyone can copy a display name. Nobody can pick a short code, because it is calculated from the account's dID.

**Account key statement.** Each account publishes one in its Matrix profile under `org.oma3.chat.account_key`. It links the account's dID to its Matrix account and is signed by the dID's key. It is a compact JSON Web Signature ([RFC 7515](https://www.rfc-editor.org/rfc/rfc7515)) with standard JWT claims ([RFC 7519](https://www.rfc-editor.org/rfc/rfc7519)) and one of our own:

| Part | Field | Value |
|---|---|---|
| Header | `alg` | `EdDSA` for an Ed25519 dID, `ES256` for a P-256 dID |
| Header | `typ` | `matrix-account-key+jwt` |
| Payload | `iss` | The account's dID, as canonical `did:jwk` text |
| Payload | `sub` | The account's Matrix user ID, in full |
| Payload | `matrix_master_public_key` | The account's Matrix master public key, 32 bytes in standard unpadded base64 |

There are no other fields.

- **Checking.** A client accepts a statement only if the key in `iss` verifies the signature, `sub` is the account whose profile it came from, and `matrix_master_public_key` is the one the homeserver gives for that account. It refuses any other `alg`, `typ` or field. It MUST show a short code only after all these checks pass, and MUST calculate the code itself from the dID it checked. It never takes a code from a server or another account. An account without a valid statement has no short code. When the lookup is unavailable the client says it could not check and tries again. A signed master that conflicts with the current master is an identity mismatch, even on first contact. Show no code, discard any comparison in progress and require a fresh checked statement and acceptance before signing.
- **The account's own dID.** A client MUST know its own account's dID without asking the homeserver. It is the account ID in did-login (did-root-auth D26), which is the dID from signup. Every device of the account saves it when it signs up, recovers the account or is added. The user's own code always comes from this saved dID, never from the profile. A hacked homeserver can put any statement there. Looking up the user's own Matrix user ID like any other account MUST NOT return a different dID either.
- **Publishing.** The client core publishes the statement after signup or sign-in, once the account's Matrix cross-signing keys are complete. If the profile already has a valid one that names the account's own dID, it leaves it alone. The account therefore keeps its code when it adds or replaces a device. It replaces a statement that names any other dID. Each client saves its own account's statement and puts it back if it disappears or is replaced. A device whose key is not the one in that dID cannot sign a new one. Without a saved copy it leaves the profile to a device that can, and still shows the account's own code.
- **If the profile is unavailable.** Sign-in, sync and messages MUST still work, without waiting, when the client cannot read or publish its own statement or the homeserver does not answer. It tries again later. Setting up an agent is the exception: the agent invites its owner only after its statement is published ([CLI spec](../../../cli/spec.md) C-29).
- **The dID and code stay the same.** Nothing in this version changes an account's dID, so its code never changes either. A new Matrix master key needs a new statement that names the same dID. Only a device that holds that dID's key can sign it. Until one does, the account has no valid statement. Making a new Matrix master key never lets a device change the account's dID. Moving an account to another dID needs a root identity, which is [future work](#future-work).

**The short code.** Take the SHA-256 hash of the UTF-8 text in `iss`. Encode the first 60 bits in [Crockford's Base32](https://www.crockford.com/base32.html) as 12 uppercase characters, in three groups of four with hyphens between them. The client core calculates it once for all clients.

**What clients do.**

- They show the whole code beside the display name: the user's own on their profile, the sender's on every invitation, the other person's in every chat and each member's in a group. For an account with no code, they show the Matrix user ID and say that it has none.
- They save the dID and the Matrix master public key of each account that the user accepts (the contact record in §14.1). If either changes, they tell the user. If the dID changed, they show the old and the new code. If a new account has the same code as a saved one but a different dID, they warn that it is not the same account.
- They compare full dIDs, never short codes. Two accounts could share a code. Among 10 million accounts, the chance that any two do is about 1 in 23,000. Someone with enormous computing power could also search for a key that gives a chosen code.

**What the code proves.** The statement stops a homeserver from swapping an account's Matrix master key without also changing the code. The code tells the user who an account belongs to only if they got it, or the full dID, from that person some other way, such as in person or in another app. Getting it through more than one channel makes it harder to fake. On an invitation from a stranger, it only lets them recognize the same account next time.

Showing a code does not mark an account as verified in Matrix (§5). Accepting the account does (§8.3).

## 9. Privacy and retention

- The account key statement (§8.5) shows an account's dID to anyone who can read its Matrix profile, including the homeserver. Someone who sees the same dID at another service can tell that it is the same account. did-login's tokens still never carry a dID.
- Contact records (§14.1) show who a person talks to. The app encrypts them before they leave the device, so the platform's operator cannot read them. It can still see how many there are and when they change.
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
| `native app` | Apply `docs/handoffs/native-app.md` to the iOS specification, then delete that file. It covers the superseded key binding (did-root-auth D6), separate accounts (did-root-auth D2, D3), connections and standard verification (did-root-auth D12, D13, §8), replacing a phone or a stolen account (§14.1), token renewal in the app and its extension (§4.3), background signing (did-root-auth §7.3), and signup under the deployment’s admission policy (§14, did-root-auth §7.2). | Client alignment |
| `native app` | Consume the shared core's Swift package. Implement the signer (§4.1, did-root-auth §9.1), the synced key storage and the contact records (§14.1). | iOS messaging and recovery |
| This repository | Qualify the [CLI package](../../../cli/RELEASING.md) and matching skill. | Agent installation |
| Agent host integrations | Verify supervision, wake delivery and lifecycle recovery in the target runtime ([CLI gates](../../../cli/spec.md#9-verification-and-release-gates)). | Agent wake-up |

## 12. Open decisions

O5–O9 retain their original numbers from did-root-auth. D6 closes O2 and D4 closes O17.

| # | Decision | Recommendation |
|---|---|---|
| O5 | Assertion grant at MAS | Optional enhancement independent of the production gates (§13.3). |
| O6 | Production retention window | Start with the configurable seven-day default and qualify operator backup, replica and push retention (§9). |
| O7 | Enable operator approval at a test deployment? | Use upstream OIDC if selected. I2 verifies that a pending provider account gets no Matrix access. A separate staging fixture exercises issuer invitations. |
| O8 | The server name of the first production homeserver (§10.4). It is permanent and part of every user ID. | Use a domain controlled by the long-term homeserver operator. |
| O9 | Closed 2026-12-24. Which verification method do participants use? | The key check and short code in §8.3, for everyone. |
| O16 | Production session deadline and effective revocation bound | Select the interval and accept the measured worst case, including cache delay, on the qualified build (§13.3, I1-23). |
| O18 | How quickly does emergency disablement end existing sessions? | Measure direct backchannel logout and emergency MAS lock separately with retained credentials (H3-02). |
| O19 | Retain the admin-API personal-session design as a break-glass option? | Decision deferred. Preserve the full design in §13.2. Enabling or implementing it requires a separate decision and fresh qualification. |
| O20 | Which implementation should deliver agent push? | Evaluate an isolated Sygnal instance with a custom handler first. Compare a dedicated gateway under P5-00. Keep the mobile pin unchanged and defer selection until the feasibility and licence checks are recorded. |
| O21 | Which additional agent interfaces are needed? | Start with the CLI and Standard Webhooks. Require a real host demonstration before adding local MCP tools or another wake transport. D9 applies to every option. |
| O22 | How should a running homeserver upgrade with minimal downtime? | Future work, before launch. The current [upgrade](../../../deploy/README.md#upgrade-a-running-homeserver) restarts every service, so chat stops for up to a minute. Restart only the services a release changes. Run two copies of did-login and MAS behind the proxy so sign-in stays up during an upgrade. Synapse runs one main process per database and its workers are upgraded together, so keep its restarts short and announce them. Set a downtime target for production. |
| O23 | Closed 2026-12-27. Should the Key Chat CLI keep a `verify` command for emoji comparison? | No. The command is removed. The owner compares the short code (§8.3). An agent can chat with other contacts, but it does not mark them as verified. |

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

Each installation asks for its own saved Matrix device ID every time it signs in, and reuses its local encryption store (§13.4). did-login issues no refresh token. MAS issues its own access and refresh tokens, and the core uses standard Matrix OAuth refresh for ordinary renewal (D3). A new session or reauthentication uses the DID sign-in flow.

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
| Matrix cross-signing keys (master, self-signing, user-signing) | Account | For a person, the app, before signup (§14.1). For an agent, the Matrix SDK, after first sign-in. | Standard Matrix account identity and device trust. |
| Room keys | Per room, per sender device | The Matrix SDK | Standard Megolm message encryption. |

**Device lifecycle.**

- **One Matrix device per installation (D12).** Before its first sign-in, an installation makes a random Matrix device ID and saves it with its encryption store. It asks for that ID at every later sign-in, so it keeps the same device and the same encryption keys. An installation that already has a device ID from an earlier version keeps it. Processes that share the store share the ID (§4.3). P1 exercises renewal against the same encryption store.
- **After a new sign-in, the server must have this installation's keys.** A server that ends a session can delete the Matrix device with its published keys and the room keys waiting for it. The stock MAS and Synapse do this (**Verified** locally, 2026-12-27), and it will be ordinary once sessions have a maximum length (§13.3). The SDK remembers that it published the keys and does not do it again, so other people's apps stop encrypting for this installation, and nobody is told. After every new sign-in the core MUST make sure that the server has the same device keys as before, signed by the account, and one-time keys. This applies to every app that uses the core. Messages whose room key was deleted, or that were sent while no keys were published, stay unreadable.
  - The core records pending publication before saving a fresh session and checks older stores on upgrade. It compares both device keys with the SDK, restores missing public keys, checks the account signature and confirms a supply of one-time keys. A conflicting device key stops the operation. This check also runs after an interrupted repair.
  - A direct request to a profile or key endpoint can be the first request to discover that a session ended. Treat a Matrix `401 M_UNKNOWN_TOKEN` as a rejected session. Ignore generic HTTP refusals as evidence of token expiry. Renew once for a rejected identity read and repeat its checks with the new session. Explicit statement publication rechecks the local account and live master before writing. Background profile repair does not rotate credentials. Never blindly repeat a signature upload or a send.
  - The sync that restores a device can contain messages sent before the session ended. Install event handling before that sync. Deliver decryptable events to the live native subscription, including the first subscriber when reopening. A detector MUST reconcile history without waiting for a later message. Deduplicate by room and event ID. A lost first room key is still subject to the unreadable-message rule.
  - A sender can still think a discarded room key reached this device. Before sending, the core checks for recipient device changes since its last send in that chat. On a change or an unknown baseline it asks the SDK to start a new outbound session. Both ends need the updated core for this guarantee. This cannot recover an earlier lost room key.
- **The device ID never comes from the dID.** A new phone uses the same sign-in key as the one it replaces, which may still be signed in. If they also shared a device ID, the homeserver would treat them as one device, and the new phone could not receive messages.
- **The device ID and the encryption store belong together.** If the store is lost, the installation makes a new device ID. Neither is ever synced or included in a device backup, because two phones with a copy of one store would act as one device.
- After signup, the client continues with standard Matrix: upload device keys, then set up cross-signing. **Verified (Synapse):** first-time cross-signing upload needs no further authentication (MSC3967), including with MAS.
- With §13.1, a client uses standard MAS refresh (D3), coordinating rotated access/refresh credentials across processes (§4.3). Adding or replacing a signing key leaves the permanent original-DID account ID, its subjects and its Matrix user unchanged. A replacement device still gets its own Matrix device.
- A device that has imported the account's cross-signing keys signs itself (§14.1). For any other added device, standard Matrix verification cross-signs it.
- When MAS receives logout for a removed enrollment, the Matrix devices that signed in with that key disappear in the pinned stack (§13.1). For a person's account that is all of them. Key removal at did-login alone does not revoke cached Matrix access or erase previously received room keys.
- Signing out one Matrix device ends that device's session and leaves the others alone (**Unverified** for devices that share a sign-in key, I3-07). It does not take away the sign-in key, so that device can sign in again.
- An active enrollment authorizes adding a key under did-root-auth §7.4. A MAS browser session grants no did-login enrollment authority. Reading old messages on another device requires the corresponding Matrix room keys (§14.1).

### 13.5 Approving a cross-signing reset

**Verified (Synapse):** with MAS enabled, replacing existing cross-signing keys requires the auth service to first mark the master key as replaceable. Synapse otherwise answers with an approval URL on MAS's account pages. MAS reaches this through Synapse's admin endpoint `_allow_cross_signing_replacement_without_uia`.

Stock MAS has no reset approval meeting I1-19. Initial cross-signing setup stays available. The core returns a typed reset-unavailable error before any replacement request. The owner GraphQL route needs `undocumented_oauth2_access` and accepts repeat approvals without fresh proof. Only the isolated I1 fixture enables it.

The production core requires a supported headless route on MAS that binds fresh owner authentication to one reset (§13.3). Agree the interface with Element before implementing the client. The stock development core continues to return `ResetUnavailable`. First-time setup uses the existing Matrix flow. Recovering an account on a new device needs no reset (§14.1).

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

The plan cites these Matrix acceptance criteria as AC-1 through AC-16. AC-1 to AC-10 originated in did-root-auth §16. AC-8, AC-11 to AC-13, AC-15 and AC-16 are needed before production, not for the next CLI release. AC-14 is future work.

1. The local Matrix environment (§10.3) starts Synapse, MAS, PostgreSQL, and did-login reproducibly from a clean checkout with the upstream OIDC configuration in §13.7.
2. **Feasibility gate.** I1 uses an isolated upstream OIDC fixture and I2 uses real did-login. In each, sign a new and a returning user in to MAS headlessly, approve only the client’s own bound consent request, and use the resulting tokens for standard Matrix calls. Verify device continuity and delivered removal on the pinned stack. Production also requires the finite lost-logout bound and headless reset with fresh proof (§13.3, I1-19, I1-23).
3. The stock did-login binary has no Matrix admin integration or credential.
4. Signing in again on the same installation, or renewing a token, keeps the Matrix device ID and the device's encryption identity.
5. Delivered logout ends the removed enrollment’s Matrix sessions. I1-23 and I2-18 require a finite bound when delivery fails, including retained refresh tokens and cookies under active use.
6. Two clients built on the shared client core exchange encrypted messages and complete standard Matrix verification with each other, with the trust settings of §5 enforced.
7. A signature for one homeserver's did-login is rejected at another.
8. A replacement device signs in to the same Matrix user, with the old device gone and also while it is still signed in. It has its own Matrix device ID. Signing in on one of them, or signing one out, does not end the other's session or damage its encryption.
9. With the OIDC profile, re-registering MAS with did-login on the same host, or reapplying the bundle's configuration, leaves every account's `sub` and Matrix user unchanged; a registration change that would move MAS to another host is refused (§13.7).
10. With the OIDC profile, the core signs in to MAS with its own callback read and never requested, and with no request to a non-`https` URL (§13.1).
11. A new device that has only the synced account item gets the account back with the same dID, short code, Matrix user ID, Matrix master key, rooms and accepted contacts. While the item has not arrived, it makes no key and no account without asking (§14.1).
12. After recovery, if a saved contact record shows that the dID or Matrix master key changed, sending stops until the person accepts the contact again. Without a record, an unchanged Matrix signature permits ordinary chat only. A missing record never proves an agent connection. Check records that arrive late before further sends (§14.1).
13. After the operator closes an account whose keys were stolen, no key can sign in to it, also not one that a thief added. No enrollment code or unused authorization code works, its sessions end within the bound in AC-5, and nobody can reopen it or sign up with its original key. The replacement account gets no contact, connection or agent by itself (§14.1).
14. Future work: several devices of one account are used side by side for as long as the person likes.
15. A setup that stopped at any point after the account item was saved can be finished on another device, with the same keys and as the same account. An outage or a failed lookup never leads to another account (§14.1).
16. A new device does not restore an account that it knows was replaced or closed. It waits for the replacement and asks before it makes another account (§14.1).

## 14. Signup and account continuity

D7 selects one sign-in path for people and agents. Eligibility is checked at initial signup. Returning accounts use their existing enrollments even when the decision service is unavailable. The [staging evidence](../../research/deployment-evidence.md) covers issuer invitations. Decision-based signup and isolation have [local fixture evidence](plan.md#direct-profile-evidence-2026-12-04).

### 14.1 Accounts, enrollment and clients

In evaluation mode, an agent signs up with its key once the operator’s admission policy accepts its public DID. The key is registered with that policy before signup starts, so the client never waits or polls for a registration. It signs each signup attempt afresh and sends no admission evidence. If did-login has already created the account, the same key can resume through ordinary authentication. The client only approves the MAS grant it initiated, on the existing trusted direct discovery route.

Rust, Swift and Kotlin callers can branch on a sign-in error kind. Transport failures, HTTP 429, HTTP 5xx and explicit OAuth outages return `TemporarilyUnavailable`. A signed signup that receives 503 with the SIWK code `upstream_unavailable` is the sole 503 exception and returns `RefusedForNow`. Discovery, authorization and every other signed operation return `TemporarilyUnavailable` for the same 503. The other temporary refusals are a signed signup’s 403 `signup_closed` and a busy SIWK operation’s 409 `operation_in_progress`.

`Refused` identifies a provider or OAuth refusal of the supplied proof, account or grant, including a removed key. The device signer can report `SignerUnavailable` for a locked key, `SignerCancelled` for a cancelled biometric prompt, or `SignerFailed` for another local callback failure. A bad signer configuration, malformed public key or locally invalid signature returns `Misconfigured`, as do trust and protocol configuration errors. `RandomUnavailable` identifies an OS randomness failure and `LocalStorage` a client store failure. Include the HTTP status, Retry-After and protocol code when available. Encountering unexpected consent has its own native error.

Signup never retries by itself. Every refusal and outage returns immediately to the caller, including an HTML 503 during signup. To try again, the caller discovers a fresh login handle with the same signer and store. A caller can honor Retry-After without keeping an expired handle or creating another key. The [native binding contract](../../../packages/native.md#sign-in-errors) gives the fields and types.

#### Keeping a person's account

**Decided (2026-12-26, D12).** Not implemented yet. Required before production.

A person has one messaging account. Losing a phone, or buying a new one, must not cost them the account. For launch, a person uses one device at a time and can replace it. Using several at the same time is [future work](#future-work).

| What | How a new device gets it |
|---|---|
| Sign-in key (SIWK). Signs signup, every sign-in and the account key statement (§8.5). | The account item, in synced key storage. On iOS that is iCloud Keychain. |
| Matrix master, self-signing and user-signing private keys | The account item |
| Contact records key. Encrypts the contact records. | The account item |
| Account record: the account's dID, the homeserver, the did-login issuer, the Matrix master public key and, for a replacement account, the dID of the account that it replaces | The account item |
| Full Matrix user ID | A synced item of its own, saved after the first sign-in |
| Short code | Calculated from the dID |
| Rooms | The homeserver |
| Accepted contacts and connections | The person's own Matrix signatures, and encrypted contact records. On iOS these are in CloudKit. |
| Matrix device ID, device keys and encryption store | Made new on each installation. Never synced or backed up (§13.4). |
| Old messages | Not recovered in this version |

An application's own approval keys are separate. They are never used for messaging, and nothing here syncs or recovers them.

**One item, saved before signup.** The app makes the sign-in key, the three Matrix private keys and the contact records key before it signs up. It saves them with the account record as one synced item, the account item, and never changes it afterwards. A new phone therefore finds all of the keys or none. If they were saved separately, a phone lost at the wrong moment could leave a sign-in key without its Matrix keys, and that account could not be recovered.

**Verified (local stack, 2026-12-26: matrix-rust-sdk 0.19.1, Synapse 1.165.0, MAS 1.28.0).** Synapse accepts public keys calculated from private keys made before signup, and the SDK imports those private keys. A second installation that has only these keys gets the account back, still counts the contact as verified, and exchanges messages with it both ways. The same public keys can be uploaded again after an interrupted setup. Different ones are refused.

**The app cannot tell whether the account item has reached iCloud.** Saving it on the phone does not prove that another phone can get it. We found no Apple call that reports this, or whether iCloud Keychain is on (**Unverified**). So the app never says that the account is backed up. It says that the account is kept in iCloud Keychain, how to check that this is on, and that without it a lost phone means a lost account.

**Setting up an account**

1. The app looks for an account item for this homeserver. If it finds one, it follows the steps for a new device.
2. If it finds none, it MUST ask whether the person already has a messaging account, before it makes a key. If they do, it waits for the item and says what to check. It never makes a second account silently.
3. The app makes the account item and saves it. If saving fails, it does not sign up.
4. If the operator's admission service needs a registration, the app registers the dID there. Then it signs up, signs in to Matrix and saves the Matrix user ID. The core uploads the three Matrix public keys, and the device signs itself with the self-signing key.

**Recovering the account on a new device**

1. The app finds the account item and checks that the account was not replaced (see "A replaced account" below). It makes a new device ID and store (§13.4) and signs in. This needs neither the old device nor a new signup decision. If the old device is still signed in, it stays signed in. If did-login answers that the key is not enrolled, setup may be unfinished or someone may have removed the key (see "Finishing an interrupted setup").
2. The core compares the Matrix user ID it signed in to with the saved one. If they differ, it stops and imports nothing. If the saved one has not arrived yet, step 3 decides.
3. It compares the master public key from the homeserver with the one in the account item.
   - **The same.** The core imports the private keys before the first sync. The new device makes its own device keys, and the self-signing key signs them.
   - **None.** An earlier setup stopped before the upload. The core uploads the saved keys and finishes it.
   - **Another one.** The core stops, changes nothing and tells the person.
4. It checks the contacts, as described below.

A client MUST NOT make new Matrix cross-signing keys for an account that already exists. A slow sync, a missing item and a failed lookup are never a reason to make new keys or a new account.

| What the new device finds | What it means | What the app does |
|---|---|---|
| The account item | Everything it needs has arrived. | Recovers the account. |
| The account item, but no account at did-login | The first setup stopped early. | Finishes it with the same keys. |
| The account item of a replaced or closed account | The replacement may not have arrived yet. | Does not restore it. Waits and asks. |
| No account item | It has not arrived yet, the person has no account, or it is lost. | Asks, as in step 2 of setting up. |
| A sign-in key without its Matrix keys | A fault. An app that saves one item never causes this. | Stops and keeps what it found. See "If only the Matrix keys are lost" below. |
| Nothing, and the person says that no other copy exists | The sign-in key is gone for good. | Offers a new account. Nobody can recover the old one in this version. |

**Finishing an interrupted setup**

The first phone can be lost after the account item was saved and before the account is complete. The new phone cannot see how far the first one got, and does not need to. It starts by signing in, and goes back a step only when it gets a definite answer. Every step is safe to repeat with the same keys. The account ID is the dID of the sign-in key, so repeating signup cannot make a second account.

| The first phone stopped | What the new phone finds | What it does |
|---|---|---|
| After saving the account item, before registration | did-login answers `key_not_enrolled`. The admission service has no registration. | Registers the dID, signs up and goes on. |
| After registration, before signup | did-login answers `key_not_enrolled`. The registration is there. | Signs up and goes on. |
| After signup, before the Matrix sign-in | Sign-in works. | This first sign-in creates the Matrix user. Goes on. |
| After the Matrix sign-in, before saving the Matrix user ID | Sign-in works and reaches the same Matrix user. | Saves the Matrix user ID and goes on. |
| Before or during the upload of the Matrix keys | The homeserver has no master key for the account. | Uploads the saved keys. |
| After the upload, before the reply | The homeserver has the saved master key. | Uploads nothing. Signs its own device. |

- **Check before retrying.** `key_not_enrolled` from the saved issuer alone cannot distinguish interrupted signup from a removed key. If the account is known to be closed or replaced, or the key known to be removed, stop. Otherwise, only this response allows the app to reconcile the exact registration and any outstanding signup and, with confirmation, retry signup with the original key for the same dID. A timeout, HTTP 429 or 5xx, `operation_in_progress`, `account_locked`, a web page or an error from the homeserver proves nothing. The app says that it could not check, keeps the item and tries again.
- **If signup answers `account_id_reserved`,** the identifier cannot be registered again. Recheck sign-in with the saved key in case another phone finished setup. Continue only if the returned account ID is the saved dID. If still unenrolled, stop and offer the stolen-key procedure. Never substitute another account or key.
- **If the admission service refuses the registration,** the app says so and stops. It never tries again with another key.
- The person confirms once that the app should finish the setup. If both phones are working on it at the same time, they end up with the same account.

**If only the Matrix keys are lost.** Recovery does not depend on this case, because one item prevents it. Stock MAS has no reset that the core may use (§13.5). The production MAS build has to provide one that needs a fresh sign-in for each reset (§13.3, I1-19). Once the core supports it, the person can keep the account, with the same dID, short code and Matrix user ID. It gets a new Matrix master key, so every contact has to accept it again (§8.3). Until then, the app says that the account cannot be recovered and offers a replacement.

**Contacts after recovery**

Three things are involved, and none replaces another:

- **The person's Matrix signatures** on the homeserver show which master keys they accepted.
- **Contact records** show what the app knew about each contact, including connections (§8.1).
- **An agent's record of its owner** is on the agent's side. The recovered account has the same Matrix user ID and master key, so the agent keeps following it and nothing has to be set up again.

A contact record holds the person's own dID, the contact's full Matrix user ID, the contact's dID or "none", the Matrix master public key the person accepted, the state (`accepted` or `removed`) and the time. An application can add its own fields, such as the kind of connection. The app saves the record when the person accepts the contact and the homeserver has taken the signature, and again when they accept a changed key or remove the contact.

The app MUST encrypt each record before it leaves the device, with the contact records key from the account item. The platform's operator then cannot read the records, whatever the person's settings are, and nobody can change one unnoticed. A record can still go missing, which the table below covers. The name and everything else that is stored unencrypted MUST NOT show whom the record is about.

On iOS, each record is one record in the private database of the app's CloudKit container. iCloud Keychain is for the keys only. We found no stated limit for the number of items in it, and a contact list has to be able to grow. CloudKit's own encrypted fields are not enough, because Apple holds their keys unless the person has turned on [Advanced Data Protection](https://support.apple.com/en-us/102651). The exact format is in the [native app handoff](../../handoffs/native-app.md#2-sign-in-and-keys).

- **Saving.** The app also keeps its records on the device and uses those from day to day. It keeps trying until CloudKit confirms each one. If the person is not signed in to iCloud or has no space left there, chat goes on as normal and the app says that contacts are not being saved.
- **On a new device,** the app fetches all records before it sends for the first time. If iCloud cannot be reached, it goes on without them, and the last two rows of the table below apply until they arrive.
- **A record that the app cannot decrypt** counts as missing. The app keeps it and does not overwrite it.

The SDK does not notice a contact that changed while the person had no device. A new store takes the first key that the homeserver gives for a contact as the known one and reports no change (read in the source of matrix-rust-sdk 0.19.1). So before a new device sends to a contact, the client compares the contact's current dID and master public key with the record:

| Contact record | Current key signed by the person's user-signing key | Result |
|---|---|---|
| `accepted`, with the same dID and key | Yes | Accepted. Nothing to do. |
| `accepted`, with the same dID and key | No | Accepted. If the contact has a valid statement, the core signs the key again. |
| `accepted`, with another dID or key | Yes or no | Changed. Sending waits until the person accepts the account again (§8.3). If the dID changed, the app shows the old and the new code. |
| `removed` | Yes or no | Not a contact. |
| None, or not here yet | Yes | Accepted for chat, because only the person's own key can make that signature. The app does not assume any other connection, and says that it has no record of the contact's code. |
| None, or not here yet | No | Not accepted on this device. The app shows the code and asks before it sends. |

If a record arrives later, it decides. It can turn an accepted contact into a changed or removed one, and then sending stops. A statement that is missing from the profile changes nothing if the key is still the same.

A missing record never grants anything. Without one, no application may treat a contact as the person's agent or give it any other permission.

Two limits remain while a record is missing. We accept both for launch:

- **A removed contact can come back,** because the person's signature on its key is still there. The person can remove it again.
- **The app cannot tell whether the contact's dID changed.** The person's signature covers the Matrix master key, not the dID. If the master key is the same, the app accepts the contact for chat, and messages still go to the same Matrix account. The code it shows comes from the statement in the profile now. Any key can sign a statement that names someone else's account, so a hacked homeserver could show a wrong code here. The app therefore saves no contact record from what it sees until the person accepts the contact again. Otherwise a new record could override the real one when that arrives.

**Rules for synced items**

- These rules cover the account item, the Matrix user ID and the contact records.
- Deleting a synced item deletes it on every device. Signing out, reinstalling and clearing local data MUST leave synced items alone. An app deletes them only when the person asks to remove the account from all their devices.
- An account item is never changed or overwritten. It is saved under the account's dID and homeserver, so a second account never replaces the first. If there is more than one, "A replaced account" below says which one counts.
- Test and production apps use separate synced storage, homeservers and accounts. Neither reads the other's items, and nothing moves from one to the other.
- The sign-in key MUST be usable while the device is locked, after its first unlock, because background processes sign in again (did-root-auth §7.3).
- If the app has its own signed-in accounts, bind each item and local store privately to the correct app account, service, homeserver, issuer and environment. Enforce that scope before opening the store, including in extensions. A sign-out stops local access without deleting synced keys. This binding never goes in the public statement.

**A replaced account**

The account item of a replacement names the account that it replaces. Both items stay in synced storage, and either can arrive first.

- **If there are several items,** the app leaves out every account that another item replaces. If one is left, it uses that. If more are left, it shows the code of each and asks.
- **Before it restores an account on a new device,** the app asks the operator's admission service, if there is one, whether the registration was withdrawn. If it gets no answer, it goes on with did-login alone and asks again later. Ordinary sign-in on an existing device does not depend on the admission service. A pending check survives restart.
- **A withdrawn registration, or `account_deactivated` from did-login,** means that the account was replaced or closed. The app does not restore it, and stops using it if it already did. It says so and waits for the replacement to arrive. It offers another account only when the person says that no other device has one.
- **An interrupted replacement** continues with the replacement's account item, from the first step that is not done. Once the new registration is confirmed, use its `replaces` reference to reconcile withdrawal of the old registration on this or another device. Retry after failure, restart or a lost reply until withdrawal is confirmed. If that item has not arrived, the app waits and asks, as above. It never starts another replacement by itself.
- **If the old dID is not known,** because its item was lost everywhere, the replacement names no account. If the old item turns up later, the app finds two and asks. The person's answer makes the other one the replaced account.
- **A device that already uses an account** stops using it as soon as it sees a replacement that names it, a withdrawn registration or deactivation. It tells the person and never switches an active account silently.

A new device can temporarily restore an old account before it sees the replacement or closure. This can happen both during an outage and when a reachable service still shows an enabled registration because withdrawal is pending. Recheck on recovery and when synced items change. A successful lookup cannot rule out a replacement still in progress.

**A lost or stolen phone.** The person locks or erases it with the platform's own tool, such as Apple's Find My, and recovers the account on a new phone. Contacts and agents notice nothing, and nobody compares a code. A lost phone alone is no reason for new keys or a new account.

**Stolen keys.** This is a different case: someone else has a copy of the keys, for example because they got into the person's iCloud account. Changing a password or signing out a device does not take a copy back. Removing the stolen key from the account is not enough either, because the thief may have added a key of their own. So the person replaces the account, and the old one is closed for good:

1. They tell each of their agents to stop, in the agent's own app.
2. They secure their platform account, so that the thief does not get the new keys as well.
3. The app makes a replacement account. It has a new account item, dID, short code and Matrix user ID, and its own contact records. Nothing is copied into it. The app withdraws the old account's registration, if it has one, as soon as the new dID is registered.
4. They ask the operator to close the old account. The app shows how, and gives them its dID.
5. Contacts accept the new account like any other. An agent follows it only after its owner says so in the agent's own app (§8.3).

**Closing an account.** Decided 2026-12-26: for launch, only the operator can close one. The operator sets the account to `deactivated` at did-login (did-root-auth §7.9). That applies to the whole account:

- did-login refuses every key of the account, including any that a thief added.
- Enrollment codes stop working, and nobody can make new ones.
- An authorization code that was not used yet is refused.
- MAS gets a logout for the whole account, and its sessions end as in §13.1. If the logout is lost, the production limit on session length ends them (§13.3, I1-23). Tokens that did-login already issued run out within minutes.
- The account ID stays reserved, and nobody can sign up with its key again.
- It cannot be undone, not even by the operator. Doing it twice changes nothing, so a lost reply does no harm.

did-login does all of this today, so neither it nor the Sign-In with Key protocol has to change. We read this in its source at `fbbc841`. Its own tests and ours cover locking an account and part of deactivation. P1-29 has to cover the rest.

**Who can ask for it.** The operator closes an account only for the person who registered its dID, and checks that first. The stolen key alone cannot authorize operator closure. An enrolled key can remove the original enrollment, even the last one. That can permanently lock the person out despite a synced copy. We accept that risk for launch. Loss of access does not end the thief's other enrollments or sessions, so still request account-wide closure. Until the operator acts, the thief can read new messages in the old account and write as the person. So the person stops their agents first and warns their contacts.

A closed account still exists on the homeserver. Contacts can write to its rooms, and its statement still passes the check. Nobody tells them that it is closed, so the person has to.

**What this design relies on.** For launch we rely on the platform to protect synced keys and to give them back to the right person. Anyone who gets the synced keys has the account. The design also has these limits:

- The sign-in key is a software key, because it has to leave the phone to be synced. Whoever copies it can use it anywhere. An application's approval key that is made in secure hardware cannot be copied, and is never synced.
- Someone who holds the person's unlocked phone may be able to use the running app without copying any key. That ends when the phone is locked or erased.
- One device cannot be cut off for good. It can be signed out, but it can sign in again for as long as it has the key. Closing the account ends sign-in on every device.
- Taking a phone off the person's platform account does not take back a key that the phone already has.
- If the phone is lost before the account item reaches iCloud, the account is lost. This can happen minutes after signup, or at any time if iCloud Keychain is off.

**Accounts with several sign-in keys.** did-login still lets an account enroll more keys (did-root-auth §7.4), and an operator or another service can use one hardware key for each device. Every enrolled key has equal rights, including removing the others. A person's account does not use this in this version. did-login does not need a setting to forbid it: a thief could use it to add a key or remove the person's, but closing covers the whole account either way.

#### Future work

Nothing in this version depends on any of these.

**Several devices at the same time.** The design allows it, because every installation is its own Matrix device. Still to be specified and tested: using several devices side by side every day, two devices that are first set up at the same moment, finding an existing registration without asking the person, and a list of devices from which one can be signed out.

**Closing an account from the app.** The account's own key could sign the request, so that closing needs no operator. did-login and the Sign-In with Key protocol would need a new request for it, and a way to stop a thief from removing the person's key first. Anyone with a stolen key could then close the account too.

**A root identity.** A person could add a root key, for example on a hardware token, that can replace a lost or stolen sign-in key without losing the account. did-root-auth §18 and the Sign-In with Key specification describe it. The account's sign-in key has to approve the root while the person still has that key, so accounts created now can add one later. Someone who stole the sign-in key could approve a root of their own in the same way. Adding a root therefore needs a waiting period and a warning on the account's other devices. After a root replaces the sign-in key, the account keeps its account ID, but its dID for the statement and its short code can change, and contacts have to check the new one.

### 14.2 Continuity and production gates

Across a host or cloud move, preserve the public Matrix server name, did-login issuer, MAS upstream provider ID, registration and sector, account reservations, subject mappings, keys and databases (D4, §13.7). Restore and check the existing Matrix users and devices under H2-01. A change of identity namespace requires H2-03 before rollout. Production also requires I1-19 and I1-23, the corresponding real-provider checks in I2, and recovery and replacement of a person's account (§14.1, AC-8, AC-11 to AC-13, AC-15, AC-16, H1-02 to H1-02a, H1-05, H1-07 to H1-11).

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
