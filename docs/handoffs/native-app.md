# Native client integration

**Temporary.** This file collects what this repository's MVP specification (`docs/features/mvp/spec.md`, "MVP" below) and the sign-in specification in `signerset/did-root-auth` ("did-root-auth" below) ask of the companion iOS app, for the companion app’s messaging specification. Delete this file once they are. The integration checklist below covers consuming the local packages. Product and hardware validation belong to the app project.

**Non-normative** for did-chat and did-root-auth: the iOS specification decides how the app behaves. Labels keep the meanings of MVP §2.

## Stock MAS app integration

Refresh the sibling did-root-auth and did-chat checkouts together and rebuild the local Swift package with `scripts/package-native apple`. Integrate the matching generated wrapper and XCFramework in the app and its extension. Keep the permanent account ID, signer and per-device App Group directory consistent across processes. For the retired prototype, use a fresh test account and directory until a migration is separately qualified.

Use the core’s signup, enrollment and resume entry points. The core owns consent, PKCE, session storage and renewal. Surface `ChatError.UnexpectedPage` as a stopped sign-in. Present `ChatError.ResetUnavailable` as an unavailable operation and keep first-time cross-signing and normal device verification available. The MAS upstream secret belongs exclusively to the server registration.

On a physical device against the stock development stack, test signup, extension resume and sync, encrypted send and receive, explicit verification, and enrollment of another device into the original account. Record the OS, package revisions and results. For production qualification, repeat against the candidate MAS with both settings enabled. Use the core’s supported reset flow and verify each reset needs a new signed approval. Exercise foreground and extension sync across the deadline, including a background signer that is temporarily unavailable. Resume with the original account, Matrix device and encryption keys once signing is available. Record the candidate digest alongside the app results. Stock development retains the reset-unavailable behavior.

## 1. Decisions to record in the iOS spec

| iOS spec item | Change | Source |
|---|---|---|
| §9.8 "dID signs the master key" binding; MSG-KEY-001 | Superseded: the dID is only a sign-in credential, and Matrix cross-signing decides device trust | did-root-auth D6 |
| §9.9 | Decided as option A: every participant, including each agent, has its own Matrix account | did-root-auth D2 |
| MSG-A-002; MSG-KEY-005's WorkOS-to-Matrix mapping | Replaced: messaging accounts are independent MAS users, not mapped from another account system | did-root-auth D3 |
| Agent pairing | Replaced by connection invitations, acceptance by both sides, and standard Matrix verification. There is no pairing secret or custom pairing protocol. | did-root-auth D12, D13; MVP §8 |
| Adding a device | An enrolled device authorizes it, then the new device proves it holds its own key | did-root-auth §7.4 |
| Signup | No invite code. A person who signs in to the app is admitted: the app's backend issues an admission token for the device key, and the app signs up with it. | did-root-auth D12, D15, §7.2 |

## 2. Sign-in and keys

- Consume the shared core's Swift package and implement the Secure Enclave signer (MVP §4.1, did-root-auth §9.1).
- The messaging key must allow signing without user interaction, because the Notification Service Extension renews tokens or signs in again in the background (did-root-auth §7.3, §7.12).
- The messaging key is not the application approval key (did-root-auth §5).
- Persist `account_id` separately from the current signer: it remains the original canonical signup DID when an authorized key replaces it. The OIDC subject and Matrix user stay unchanged, so existing connections stay unchanged. The original key has no residual access after removal; root delegation remains future work (did-root-auth D26).
- The app and extension share one Matrix device and coordinate renewal through the core (MVP §4.3). The OIDC profile uses standard MAS refresh and atomically shares the returned access/refresh pair, including refresh-token rotation. Fresh sessions or reauthentication can still need background DID signing.
- Initial cross-signing setup is supported. Surface reset unavailability and unexpected sign-in pages as distinct errors. Keep the consent decision inside the core (`docs/features/sign-in-integration/spec.md` §6).

## 3. Connecting with an agent

**Proposed** flow for the app's side, replacing the withdrawn pairing protocol:

1. "Add agent" creates a connection invitation and shows the setup instruction: the homeserver, the owner's Matrix user ID, the invitation, and an admission token from the app's backend for an agent without an account. They stay separate: the token admits one signup, and the invitation only asks to connect (did-root-auth §7.2, §12.1). An agent that already has an account, or that its organization admits through OMATrust, ignores the token.
2. The agent asks to connect. The app shows the request with the agent's user ID. The owner checks it against the user ID the agent reported in its own chat, then accepts.
3. The owner verifies the agent with standard Matrix verification: preferably by scanning the QR code the agent shows, otherwise by comparing emoji (`docs/features/agent-client/research.md` §9). A scan verifies the agent for the app, but the agent's side must still confirm the scan before it trusts the owner. How the agent obtains that confirmation is unresolved, and the app's flow may need a step for it.
4. Until verification completes, the app shows the agent as unverified and sends it no control messages. If the agent's master key later changes, the app returns to that state until the owner verifies again (MVP §8.3).
5. "Add agent" for an agent account that is already connected reuses the existing connection. An owner has at most one connection per agent account, and the agent adding a device does not create another (MVP §8.2).

## 4. Push

Sygnal holds the app's Apple push credentials and is run by the app's publisher (MVP §10.4). The app registers a standard Matrix pusher pointing at it.

## 5. Control messages

Application setup synchronization uses typed control messages between the app and its agents. Design notes are in `docs/features/agent-client/research.md` §10; the message types are defined by the consuming application (MVP §11).

## 6. Open items for the iOS spec

- **Admission tokens from the app's backend** (did-root-auth D15, §7.2, §15): the backend applies the client core's account controls, issues tokens for signed-in people and for agents they invite, and locks the accounts of people it disables. x402 signup comes later and is for agents, so in-app purchase is not needed.
- **Server-side key backup:** the iOS app and the agent do not enable it in the MVP (MVP §5, did-root-auth D7). The iOS spec decides whether that changes.
