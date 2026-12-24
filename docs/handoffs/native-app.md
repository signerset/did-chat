# Native client integration

**Temporary.** This handoff collects requirements from the [did-chat MVP specification](../features/mvp/spec.md) and the did-root-auth MVP specification for the native iOS app. Retire it after the app specification incorporates them. Product and physical-device validation belong to the app project.

**Non-normative** for did-chat and did-root-auth: the iOS specification decides how the app behaves. Labels keep the meanings of MVP §2.

## Stock MAS app integration

Refresh the sibling did-root-auth and did-chat checkouts together and rebuild the local Swift package with `scripts/package-native apple`. Integrate the matching generated wrapper and XCFramework in the app and its extension. Keep the permanent account ID, signer and per-device App Group directory consistent across processes. Reuse the existing device store when the verified homeserver and account match.

Use the core’s signup, enrollment and resume entry points. The core owns consent, PKCE, session storage and renewal. Surface `ChatError.UnexpectedPage` as a stopped sign-in. Present `ChatError.ResetUnavailable` as an unavailable operation and keep first-time cross-signing and normal device verification available. The MAS upstream secret belongs exclusively to the server registration.

On a physical device against the stock development stack, test signup, extension resume and sync, encrypted send and receive, explicit verification, and enrollment of another device into the original account. Record the OS, package revisions and results. For production qualification, repeat against the candidate MAS with both settings enabled. Once implemented, use the candidate core’s supported reset flow and verify each reset needs a new signed approval. Exercise foreground and extension sync across the deadline. When the locked device prevents a required background signature, verify that the app receives `.signerUnavailable`. After unlock, resume with a fresh login handle and the same signer and store. Verify that the account, Matrix device and encryption keys are preserved. Record the candidate digest alongside the app results. Stock development retains the reset-unavailable behavior.

## 1. Decisions to record in the iOS spec

| iOS spec item | Change | Source |
|---|---|---|
| §9.8 "dID signs the master key" binding; MSG-KEY-001 | Superseded: the dID is only a sign-in credential, and Matrix cross-signing decides device trust. An agent's dID also signs one statement during setup (MVP §8.3). | did-root-auth D6 |
| §9.9 | Decided as option A: every participant, including each agent, has its own Matrix account | did-root-auth D2 |
| MSG-A-002; MSG-KEY-005's external identity-to-Matrix mapping | Replaced: messaging accounts are independent MAS users, not mapped from another account system | did-root-auth D3 |
| Agent pairing | Replaced by connection invitations, acceptance by both sides, and standard Matrix verification. There is no pairing secret or custom pairing protocol. An owner and the agent they set up use the key check and short code in place of emoji or QR (2026-12-23). | did-root-auth D12, D13; MVP §8 |
| Adding a device | An enrolled device authorizes it, then the new device proves it holds its own key | did-root-auth §7.4 |
| Signup | Follow the homeserver’s admission policy. Issuer-mode staging and tests take an invitation bound to the signup key. Production clients omit `admission` and the provider checks eligibility at first signed signup. Personal key registration is deferred under MVP §14.1. | did-root-auth D12, D15, §7.2 |

## 2. Sign-in and keys

- Consume the shared core's Swift package and implement the Secure Enclave signer (MVP §4.1, did-root-auth §9.1).
- The messaging key must allow signing without user interaction, because the Notification Service Extension renews tokens or signs in again in the background (did-root-auth §7.3, §7.12).
- The messaging key is not the application approval key (did-root-auth §5).
- Persist `account_id` separately from the current signer: it remains the original canonical signup DID when an authorized key replaces it. The OIDC subject and Matrix user stay unchanged, so existing connections stay unchanged. The original key has no residual access after removal; root delegation remains future work (did-root-auth D26).
- The app and extension share one Matrix device and coordinate renewal through the core (MVP §4.3). The OIDC profile uses standard MAS refresh and atomically shares the returned access/refresh pair, including refresh-token rotation. Fresh sessions or reauthentication can still need background DID signing.
- Initial cross-signing setup is supported. Surface reset unavailability and unexpected sign-in pages as distinct errors. Keep the consent decision inside the core ([MVP §13.5](../features/mvp/spec.md#135-approving-a-cross-signing-reset)).

In both `DeviceSigner` callbacks (`publicJwk` and `sign`), translate platform errors into the declared Swift `DeviceSignerError` or Kotlin `DeviceSignerException`. Use the following cases.

| Platform outcome | Swift error to throw | Kotlin exception to throw | Sign-in kind in Swift |
|---|---|---|---|
| User cancels Face ID or another signing prompt | `DeviceSignerError.Cancelled` | `DeviceSignerException.Cancelled()` | `.signerCancelled` |
| Key is temporarily inaccessible while the device is locked | `DeviceSignerError.Unavailable` | `DeviceSignerException.Unavailable()` | `.signerUnavailable` |
| Key or signer configuration is invalid | `DeviceSignerError.Misconfigured` | `DeviceSignerException.Misconfigured()` | `.misconfigured` |
| Other signer failure | `DeviceSignerError.Failed` | `DeviceSignerException.Failed()` | `.signerFailed` |

An unrecognized exception escaping either callback also reaches the app as `.signerFailed`. After cancellation, wait for a new user action before prompting again. The [native bindings’ “Sign-in errors” section](../../packages/native.md#sign-in-errors) gives the result fields and kind names for both languages.

## 3. Connecting with an agent

**Superseded 2026-12-23 for adding an agent.** The app follows agent onboarding in `mpas-coordination-server` (`docs/features/agent-onboarding-api/spec.md` §2) and MVP §8.3. The steps below remain for connecting to an agent that was set up some other way.

1. "Add agent" creates a connection invitation and shows the setup instruction: the homeserver, the owner's Matrix user ID, and the connection invitation. For a new agent, production evaluates the agent’s DID at signup. Issuer-mode staging may supply a key-bound signup invitation. Returning agents use their existing enrollment. A connection invitation requests only a connection (MVP §14.1, did-root-auth §7.2, §12.1).
2. The agent asks to connect. The app shows the request with the agent's user ID. The owner checks it against the user ID the agent reported in its own chat, then accepts.
3. The owner verifies the agent with standard Matrix verification: preferably by scanning the QR code the agent shows, otherwise by comparing emoji ([agent-client research §9](../research/agent-client.md#9-verifying-the-owner)). A scan verifies the agent for the app, but the agent's side must still confirm the scan before it trusts the owner. How the agent obtains that confirmation is unresolved, and the app's flow may need a step for it.
4. Until verification completes, the app shows the agent as unverified and sends it no control messages. If the agent's master key later changes, the app returns to that state until the owner verifies again (MVP §8.3).
5. "Add agent" for an agent account that is already connected reuses the existing connection. An owner has at most one connection per agent account, and the agent adding a device does not create another (MVP §8.2).

### Rooms on the phone

Use the [native room methods](../../packages/native.md#room-state-and-uncertain-operations) to populate Chats after sync and relaunch. Merge bookmarks by the full Matrix room ID. Display the SDK room name and member names, keeping exact user IDs for verification. Keep cached history and device stores during reconciliation. A failed or incomplete state read must not erase bookmarks.

Persist the peer and operation ID before submitting a create. Use the same operation ID after a timeout, cancellation or relaunch. An accepted invitation retains its room ID. Enable Send for the joined recipient as soon as Rust confirms encryption, including before the creator sends. Replace the old first-inbound-message check. Keep `sendText` as the outbound path.

For a staging build, produce the Swift wrapper and XCFramework together from the reviewed did-chat revision with `scripts/package-native apple` and the pinned did-root-auth checkout. Update the app and notification extension together with those artifacts and record their hashes. Use a development build on two phones. Verify B sees A’s exact room ID, joins it, sends first, receives A’s reply and can reopen it after both apps relaunch. For an ambiguous attempt, capture the operation stage, membership, encryption state and any HTTP status/Matrix error code. Preserve both entries if the devices independently created two rooms.

## 4. Push

Sygnal holds the app's Apple push credentials and is run by the app's publisher (MVP §10.4). The app registers a standard Matrix pusher pointing at it.

## 5. Control messages

Application setup synchronization uses typed control messages between the app and its agents. Design notes are in [agent-client research §10](../research/agent-client.md#10-control-messages); the message types are defined by the consuming application (MVP §11).

## 6. Open items for the iOS spec

- **Initial signup:** on issuer-mode staging, display the prepared messaging DID so the operator can [issue a staging invitation for that phone](../../deploy/README.md#issue-a-staging-invitation-for-a-phone). Require an exact match between the invitation’s `sub` and that DID. Personal key registration with an admission service belongs to the deferred personal-client contract. For an agent in evaluation mode, use the [native bindings](../../packages/native.md) to wait for eligibility (MVP §14.1).
- **Server-side key backup:** the iOS app and the agent do not enable it in the MVP (MVP §5, did-root-auth D7). The iOS spec decides whether that changes.
