# Using the local bindings

Run `scripts/package-native apple` and `scripts/package-native kotlin` from the workspace with the pinned Rust toolchain. Apple packaging requires Xcode and the Rust device and simulator targets `aarch64-apple-ios` and `aarch64-apple-ios-sim`. The root Swift package consumes the locally built XCFramework and generated Swift source. The Kotlin recipe uses JDK 21 and Gradle 8.14.3, with a pinned Gradle container available for hosts without Gradle. Local artifact checksums are in `.local/native/*-sha256.json`. The generated Kotlin bindings use JNA 5.17.0 and kotlinx-coroutines-core 1.10.2. Include both at runtime when consuming the JAR outside the supplied Gradle project. The Kotlin JAR includes the compiled wrapper and, on Apple Silicon, the local macOS native library. Android needs a native library for each deployed ABI.

Supply a device signer that returns its public JWK and signs the exact byte array passed to its asynchronous method. Return a raw 64-byte signature or a DER-encoded P-256 ECDSA signature. Keep the private key in the platform signer. Pass a trusted HTTPS homeserver and the `org.oma3.chat` discovery namespace. One account and device own one private store directory. The application's processes sharing a device must use the same directory, signer and trusted configuration.

For first-time setup, register the key with the operator's admission service first, then call `signUp` on a fresh login handle. It makes one attempt and returns each admission answer to the caller. If the provider has already created the account, use a fresh handle with the same directory and signer to resume. Returning accounts use resume.

`discover` returns a single-use login handle. Use signup, enrollment or resume to obtain a messenger. A failed attempt can be retried with a freshly discovered login handle and the same directory. The SDK owns encryption, room state and verification. Call sync from the application's scheduling context and consume the bounded message stream. Treat a missed-message error as a gap. The core coordinates standard MAS token rotation across processes and restores listeners and crypto state when another process changes the session. Handle a changed identity explicitly and obtain a person's confirmation before accepting an emoji match or a QR scan. Handle an unexpected consent page as a failed sign-in and cross-signing reset as unavailable. First-time setup and ordinary device verification remain available.

## Sign-in errors

Run `scripts/check acceptance --phase H1` to exercise both generated bindings. The gate requires a working host Java 21 runtime on PATH or selected with `JAVA_HOME`, and a Swift toolchain. macOS exercises the Swift package and XCFramework. Linux exercises the same Swift consumer against the host library. Both consumers must run to pass.

Swift throws `ChatError.SignIn(kind:httpStatus:retryAfterSeconds:code:reason:)`. Kotlin throws `ChatException.SignIn` with the same five properties. Switch on `SignInKind`. `httpStatus` is an optional unsigned 16-bit value, `retryAfterSeconds` an optional unsigned 64-bit value rounded up to a whole second, and `code` an optional string. An absent delay differs from zero. Use `reason` only for diagnostics. The Rust core exposes the equivalent facts through `Error::sign_in_failure()` with a duration for Retry-After.

| Swift kind | Kotlin kind | When the caller sees it |
|---|---|---|
| `.temporarilyUnavailable` | `TEMPORARILY_UNAVAILABLE` | Network failure, timeout, HTTP 429, any HTTP 5xx (with the signed signup exception below), or an OAuth outage. The caller may start another attempt. |
| `.refusedForNow` | `REFUSED_FOR_NOW` | 403 `signup_closed`, 409 `operation_in_progress`, or 503 `upstream_unavailable` at signed signup. A busy SIWK operation also reports `operation_in_progress` outside signup. Discovery, authorization and every other signed operation return `temporarilyUnavailable` for the same 503. The caller decides when to try again. |
| `.refused` | `REFUSED` | The provider or OAuth service refused the proof, account, grant or operation. For example, 409 `account_id_reserved` ends signup with a removed key. |
| `.misconfigured` | `MISCONFIGURED` | Inspect the configuration, trust settings or unexpected protocol response. This includes malformed JWK, invalid signature encoding or length, and a signature that fails local verification. An HTML 404 carries status 404 and no code. |
| `.localStorage` | `LOCAL_STORAGE` | The account or device store cannot be opened, locked or updated. |
| `.signerUnavailable` | `SIGNER_UNAVAILABLE` | The device key is temporarily inaccessible. For a locked device, wait for unlock before starting a fresh attempt. |
| `.signerCancelled` | `SIGNER_CANCELLED` | The user cancelled the key operation. A new user action can start another attempt. |
| `.signerFailed` | `SIGNER_FAILED` | The device callback reported a generic failure or threw an unrecognized exception. |
| `.randomUnavailable` | `RANDOM_UNAVAILABLE` | The OS random source failed. |

In both `publicJwk` and `sign`, translate the platform outcome into the declared callback error. Swift can throw `DeviceSignerError.Unavailable`, `.Cancelled`, `.Misconfigured` or `.Failed`. Kotlin can throw the corresponding `DeviceSignerException.Unavailable()`, `Cancelled()`, `Misconfigured()` or `Failed()` subclasses. Report a cancelled Face ID prompt as `Cancelled` and a known invalid signer configuration as `Misconfigured`. An unrecognized exception becomes `signerFailed`. The sign-in result omits its private text. Local failures carry no HTTP status, retry delay or protocol code. Each ends the current signup attempt.

For a 503 with no SIWK admission answer, the core returns `temporarilyUnavailable` on the first failure. The caller decides when to call again using a fresh login handle, the same key and the same directory. An unexpected consent page has a dedicated case (`UnexpectedPage`). Reusing a consumed login handle returns `InvalidArgument`. Ordinary messaging and verification keep their operation-specific errors.

## Encrypted user mentions

Use Swift `try await chat.sendTextWithMentions(room: room, body: text, userIds: ids)` or Kotlin `chat.sendTextWithMentions(room, text, ids)`. Supply exact Matrix user IDs selected from the room, including the original author for replies. The core parses the IDs before sending, deduplicates them and puts them in `m.mentions.user_ids` inside the encrypted message. It returns the event ID. Ordinary `sendText` is unchanged.

## Room state and uncertain operations

After a successful `syncOnce`, use these Swift methods on `Messenger`. The Kotlin binding exposes the same operations.

| Method | Result |
| --- | --- |
| `roomSummaries()` | An array of joined and invited rooms from the SDK store. Each summary has `roomId`, `membership` (joined or invited), the SDK’s calculated `displayName`, and `encryption` (unknown, unencrypted or encrypted). |
| `roomMembers(roomId:)` | Active members with exact `userId`, optional room-scoped `displayName`, and `membership`. A joined room can fetch missing membership. An invitation has only the stripped state supplied by the server. |
| `roomEncryption(roomId:)` | The SDK’s encryption state. In a joined room the SDK requests missing state from the homeserver. A request error leaves Send disabled until a successful check. |
| `createDmOnce(user:operationId:)` | The created room ID. Store a UUID per deliberate creation before calling. Reusing that ID in the same account/device store returns the recorded room or throws `ChatError.RoomCreationUncertain(httpStatus:matrixCode:)`. A different peer with the same operation ID is invalid. |

Show Send only for a joined room with confirmed encrypted state. Refresh selected-room state after sync, joining, and reopening the store. The receiver can send the first message as soon as these checks pass. `sendText(room:body:)` checks membership and encryption again in Rust. `ChatError.RoomEncryptionRequired` means the caller should refresh state. SDK trust and key-sharing checks can still fail separately. Use Matrix user and room IDs for addressing, selection and verification. Treat names as untrusted display text, render them as text, and show the exact ID when distinguishing people with the same name.

On an uncertain create, keep the operation ID, sync and show the joined and invited rooms with their exact IDs and participant memberships. If the invite already exists, accept that room. If several rooms match, let the user select one. An empty list after one sync does not establish that the POST failed. A pending operation never submits another create; only a separate, explicit new-room action gets a new operation ID. The first failed HTTP response can supply the status and Matrix error code. A crash or lost response can leave both fields empty. After an uncertain join, sync, look up the same room ID, and retry `join(room:)` only when still invited. Keep both rooms and their histories if independent creators already made two.
