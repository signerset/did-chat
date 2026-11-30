# did-chat — Sign-in integration specification

Status: Local implementation and evidence exist for the personal-session profile. The preferred stock MAS cutover is blocked at sign-in I1.
Date: 2026-11-22. Moved from did-root-auth's specification when did-root-auth was made independent of any one service (did-root-auth D17). The text was written there from 2026-11-04. Revised the same day for did-root-auth D18: Matrix signs in through MAS's upstream login, with the integration as the fallback. Revised on 2026-11-24 for Sign-In with Key (did-root-auth D20–D24): the core's own callback at MAS, what bounds Matrix access after a key is removed, keeping every account's `sub` and so every Matrix user stable, and O5 aimed at identity assertion grants. The same-day follow-up defines complete deployment profiles, standard MAS refresh with server-enforced revocation bounds, permanent signup-DID account IDs and private hexadecimal subjects (did-root-auth D26), and response-mode-aware callbacks (did-root-auth D27).

## 1. Purpose

did-root-auth's did-login signs devices in to services with a dID (did-root-auth §1), under Sign-In with Key (SIWK, `did-root-auth/specs/sign-in-with-key.md`), the protocol did-root-auth specifies. In SIWK's terms, MAS is the service, did-login the provider, and the shared client core the agent. This specification connects a homeserver running Synapse and MAS to it.

**Proposed (did-root-auth D18, D21).** MAS accepts did-login as an upstream OpenID Connect provider, by configuration and with no SIWK-specific code (§4.1). A device signs in to MAS through did-login without a browser and receives MAS's standard OAuth tokens for Matrix, and did-login holds no MAS or Synapse credential. Where that falls short, the fallback is an integration compiled into did-login that maps a did-root-auth account to a MAS user and a device's session to a MAS personal session (§4.2). After sign-in, everything is standard Matrix.

This repository builds the did-login image every homeserver operator runs in its bundle (MVP spec §10.4). The fallback integration, a Rust crate here (`crates/did-login-integration`), is compiled into it only if it is used.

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
- did-root-auth D18: did-login is an OpenID Provider. MAS accepts it as an upstream login and links each MAS user to a did-root-auth account; the integration is the fallback.
- did-root-auth D21: unattended sign-in is each service's choice, so MAS must be configured for it (§8). Removing a key stops did-login's tokens at once, but MAS's own sessions end only when MAS acts on the logout or its own limits expire (§4.1). An ID token's `aud` is always MAS's `client_id`. A client's own callback is read, never requested.
- did-root-auth D22, D24, D26: each account permanently uses its original signup DID as `account_id`; authorized replacement keys do not change it. Private, stored subjects stay stable across key changes and client re-registration in the same sector. A new `sub` is a new user, so MAS keeps its host (§8). Root delegation remains future work and requires a prior grant from an authorized account key.

## 4. How a device obtains a Matrix session

**Verified (MAS v1.28.0):** MAS's token endpoint handles only `authorization_code`, `refresh_token`, `client_credentials`, and the device-code grant. `jwt-bearer` exists as a type name but is not handled. MAS has no plug-in mechanism for new grants; its Open Policy Agent policies can only allow or deny.

**Deployment profiles.** I1 selects one complete profile before users are created: `oidc` (§4.1), preferred, or `personal_sessions` (§4.2), the full fallback. The OIDC profile has no integration or MAS/Synapse admin credential. The fallback includes account/session provisioning, renewal, removal, and reset approval. A reset-only hybrid and migration of existing deployments between profiles are outside this MVP. If a mandatory requirement fails, stop the cutover. Compare a targeted MAS fork with the full personal-session profile using the I1 plan. Personal sessions require an explicit operator break-glass selection.

### 4.1 Preferred: MAS upstream login through did-login

**Proposed (did-root-auth D18).** MAS accepts did-login as its only upstream OpenID Connect provider, through did-login's authorization-code flow (did-root-auth §7.12, flow 2). MAS does not handle the JWT-bearer grant (above), so did-login's device token request (flow 1) is not used with Matrix. O5 considers a standard grant for later.

The operator registers MAS with did-login as a service for the authorization-code flow, and configures MAS with did-login as its upstream provider and no password login (§8). The shared client core (MVP §4) then signs in without a browser:

1. The device already has a did-login account (did-root-auth §7.2), and knows its `account_id`.
2. The core starts a standard Matrix OAuth 2.0 login with MAS: authorization code with PKCE, with the scopes `urn:matrix:client:api:*` and `urn:matrix:client:device:<device ID>`, using its own registered native client at MAS. The redirect URI it registers is its callback (SIWK §3.6.1.1): a loopback URL with an IP literal, a private-use URI scheme, or an HTTPS callback accepted by MAS for this client (**Unverified**, I1). The core establishes the response mode with the request; Matrix requires fragment mode for an HTTPS redirect URI. Native callback query mode and HTTPS fragment mode are tested separately. It follows MAS's redirects itself, with its own HTTP client, only to `https` URLs, keeping the cookies MAS sets for the duration of this sign-in (SIWK §3.6.1).
3. MAS redirects to did-login. The core completes did-login's authorization request by signing it, through the sign-in library (did-root-auth §7.12, §9), after checking that the response names did-login as `issuer` and MAS as `client_id` (§7), and follows `redirect_to` back to MAS.
4. MAS redeems did-login's code, finds the MAS user linked to the account's `sub` or creates one, presents its downstream consent form, then redirects to the core's callback with MAS's own code. OxRunner approves only its own pending login, binding MAS's grant identifier, native client, callback, scopes, state, PKCE and per-attempt cookies as specified in I1-12. Any unexpected page or transaction ends the attempt. The core recognizes the callback under SIWK §3.6.1.1: query mode preserves its registered query parameters; fragment mode matches everything before the fragment exactly. It rejects unexpected modes, duplicate or ambiguous parameters, and wrong `state`, reads MAS’s code from the expected query or fragment without requesting the callback, exchanges the code at MAS for Matrix tokens, and hands the session to matrix-rust-sdk.

The core asks for the same device ID on every sign-in of a device, so the device keeps its encryption store (§5). did-login issues no refresh token. MAS issues its own access and refresh tokens, and the core uses standard Matrix OAuth refresh for ordinary renewal (O16). A new session or reauthentication uses the DID sign-in flow. This separates provider authentication from the service’s standard session lifecycle.

When a device is removed or an account locked at did-login (did-root-auth §7.5, §7.9), did-login stops issuing tokens for it at once and sends MAS a back-channel logout, and MAS must end the matching sessions. I1 verifies the behavior, including refresh tokens and Synapse’s introspection cache. Existing MAS credentials keep working until the server invalidates them or their enforceable lifetime ends.

**Required (did-chat D3; did-root-auth D21 explains the service boundary).** A lost logout is bounded only by server-enforced session expiry or reauthentication that requires fresh DID proof. A client discarding refresh tokens or cookies creates no security bound: a compromised client can retain and use them. I1 must measure a finite bound while logout delivery to MAS is blocked and the client actively uses retained refresh tokens and MAS cookies, including attempts to create fresh sessions. An inactivity timeout alone is insufficient. Record the effective maximum and its settings (§8); if no finite bound is supported, block the preferred profile and compare the alternatives under the I1 decision procedure.

A pending account in `approval` mode (did-root-auth §7.2) gets no did-login token, so it never reaches MAS. On this path approval mode needs nothing from MAS (O7).

Compared with the fallback (§4.2), did-login holds no MAS admin credential and no Synapse admin credential; it changes nothing in MAS itself, so no durable two-system operations arise; and Matrix usernames are MAS's (§8, O17).

**Unverified, to test first (I1):**

- With did-login as its only upstream provider and password login disabled, MAS starts the upstream flow at once, and creates a new user without a confirmation page (documented: one provider with passwords disabled redirects automatically, and `claims_imports.skip_confirmation`). The pinned MAS shows a consent screen for its downstream client. I1 tests the page contract on every MAS upgrade.
- A second sign-in with the same `sub`, including from another device of the account, reaches the same MAS user (documented: MAS links an upstream identity by `sub` by default).
- A client can ask for a device ID it used before and keep that device and its keys.
- MAS acts on did-login's back-channel logout for one `sid`, ending only that device's sessions (documented: `on_backchannel_logout`); whether it also deletes the Matrix device.
- MAS accepts did-login's ID tokens with the signing algorithm registered for it (documented: `id_token_signed_response_alg`, default `RS256`).
- matrix-rust-sdk can finish an OAuth login whose redirects the core followed itself.
- Which callback forms and response modes MAS accepts when the Matrix client registers (native loopback/private-use query and HTTPS fragment), so the core can read the callback without requesting it.
- Whether MAS's upstream flow needs its cookies returned between the redirect to did-login and MAS's upstream callback.
- Which server-enforced limits bound access despite retained refresh tokens, MAS cookies and continuing activity, including sessions created from those cookies; token expiry and inactivity limits alone do not establish this bound.

### 4.2 Fallback: personal sessions through an integration

Available as a complete break-glass deployment after explicit operator selection per I1. Do not combine it with upstream OIDC for reset alone.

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

The break-glass integration accepts proposed Matrix localparts of 1–200 ASCII characters from lowercase letters, digits and `.=-_/+`, with no leading underscore. An unsupported name produces `invalid_request`. This rule applies to proposed usernames only.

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

**Later:** decide whether to propose that MAS accept an identity assertion from an upstream provider as a grant (O5). Upstream contribution requires Element's Contributor License Agreement.

## 5. Matrix around sign-in

| Item | Scope | Created by | Purpose |
|---|---|---|---|
| Access token | One device session | MAS, after a sign-in through did-login (§4.1), or through the fallback integration (§4.2) | Bearer credential for every Matrix API call. Its lifetime is MAS's (§4.1) or did-root-auth §7.3's (§4.2). |
| Matrix device keys (Ed25519 + Curve25519) | One device | The Matrix SDK, after first sign-in | Standard Matrix encryption identity of the device. |
| Matrix cross-signing keys (master, self-signing, user-signing) | Account | The Matrix SDK, after first sign-in | Standard Matrix account identity and device trust. |
| Room keys | Per room, per sender device | The Matrix SDK | Standard Megolm message encryption. |

**Proposed:**

- Each dID maps to exactly one Matrix device ID for as long as it is enrolled, so a device keeps its encryption store across token renewals. With §4.1 the client keeps this by asking MAS for the same device ID on every sign-in; with §4.2 did-login keeps it (did-root-auth §5).
- After signup, the client continues with standard Matrix: upload device keys, then set up cross-signing. **Verified (Synapse):** first-time cross-signing upload needs no further authentication (MSC3967), including with MAS.
- With §4.1, a client uses standard MAS refresh (O16), coordinating rotated access/refresh credentials across processes (MVP §4.3). Adding or replacing a signing key leaves the permanent original-DID account ID, its subjects and its Matrix user unchanged. A replacement device still gets its own Matrix device and verification.
- With §4.2, clients renew shortly before expiry, or after a Matrix `M_UNKNOWN_TOKEN` error, by signing a new login (did-root-auth §7.3). **Verified (matrix-rust-sdk 0.19.1):** the SDK accepts tokens obtained elsewhere through `restore_session`, and reports an expired token as `SessionChange::UnknownToken`. On this path the client core handles renewal itself instead of the SDK's OAuth refresh (MVP §4.3).
- After a device is added (did-root-auth §7.4), standard Matrix verification cross-signs it.
- Removing a device (did-root-auth §7.5) deletes its Matrix device but does not change Matrix trust. Other clients stop trusting it when its device is deleted, or when the account's owner withdraws its cross-signing in the usual way.
- Recovery (did-root-auth §7.7): an operator can configure MAS with any MAS-supported login, such as email or an upstream identity provider like SignerSet, and the integration can accept a MAS browser session as authorization to issue an enrollment code. **Proposed for a later milestone.** Recovering message history depends on whether the client kept the Matrix account keys and room keys somewhere it can restore from, which is a client decision (did-root-auth D7).

## 6. Approving a cross-signing reset

**Verified (Synapse):** with MAS enabled, replacing existing cross-signing keys requires the auth service to first mark the master key as replaceable. Synapse otherwise answers with an approval URL on MAS's account pages. MAS reaches this through Synapse's admin endpoint `_allow_cross_signing_replacement_without_uia`.

With §4.1, I1 tests MAS's owner GraphQL mutation through a separate reset-purpose login. Require fresh provider authentication for each reset and deny the ordinary Matrix credential. Retained reset tokens and cookies must not open a second allowance without fresh proof. Test Synapse replacement and expiry independently. No MAS or Synapse administrator credential is available to did-login in this profile.

**Break-glass.** Accounts that sign in through personal sessions (§4.2) use a signed integration operation for reset approval. **Proposed:** the fallback integration adds the operation `POST /did-root-auth/v1/cross-signing/allow-reset` (did-root-auth §7.6), signed by an enrolled dID of the account, with `type` `AllowCrossSigningResetRequest`. It calls the same Synapse admin endpoint for a short window. This is the key equivalent of "re-enter your password to reset your encryption identity." The client core calls it when Synapse asks for that approval.

## 7. Discovery

**Proposed:** clients find did-login through the homeserver's standard `/.well-known/matrix/client` file, under a did-root-auth key:

```json
{
  "m.homeserver": { "base_url": "https://matrix.example.org" },
  "<ns>.did_login": {
    "base_url": "https://login.example.org",
    "mode": "oidc",
    "client_id": "<MAS's client ID at did-login>"
  }
}
```

`mode` identifies the selected profile: `oidc` requires `client_id`; `personal_sessions` omits it and uses the signed integration login. A client rejects an absent or unknown mode and never switches profiles after a sign-in failure. This is deployment configuration, not automatic fallback. `<ns>` is the reverse-DNS namespace for this key (open decision O2). The `audience` a client signs, and the rule that no link or remote server replaces a homeserver the user already trusts, are in did-root-auth §7.10. With §4.1, the client also signs an authorization request only when MAS's redirect lands on the authorization endpoint named in this did-login's discovery document, and the response names that did-login as `issuer` and this `client_id` (SIWK §3.6.1, did-root-auth §9). **Proposed:** publishing `client_id` lets the core check it, so a sign-in another service started at the same did-login cannot be passed off as MAS's.

## 8. Synapse and MAS configuration

- Synapse delegates authentication to MAS (standard MAS setup). Synapse's own password login and registration stay disabled.
- **Proposed (§4.1):** did-login registers MAS as its only service, for the authorization-code flow, with `private_key_jwt`, MAS's callback `https://<mas>/upstream/callback/<provider id>` as the redirect URI, MAS's `https://<mas>/upstream/backchannel-logout/<provider id>` as the logout URI, and the `pairwise` subject type, whose sector is MAS’s host (did-root-auth §7.12). The deployment's setting that requires a logout URI at registration is on (did-root-auth §17.1, issue 11). did-login needs no integration and holds no MAS or Synapse credential on the OIDC profile.
- **Decided (did-root-auth D22, D24).** MAS's public host never changes, and MAS's subject type at did-login stays `pairwise`. Pairwise subjects depend on the account and the sector, which is MAS's host, and did-login refuses any registration change that would alter the sector. Re-registering MAS with did-login on the same host therefore keeps every `sub`. A new host would give every account a new `sub`, MAS would create a new Matrix user for each, and Matrix never reuses user IDs. Moving a homeserver to another did-login deployment changes every `iss` and `sub` the same way. Existing users would then need a MAS administrator to link them to their new upstream identities, the service's own recovery (SIWK §5.3; **Unverified** that MAS's admin API can add such links).
- **Required (did-chat D3).** Record the server-enforced maximum duration of Matrix access after key removal when MAS cannot receive logout, including retained refresh tokens/cookies and active use (§4.1). I1 proves the selected settings. If the pinned MAS offers only access-token TTL and inactivity limits, those do not satisfy this requirement; stop the cutover for the I1 operator decision.
- **Proposed (§4.1):** MAS has did-login as its only upstream provider (`upstream_oauth2`): `token_endpoint_auth_method: private_key_jwt`, PKCE, discovery from did-login's issuer, `id_token_signed_response_alg` matching did-login's registration of MAS, the subject from `sub` (MAS's default), the localpart imported verbatim from the provider’s 64-character lowercase-hex `sub` (O17), with `claims_imports.skip_confirmation` and `claims_imports.localpart.on_conflict: fail`, and `on_backchannel_logout: logout_all`. MAS password login and registration are disabled, so MAS sends every sign-in to did-login at once. Together these are what SIWK requires of a service that supports unattended sign-in (SIWK §2.10.1). **Unverified** until I1.
- With the fallback (§4.2), MAS password login and registration are disabled unless an operator enables them for recovery. Logins enabled for recovery must not create new users, so no other path can claim a username did-login has reserved (did-root-auth §7.11, §8). **Proposed.**
- Synapse never reuses a user ID, so an abandoned signup's username stays unavailable (did-root-auth §7.11).
- Each homeserver runs its own Synapse, MAS, and did-login, and a dID is enrolled per homeserver (did-root-auth §5). Members' users meet in rooms through ordinary Matrix federation, limited by the allowlist (MVP §10.4).
- Trust settings for clients, and encrypted rooms, are in MVP §5.

## 9. Acceptance criteria

Moved from did-root-auth §16 where they concern Matrix.

1. The local Matrix environment (MVP §10.3) starts Synapse, MAS, PostgreSQL, and did-login reproducibly from a clean checkout in the complete profile selected by I1 (§4).
2. **Feasibility gate:** with did-login, or before it exists a stand-in OpenID provider, as MAS's only upstream, a client signs a new and a returning user in to MAS headlessly, approving only its own bound consent request, and the MAS token works for standard Matrix client-server calls. This profile must also pass device continuity, removal and its server-enforced bound, and headless reset. If any mandatory result fails, stop the cutover and compare a MAS patch with explicit selection of the complete break-glass profile (§4.2). If neither profile passes, stop for a design decision; do not silently relax the requirements or build a hybrid.
3. If the fallback is built, the integration passes did-root-auth's integration conformance tests (did-root-auth §16) against real Synapse and MAS.
4. Signing in again, or renewing a token, keeps the Matrix device ID and the device's encryption identity.
5. Removing a device ends its Matrix session: through back-channel logout with §4.1, and within MAS's configured bound when the logout is lost (§8); or by revoking its personal session and deleting its Matrix device with §4.2. Both profiles prove a finite maximum for already-issued credentials, including cache delay and an unavailable revocation endpoint; the fallback’s configured token expiry bounds access when renewal is refused.
6. Two clients built on the shared client core exchange encrypted messages and complete standard Matrix verification with each other, with the trust settings of MVP §5 enforced.
7. A signature for one homeserver's did-login is rejected at another.
8. A second device of the same account signs in to the same Matrix user.
9. With the OIDC profile, re-registering MAS with did-login on the same host, or reapplying the bundle's configuration, leaves every account's `sub` and Matrix user unchanged; a registration change that would move MAS to another host is refused (§8).
10. With the OIDC profile, the core signs in to MAS with its own callback read and never requested, and with no request to a non-`https` URL (§4.1).

## 10. Open decisions

These are did-chat's own open decisions (MVP §3, D1). O2, O5, and O7 kept the numbers they had in did-root-auth §17, where they were first recorded; O16 and O17 were first recorded here. Each is unrelated to the did-root-auth open decision with the same number.

| # | Decision | Recommendation |
|---|---|---|
| O2 | The reverse-DNS namespace for the discovery key (`<ns>`, §7), which must be a domain the project controls. | Choose with the OMA3 governance question in mind. |
| O5 | Whether to propose that MAS accept an identity assertion from a configured upstream provider as a grant, so devices and agents sign in without the redirect flow. Revised 2026-11-24: did-login's device token (did-root-auth §7.12, flow 1) is an ID token addressed to the service's `client_id`, and did-login never changes its `aud`. A JWT-bearer grant (RFC 7523) needs an assertion addressed to MAS itself, so this waits on SIWK open issue 6 (did-root-auth §17.1). | Propose the IETF identity assertion authorization grant (ID-JAG), the standard form for this, once §4.1 works and SIWK open issue 6 is settled; a standard grant is easier for Element to accept than a custom key-login grant. Ask Element before writing it. The I1 comparison includes a MAS fork after a mandatory failure. A patch requires a separate design decision and proof for every failed session and reset requirement. |
| O7 | Whether `approval` mode (did-root-auth §7.2) is offered with Matrix. | With §4.1, yes: a pending account gets no did-login token. With the fallback, only if a locked MAS user's personal-session tokens are confirmed rejected. |
| O16 | MAS session renewal and the bound after lost logout. | **Renewal decided:** use standard MAS refresh. New sessions and reauthentication use DID sign-in. I1 must still establish a finite server-enforced removal bound despite retained refresh tokens/cookies and active use; client behavior cannot establish it (§4.1, §8). |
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
