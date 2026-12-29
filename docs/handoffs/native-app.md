# Native client integration

**Temporary.** This handoff collects requirements from the [did-chat MVP specification](../features/mvp/spec.md) and the did-root-auth MVP specification for the native iOS app. Retire it after the app specification incorporates them. Product and physical-device validation belong to the app project.

**Non-normative** for did-chat and did-root-auth: the iOS specification decides how the app behaves. Labels keep the meanings of MVP §2.

## Stock MAS app integration

Refresh the sibling did-root-auth and did-chat checkouts together and rebuild the local Swift package with `scripts/package-native apple`. Integrate the matching generated wrapper and XCFramework in the app and its extension. Keep the permanent account ID, signer, Matrix device ID and per-device App Group directory consistent across the app and its extension. Reuse the existing device store when the verified homeserver and account match.

Use a fresh `discover` handle for each attempt. Call `signUp(username:label:issuerToken:)` once for an admitted new account, or `resume(account:)` for an existing one. Show the returned admission answer and honor `retryAfterSeconds`. A retry needs an explicit new attempt with the same signer and directory. Remove calls to `signUpWhenAdmitted` and `cancelSignup` and cases for `SignupCancelled` and `SignupTimedOut`. Signer cancellation remains a distinct sign-in failure. The core owns consent, PKCE, session storage and renewal. Surface `ChatError.UnexpectedPage` as a stopped sign-in. Present `ChatError.ResetUnavailable` as an unavailable operation and keep first-time cross-signing available. The MAS upstream secret belongs exclusively to the server registration.

**When a session ends.** Rebuild the app and extension with this core. Keep the same native calls and order. Continue syncing an open messenger, or call `resume(account:)` on a new handle with the saved signer, account and store. The core republishes missing device keys and checks the signature and one-time keys. A direct account lookup may also renew the session. Keep reading `nextMessage()` across recovery. Merge it with room history by room and event ID, including events sent just before logout. If the event stream reports `MissedMessages`, read the gap from history. Senders also need this build to share a new room key when a recipient lost its queued one. An earlier message without its room key may stay unreadable. Show that state and let the user ask for a resend. A `ChangedIdentity` failure during recovery can mean the homeserver returned different keys for this installation. Stop and preserve the store. Never clear keys or silently enroll another device to work around it.

On a physical device against the stock development stack, test signup, extension resume and sync, encrypted send and receive, and acceptance of a contact by its short code. Recovery on another phone and replacement of a stolen account (MVP §14.1) are needed before production, not for the next CLI release. Record the OS, package revisions and results. For production qualification, repeat against the candidate MAS with both settings enabled. Once implemented, use the candidate core’s supported reset flow and verify each reset needs a new signed approval. Exercise foreground and extension sync across the deadline. When the locked device prevents a required background signature, verify that the app receives `.signerUnavailable`. After unlock, resume with a fresh login handle and the same signer and store. Verify that the account, Matrix device and encryption keys are preserved. Record the candidate digest alongside the app results. Stock development retains the reset-unavailable behavior.

## 1. Decisions to record in the iOS spec

| iOS spec item | Change | Source |
|---|---|---|
| §9.8 "dID signs the master key" binding; MSG-KEY-001 | Superseded: Matrix cross-signing decides which devices to trust. Every account's dID also signs one public statement that names its Matrix master key (MVP §8.5). | did-root-auth D6, MVP D11 |
| §9.9 | Decided as option A: every participant, including each agent, has its own Matrix account | did-root-auth D2 |
| MSG-A-002; MSG-KEY-005's external identity-to-Matrix mapping | Replaced: messaging accounts are independent MAS users, not mapped from another account system | did-root-auth D3 |
| Agent pairing | Replaced by connection invitations, acceptance by both sides, and the key check and short code, for people and agents alike. There is no emoji or QR code step, pairing secret or custom pairing protocol. | did-root-auth D12, D13; MVP D11, §8 |
| Replacing a phone | One account item in iCloud Keychain holds the sign-in key and the account's three Matrix cross-signing keys. A new phone finds it, signs in and imports the keys. The old phone is not needed, and may still be signed in. Each phone is its own Matrix device. Using several phones at the same time is future work. | MVP D12, §13.4, §14.1 |
| Interrupted setup | A phone that finds an account item without an account finishes the setup with the same keys, after the person confirms. | MVP §14.1 |
| Stolen keys | The app makes a replacement account whose item names the old one, withdraws the old registration, and shows how to ask the operator to close the old account. Contacts and agents have to accept the new account. | MVP §14.1 |
| Signup | Follow the homeserver’s admission policy. Issuer-mode staging and tests take an invitation bound to the signup key. Production clients omit `admission` and the provider checks eligibility at first signed signup. A person's key is registered with the operator's admission service before signup. | did-root-auth D12, D15, §7.2 |

## 2. Sign-in and keys

- Consume the shared core's Swift package and implement the signer (MVP §4.1, did-root-auth §9.1), the synced key storage and the contact records (MVP §14.1).
- **The sign-in key must be a synced software key.** Make a P-256 key outside the Secure Enclave. A Secure Enclave key can never be copied to another phone, and turning on sync later does not change that. Test accounts that use one are not carried over: the production app starts with new accounts.
- **Save one account item before signup** (MVP §14.1). It is one generic password item in iCloud Keychain, with the fields below. Never change or overwrite it. If it cannot be saved, do not sign up. The core has to provide a call that makes the three Matrix private keys, one that sets up an account with them, and one that recovers an account with them. None of the three exists yet.

  | Field | Value |
  |---|---|
  | `version` | `1` |
  | `homeserver` | The homeserver URL |
  | `issuer` | The did-login issuer |
  | `did` | The account's dID, as canonical `did:jwk` text |
  | `sign_in_key` | The P-256 private key, 32 bytes |
  | `matrix_master_key`, `matrix_self_signing_key`, `matrix_user_signing_key` | The three private keys, 32 bytes each, as the core returns them |
  | `matrix_master_public_key` | 32 bytes in standard unpadded base64, as in the statement (MVP §8.5) |
  | `contact_records_key` | 32 random bytes. Used only to encrypt the contact records. |
  | `app` | Optional private client metadata. If the app has its own login, include its stable account scope and service. Enforce the same scope, issuer, homeserver and environment in the app and extension before selecting a store or opening any synced item. Never publish this field. |
  | `replaces` | Only in a replacement account: the dID of the account that it replaces. Leave it out if that dID is not known. |

- **Save the Matrix user ID** in a second item after the first sign-in.
- **An account item can be there before the account is.** Start with sign-in. Only `key_not_enrolled` permits a confirmed same-key signup retry after registration and pending operations are reconciled. The key may also have been removed. On `account_id_reserved`, recheck sign-in to the saved dID and stop if still unenrolled. Never retry signup on known removal, replacement, closure or outage. MVP §14.1 lists each case. The core has to report them as separate results, which it does not do yet.
- **An account item can belong to a replaced account.** Leave out any account that another item names in `replaces`. On a new phone, check the registration before restoring an account, and treat `account_deactivated` as closed. Resume withdrawal from `replaces` after a crash or lost reply. An old item can appear valid before withdrawal completes. Recheck on sync and service recovery. Stop using a known superseded account immediately and ask before switching an active account (MVP §14.1).
- **How to save them.** Use [`kSecAttrSynchronizable`](https://developer.apple.com/documentation/security/ksecattrsynchronizable). Such an item cannot use an accessibility value that ends in `ThisDeviceOnly`. Use `kSecAttrAccessibleAfterFirstUnlock`, so that the extension can sign while the phone is locked. Put the items in an access group that the app and the extension share. Name each item after the account's dID and homeserver.
- **Never delete a synced item** when the person signs out, reinstalls or clears local data. That deletes it on every phone.
- **Do not say that the account is backed up.** We found no Apple call that tells the app whether an item has reached iCloud, or whether iCloud Keychain is on. If you know one, tell us. Otherwise explain to the person how to check it in Settings.
- **Save a contact record** for each accepted contact in the private database of the app's CloudKit container (MVP §14.1). Do not use iCloud Keychain for this, or rely on CloudKit's encrypted fields. On a new phone, check each contact against its record before sending. The SDK does not warn about a key that changed while the person had no phone. If a contact has no record, do not save one until the person accepts the contact again.

  Each record is a JSON object:

  | Field | Value |
  |---|---|
  | `version` | `1` |
  | `account_did` | The person's own dID |
  | `user_id` | The contact's full Matrix user ID |
  | `did` | The contact's dID, or `null` if the account had no valid statement |
  | `matrix_master_public_key` | The key that the person accepted, encoded as in the account item |
  | `state` | `accepted` or `removed` |
  | `updated_at` | When the person decided this, in Unix milliseconds |
  | `app` | Optional. An object with the application's own fields, such as the kind of connection |

  - **Encrypt it** with AES-256-GCM, using `contact_records_key` and a new random 12-byte nonce each time. Authenticate the CloudKit record name as additional data, so that two records cannot be swapped.
  - **Store** the nonce, ciphertext and tag as one bytes field. The record name is a random UUID. Nothing else describes the contact. New fields then never need a change to the CloudKit schema.
  - **If two records name the same contact** for the same account, the one with the later `updated_at` counts.
  - **Removing a contact** changes its record to `removed`. It does not delete the record, because the person's signature stays on the homeserver.
  - [`CKSyncEngine`](https://developer.apple.com/documentation/cloudkit/cksyncengine-5sie5) can do the sending, fetching and retries. Call its `fetchChanges` on a new phone and do not wait for its own schedule. One request holds [about 400 records](https://developer.apple.com/documentation/cloudkit/ckerror/code/limitexceeded).
  - **Handle** a phone that is [not signed in to iCloud](https://developer.apple.com/documentation/cloudkit/ckaccountstatus) and an iCloud account with [no space left](https://developer.apple.com/documentation/cloudkit/ckerror/code/quotaexceeded). Chat goes on, and the app says that contacts are not being saved.
  - **If the person deletes the app's iCloud data in Settings,** CloudKit reports [`userDeletedZone`](https://developer.apple.com/documentation/cloudkit/ckerror/code/userdeletedzone). Keep the records on the phone, and ask before saving them to iCloud again.
  - **Before the first App Store release,** [deploy the CloudKit schema to production](https://developer.apple.com/documentation/cloudkit/deploying-an-icloud-container-s-schema). App Store builds can use only that environment.
- **Keep test and production apart.** The debug and the production app use different access groups, CloudKit containers, homeservers and accounts. Do not build a way to move an account between them.
- **Keep the Matrix device ID and the store on the phone.** Do not sync them, and leave them out of device backups (MVP §13.4).
- The messaging key must allow signing without user interaction, because the Notification Service Extension renews tokens or signs in again in the background (did-root-auth §7.3, §7.12).
- The messaging key is not the application approval key (did-root-auth §5).
- Persist `account_id` separately from the current signer: it remains the original canonical signup DID when an authorized key replaces it. The OIDC subject and Matrix user stay unchanged, so existing connections stay unchanged. Save it when the account is created or recovered, and calculate the person's own short code from it, never from the Matrix profile (MVP §8.5). The original key has no residual access after removal; root delegation remains future work (did-root-auth D26).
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

### Account codes in the current bindings

After signup or resume, use `try await chat.bootstrapCrossSigning()` to finish cross-signing as needed. Resume with complete keys and successful bootstrap schedule profile repair. Neither waits for publication. Keep chat open during an outage. Show the local account's code with `shortCode(did: chat.accountId())` even offline. A separate enrollment can restore a validated copy, but only the original signer can make a new statement. `try await chat.publishAccountKey()` is an explicit repair that reports failures. Never require it to open chat.

## 3. Connecting with an agent

To add an agent, the app follows agent onboarding in `mpas-coordination-server` (`docs/features/agent-onboarding-api/spec.md` §2). The steps below are for any other invitation, from a person or from an agent that was set up some other way.

1. Call `try await chat.accountKey(user: sender)`. The core checks the statement, sender and live master and calculates the code from the checked issuer (MVP §8.5). It shows the sender's display name and, only after every check has passed, the whole short code.
2. For `nil`, show the Matrix ID and say the account has no code. For an outage, show that verification is unavailable and retry. Even on first contact, `ChatError.ChangedIdentity` can mean the signed statement and live master disagree. Hide the code, discard the comparison and do not accept or sign. Start a fresh comparison only after the checks pass.
3. When the person accepts, call `try await chat.acceptAccountKey(user: sender, did: shown.did, expected: shown.master)` with the snapshot shown. The core rechecks it before signing (MVP §8.3). The person can compare the code with one they got from the sender some other way, but does not have to.
4. If the account's master key changes later, sending stops until the app has checked the new statement and the person has accepted the account again. If its dID has changed too, the app shows the old and the new code.
5. An owner has at most one connection per agent account. The agent replacing its device does not create another (MVP §8.2).

### Tagging someone

The shared client can send tags. The member picker and reply behavior belong in the app. In a group, offer joined members from `roomMembers(roomId:)` when the author types @. Show the exact Matrix ID alongside any ambiguous name. Keep IDs with the selections, remove deleted selections, and include the original sender's ID on a reply. Pass the selected IDs to `try await chat.sendTextWithMentions(room: room, body: text, userIds: ids)`. Use `sendText(room:body:)` for ordinary text. Both return the sent event ID.

A tag travels in `m.mentions.user_ids` inside the encrypted event. An agent wakes for its owner's messages and for explicit tags from other members in the owner's chats. A name in the body or a room-wide mention alone does not wake it. A tag grants no authority (CLI C-43).

### Rooms on the phone

Use the [native room methods](../../packages/native.md#room-state-and-uncertain-operations) to populate Chats after sync and relaunch. Merge bookmarks by the full Matrix room ID. Display the SDK room name and member names, keeping exact user IDs for verification. Keep cached history and device stores during reconciliation. A failed or incomplete state read must not erase bookmarks.

Persist the peer and operation ID before submitting a create. Use the same operation ID after a timeout, cancellation or relaunch. An accepted invitation retains its room ID. Enable Send for the joined recipient as soon as Rust confirms encryption, including before the creator sends. Replace the old first-inbound-message check. Keep `sendText` as the outbound path.

For a staging build, produce the Swift wrapper and XCFramework together from the reviewed did-chat revision with `scripts/package-native apple` and the pinned did-root-auth checkout. Update the app and notification extension together with those artifacts and record their hashes. Use a development build on two phones. Verify B sees A’s exact room ID, joins it, sends first, receives A’s reply and can reopen it after both apps relaunch. For an ambiguous attempt, capture the operation stage, membership, encryption state and any HTTP status/Matrix error code. Preserve both entries if the devices independently created two rooms.

## 4. Push

Sygnal holds the app's Apple push credentials and is run by the app's publisher (MVP §10.4). The app registers a standard Matrix pusher pointing at it.

## 5. Open items for the iOS spec

- **Initial signup:** on issuer-mode staging, display the prepared messaging DID so the operator can [issue a staging invitation for that phone](../../deploy/README.md#issue-a-staging-invitation-for-a-phone). Require an exact match between the invitation’s `sub` and that DID. For a person in evaluation mode, register the key with the operator's admission service first. An agent registers itself with a setup token (§3).
- **Server-side key backup:** the iOS app and the agent do not enable it in the MVP (MVP §5, did-root-auth D7). The iOS spec decides whether that changes.
