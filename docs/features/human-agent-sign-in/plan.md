# Brokered Matrix sign-in implementation plan

Proposed. No live broker test has passed. The [spec](spec.md) describes the candidate profile. Existing staging and [I1 evidence](../sign-in-integration/plan.md) qualify the direct profile only.

## H1. Qualify the OIDC links before client or deployment adoption

Use a disposable local stack and real builds of MAS 1.28.0, the candidate broker, did-login and the shared core. Keep live staging on the direct profile during local qualification. An isolated fixture can diagnose a failure; it cannot qualify the complete flow.

| ID | Required evidence |
| --- | --- |
| H1-01 | Complete MAS → broker code exchange with configured client authentication. Check key and algorithm selection, audience, assertion lifetime/freshness/replay, callback, PKCE, nonce, ID-token signature and claims. Record versions and any registration-specific constraints. |
| H1-02 | Provision a personal Matrix user and sign in again with the same upstream identity. Check stable full `whoami` and correct device store. |
| H1-02a | Supply an expected user and return a different one via a stale MAS or broker session. Test match, mismatch, missing expected ID, explicit switch, cancellation and late callback. No mismatched store opens. Resume interrupted onboarding without changing the intended identity. |
| H1-03 | Run MAS → broker → did-login → broker → MAS unattended. Record what reaches the broker for absent, configured, unknown, empty, multi-valued and repeated ACR input and after a template error. Only the configured value selects key authentication. The initiating client must stop if the key proof is missing. Verify each hop, state/nonce/PKCE, client IDs, proof, callback and initiating consent. Reject route substitution and a cookie satisfying the wrong method. Also run direct mode. |
| H1-04 | Start setup before local policy admits the key. Verify bounded retries, jitter, Retry-After, cancellation, typed denial/outage and terminal errors. Allow the key and complete signup. Exercise crash/concurrent retries, existing-account resume and removed original key. |
| H1-05 | Verify a personal and a key account have distinct Matrix IDs and exchange/decrypt an encrypted message in both directions. Check restart, allowed key replacement, subject collision rejection, and the same personal user on a new phone with fresh keys. |

Record the accepted broker trust fields, source revisions, commands and redacted results. Stop dependent rollout if identity isolation, token exchange or unattended return fails.

## H2. Package and qualify the chosen path

- **H2-01.** Implement and re-render the qualified configuration, client bindings and discovery. Check that unmodified direct configurations still work, old clients refuse an unknown mode, and upgrades preserve the selected policy and trust bindings.
- **H2-02.** Qualify the standalone homeserver check with authorized test keys, actual broker signup, public TLS and encrypted exchange from outside the VM. Exercise emergency account lock with retained credentials. Keep the existing direct-profile logout check. Report unavailable hosted fixtures separately.
- **H2-03.** Rehearse the [disposable staging switch](../../../deploy/README.md#switch-a-disposable-staging-homeserver-to-a-broker) locally. Inventory the Compose project, three databases, client stores and old admission trust. Demonstrate old accounts, credentials and invitations fail after the reset; fresh accounts and encrypted exchange succeed. Complete H1 and local H2 before requesting explicit operator approval to reset the **existing** staging VM in place. Record host identity, DNS, TLS, ingress policy and firewall continuity. The hosted check follows the approved switch. Provide the native integrator the qualified bindings, account-matching contract and outstanding external gates.

## H3. Production gates

- **H3-01.** I1-19 requires a fresh upstream proof per cross-signing reset, bound to the individual transaction. Exercise both personal authenticator and did-login through the broker with an existing browser session. Verify max_age/prompt, actual auth_time and failed attempts to reuse the approval.
- **H3-02.** I1-23 requires an absolute limit under continuous use of retained refresh tokens and browser cookies, accounting for access tokens and Synapse cache delay. Exercise disablement and key removal; record delivered, absent and lost logout behavior separately. Track missing broker logout forwarding and session correlation under MVP O18, with the operational lock tested separately. Apply the existing fork/upstream release criteria.

Record phase evidence and external gates independently; no live result follows from source inspection alone.
