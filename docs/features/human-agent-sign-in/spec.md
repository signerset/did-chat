# OMAChat sign-in through an OIDC broker

An operator may configure MAS with one upstream OIDC broker. The broker authenticates people through its personal account service and accepts key-based authentication from the homeserver's did-login provider. The tested direct profile (MAS → did-login) remains available without a broker. Qualify the optional profile locally using the [implementation plan](plan.md) before changing staging.

## Accounts and service boundaries

| Relationship | Protocol and responsibility |
| --- | --- |
| Matrix client → MAS | Matrix OAuth authorization code with PKCE. MAS issues the Matrix session. |
| MAS → broker | One registered OIDC upstream returns a signed ID token. No MAS provider chooser is needed. |
| Broker → authenticator | Browser sign-in for a personal account; OIDC code flow to did-login when key authentication is requested. The broker validates the completed method and reports the actual authentication time. |
| did-login → decision service | At initial signup the provider asks whether the verified key qualifies under the operator's admission policy. did-login retains its own issuer, keys and database. |

Each member chooses its broker and policy. Local admission grants no remote account, room membership or federation-wide identity.

## Personal clients and device continuity

A native client starts MAS login in the system authentication browser using PKCE and its registered callback. MAS provisions or resumes the Matrix user. For a client bound to a separate app account, the caller supplies its trusted expected **full Matrix user ID**, including the server name. Before activating a new session or opening a saved crypto store, compare that ID with Matrix `whoami`. A mismatch, missing expectation, cancelled login or callback for a superseded app session leaves the store closed. An explicit app-account switch needs a new verified association. The calling application owns its account selection and resolution UI.

A second phone signs in to the same human account as a new Matrix device. MAS issues tokens. The SDK generates device keys. Verification and available room keys govern history access under the [MVP's no-backup policy](../mvp/spec.md).

## Agent setup, discovery and broker routing

1. The agent creates its DID key. The operator's trusted decision service must recognize the key as eligible. The deployment owns that registration procedure. Matrix device keys remain separate.
2. A new agent signs a SIWK signup without an admission member. did-login checks possession, calls the decision service and consumes only a successful signup under SIWK's existing atomic retry rules. The agent receives no invitation. During *initial setup* retry `signup_closed` for up to 15 minutes with bounded backoff and jitter; the registration may still be in progress. Retry `upstream_unavailable` as a dependency failure within the same absolute budget; honor Retry-After and cancellation. Use fresh SIWK signatures. Surface a typed outcome and stop on timeout, bad signature, wrong audience or other terminal error. Do not restart setup because a returning login failed.
3. The client asks MAS for the deployment's configured key authentication context in OIDC `acr_values`. MAS 1.28.0 supports forwarding through `additional_authorization_parameters`. A template such as `{{ params.acr_values }}` copies raw client input. Configure the broker to accept the absent value for personal login and the single agreed value for key login; reject unknown or ambiguous requests. A key-required client must verify that key authentication actually occurred. At the trusted SIWK provider it requests JSON, checks the broker's registered client ID, and signs the final authorization POST. The broker validates the callback before completing its transaction with MAS. [Pinned MAS configuration](https://github.com/element-hq/matrix-authentication-service/blob/v1.28.0/crates/config/src/sections/upstream_oauth2.rs) · [Template rendering](https://github.com/element-hq/matrix-authentication-service/blob/v1.28.0/crates/handlers/src/upstream_oauth2/authorize.rs)
4. Maintain separate state/nonce/PKCE and registered callbacks on the OIDC links. The client starts its transaction from its trusted homeserver and only approves the expected MAS consent for this login. Unexpected cookies that bypass required key proof, provider origins, forms, client IDs, callbacks or identities must stop sign-in. The agent never automates personal login pages.

In `org.oma3.chat.did_login` retain the SIWK issuer/base URL and the client ID expected **at did-login** (the broker's registration for the brokered profile). Extend trusted discovery with an explicit brokered mode distinct from direct `oidc`, e.g. `oidc_broker`, and a `broker` object with issuer, authorization endpoint, permitted return endpoints, broker callback URI registered with did-login and required authentication context. Render these from operator configuration under the trusted Matrix client well-known. Bind these exact values plus the MAS issuer to persisted trust for the account. Validate HTTPS, exact issuer metadata and endpoints, role and redirect direction; reject incomplete, substituted or downgraded routes before signing. Direct mode retains its existing field semantics. A redirect or JSON Accept header cannot add an origin. Old clients must fail closed on the new mode. Freeze the tested field names and example in H1 before handing off the bindings.

## Subjects, packaging and lifecycle

The broker supplies a stable, service-specific subject safe for the configured Matrix localpart mapping. MAS imports that subject verbatim and rejects collisions. Preserve the same Matrix user through restart, legitimate key replacement and client re-registration within the same service. Never lowercase an arbitrary OIDC subject or link users by email, localpart or display name. Subject derivation and preservation across identity-provider changes are the broker's responsibility.

The renderer adds a brokered option with trusted broker discovery, registered client ID and keys, OIDC client authentication and ID-token algorithm, exact callbacks, PKCE, ID-token claims import and explicit ACR forwarding. Qualify the chosen broker configuration with the real client/server pair. Preserve the direct profile, persisted render policy, local build/source pins, private admin ingress and the release upgrade checks.

Signup eligibility alone does not terminate existing sessions. An operator can use `mas-cli manage lock-user <localpart>` for emergency response. Measure the effect on existing MAS tokens, cookies and Synapse access. [Open decision O18](../mvp/spec.md#12-open-decisions) tracks missing broker logout propagation and the production closure criteria.

The [production MAS requirements](../sign-in-integration/spec.md) still apply. Propagate fresh-authentication requests through the broker to the selected authenticator and verify that the signed `auth_time` reflects the actual authentication, including on a reused broker session. A bounded session and one-use fresh approval for reset must be proven against retained credentials. The missing logout chain and its production consequences stay recorded; an operator lock or a successful staging sign-in cannot discharge the existing gates.
