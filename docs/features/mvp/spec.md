# did-chat — MVP specification

Status: Development uses stock MAS upstream OIDC. Production targets the MAS fork until a released upstream build qualifies under §4.3 of the sign-in integration spec. I1-19 and I1-23 remain open production gates.
Repository: `signerset/did-chat`.
Date: 2026-11-21. These sections were written from 2026-11-04 in the sign-in repository, then also named did-chat, and moved here when messaging was separated from sign-in (did-root-auth D16). The Matrix sign-in integration and the local Matrix environment followed on 2026-11-22 (did-root-auth D17); the integration has its own spec in `docs/features/sign-in-integration/`. Updated 2026-11-24 for complete sign-in profiles, standard MAS refresh, stable DID-derived identity and mirror source obligations (D3, D4).

## 1. Purpose

did-chat is federated, end-to-end encrypted messaging for humans and AI agents. It works with Matrix. Every participant has its own Matrix account. In the tested staging profile, humans and agents sign in with a device key identified by a `did:jwk` DID. The [proposed human and agent profile](../human-agent-sign-in/spec.md) uses one broker as MAS's upstream, with personal OIDC sign-in and SIWK key sign-in behind it. Its feasibility gate precedes any change to the bundle default.

did-root-auth (`signerset/did-root-auth`) defines key-based sign-in for any service: the Sign-In with Key protocol (SIWK, `specs/sign-in-with-key.md` there), the did-login service that implements it, and the client sign-in library. The integration through which did-login signs devices in to Matrix accounts is in this repository, with its own spec (`docs/features/sign-in-integration/spec.md`, did-root-auth D17). After sign-in, everything is standard Matrix: access tokens, devices, rooms, end-to-end encryption, cross-signing, verification, push, and federation.

The project is product-independent. It must not depend on any one product's account system, and it may later be governed by OMA3 together with the federation it serves. The first consumer is the companion iOS app (`native app`), and application agents are the first agent consumers. Product-specific behavior, such as application setup synchronization, is built by those products on the generic mechanisms here (§8, §11).

This repository contains:

1. **The shared client core**, a Rust library on matrix-rust-sdk with Swift and Kotlin bindings (§4).
2. **The agent client**, a Linux binary that serves MCP tools over stdio and can also run as a persistent listener (§6).
3. **The wake gateway**, a service that turns standard Matrix push into wake-up signals for agent hosts, without seeing message content (§7).
4. **Deployment configuration** for the local Matrix environment, the homeserver bundle, and the app-side services (§10).
5. **The sign-in integration**, which connects did-root-auth's did-login to Synapse and MAS, through MAS's upstream login, and the did-login image (`docs/features/sign-in-integration/`).

**How the pieces fit (D2).** A deployment draws on three repositories:

- **did-root-auth** provides sign-in: SIWK, did-login, and the sign-in library. It knows nothing about Matrix.
- **The Matrix mirror** holds unmodified Synapse and MAS releases (§10.2). The sign-in specification documents the production fork and upstream release criteria for I1-19 and I1-23.
- **did-chat**, this repository, joins them. On the server side it is deployment and configuration: mirrored Synapse and the MAS build specified by D5, the did-login image built from did-root-auth's crates, and the settings that make MAS accept did-login (sign-in integration spec §8). On the client side it is code: the shared client core and its bindings, the agent client, and the wake gateway, an app-side service (§10.4).

The client side is needed because a standard Matrix client, such as Element, cannot sign in with a key: it would open did-login in a browser and find nothing to sign with. Apps and agents sign in through the shared client core instead.

**Scope of this specification.** This spec is normative for the shared client core (§4), its trust settings (§5), connections between participants (§8), retention (§9), and deployment (§10). The sign-in integration has its own spec and plan. The agent client, the wake gateway, message handling, and product control messages are not specified yet. Their research is kept, non-normative, in `docs/features/agent-client/research.md`, and the iOS app's share in `docs/handoffs/native-app.md` until the iOS repository is updated (§11).

## 2. How to read this spec

Labels (**Decided**, **Verified**, **Proposed**, **Unverified**, **Future work**) and the term **operator** have the meanings of did-root-auth §2.

"did-root-auth §n" means section n of the sign-in specification (`signerset/did-root-auth`, `docs/features/mvp/spec.md`), and "did-root-auth Dn" or "did-root-auth On" one of its decisions or open decisions. "§n" alone means this spec, and "Dn" or "On" alone one of this repository's own decisions or open decisions (§3).

Upstream versions are those checked in the sign-in integration spec §2: matrix-rust-sdk `matrix-sdk-0.19.1`, MAS `v1.28.0`, and Synapse `develop` as of 2026-11-04. The implementation pins exact versions (§10.2).

## 3. Decisions

did-chat numbers its own decisions and open decisions (D1). A number written without a repository name is did-chat's; one of did-root-auth's always names it, as in "did-root-auth D18" or "did-root-auth O16". Until 2026-11-24 the two repositories shared one sequence, because did-chat's specifications were split out of did-root-auth's.

### 3.1 did-chat's decisions

| # | Decision |
|---|---|
| D1 | (2026-11-24) did-chat keeps its own decision and open-decision numbers, separate from did-root-auth's. did-root-auth serves services other than Matrix and may be governed apart from this repository, so it neither records did-chat's decisions nor reserves numbers for them. Open decisions that moved here from did-root-auth (O2, O5 to O9) keep their numbers, O16 and O17 were first recorded here, and new ones continue from O18. References to the other repository's numbers always name it. did-root-auth records the same split as its D25. |
| D2 | Deploy unmodified Synapse and the generic did-login release image. Select the MAS image under D5. |
| D3 | Stock upstream OIDC is the only implemented mode. Ordinary MAS refresh preserves the Matrix session. Production requires a finite lost-logout bound and fresh proof for every reset. |
| D4 | (2026-11-24) did-root-auth’s permanent account ID is the original canonical signup DID (did-root-auth D26). Authorized replacement keys change credentials, not the account, OIDC subject or Matrix user. MAS imports the provider’s stored 64-character lowercase-hex subject verbatim as localpart; it never lowercases an arbitrary subject or automatically links a collision. Root delegation remains future work. |
| D5 | Approve only the sign-in the client core initiated. Stock MAS is available for development. Production targets the MAS fork until a released upstream MAS passes the same gates with both controls enabled. Admin personal sessions remain a documented last resort. |
| D6 | (2026-12-02, closes O2) All staging and production deployments use `org.oma3.chat.did_login` for discovery. Future did-chat event types use the `org.oma3.chat.` prefix. |
| D7 | (2026-12-03) Members may select a brokered MAS profile with one upstream for personal and SIWK sign-in. The direct did-login profile remains supported. Qualify routing, account isolation and session bounds separately. [Brokered profile](../human-agent-sign-in/spec.md) |

### 3.2 did-root-auth decisions that apply here

The decisions recorded in did-root-auth §3 apply here. Those that shape this repository:

- did-root-auth D1: stay as close to standard Matrix as possible.
- did-root-auth D2: every participant, including each agent, has its own Matrix account.
- did-root-auth D6: the dID is only a sign-in credential; Matrix cross-signing decides which devices to trust.
- did-root-auth D7: key storage and backup are client decisions.
- did-root-auth D10: no company name in repository or protocol names; "Matrix" only as "works with Matrix".
- did-root-auth D12: a connection invitation never admits a signup.
- did-root-auth D13: participants authenticate each other with standard Matrix verification; there is no custom pairing protocol.
- did-root-auth D14: client behavior is specified separately from the login extension, here.
- did-root-auth D16: messaging is separated from sign-in, in this repository.
- did-root-auth D17: did-root-auth contains no integration with any particular service; the Matrix sign-in integration is in this repository.

## 4. Shared client core

A Rust library built on matrix-rust-sdk. It owns:

- sign-in, through did-root-auth's client sign-in library (did-root-auth §9): the device signer interface, did-login requests, obtaining a Matrix session through the profile selected by trusted discovery (sign-in integration spec §4, §7), and keeping one session across processes (§4.3), after finding did-login through the homeserver (sign-in integration spec §7);
- Matrix sync, encryption, verification, and the SDK's persistent store.

Message handling for agents (inbox, acknowledgments, duplicate-safe sending) is not specified here; its research is in `docs/features/agent-client/research.md` §4–§5.

Swift uses UniFFI bindings; Kotlin bindings come from the same UniFFI definitions. The agent binary links the core directly. Swift and Kotlin must not implement a parallel Matrix client or crypto state machine (iOS spec MSG-ARCH-001).

**Proposed:** the core builds on the `matrix-sdk` crate with its own, narrower UniFFI surface, not on Element's `matrix-sdk-ffi`. That surface is shaped by the iOS specification's operation groups (iOS spec §9.11).

### 4.1 Signers

The core passes the platform's signer to the sign-in library (did-root-auth §9.1) and never holds an iOS device private key. On iOS the signer is backed by the Secure Enclave. The agent binary's signer is in-process and keeps an Ed25519 or P-256 key in its workspace.

### 4.2 Persistent store

The SDK's SQLite store and the sign-in library's state, such as the current token, live together per account and device. Several processes may use one store: the iOS app and its Notification Service Extension, or an agent's `wait` process and the commands a woken turn runs.

**Verified (matrix-rust-sdk 0.19.1):** the SDK's cross-process lock (`enable_cross_process_store_lock`) protects the crypto store. Only one process writes it at a time, and other processes reload crypto state their in-memory caches hold. It does not coordinate access tokens; how processes keep one session is in §4.3.

**Proposed:** every process enables the crypto-store lock.

**Unverified:** the lock behaves correctly between the agent's processes.

### 4.3 Token renewal

With MAS’s upstream login (sign-in integration spec §4.1), processes that share one device share one MAS session and use standard OAuth refresh. Only one process refreshes at a time; it stores the returned access/refresh pair atomically, including any rotated refresh token, and other processes reload it. Late responses cannot overwrite newer credentials. Recovery after a lost refresh response follows the pinned MAS/SDK behavior proven in P1-04; if the session cannot be recovered, obtain a fresh session through DID sign-in. A new session or reauthentication also uses DID sign-in. Production also requires the server-enforced bound in the sign-in integration spec.

**Decided (2026-11-24, operator clarification).** The stock client coordinates MAS refresh across processes in the core. It uses a controlled rebuild of the SDK client when it loads a new credential generation. Stop sync and release the old client’s store, restore the same session and device against the existing store, reattach listeners, and resume sync from the saved position. P1-04 verifies continuity, including encryption keys and pending work, with two processes.

## 5. Trust settings

**Verified (matrix-rust-sdk 0.19.1):** the SDK can share room keys only with cross-signed devices (`CollectStrategy::IdentityBasedStrategy`) and decrypt only from cross-signed devices (`TrustRequirement::CrossSigned`, or `CrossSignedOrLegacy`).

**Verified (matrix-rust-sdk 0.19.1):** `IdentityBasedStrategy` distributes room keys only to devices signed by their own account's identity, and refuses to send from a device that is not signed by its own identity. It says nothing about whether we have verified that account. If a user we did verify replaces their identity, sharing fails with `VerifiedUserChangedIdentity` until the client resolves it.

**Proposed:** the shared core enables both by default. This makes Matrix cross-signing, not did-login enrollment, the gate for encrypted content. A client built on the core may change them; that is its decision.

**Proposed: three separate checks.** Each answers a different question, and none implies another:

| Check | Question | Established by |
|---|---|---|
| Device | Is the sending device signed by its own account's identity? | The SDK settings above |
| Account verification | Have we signed this account's master key with our user-signing key, and has the key not changed since? | Standard Matrix verification through the SDK (§8.3) |
| Connection | Have both participants accepted a connection for this purpose, such as owner and agent? | The application's own record (§8.1), kept outside Matrix. It is not a cryptographic check and never replaces account verification. |

Displaying an encrypted chat message needs only the device check. An application acting on control messages requires all three (§8). did-login enrollment is none of these: it decides who can sign in, not whom to trust.

Rooms created by clients built on the core are encrypted by default.

The iOS app and the agent binary do not enable server-side key backup or secret storage in the MVP, following the iOS specification. That is a client decision recorded for these clients (did-root-auth D7), not a protocol rule.

## 6. Agent client

Not specified yet. The agent client is one statically linked Linux binary (`crates/agent`) that links the shared core (§4). Its modes, tools, message delivery, and duplicate-safe replies are researched in `docs/features/agent-client/research.md` §1–§5, the input to its own spec and plan (§11).

What is already required of it: it signs did-login requests through the core's signer (§4.1), keeps its device key in a directory the host preserves across restarts, and renews tokens under §4.3 for the selected profile.

## 7. Agent wake-up

Not specified yet. The wake gateway (`crates/wake-gateway`) and the wake-up mechanism for each agent host, including the Muse probes of 2026-11-05 and 2026-11-08, are researched in `docs/features/agent-client/research.md` §7–§8.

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

- Client code handles the verification events. An agent's model does not have to take a turn for each event. Confirming a verification is still a trust decision, not an event to handle automatically (`docs/features/agent-client/research.md` §9).
- Accepting a connection (§8.1) is the application's record that both sides agreed to connect. It is not a cryptographic check and never replaces verification (§5).
- If the other account's master key changes, the application treats the connection as unverified until the participants verify again, as standard Matrix clients do.
- **Unverified:** that SAS or QR verification completes in each agent runtime. Neither is relied on in a runtime until tested there; the questions to test are in `docs/features/agent-client/research.md` §9.

Applications that exchange typed control messages over a connection act on them only when all three checks of §5 pass. Design notes for control messages are in `docs/features/agent-client/research.md` §10; product message types belong to the products (§11).

### 8.4 Names

Display names and avatars are presentation only, never identity or authorization. Identity is the Matrix user ID plus cross-signing verification. The iOS specification's shared-profile direction (iOS spec §7.1) applies.

## 9. Privacy and retention

- Message plaintext and decryption keys stay in clients. Servers hold ciphertext, metadata, and queued to-device messages.
- **Proposed:** a configurable server retention window for message events, using Synapse's message retention policies. Seven days is a proposal, not a settled duration.

**Verified (Synapse docs):**

- Retention is enforced by purge jobs that run periodically, so an event may outlive its window until the next job.
- Synapse never deletes the last event in a room; it only hides it from clients.
- A remote server that receives an event stores it until its own purge job runs.
- Purging deletes database rows but does not return disk space without database maintenance.

**Unverified, to measure before any user-facing promise:** state events, to-device queues, media, push and notification tables, logs, database replicas, and backups. did-chat will document what actually remains after a purge and never promise zero server records.

## 10. Repository and deployment

### 10.1 Layout

**Proposed:** one Rust workspace plus client packaging.

```
crates/
  core/           shared client core on matrix-sdk and did-root-auth's sign-in library (§4)
  ffi/            UniFFI bindings
  agent/          rmcp agent binary (§6)
  wake-gateway/   Matrix push gateway to agent hosts (§7)
hosts/            per-host wake-up adapters and setup text, e.g. the Muse hook script (§7)
packages/npm/     npm distribution of the agent binary
kotlin/           Gradle publishing of Kotlin bindings
Package.swift     Swift package with the compiled XCFramework as a release binary target
deploy/           local Matrix environment (§10.3), the did-login image, and the homeserver bundle and app-side services (§10.4)
docs/features/    specifications, plans, and research notes
docs/handoffs/    temporary handoffs to other repositories (§11)
```

The Swift package lives at the repository root because Swift Package Manager requires it there; it references the framework attached to each GitHub release. Swift Package Manager clones the whole repository when resolving, which is slower but acceptable.

**Proposed:** the core depends on did-root-auth's sign-in library, and the deployment uses did-root-auth’s generic release image, at exact versions, or at pinned git revisions until they are published.

### 10.2 Upstream components

| Component | Licence | How used |
|---|---|---|
| did-root-auth (provider and sign-in library) | Open decision did-root-auth O4 | Stock provider release build and native client dependency |
| Synapse, MAS | AGPL-3.0 (or Element commercial) | Pinned Synapse mirror and MAS production image under D5 |
| PostgreSQL | PostgreSQL licence | Shared by Synapse, MAS, and did-login with separate databases |
| matrix-rust-sdk | Apache-2.0 | Pinned crate dependency |
| Sygnal | Apache-2.0 | Pinned, for Apple push to the iOS app |
| rmcp, UniFFI | Apache-2.0 / MPL-2.0 | Pinned crate dependencies |

Development uses unmodified MAS. The deployment configures the upstream services. The shared client uses their published HTTP interfaces and the pinned consent-page behavior. Conveying their binary images, even unmodified, requires the applicable AGPL notices and access to Corresponding Source under §6. If this project modifies Synapse or MAS for network use, §13 additionally requires offering the modified version’s Corresponding Source to its remote users.

**Proposed: how upstream is pinned.** Moved from did-root-auth §14.2 (did-root-auth D17).
- **Container images** (Synapse, MAS, PostgreSQL, Sygnal, and the did-login image): pinned in `deploy/` by version and digest, so a moved tag cannot change what runs.
- **Rust crates:** exact versions with `Cargo.lock` committed. **npm packages:** exact versions with `package-lock.json` committed.
- **Configuration** (`homeserver.yaml`, MAS config) lives in `deploy/` and uses only settings upstream supports. It is not a modification.
- **Upgrades:** each one is a pull request that bumps one pin and passes CI. MAS upgrades rerun the consent, callback, refresh, logout and reset probes.

**Upstream images.** D5 selects the patched MAS production image until an upstream release qualifies. Pinning alone does not protect against upstream risk. Images can be deleted from a registry, repositories can move or disappear, and licences can change for later versions, as Synapse's did from Apache-2.0 to AGPL-3.0 in 2023. The project therefore keeps mirrors:

- **Images:** each pinned image is copied into the project's own container registry, and deployments pull from there.
- **Source:** the Synapse and MAS source is mirrored at each pinned version, with no changes, in the project's Matrix mirror (D2). Upstream keeps Synapse and MAS in separate repositories, so the mirror may be two repositories.
- **Libraries:** crates.io does not delete published versions, so the lock file is enough for them.

| | Mirror | Fork |
|---|---|---|
| Contents | Unmodified copies of the pinned images and source | Upstream plus our own changes |
| Protects against | Removed images or repositories; a licence change in later versions, since the last acceptable version is kept | The same, plus an upstream that refuses a change we need or stops maintaining the project |
| Ongoing cost | Copy each newly pinned version | Merge every upstream release, security fixes included, and resolve conflicts with our changes |
| Upgrades | Upstream releases as published | Delayed until our changes are carried forward |
| AGPL | Conveyed binary images require notices and access to matching Corresponding Source (§6), even unmodified | The same distribution duties; modified network versions also offer Corresponding Source to remote users (§13) |
| Licence of what we hold | Released versions keep their licence permanently | The same; our changes take the upstream licence |

For each shipped Synapse/MAS image digest, keep a release manifest identifying its exact source revision, matching Corresponding Source and build materials required by the licence, retained notices, and the source location made available to image recipients. Verify this in packaging before distribution (plan P3-10). Merely preserving a source repository without making the required source access available to recipients is insufficient. See the [MAS AGPL licence](https://github.com/element-hq/matrix-authentication-service/blob/v1.28.0/LICENSE), §§6 and 13.

Keep Synapse and the MAS upstream base unmodified in the mirror. Build the production MAS image from the signerset patch branch under sign-in integration §4.3. Offer remote users of modified MAS access to its matching Corresponding Source under AGPL §13.

### 10.3 Local environment

`deploy/local` starts Synapse, MAS, PostgreSQL and the generic did-login release on an isolated network. Synapse uses the `C` database locale. A second instance supports federation and audience checks. MAS is the only relying party registered with did-login. The provider holds its own operator and signing credentials. See the sign-in integration spec §8.

### 10.4 Production hosting

**Proposed.** Production runs in two groups:

| Group | Components | Who runs it |
|---|---|---|
| Homeserver bundle | Synapse, MAS, did-login, PostgreSQL, and a reverse proxy for TLS | Each participating homeserver operator |
| App-side services | Sygnal and the wake gateway | The publisher of an app or agent integration. Sygnal holds that app's Apple push credentials, and clients register pushers pointing at these services, so every homeserver sends that app's pushes to them. Homeserver operators do not run them unless they publish their own app. |

The provider holds its own signing keys, subject secret, operator credential and upstream client registration. It holds no MAS or Synapse admin credential.

**Homeserver bundle: containers on any Linux VM.** The bundle is the same set of containers as `deploy/local` (§10.3), with production settings, run with Docker Compose. Any cloud or provider works (GCP, Azure, Hetzner, DigitalOcean, or on premises). An operator needs a domain, a VM, and one command, and one definition then covers development, CI, and production, with the pins and mirrors in §10.2 applying everywhere. Federation is delegated to port 443 through `/.well-known/matrix/server`, so no extra port is opened.

The [operator walkthrough](../../../deploy/README.md) covers per-member provisioning from a domain and certificate, private provider initialization, issuer-admitted staging accounts, certificate renewal and release upgrades that reuse the member’s private settings and persistent data. The member’s private settings include durable render policy for trusted proxies, ingress limits, federation members, message retention, purge interval and the backend subnet. Re-rendering reuses this policy. On the first upgrade from an older bundle, the renderer recovers the installed policy and verifies it before replacing service settings. The five homeserver services use Docker’s `unless-stopped` policy to recover when the daemon starts after a reboot. Before building the standalone client, operators can check public TLS, discovery, published signing keys and admin-route isolation without consuming invitations. Staging uses stock MAS and keeps issuer admission enabled. Every member uses `org.oma3.chat.did_login` for discovery. Operator acceptance uses a standalone client against the public names and public CA roots to check two signups, encrypted delivery and effective backchannel logout. The client can run on an external workstation with the release-matched code and two short-lived invitations streamed from the homeserver. Each member operates its own ingress. OMA3 hosts no infrastructure. The first milestone is one homeserver with an empty federation allowlist. Apps must be able to sign in and exchange messages there. The bundle's TLS proxy enforces independent per-address rates and immediate burst allowances for did-login (10 requests/s plus 30 burst), MAS (20/s plus 60), and Matrix (50/s plus 100). MAS’s server-side OIDC requests to did-login and did-login’s signed logout deliveries to MAS must remain available when client budgets are exhausted. nginx identifies these calls by transport peer, destination, method and route. Public callers of the same routes remain limited. It returns 429 on excess. Operators can tune or disable each budget. These starting values require workload qualification.

nginx derives the address from the connecting peer by default. Only explicitly configured proxy addresses may supply a forwarded chain. nginx replaces incoming address headers with the resolved client address, which MAS and Synapse use on private listeners. An operator behind a load balancer must configure and verify its trusted hops. A cloud edge is optional. See the [bundle settings](../../../deploy/README.md#single-server-ingress).

Before admitting another member, give federation and server-key traffic a budget independent of app traffic and qualify it with two homeservers. One peer address can represent many users.

- **PostgreSQL:** a container, or a managed service for backups (Cloud SQL or Azure Database for PostgreSQL). Synapse needs its database created with the `C` locale.
- **Media:** a persistent local volume, included in backups.
- **Size:** set from measured workloads in the plan. An allowlisted federation (below) with few users is expected to fit a small VM.
- **Alternative:** Element's ESS Community Helm chart deploys Synapse, MAS, and PostgreSQL on single-node k3s, for 1 to 100 users. Element then keeps Synapse and MAS versions and configuration in step, but operators need Kubernetes and did-login must be added beside the chart. Worth a short trial before production; Compose stays the default.

**Not used for the homeserver:**
- **Vercel:** serverless functions cannot run Synapse, which is a long-running process holding sync requests open.
- **Supabase:** Synapse needs a `C`-locale database and has trouble with transaction-mode connection pooling. Neither has been confirmed on Supabase.
- **Render or Railway:** they can run the containers, but the production deployment would then differ from what other operators run, leaving two deployment paths to maintain. Render's persistent disks also prevent zero-downtime deploys.

**App-side services: any container host.** Sygnal and the wake gateway are stateless HTTP services, so a platform host such as Render suits them.

**Federation.** **Decided** (moved from did-root-auth on 2026-11-21, did-root-auth D16): federation is limited to consortium members with Synapse's `federation_domain_whitelist`. Arbitrary public federation is not a launch promise. Each member's did-login binds signatures to itself (did-root-auth §5), so federation needs nothing more from sign-in.

**Server name.** A homeserver's server name is fixed once accounts exist, and every user ID (`@alice:server`) contains it. Delegation lets the machine move between clouds by changing DNS and restoring the database, but a domain cannot be changed. The first production homeserver's server name is open decision O8.

## 11. Dependencies and handoffs

| Where | Change | Needed for |
|---|---|---|
| `did-root-auth` | Provide the generic provider release image and native sign-in library. | Upstream sign-in and enrollment |
| Matrix mirror | Mirror the pinned upstream releases and supply the qualified MAS build under §10.2 and D5. | The homeserver bundle |
| This repository | Build the sign-in integration and the local Matrix environment (`docs/features/sign-in-integration/`). | Sign-in, and everything after it |
| `native app` | Apply `docs/handoffs/native-app.md` to the iOS specification, then delete that file. It covers the superseded key binding (did-root-auth D6), separate accounts (did-root-auth D2, D3), connections and standard verification (did-root-auth D12, D13, §8), adding a device (did-root-auth §7.4), token renewal in the app and its extension (§4.3), background signing (did-root-auth §7.3), and signing up with an admission token (did-root-auth D15, §7.2). | Client alignment |
| `native app` | Consume the shared core's Swift package and implement the Secure Enclave signer (§4.1, did-root-auth §9.1). | iOS messaging |
| This repository | Write the agent client's spec and plan in `docs/features/agent-client/`, from its research notes. | Agent client |
| the consuming application | Define application setup-synchronization message types on the control-message convention (`docs/features/agent-client/research.md` §10), using the existing maintainer-plugin schema. | Setup after connecting |
| Muse, Dots, Grok environments | Prove each wake-up mechanism (`docs/features/agent-client/research.md` §7). | Agent wake-up |

## 12. Open decisions

These are did-chat's own open decisions (D1). O6, O8, and O9 kept the numbers they had in did-root-auth §17, where they were first recorded. O5 and O7, which also moved from there, are in the sign-in integration spec (§10 there), with O16 and O17. New open decisions continue from O18.

| # | Decision | Recommendation |
|---|---|---|
| O6 | Seven-day retention. | Keep as a configurable default until purge behavior is measured. |
| O8 | The server name of the first production homeserver (§10.4). It is permanent and part of every user ID. | A domain not tied to Wivity, if the instance may move to OMA3. |
| O9 | Which standard verification method the iOS app and agents use between an owner and an agent (did-root-auth D13). | QR code shown by the agent and scanned by the owner first; test both in each runtime (`docs/features/agent-client/research.md` §9). |
| O18 | How does logout or disablement propagate from the authenticator through the broker to MAS, and what happens if delivery is lost? | Open. Use manual MAS lock for emergency response in staging. Define propagation and session correlation on both links, test delivered and lost logout with retained cookies/tokens in active use, and measure the residual bound. H3 and I1-19/I1-23 remain production gates. |

## References

- Sign-In with Key (SIWK), the sign-in protocol: `did-root-auth/specs/sign-in-with-key.md`.
- Sign-in specification: `did-root-auth/docs/features/mvp/spec.md`, which records how did-login implements SIWK.
- Sign-in integration: [../sign-in-integration/spec.md](../sign-in-integration/spec.md).
- matrix-rust-sdk: `matrix-org/matrix-rust-sdk` (`matrix-sdk-0.19.1`).
- Synapse source and documentation: `element-hq/synapse`: `push/httppusher.py`, `docs/message_retention_policies.md`.
- Sygnal: `matrix-org/sygnal`.
- MSC4153 (exclude insecure devices).
- Matrix specification: key verification (SAS and QR code methods) and cross-signing.
- Matrix.org Foundation trademark policy.
