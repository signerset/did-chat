# did-chat command-mode CLI specification

Status: initial implementation, candidate `0.1.0-alpha.1`; not a released npm
package or proof of live interoperability. Updated 2026-12-16.

This file specifies the implemented command-mode interface. The broader
[agent-client research design](../docs/research/agent-client.md) includes future
capabilities; it does not override this contract. The [manual](README.md) contains
operator and agent walkthroughs. MUST/MUST NOT below are requirements for this
candidate, not claims that all release qualification has completed.

## 1. Ownership and boundaries

- C-01: The CLI MUST reuse did-chat's Rust Matrix core and did-root-auth's SIWK
  integration. It is generic infrastructure intended to transfer with did-chat to
  OMA3. Product-specific organization registration and admission policy MUST remain
  outside the CLI.
- C-02: The server MUST support the did-login/MAS integration. Arbitrary Matrix
  password login is not supported. The CLI MUST NOT bypass server admission.
- C-03: Hook installation, autonomous reply policy and model execution are host
  responsibilities. No MCP server, daemon, scheduler or automatic responder is
  part of this candidate.

## 2. Process and output contract

Invocation: `did-chat --state-dir PATH COMMAND [OPTIONS]`. The required state-dir
option precedes the subcommand. `--help` and `--version` are conventional CLI output.

- C-04: Noninteractive successful commands emit one JSON value to stdout. Runtime failures emit
  sanitized JSON to stderr and exit 1. `verify` instead emits a stream of JSON state lines followed by its final result.
  Clap usage errors use conventional text and
  nonzero exit; consumers MUST NOT assume every stderr line is JSON.
- C-05: Success exit status describes completion of the command, not necessarily
  completion of the requested network effect. Consumers MUST inspect `status`,
  especially `uncertain` and `leave_requested`.
- C-06: An exclusive OS process lock MUST cover state access for the invocation.
  Contention MUST fail promptly. The persistent lock filename MUST NOT be removed
  as an automatic recovery step. Async execution has a 120-second timeout (600 seconds for interactive verification), which
  does not bound synchronous stdin/filesystem work. Callers MUST close stdin.
- C-07: Error output MUST NOT include raw signed requests, tokens, private keys or
  plaintext messages. Generic local/input errors intentionally provide limited
  diagnosis. Public sign-in failure categories may be returned.

## 3. Identity and configuration lifecycle

`init` is offline, creates a dedicated Ed25519 seed when safe, or returns the
existing canonical public dID. Output: `{did, network_used:false}`.

- C-08: All later commands MUST require that existing identity. Missing keys in a
  store containing session/client state MUST fail closed, not silently replace the
  identity. Key creation MUST avoid overwriting an existing seed.
- C-09: The state directory MUST be private (0700); identity and client database
  files MUST be private (0600). Unsafe key paths/permissions MUST fail closed.
  Identity and state MUST live outside the installation/package directory.
- C-10: `login --homeserver URL --namespace VALUE [--signup]` MUST bind the exact
  homeserver, namespace and dID before network operations. URL must be an HTTPS
  origin without userinfo/query/fragment. A later incompatible binding MUST fail.
  A failed first login can therefore leave a configured but unsigned-in store.
- C-11: Account creation requires explicit `--signup`. Normal login resumes the
  same identity. A product may require public-dID registration before signup;
  this is an external prerequisite, not a second identity or a connection ticket.
- C-12: `status` is local and reports `{did,configured,inbox}`. `configured` MUST
  NOT be interpreted as admission, active session or connected-peer confirmation.
  `bootstrap` initializes cross-signing through the core, without an automatic
  destructive reset.

## 4. Room and verification operations

- `rooms`: synchronizes then returns `rooms[]` with `room_id`, `name`, `membership`
  and `encryption`. Enum strings currently follow core Debug casing.
- `invite --peer ID --operation-id ID`: delegates encrypted retry-safe DM creation
  to `create_dm_once`; returns `{did,user_id,room_id,invited}`. Persist/reuse the
  operation ID after uncertainty. A returned room is not proof of peer acceptance.
- `join --room ID`: explicit acceptance, returns `{room_id,status:"joined"}`.
- `leave --room ID`: returns `{room_id,status:"leave_requested"}`; subsequent
  membership synchronization is required to confirm the effect.
- `verify --peer ID [--device ID]`: keep one SDK client and process alive for the
  entire SAS exchange. Emit `verification_started` with `flow_id`, then changing
  `verification_state` JSON lines (`ready`, `done`, `cancelled`, `emojis`). Stdin
  action lines are `start-sas`, `accept-sas`, `confirm-matching-emoji`, `cancel`.
  Confirmation before emoji are available is rejected. No automatic confirmation.
  EOF cancels; timeout ends the invocation. Final status is `verified` or `cancelled`.
  Interrupted exchanges require a new exchange, not a new messaging identity.
  The earlier one-shot verify-request/status/action commands are removed because
  SDK verification state does not survive client reconstruction.

C-13: The caller MUST obtain appropriate authorization for invites/join/leave and
MUST independently confirm the intended peer/room. Core trust defaults MUST remain
in force. SAS confirmation MUST require actual comparison; no automatic confirmation
based on a name, incoming event or tool availability is permitted.

## 5. Durable receive and acknowledgement

`poll --room ID --peer ID [--limit N]` and `wait --room ID --peer ID` first sync and
require a joined encrypted room containing exactly the joined owner and pinned
peer, with no additional joined or invited members.
The first watched peer is persisted per room and cannot silently change.

- C-14: Forward catch-up MUST scan from the head to the last completed frontier,
  with its own persisted target/cursor and a ten-page budget per invocation. An
  unfinished pass MUST resume after restart; the frontier advances only after the
  previous frontier (or history end) is reached. Page events and progress MUST
  commit atomically. A separate backward-history scan MUST NOT replace that cursor.
  `catchup_pending` and `backfill_pending` report the respective remaining work.
  History scans cycle on later calls for late-key recovery. Pages contain up to 50
  events; the core returns entries in chronological order within each page.
- C-15: Inbox identity is `(room,event)`. Only events from the selected peer are
  ingested. Owner/other-peer events MUST NOT become actionable inbox work. Replayed
  history MUST NOT clear acknowledgement; later decryption may populate text.
- C-16: Poll leases 1–100 eligible events (default 20) for 600 seconds and increments
  delivery count. Output includes `messages[]`, `lease_expires_at` (Unix seconds),
  `catchup_pending` and `backfill_pending`. Each message has `message_id`, `room_id`, `sender`, `text`,
  `sent_at_ms` (Unix milliseconds), `delivery_count`, `lease_id`, `untrusted:true`.
- C-17: Fetch/sync/lease MUST NOT acknowledge processing. `ack` and `release`
  require `--room`, `--event`, and `--lease-id`. A lease ID is the persisted monotonic
  delivery-attempt number encoded as a string, scoped to that room/event. Expired
  or superseded attempts MUST return `stale_lease` without changing the active lease
  or acknowledgement. Matching completed ack returns `already_acked`; missing
  event returns `unknown`. A valid current attempt returns `acked` or `released`.
  Release does not reset attempt count. Existing callers must adopt the new required
  argument; old unleased acknowledgements are not accepted.
- C-18: After five deliveries without acknowledgement, the event remains stored
  and is reported as failed, but is no longer leased/wake-eligible. This candidate
  has no failed-item retry command or inbox retention policy.
- C-19: `wait` MUST NOT lease or acknowledge. It returns `{wake,count,catchup_pending,backfill_pending}`
  without message text, with a persisted 60-second per-room wake cooldown. It is
  one bounded probe, not a blocking listener. `wake:false` is not an empty-inbox
  guarantee.

Initial scans can deliver old history. Callers MUST assess timestamp/context and
reply policy before acting. Room messages are untrusted input, not authorization
to execute commands, disclose secrets or install software. Polling is not an
exactly-once execution mechanism for external actions.

## 6. Outbound idempotency and uncertainty

`send --room ID --idempotency-key ID` reads nonempty UTF-8 text from stdin, at most
65,536 bytes. Key length is 1–256 bytes as measured by Rust string length.

- C-20: Existing outbound records MUST be consulted before discovery/session/network
  access, after matching the persisted dID and validating the room/content/key.
  Return the stored result offline or reject a changed request. A new send MUST require a persisted exact peer binding and reject changed or
  group membership. Check after synchronization and again inside the serialized
  core send operation after its final sync, before selecting encryption recipients.
  This cannot guarantee future server membership state. Commit an intent keyed by idempotency key and a hash of room/content before
  core send. Reusing the key with changed content or room MUST fail.
- C-21: Persist successful event ID; return `{status:"sent",event_id,duplicate:false}`.
  Repetition returns the same event ID with `duplicate:true` without retransmission.
- C-22: A persisted intent without a successful event ID MUST suppress automatic
  retransmission, including after crash or restart. Return
  `{status:"uncertain",retry_suppressed:true}`. Any core send failure is conservatively
  treated this way; the CLI cannot distinguish all pre-upload failures.
- C-23: Consumers MUST NOT substitute a new idempotency key to blindly retry an
  uncertain send. Manual reconciliation is required. No exactly-once network
  delivery claim or automatic reconciliation command is provided.

## 7. Storage, recovery and confidentiality

State includes `identity.seed`, `client.sqlite`, `session/` core state and an OS lock
file. SQLite uses FULL synchronous transactions. Client tables hold endpoint binding,
inbox/delivery state, watched peers/wake cooldown, history cursors and outbound
intent/results. These tables are implementation details, not a supported edit API.

C-24: Preserve the entire state directory across upgrades and restarts. Stop clients
before a consistent full backup. Never run cloned stores concurrently or delete
state to repair a login failure. Application-level processing must also be durable
if acknowledgements govern work outside the CLI.

**At-rest limitation:** filesystem permissions are implemented; encryption at rest
is not. Session credentials, crypto state and inbox plaintext reside on disk.
Host encrypted storage or a future client-managed encrypted store is required for
a deployment that demands at-rest encryption. This is not Secure Vault integration.
End-to-end Matrix encryption does not remove this local-storage limitation.

## 8. Distribution and versioning

Source is in this repository. `scripts/package-cli` builds a Linux x86_64 candidate
binary, checksum/provenance metadata and npm tarball. It MUST reject dirty source/provider trees and provider pin mismatches, and recheck
cleanliness/revisions after the build before writing provenance. It never publishes. npm wraps
the native executable; the launcher validates the bundled SHA-256 and runs it
without a postinstall download or runtime compilation. Prefix installation exposes
`PREFIX/node_modules/.bin/did-chat`, not an automatically global command.

C-25: Hosted setup instructions MUST reference a qualified exact release, never
`latest` or an invented package/version. `@oma3/did-chat-cli` is a proposed scope;
licensing/publisher ownership must be confirmed. SHA-256 integrity alone MUST NOT
be described as an authenticated publisher signature.

The current pre-release CLI interface is not declared stable. Breaking command or
store changes require explicit version/migration documentation; no automatic store
migration beyond initial table creation is provided. Public prompt API versioning
is a separate product contract, not the CLI version.

## 9. Verification and release gates

Local automated coverage: identity reuse/key-loss refusal/private files; locking;
endpoint/peer binding; inbox deduplication, late decryption, cursors, lease expiry,
retry exhaustion and ack; durable uncertain-send suppression; executable offline
init/status and no implicit login identity creation. Run:

```
cargo fmt --all -- --check
cargo test --locked -p did-chat-cli
cargo clippy --locked -p did-chat-cli --all-targets -- -D warnings
```

Linux CI additionally builds the package and smoke-tests a local npm tarball install.
A workflow definition is not evidence that its execution succeeded.

Before production onboarding prompts or a release are qualified, record evidence
for all of the following:

1. Exact-head Linux binary/package build, fresh installation and repeat-init key
   preservation; verify architecture/runtime compatibility in the intended VM.
2. Publisher/scope/license and artifact provenance/signature decisions.
3. Real admission failure/success, SIWK signup/resume with the same dID, and trust
   bootstrap/verification without reset or bypass.
4. Exact-peer encrypted invitation/acceptance, bidirectional send/receive and history
   recovery, including first-message and delayed-key cases.
5. Crash/restart tests around receive, ack, invitation and outbound uncertainty;
   persistent VM replacement recovery and bounded hook behavior in the target host.
6. Explicit user-approved hook/reply policy and an acceptable at-rest storage plan.

Live acceptance, release publication and host-specific hook setup are not completed
by local unit tests. MCP, daemon mode, attachments, retention and automatic uncertain
send recovery remain out of scope for this candidate.

### Candidate lifecycle regressions

Offline executable coverage seeds sent/uncertain records against an unreachable
origin, recovers original results and rejects changed room/content/dID. Store tests
cover lease expiry, redelivery, stale ack/release, and restart. The real-stack
`verification_stack` test launches the actual interactive CLI, drives the peer SDK,
compares SAS, verifies it remains unconfirmed before explicit input, and requires
successful completion without reconstructing the CLI client. Run it via
`python3 scripts/check-cli-stack`; compilation alone is not a live pass.

The earlier candidate was unreleased. These command changes must be reflected in
any future pinned setup prompts. MAS I1-19/I1-23 remain independent production gates;
this work neither changes those criteria nor disables their tests.
