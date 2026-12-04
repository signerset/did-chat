# did-chat — Sign-in integration specification

Status: Development uses stock MAS upstream OIDC. Production targets the MAS fork until a released upstream build qualifies under §4.3 of the sign-in integration spec. I1-19 and I1-23 remain open production gates.
Date: 2026-11-22. Moved from did-root-auth's specification when did-root-auth was made independent of any one service (did-root-auth D17). The text was written there from 2026-11-04. Revised the same day for did-root-auth D18: Matrix signs in through MAS's upstream login, with the integration as the fallback. Revised on 2026-11-24 for Sign-In with Key (did-root-auth D20–D24): the core's own callback at MAS, what bounds Matrix access after a key is removed, keeping every account's `sub` and so every Matrix user stable, and O5 aimed at identity assertion grants. The same-day follow-up defines complete deployment profiles, standard MAS refresh with server-enforced revocation bounds, permanent signup-DID account IDs and private hexadecimal subjects (did-root-auth D26), and response-mode-aware callbacks (did-root-auth D27).

## 1. Purpose

did-root-auth's did-login signs devices in to services with a dID (did-root-auth §1), under Sign-In with Key (SIWK, `did-root-auth/specs/sign-in-with-key.md`), the protocol did-root-auth specifies. In SIWK's terms, MAS is the service, did-login the provider, and the shared client core the agent. This specification connects a homeserver running Synapse and MAS to it.

**Tested single-provider profile (did-root-auth D18, D21).** The [proposed brokered profile](../human-agent-sign-in/spec.md) has its own feasibility gate. In the baseline described below, stock MAS accepts did-login as its only upstream and issues standard Matrix OAuth tokens (§4.1). The local implementation uses this profile. I1-19 and I1-23 block production. Section 4.3 defines the production path. Section 4.2 records the administrative last resort.

The bundle uses the generic did-login release image built from did-root-auth. The provider mounts its own private state, database and operator credentials, admission public keys and the CA needed for back-channel logout.

**Scope of this specification.** It is normative for how a device obtains a Matrix session through did-login (§4), what a device does in Matrix around sign-in (§5), approving a cross-signing reset (§6), discovery (§7), the Synapse, MAS, and did-login configuration it needs (§8), and its acceptance criteria (§9). The protocol is specified in SIWK, and did-login itself, its endpoints, signatures, admission, tokens, and durable operations in did-root-auth.

## 2. How to read this spec

Labels and references follow MVP spec §2. "MVP §n" means this repository's `docs/features/mvp/spec.md`.

Upstream versions checked: MAS `v1.28.0` (latest release, 2026-10-27), Synapse `develop` as of 2026-11-04 (latest release candidate `v1.165.0rc1`), and matrix-rust-sdk `matrix-sdk-0.19.1`. The implementation pins exact versions (MVP §10.2).

MAS's configuration reference for upstream providers (`upstream_oauth2`) and its single sign-on guide were read on 2026-11-22 as published, without confirming that they match `v1.28.0`. What they document is marked **Unverified** below until I1 demonstrates it at the pinned version.

## 3. Decisions

did-chat's own decisions are in MVP §3.1. The did-root-auth decisions, recorded in did-root-auth §3, that shape this integration:

- did-root-auth D1: a device key replaces the password; nothing else in Matrix changes.
- did-root-auth D2: every participant, including each agent, has its own Matrix account.
- did-root-auth D3: accounts are MAS users. An operator may connect an external login, such as SignerSet, to MAS for recovery, as ordinary MAS configuration.
- did-root-auth D6: the dID is only a sign-in credential; Matrix cross-signing decides which devices to trust.
- did-root-auth D11: each did-login operation that signs a device in yields standard Matrix credentials; messaging uses Matrix keys and verification, never dID signatures.
- did-root-auth D17: did-root-auth contains no integration; this one lives here.
- did-root-auth D18: did-login is an OpenID Provider. MAS accepts it as an upstream login and links each MAS user to a did-root-auth account; the historical admin integration is documented in §4.2.
- did-root-auth D21: unattended sign-in is each service's choice, so MAS must be configured for it (§8). Removing a key stops did-login's tokens at once, but MAS's own sessions end only when MAS acts on the logout or its own limits expire (§4.1). An ID token's `aud` is always MAS's `client_id`. A client's own callback is read, never requested.
- did-root-auth D22, D24, D26: each account permanently uses its original signup DID as `account_id`; authorized replacement keys do not change it. Private, stored subjects stay stable across key changes and client re-registration in the same sector. A new `sub` is a new user, so MAS keeps its host (§8). Root delegation remains future work and requires a prior grant from an authorized account key.

## 4. How a device obtains a Matrix session

**Verified (MAS v1.28.0):** MAS's token endpoint handles only `authorization_code`, `refresh_token`, `client_credentials`, and the device-code grant. `jwt-bearer` exists as a type name but is not handled. MAS has no plug-in mechanism for new grants; its Open Policy Agent policies can only allow or deny.

**Deployment profile.** Only stock MAS upstream OIDC is implemented. Production keeps the same upstream OIDC architecture with the two MAS controls in §4.3.

### 4.1 Preferred: MAS upstream login through did-login

**Proposed (did-root-auth D18).** MAS accepts did-login as its only upstream OpenID Connect provider, through did-login's authorization-code flow (did-root-auth §7.12, flow 2). MAS does not handle the JWT-bearer grant (above), so did-login's device token request (flow 1) is not used with Matrix. O5 considers a standard grant for later.

The approved upstream token authentication method is HTTP Basic over TLS. Stock MAS 1.28 addresses client assertions to the token endpoint and omits the client ID form parameter. The pinned provider validates issuer-audience assertions. The static native app uses PKCE and has no client secret.

The operator registers MAS with did-login as a service for the authorization-code flow, and configures MAS with did-login as its upstream provider and no password login (§8). The shared client core (MVP §4) then signs in without a browser:

1. The device already has a did-login account (did-root-auth §7.2), and knows its `account_id`.
2. The core starts a standard Matrix OAuth 2.0 login with MAS: authorization code with PKCE, with the scopes `urn:matrix:client:api:*` and `urn:matrix:client:device:<device ID>`, using its own registered native client at MAS. Its static registration uses the HTTPS callback in §7 with fragment response mode (SIWK §3.6.1.1). The core establishes the response mode with the request; Matrix requires fragment mode for an HTTPS redirect URI. Native callback query mode and HTTPS fragment mode are tested separately. It follows MAS's redirects itself, with its own HTTP client, only to `https` URLs, keeping the cookies MAS sets for the duration of this sign-in (SIWK §3.6.1).
3. MAS redirects to did-login. The core completes did-login's authorization request by signing it, through the sign-in library (did-root-auth §7.12, §9), after checking that the response names did-login as `issuer` and MAS as `client_id` (§7), and follows `redirect_to` back to MAS.
4. MAS redeems did-login's code, finds the MAS user linked to the account's `sub` or creates one, presents its downstream consent form, then redirects to the core's callback with MAS's own code. The client core approves only its own pending login, binding MAS's grant identifier, native client, callback, scopes, state, PKCE and per-attempt cookies as specified in I1-12. Any unexpected page or transaction ends the attempt. The core recognizes the callback under SIWK §3.6.1.1: query mode preserves its registered query parameters; fragment mode matches everything before the fragment exactly. It rejects unexpected modes, duplicate or ambiguous parameters, and wrong `state`, reads MAS’s code from the expected query or fragment without requesting the callback, exchanges the code at MAS for Matrix tokens, and hands the session to matrix-rust-sdk.

The core derives its stable device ID from the enrolled signing DID and reuses its local encryption store (§5). did-login issues no refresh token. MAS issues its own access and refresh tokens, and the core uses standard Matrix OAuth refresh for ordinary renewal (O16). A new session or reauthentication uses the DID sign-in flow. This separates provider authentication from the service’s standard session lifecycle.

When a device is removed or an account locked at did-login (did-root-auth §7.5, §7.9), did-login stops issuing tokens for it at once and sends MAS a back-channel logout, and MAS must end the matching sessions. I1 tests the behavior, including refresh tokens and Synapse’s introspection cache. Existing MAS credentials keep working until the server invalidates them or their enforceable lifetime ends.

**Required (did-chat D3; did-root-auth D21 explains the service boundary).** A lost logout is bounded only by server-enforced session expiry or reauthentication that requires fresh DID proof. A client discarding refresh tokens or cookies creates no security bound: a compromised client can retain and use them. I1 must measure a finite bound while logout delivery to MAS is blocked and the client actively uses retained refresh tokens and MAS cookies, including attempts to create fresh sessions. An inactivity timeout alone is insufficient. Record the effective maximum and its settings (§8); if no finite bound is supported, block production under D5.

A pending account in `approval` mode (did-root-auth §7.2) gets no did-login token, so it never reaches MAS. On this path approval mode needs nothing from MAS (O7).

Compared with the fallback (§4.2), did-login holds no MAS admin credential and no Synapse admin credential; it changes nothing in MAS itself, so no durable two-system operations arise; and Matrix usernames are MAS's (§8, O17).

**Qualification on the pinned servers.** The [I1 record](i1-stock-mas.md) and the I2 completion record track the following checks.

- With did-login as its only upstream provider and password login disabled, MAS starts the upstream flow at once, and creates a new user without a confirmation page (documented: one provider with passwords disabled redirects automatically, and `claims_imports.skip_confirmation`). The pinned MAS shows a consent screen for its downstream client. I1 tests the page contract on every MAS upgrade.
- A second sign-in with the same `sub`, including from another device of the account, reaches the same MAS user (documented: MAS links an upstream identity by `sub` by default).
- A client can ask for a device ID it used before and keep that device and its keys.
- MAS acts on did-login's back-channel logout for one `sid`, ending only that device's sessions (documented: `on_backchannel_logout`); whether it also deletes the Matrix device.
- MAS accepts did-login's ID tokens with the signing algorithm registered for it (documented: `id_token_signed_response_alg`, default `RS256`).
- matrix-rust-sdk can finish an OAuth login whose redirects the core followed itself.
- Which callback forms and response modes MAS accepts when the Matrix client registers (native loopback/private-use query and HTTPS fragment), so the core can read the callback without requesting it.
- Whether MAS's upstream flow needs its cookies returned between the redirect to did-login and MAS's upstream callback.
- Which server-enforced limits bound access despite retained refresh tokens, MAS cookies and continuing activity, including sessions created from those cookies; token expiry and inactivity limits alone do not establish this bound.

### 4.2 Documented fallback, not implemented: admin-API personal sessions

This last-resort design has no implementation or configuration switch. It would give did-login both MAS and Synapse administrator credentials. A compromise of did-login could compromise every account on the homeserver.

**Verified (MAS v1.28.0):** the MAS admin API can create users (`users/add`), lock and unlock them, and manage personal sessions. A personal session belongs to an actor user, carries a scope that may include a Matrix device (`urn:matrix:client:device:<id>`), and on creation MAS provisions that device on the homeserver. A session's token can be regenerated with a new expiry, which revokes the previous token, and the session can be revoked.

**Proposed (fallback):** the integration is a MAS admin client (client-credentials grant with `urn:mas:admin`) and uses personal sessions. It implements did-root-auth's integration interface (did-root-auth §7.1) as follows:

| Interface operation | Matrix integration |
|---|---|
| Check a username, create an account, find an account by username | MAS admin user lookup and `users/add` |
| Create a session for a new device | A personal session scoped to `urn:matrix:client:api:*` plus that dID's device; MAS provisions the device on the homeserver |
| Find a device's session | List the user's personal sessions by device scope |
| Regenerate a session's token | Regenerate the personal session's token with the configured expiry, which revokes the previous token |
| Revoke a session and remove its device | Revoke the personal session, and delete the Matrix device if Synapse does not |
| Lock, unlock, deactivate, report state | MAS lock, unlock, and deactivate |
| Discovery | `/.well-known/matrix/client` (§7) |
| Integration operation | Approving a cross-signing reset (§6) |

This needs no fork of MAS or Synapse.

The historical prototype accepted proposed localparts of 1–200 lowercase ASCII letters, digits and `.=-_/+`, with no leading underscore.

Costs of this approach, accepted only for the fallback:

- The integration holds a MAS admin credential that can mint tokens for any user, which makes did-login the most sensitive component in the deployment. It must be small, isolated, and audited (did-root-auth §14.4, MVP §10.3).
- Sessions appear in MAS as personal sessions, not OAuth sessions, and have no refresh tokens. A fresh signature replaces refresh.
- Personal sessions are designed for administrator-issued tokens. Their behavior under this use must be tested (§9).

**Unverified, to test first:**

- Synapse accepts a personal access token for ordinary client-server calls through MAS introspection.
- Revoking a personal session removes the device from Synapse, or the integration must also delete it.
- Regenerating a token leaves the device and its keys in place.
- Personal-session tokens reach Synapse with their device ID, so Synapse deduplicates sends per device and not per token (`docs/features/agent-client/research.md` §5).
- The admin API can find a user by username and list a user's personal sessions with their scopes, so did-login can recover from a lost response (did-root-auth §7.11).
- A locked MAS user's existing tokens are rejected, which `approval` mode needs (did-root-auth §7.2; O7).

### 4.3 Production MAS fork and upstream path

**Decision (2026-11-30).** The planned production build carries both controls in the signerset GitHub fork of MAS. Development uses the pinned stock release while the fork awaits implementation and qualification. If a qualifying upstream release is available before launch, ship that release directly.

Propose two independent, opt-in MAS settings upstream. Open an issue with Element describing both security requirements before developing a patch and submitting a pull request.

- **Fresh authentication for cross-signing reset (I1-19).** Require a new authentication with the upstream provider for each reset approval and bind it to that one approval. An operator can protect this sensitive action at the cost of an extra sign-in when a user resets their encryption identity.
- **Maximum time since upstream authentication (I1-23).** Let the operator set an absolute deadline measured from the last fresh upstream authentication. Both token refresh and authorization through a MAS browser cookie must respect that deadline, even during continuous use. This bounds access if MAS misses a logout. A shorter deadline means more frequent sign-ins and can pause background sync until the user authenticates again.

Both settings should default to disabled on fresh installations and upgrades. Operators who keep the defaults need take no action. Their users keep the existing sign-in, refresh and reset behavior, with no extra prompts. did-chat’s production profile requires both settings enabled and both I1 gates to pass.

An optional standard assertion grant (RFC 7523 or RFC 8693, following settled ID-JAG work) could simplify sign-in. The two security requirements apply independently of the grant used. Account for the contributor license agreement, security-release rebases and distribution of corresponding modified source under the AGPL. Keep the fork’s main branch aligned with unmodified upstream and carry the changes on a patch branch. A fork release identifies the upstream base, exact patched revision, versioned image digest, matching Corresponding Source and passing qualification results (MVP P3). Carry the patch forward and requalify each upstream release, prioritizing security releases. Switch to the mirrored upstream image once a released build passes the same production gates and upgrade checks.

**Fresh proof.** For upstream OIDC, MAS requests active authentication (for example, `max_age=0`), validates the ID token and its `auth_time`, and ties the authentication response to the initiating transaction. Each reset consumes its own approval once. Verify with did-root-auth that a new authorization requires the enrolled key to sign after the request starts and that the signed result reports that authentication time. For installations using MAS password login, propose equivalent enforcement using a fresh local authentication. did-chat uses did-login as its only upstream.

**Session deadline.** All access derived from the same authentication inherits its deadline, including browser sessions, OAuth refresh, and MAS legacy Matrix login via `m.login.sso` and `m.login.token`. Cap access-token validity at that deadline. Include any final Synapse introspection-cache delay in the measured upper bound. On enablement, evaluate existing sessions against their original authentication time. An expired session or one without reliable authentication time needs fresh proof before it can grant further access. Measure outstanding credentials during this transition. Before release the operator must select the production interval and accept the measured worst-case time from removal to denial. The fixture’s access-token TTL sets neither value.

## 5. Matrix around sign-in

| Item | Scope | Created by | Purpose |
|---|---|---|---|
| Access token | One device session | MAS after upstream sign-in | Bearer credential for the Matrix client APIs, renewed at MAS. |
| Matrix device keys (Ed25519 + Curve25519) | One device | The Matrix SDK, after first sign-in | Standard Matrix encryption identity of the device. |
| Matrix cross-signing keys (master, self-signing, user-signing) | Account | The Matrix SDK, after first sign-in | Standard Matrix account identity and device trust. |
| Room keys | Per room, per sender device | The Matrix SDK | Standard Megolm message encryption. |

**Proposed:**

- Each dID maps to exactly one Matrix device ID for as long as it is enrolled, so a device keeps its encryption store across token renewals. With §4.1 the client requests its stable device ID on each sign-in. P1 exercises renewal against the same encryption store.
- After signup, the client continues with standard Matrix: upload device keys, then set up cross-signing. **Verified (Synapse):** first-time cross-signing upload needs no further authentication (MSC3967), including with MAS.
- With §4.1, a client uses standard MAS refresh (O16), coordinating rotated access/refresh credentials across processes (MVP §4.3). Adding or replacing a signing key leaves the permanent original-DID account ID, its subjects and its Matrix user unchanged. A replacement device still gets its own Matrix device and verification.
- After a device is added (did-root-auth §7.4), standard Matrix verification cross-signs it.
- Removing a device (did-root-auth §7.5) deletes its Matrix device but does not change Matrix trust. Other clients stop trusting it when its device is deleted, or when the account's owner withdraws its cross-signing in the usual way.
- Recovery (did-root-auth §7.7): an operator can configure MAS with any MAS-supported login, such as email or an upstream identity provider like SignerSet, and the integration can accept a MAS browser session as authorization to issue an enrollment code. **Proposed for a later milestone.** Recovering message history depends on whether the client kept the Matrix account keys and room keys somewhere it can restore from, which is a client decision (did-root-auth D7).

## 6. Approving a cross-signing reset

**Verified (Synapse):** with MAS enabled, replacing existing cross-signing keys requires the auth service to first mark the master key as replaceable. Synapse otherwise answers with an approval URL on MAS's account pages. MAS reaches this through Synapse's admin endpoint `_allow_cross_signing_replacement_without_uia`.

Stock MAS has no reset approval meeting I1-19. Initial cross-signing setup stays available. The core returns a typed reset-unavailable error before any replacement request. The owner GraphQL route needs undocumented_oauth2_access and accepts repeat approvals without fresh proof. Only the isolated I1 fixture enables it.

The production core requires a supported headless route on MAS that binds fresh owner authentication to one reset (§4.3). Agree the interface with Element before implementing the client. The stock development core continues to return `ResetUnavailable`. First-time setup uses the existing Matrix flow.

## 7. Discovery

**Proposed:** clients find did-login through the homeserver's standard `/.well-known/matrix/client` file, under a did-root-auth key:

```json
{
  "m.homeserver": { "base_url": "https://matrix.example.org" },
  "org.oma3.chat.did_login": {
    "base_url": "https://login.example.org",
    "mode": "oidc",
    "client_id": "<MAS's client ID at did-login>"
  }
}
```

`mode` must be `oidc`; `client_id` is MAS’s registration at did-login. The static public native client at MAS is `01J00000000000000000000003` with HTTPS fragment callback `<MAS issuer origin>/native/callback`. MVP §3.1 D6 closes O2. Every staging and production deployment uses `org.oma3.chat` for discovery and as the prefix for future did-chat event types. The `audience` a client signs, and the rule that no link or remote server replaces a homeserver the user already trusts, are in did-root-auth §7.10. With §4.1, the client also signs an authorization request only when MAS's redirect lands on the authorization endpoint named in this did-login's discovery document, and the response names that did-login as `issuer` and this `client_id` (SIWK §3.6.1, did-root-auth §9). **Proposed:** publishing `client_id` lets the core check it, so a sign-in another service started at the same did-login cannot be passed off as MAS's.

## 8. Synapse and MAS configuration

- Synapse delegates authentication to MAS (standard MAS setup). Synapse's own password login and registration stay disabled.
- **Proposed (§4.1):** did-login registers MAS as its only service, for the authorization-code flow, with `client_secret_basic` over TLS, MAS's callback `https://<mas>/upstream/callback/<provider id>` as the redirect URI, MAS's `https://<mas>/upstream/backchannel-logout/<provider id>` as the logout URI, and the `pairwise` subject type, whose sector is MAS’s host (did-root-auth §7.12). The deployment's setting that requires a logout URI at registration is on (did-root-auth §17.1, issue 11). did-login needs no integration and holds no MAS or Synapse administrator credential on the OIDC profile.
- **Decided (did-root-auth D22, D24).** MAS's public host never changes, and MAS's subject type at did-login stays `pairwise`. Pairwise subjects depend on the account and the sector, which is MAS's host, and did-login refuses any registration change that would alter the sector. Re-registering MAS with did-login on the same host therefore keeps every `sub`. A new host would give every account a new `sub`, MAS would create a new Matrix user for each, and Matrix never reuses user IDs. Moving a homeserver to another did-login deployment changes every `iss` and `sub` the same way. Existing users would then need a MAS administrator to link them to their new upstream identities, the service's own recovery (SIWK §5.3; **Unverified** that MAS's admin API can add such links).
- **Required (did-chat D3).** Record the server-enforced maximum duration of Matrix access after key removal when MAS cannot receive logout, including retained refresh tokens/cookies and active use (§4.1). I1 proves the selected settings. If the pinned MAS offers only access-token TTL and inactivity limits, those do not satisfy this requirement; keep production blocked under D5.
- **Proposed (§4.1):** MAS has did-login as its only upstream provider (`upstream_oauth2`): `token_endpoint_auth_method: client_secret_basic`, PKCE, discovery from did-login's issuer, `id_token_signed_response_alg` matching did-login's registration of MAS, the subject from `sub` (MAS's default), the localpart imported verbatim from the provider’s 64-character lowercase-hex `sub` (O17), with `claims_imports.skip_confirmation` and `claims_imports.localpart.on_conflict: fail`, and `on_backchannel_logout: logout_all`. MAS password login and registration are disabled, so MAS sends every sign-in to did-login at once. Together these are what SIWK requires of a service that supports unattended sign-in (SIWK §2.10.1). See the pinned I1 and I2 results.
- Synapse never reuses a user ID, so an abandoned signup's username stays unavailable (did-root-auth §7.11).
- Each homeserver runs its own Synapse, MAS, and did-login, and a dID is enrolled per homeserver (did-root-auth §5). Members' users meet in rooms through ordinary Matrix federation, limited by the allowlist (MVP §10.4).
- Trust settings for clients, and encrypted rooms, are in MVP §5.

## 9. Acceptance criteria

Moved from did-root-auth §16 where they concern Matrix.

1. The local Matrix environment (MVP §10.3) starts Synapse, MAS, PostgreSQL, and did-login reproducibly from a clean checkout in the complete profile selected by I1 (§4).
2. **Feasibility gate:** with did-login, or before it exists a stand-in OpenID provider, as MAS's only upstream, a client signs a new and a returning user in to MAS headlessly, approving only its own bound consent request, and the MAS token works for standard Matrix client-server calls. This profile must also pass device continuity, removal and its server-enforced bound, and headless reset. I1-19 and I1-23 currently block production. Qualify the production build under §4.3 with both controls enabled.
3. The stock did-login binary has no Matrix admin integration or credential.
4. Signing in again, or renewing a token, keeps the Matrix device ID and the device's encryption identity.
5. Delivered logout ends the removed enrollment’s Matrix sessions. I1-23 and I2-18 require a finite bound when delivery fails, including retained refresh tokens and cookies under active use.
6. Two clients built on the shared client core exchange encrypted messages and complete standard Matrix verification with each other, with the trust settings of MVP §5 enforced.
7. A signature for one homeserver's did-login is rejected at another.
8. A second device of the same account signs in to the same Matrix user.
9. With the OIDC profile, re-registering MAS with did-login on the same host, or reapplying the bundle's configuration, leaves every account's `sub` and Matrix user unchanged; a registration change that would move MAS to another host is refused (§8).
10. With the OIDC profile, the core signs in to MAS with its own callback read and never requested, and with no request to a non-`https` URL (§4.1).

## 10. Open decisions

These are did-chat's own open decisions (MVP §3, D1). O5 and O7 kept the numbers they had in did-root-auth §17, where they were first recorded; O16 and O17 were first recorded here. Each is unrelated to the did-root-auth open decision with the same number.

| # | Decision | Recommendation |
|---|---|---|
| O5 | Assertion grant at MAS | Optional enhancement independent of the production gates (§4.3). |
| O7 | Approval-mode signup | Applies only to upstream OIDC. Pending accounts must receive no provider token. Validate the provider’s support before enabling it. |
| O16 | Session renewal | MAS refreshes its own tokens until the configured production deadline. Continuing after the deadline requires fresh DID sign-in on the same device. Both cookie and refresh paths must meet I1-23. did-root-auth D18. |
| O17 | How MAS chooses a Matrix localpart without showing a page (§8). | **Decided:** use `sub` verbatim. did-root-auth emits a stored private derivation of the permanent signup DID as 64 lowercase hexadecimal characters (did-root-auth D26, §7.12). Never lowercase a DID or arbitrary subject: OIDC subjects are case-sensitive. Import `preferred_username` only as a display name. A collision fails closed; it never links unrelated accounts. |

## References

- Sign-In with Key (SIWK), the protocol: `did-root-auth/specs/sign-in-with-key.md` (§2.10.1 unattended sign-in, §3.6.1 following redirects and the agent's callback, §5.3 continuity).
- Sign-in specification: `did-root-auth/docs/features/mvp/spec.md` (did-root-auth D17, D18, D21–D24; integration interface §7.1; tokens for services §7.12; implementation choices for SIWK's open issues §17.1).
- RFC 8252, OAuth 2.0 for Native Apps (loopback and private-use callbacks).
- Matrix Client-Server API: [authorization code grant](https://spec.matrix.org/latest/client-server-api/#authorisation-code-grant) (HTTPS fragment response mode) and [refresh token grant](https://spec.matrix.org/latest/client-server-api/#refresh-token-grant) (standard MAS refresh).
- Messaging specification: [../mvp/spec.md](../mvp/spec.md).
- MAS source and documentation: `element-hq/matrix-authentication-service` (`v1.28.0`): admin API, personal sessions, scopes; [configuration reference](https://element-hq.github.io/matrix-authentication-service/reference/configuration.html) (`upstream_oauth2`) and [single sign-on guide](https://element-hq.github.io/matrix-authentication-service/setup/sso.html), read 2026-11-22.
- Synapse source and documentation: `element-hq/synapse`: `rest/client/keys.py` (cross-signing upload), the `_allow_cross_signing_replacement_without_uia` admin endpoint.
- matrix-rust-sdk: `matrix-org/matrix-rust-sdk` (`matrix-sdk-0.19.1`).
- MSC3967 (first-time cross-signing setup without user-interactive authentication).
