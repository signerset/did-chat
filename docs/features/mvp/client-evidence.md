# Shared client acceptance

## Stock OIDC, 2026-11-30

`scripts/check ci --phase P1` exercised signed P-256 and Ed25519 login, two processes on one device, standard MAS refresh, encrypted rooms and messages, emoji and QR verification, and refusing an unavailable reset. A test process terminated after receiving a real rotated refresh token and before persisting it. The parent resumed through the public core, synced, and retained the same device keys. The core is the single OAuth refresh coordinator. A per-device file lock serializes calls to the MAS token endpoint and replacement of the stored token pair. Each SDK client restores the resulting credential generation. Two processes racing to renew advanced the stored generation exactly once. A rejected enrollment left its directory usable for enrollment into the correct account. A separate Matrix write with a rejected access token triggered renewal and returned the original error to the caller. A subsequent write succeeded.

The identity-change test preserved the observer’s trust database, restored a disposable Synapse snapshot taken before the peer’s first master key, and bootstrapped the peer’s separately enrolled device. The observer detected the new identity, reported the account unverified, and refused the send with `VerifiedUserChangedIdentity`. Explicit acknowledgement and standard to-device verification restored encrypted messaging. No reset permission was granted by the application. Separate checks refused the wrong upstream client, a foreign issuer and malformed discovery.

`scripts/check ci --phase P2` generated Swift and Kotlin bindings with distinct unexpected-page and reset-unavailable errors. The macOS Swift consumer ran, the XCFramework included arm64 device and simulator slices, and the Gradle consumer compiled against the JAR. Current checksums are written by the build to `.local/native/{apple,kotlin}-sha256.json`. The checksum table below belongs to the earlier build.

## Historical prototype

On 2026-11-24, `scripts/check ci --phase P1` passed against fresh PostgreSQL, MAS 1.28.0, Synapse 1.165.0 and the compiled provider. The Rust client used matrix-sdk 0.19.1 and did-login-client 0.1.0. The selected profile is `personal_sessions`. The I1 decision makes standard MAS refresh, refresh-token rotation and upstream authorization callback tests inapplicable to this build.

| Tests | Local observation |
|---|---|
| P1-01, 02, 12, 13, 15 | The core discovered the complete personal-session profile, passed through a P-256 DER platform signer, registered independent accounts, synced and exchanged encrypted events. Three separate discovery runs rejected missing, unknown and unsupported modes. The P0 pin checker inspects the actual Cargo dependencies. |
| P1-03, 04 | Two native processes opened the same account/device directory, synced under the cross-process crypto lock, renewed through the sign-in library, then continued using the same Ed25519 and Curve25519 device keys. A send queued behind handover reached the other account. A listener received a subsequent encrypted event. The core serializes operations, drops the old SDK client and restores the same store and listeners on external credential generation changes. Root P7 separately checks crashes and stale writers in the renewal lease. |
| P1-05–08, 11, 14 | An unsigned enrolled device could send with relaxed trust settings. The default recipient withheld decryption. Default senders withheld room keys from that device until interactive self-verification. Direct and group room state contained Megolm encryption. The independent Matrix API returned 404 for both key backup and the default secret-storage key. |
| P1-09, 10 | Emoji verification and cross-account QR cross-signed independent users. On the displaying side, scanning a code left the request incomplete until explicit confirmation. An enrolled device also cross-signed by QR. Replacing a master key removed account verification and sending failed with `VerifiedUserChangedIdentity`. Explicit acknowledgement and fresh verification restored communication. |

The test uses an 8 MiB Rust debug test-thread stack for the SDK's nested verification futures. Native hardware signing and notification-extension behavior remain app integration gates.

## Native packages

On 2026-11-24, `scripts/check ci --phase P2` passed with UniFFI 0.32.2, Swift Package Manager/Xcode and the pinned Gradle 8.14.3/JDK 21 container. The local XCFramework includes arm64 iOS, iOS simulator and macOS. The Swift consumer called Rust and handled its typed error. A separate Kotlin consumer compiled against the generated wrapper. The locally built JAR includes the macOS arm64 native library. No remote publication or hardware validation was part of this run.

The generated sources use only the FFI crate's core API and signer callback. JNA and coroutines are declared in the Gradle recipe. A package inventory check and redacted secret scan passed. Local sha256 manifests cover every XCFramework entry and the JAR.

| Local artifact | SHA-256 |
|---|---|
| `ios-arm64-simulator/libdid_chat_ffi.a` | `43b24773957217a80da6e79460ba1b0d78657bc5f8b837eaf4e0eddf8b5b5636` |
| `ios-arm64/libdid_chat_ffi.a` | `6d909284c542d079657d0d0021092dfee1805c93b44a264d4f98f883ac78ad6c` |
| `macos-arm64/libdid_chat_ffi.a` | `c8f89f82a009064a8e1fc90f5655dec6c5a2121ab5c5cfb9480b77da2f996b23` |
| `kotlin/build/libs/did-chat-0.1.0.jar` | `b970473518f2592300a67da63af228f0425049be798025ce0aed09f8fa377979` |
