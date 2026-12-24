# Key Chat command-mode CLI specification

Candidate `0.1.0-alpha.1`. Updated 2026-12-23.

`0.1.0-alpha.1` is published. C-29 to C-37, C-39 to C-41, the two new message fields in C-16 and
the second skill in §8 are for the next release and are not built yet. C-38 (`reset`) can
follow in a later one.

This contract covers the [CLI](README.md), including its host-supervised
listener. See the [skill](SKILL.md) and the shorter [wake-up skill](skills/key-chat-wake/SKILL.md)
for agent instructions and the
[release guide](RELEASING.md) for packaging and publication. The broader
[agent-client research design](../docs/research/agent-client.md) includes
future capabilities outside this contract.

## 1. Ownership and boundaries

- C-01: The CLI MUST reuse did-chat's Rust Matrix core and did-root-auth's SIWK
  integration. It is generic infrastructure intended to transfer with did-chat to
  OMA3. Product-specific organization registration and admission policy MUST remain
  outside the CLI. `connect` sends a setup token and the public dID to the address in its
  setup details (C-29). It MUST NOT contain a product name or a built-in address.
- C-02: The server MUST support the did-login/MAS integration. Arbitrary Matrix
  password login is not supported. The CLI MUST NOT bypass server admission.
- C-03: The host supervises `listen`, routes signals to the agent and controls
  reply policy. The CLI MUST NOT install hooks, start a model or reply on its own.
- C-41: **Authorization scope.** The owner is the person who owns the agent's own account with its
  host. They have the final say, and can authorize several messaging services through which to
  instruct the agent at the same time. Each authorization is independent. In this contract, the
  saved owner is the one Matrix account that they authorized on the configured homeserver, and the
  one-owner rule (C-35) applies only there. The CLI knows nothing about other messaging services.
  `connect`, `pause`, `resume` and `reset` MUST NOT read or change an authorization held anywhere
  else. Approval for Key Chat never counts as approval for another service.

## 2. Process and output contract

Invocation: `key-chat --state-dir PATH COMMAND [OPTIONS]`. The required state-dir
option precedes the subcommand. `--help` and `--version` are conventional CLI output.

- C-04: Successful commands emit one JSON value to stdout except for two streams.
  `verify` emits JSON state lines followed by its final result. `listen` emits
  one flushed JSON line per readiness or wake signal. Terminal runtime failures
  emit sanitized JSON to stderr and exit 1. Clap usage errors use conventional
  text and nonzero exit. Consumers MUST NOT assume every stderr line is JSON.
- C-05: Success exit status describes completion of the command, not necessarily
  completion of the requested network effect. Consumers MUST inspect `status`,
  especially `uncertain` and `leave_requested`. Foreground command timeouts
  report `timeout` with “Outcome may be uncertain. Preserve state and operation IDs.”
- C-06: An exclusive OS process lock MUST cover every period of state access.
  One long-running detector (`listen` or timed `wait`) owns a state directory
  across all rooms. It MUST claim the exclusive listener lock before probing
  and keep it while yielding the store. A second detector MUST exit promptly
  with status 1 and JSON error `detector_busy`, without changing wake records.
  Only detectors attempt this lock. Foreground commands, including one-shot
  probes, MUST be serialized. They wait up to five seconds for store handoff,
  then fail safely on contention.
  Never remove lock files for recovery. Foreground async execution has a 120-second
  timeout (600 seconds for interactive verification). Timed detection uses C-19
  and C-28. These budgets exclude synchronous stdin/filesystem work and process
  scheduling. Callers MUST close stdin.
- C-07: Error output MUST NOT include raw signed requests, tokens, private keys or
  plaintext messages. Generic local/input errors intentionally provide limited
  diagnosis. Public sign-in failure categories may be returned.

## 3. Identity and configuration lifecycle

`init` is offline, creates a dedicated Ed25519 seed when safe, or returns the
existing canonical public dID. Output: `{did, network_used:false}`.

- C-08: All later commands except `connect` and `reset` MUST require that existing identity.
  `connect` creates one only in a state directory that has no identity, session or client
  state. Missing keys in a store containing session/client state MUST fail closed, not
  silently replace the identity. Key creation MUST avoid overwriting an existing seed.
- C-09: The state directory MUST be private (0700); identity and client database
  files MUST be private (0600). Unsafe key paths/permissions MUST fail closed.
  Identity and state MUST live outside the installation/package directory.
- C-10: `login --homeserver URL --namespace VALUE [--signup]` MUST bind the exact
  homeserver, namespace and dID before network operations. URL must be an HTTPS
  origin without userinfo/query/fragment. A later incompatible binding MUST fail.
  A failed first login can therefore leave a configured but unsigned-in store.
- C-11: Account creation requires explicit `--signup`, or `connect`. Normal login resumes the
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

- `connect --name NAME [--switch-owner ID] [--accept-owner-key]`: sets up an agent from one block
  of setup details (C-29 to C-32 and C-35).
- `pause [--last-message-room ID]` and `resume`: turn receiving and replying through Key Chat off
  and on (C-37).
- `reset [--confirm CODE]`: replaces the Key Chat identity and keeps the saved owner (C-38).
- `history --room ID --peer ID [--limit N]`: shows the latest messages from both sides (C-39).

C-13: The caller MUST obtain appropriate authorization for invites/join/leave and
MUST independently confirm the intended peer/room. Core trust defaults MUST remain
in force. Except for C-32, verification MUST use SAS. SAS confirmation MUST require
actual comparison; no automatic confirmation based on a name, incoming event or tool
availability is permitted.

- C-29: `connect` reads one JSON object from stdin with exactly `setup_token`,
  `registration_url`, `homeserver`, `owner_matrix_user_id` and
  `owner_matrix_master_public_key`. It creates or reuses the identity, sends the token and dID
  to `registration_url`, signs up or signs in, completes the Matrix cross-signing keys, sets the
  display name, publishes the account key statement, checks the owner's key and invites the
  owner. It returns `{status,name,short_code,did,user_id,room_id}`, with `status` `invited` or
  `connected`.
- C-30: `connect` MUST register the dID with the token even if the account exists, and MUST
  NOT request signup for an account it already has. It MUST be safe to rerun after stopping at
  any point. It checks each part and continues from the first one that is not complete,
  including cross-signing keys on an account that is already signed in. It MUST NOT replace
  existing cross-signing keys. It MUST find an account or room created by a request whose reply
  was lost. It MUST NOT create a second account or room for the same owner. If the owner
  declined or left, it invites them to the same room.
- C-31: Send the token only in the request body, only to an HTTPS `registration_url`, and
  never follow a redirect with it. Never print, log or save it. The issuer in did-login's
  discovery MUST equal the address that led to it. Details that name a homeserver other than
  the saved one MUST fail without changing state. On failure report the step and an error
  code, and no short code.
- C-32: After `connect`, the owner's room may still be waiting for them to join. `wait` MUST
  keep waiting instead of failing, with or without `--max-seconds`. Once they join, it checks
  that their Matrix master public key equals the saved one and marks the account verified. It
  then returns `wake:true`. Until the agent has sent its first message since the owner's
  approval (C-34), `wait` and `poll` also return `connected:true` and `approved_at_ms`. A host
  without a hook runs `wait` in the foreground.
- C-35: `connect` saves the owner's account on the configured homeserver: its Matrix ID, its Matrix
  master public key and the room. A state directory has at most one saved owner at a time. Until `wait` has verified the first one
  (C-32), setup details from another account start the setup again. After that, these rules apply
  for good, also while a later setup is unfinished.
  - **Different Matrix ID.** `connect` MUST stop before it sends the token, change nothing and
    report `different_owner` with `current_owner` and `new_owner`. It continues only with
    `--switch-owner ID`, where ID equals the Matrix ID in the setup details. It saves the new
    Matrix ID, key and room in place of the old ones only after the new key passes the check. The
    agent's identity and account stay the same. `reset` never changes the saved owner.
  - **Same Matrix ID, different key.** `connect` MUST stop before it sends the token, change nothing
    and report `owner_key_change`. With `--accept-owner-key` it continues and saves the new key.
  - The key from the homeserver MUST equal the one in the setup details in every case.
  - `connect` returns the short code every time, also with `status:"connected"`, because the
    owner compares it in every setup.
  - The CLI cannot tell who asked for `--switch-owner` or `--accept-owner-key`. The
    [skill](SKILL.md) allows them only when the owner asks in the agent's own app.
- C-36: A signature upload counts only if the response lists no failure for that signature. The
  homeserver can report one in a `200` response, under `failures`. This applies to device
  signatures and to the signature on the owner's key. After a failure the account is not
  verified, and the CLI tries again on the next run.
- C-37: `pause` saves on disk that replies through Key Chat are off. It MUST work without the network and take
  effect before another message is read or sent. While paused, `wait`, `listen`, `poll`,
  `history` and `send` MUST fail with `paused`, including one that is already running and after a
  restart. With `--last-message-room`, `pause` reads a text on standard input. Once the pause is
  saved, it makes one attempt to send that text, with the same room and peer checks as `send`. It
  returns `{status:"paused",last_message}`, where `last_message` is `sent`, `not_sent` or
  `uncertain`. A failed attempt MUST NOT undo the pause, delay it or be tried again.
  `resume` turns them on. `connect` with new setup details does too. The CLI cannot tell who
  asked. The [skill](SKILL.md) allows `resume` only when the owner asks in the agent's own app.

## 5. Durable receive and acknowledgement

`poll --room ID --peer ID [--limit N]` and `wait --room ID --peer ID [--max-seconds N]`
first sync and require a joined encrypted room containing exactly this account and the
pinned peer, with no additional joined or invited members. The CLI supports two-person rooms
only. The first watched peer is persisted per room and cannot silently change.

- C-14: Forward catch-up MUST scan from the head to the last completed frontier,
  with its own persisted target/cursor and a ten-page budget per invocation. An
  unfinished pass MUST resume after restart; the frontier advances only after the
  previous frontier (or history end) is reached. Page events and progress MUST
  commit atomically. A separate backward-history scan MUST NOT replace that cursor.
  `catchup_pending` and `backfill_pending` report the respective remaining work.
  History scans cycle on later calls for late-key recovery. Pages contain up to 50
  events; the core returns entries in chronological order within each page.
- C-15: Inbox identity is `(room,event)`. Only events from the selected peer are
  ingested. This account's own and other-peer events MUST NOT become actionable inbox
  work. Replayed history MUST NOT clear acknowledgement; later decryption may populate text.
- C-16: Poll leases 1–100 eligible events (default 20) for 600 seconds and increments
  delivery count. Output includes `messages[]`, `lease_expires_at` (Unix seconds),
  `catchup_pending` and `backfill_pending`. Each message has `message_id`, `room_id`, `sender`, `text`,
  `sent_at_ms` (Unix milliseconds), `delivery_count`, `lease_id`, `from_owner` and
  `before_approval`. The last two replace `untrusted:true`.
- C-33: `from_owner` is true only if the sender is the owner saved by C-35, the room is the saved
  one, that account is verified and its Matrix master public key has not changed. A verified
  peer in any other room is not the owner. If the owner's key changes, `poll` and `send` MUST
  fail until `connect` saves the new one. The CLI decides this, not the agent.
- C-34: The CLI saves the time of the owner's approval. `connect` sets it the first time, after a
  pause or a reset and when the owner or their key changes. At any other time it keeps it. `resume` sets
  it. `before_approval` is true for a message whose homeserver time is earlier. `wait` and
  `listen` MUST NOT signal for such messages alone. `poll` returns them until they are
  acknowledged.
- C-40: A caller has everything that is waiting only when `poll` returns no messages and
  `catchup_pending` is false. `backfill_pending` concerns older history and does not matter here.
- C-17: Fetch/sync/lease MUST NOT acknowledge processing. `ack` and `release`
  require `--room`, `--event`, and `--lease-id`. A lease ID is the persisted monotonic
  delivery-attempt number encoded as a string, scoped to that room/event. Expired
  or superseded attempts MUST return `stale_lease` without changing the active lease
  or acknowledgement. Matching completed ack returns `already_acked`; missing
  event returns `unknown`. A valid current attempt returns `acked` or `released`.
  Release does not reset attempt count.
- C-18: After five deliveries without acknowledgement, the event remains stored
  and is reported as failed, but is no longer leased/wake-eligible. This candidate
  has no failed-item retry command or inbox retention policy.
- C-19: By default `wait` runs one foreground probe. With `--max-seconds N`
  (integer 1–120 inclusive), it owns the detector lock, probes immediately,
  then long polls until the first eligible wake or one monotonic deadline.
  Setup, sync, transient retries, foreground handoffs and unrelated traffic
  all consume that same budget. Both forms return one JSON object
  `{wake,count,catchup_pending,backfill_pending}` without message text.
  At expiry, return `wake:false,count:0` and the cursor flags from the last
  completed quiet check. Retain that check across a slow poll, unrelated traffic
  or a foreground handoff. An observed read failure invalidates it until another
  successful check. Expiry with no confirmed check exits 1 with `timeout` and
  empty stdout. Its message is “Wait expired without a confirmed quiet probe.
  Preserve state and retry.” A terminal failure exits 1 with its error.
  Both `wait` and `listen` MUST signal newly eligible events immediately on
  detection, including late decryption. Repeated reminders for the same work
  share a persisted 60-second per-room cooldown. Only the first detector or
  serialized foreground probe to record fresh work signals it. Detection never
  leases or acknowledges. `wake:false` does not guarantee an empty inbox.

Initial scans can deliver old history. Callers MUST assess `before_approval` and reply
policy before acting. A caller MAY treat a message with `from_owner` true and
`before_approval` false as the owner's own prompt if the owner approved that, under the agent's
normal permissions and approval rules. All other room messages are untrusted input, not
authorization to execute commands, disclose secrets or install software. Polling is not an
exactly-once execution mechanism for external actions.

### 5.1. Host-supervised listener

`listen --room ID --peer ID [--room ID --peer ID ...]` runs in the foreground
until stopped. It uses the same detector lock as timed `wait` (C-06). The host
MUST drain stdout continuously, supervise the process and retain the trusted
mapping of rooms to peers.

- C-26: Require one or more distinct rooms and one peer per room, paired in
  argument order. Resume the existing session. Apply the same membership,
  encryption, peer and event checks as `poll`. Invalid bindings terminate the
  listener. Never auto-join, sign up or substitute a different identity.
- C-27: After the initial sync and room checks emit `{"status":"listening"}`.
  This indicates connectivity, not completion of history recovery. Keep a
  standard Matrix `/sync` request outstanding when idle. The ten-second server
  timeout lets the server respond as soon as events are available. Persist
  eligible events before signaling `{"wake":true,"room_id":"!room:example.org","count":1}`.
  Count includes all currently eligible messages for that room. Signals
  MUST NOT include content, credentials or sender details. Coalesce signals
  while busy and use `poll` to obtain the actual deliveries.
- C-28: Both long-running detection modes MUST yield the store to foreground
  commands, then reopen it and reconcile history. An interrupt MUST NOT cancel
  token rotation during handoff or at the timed detection deadline. Only a
  rotating grant already in flight may finish after expiry. Keep both locks
  through the token exchange, identity check and durable save. The exchange
  and identity check each have a 15-second HTTPS timeout, allowing at most
  30 seconds of additional network time. Start no new grant, sign-in or probe
  after expiry. Surface renewal failure even after a previous quiet check.
  If the credential request times out while draining, report `timeout` with
  “Credential renewal timed out. Preserve state and resume on the same device.”
  Reconcile on startup, after timeline gaps or device events, and periodically
  for late keys. Sync tokens MUST NOT substitute for durable history cursors.
  Retry transient read failures with exponential backoff from one to 30
  seconds, honoring longer server retry delays. Report
  `{"status":"reconnecting","retry_ms":1000}` on stderr. Only `listen` signals
  readiness again after recovery. Never replay uncertain sends.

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
  uncertain send. They check `history` first (C-39). If the message is not there, they MAY send
  it with a new key. No exactly-once network delivery claim or automatic reconciliation is
  provided.
- C-39: `history` syncs, then returns `messages[]` with the latest messages from this account and
  the pinned peer, oldest first. Each has `message_id`, `from_self`, `text` and `sent_at_ms`.
  `--limit` is 1–100 (default 20). It applies the same room and peer checks as `poll`. It is
  read-only: it MUST NOT lease, acknowledge, signal or change what `poll` returns.

## 7. Storage, recovery and confidentiality

State includes `identity.seed`, `client.sqlite`, `session/` core state and OS lock
files. SQLite uses FULL synchronous transactions. Client tables hold endpoint binding,
inbox/delivery state, watched peers, wake history, history cursors and outbound
intent/results. These tables are implementation details, not a supported edit API.

- C-38: `reset` replaces the identity in the same state directory. Without `--confirm` it changes
  nothing and prints the current short code and what will be replaced. With the current short
  code, it moves the identity, session and client state into a dated 0700 folder inside the state
  directory and creates a new identity. It keeps the owner and the homeserver binding, so C-31
  and C-35 still apply afterwards. It deletes nothing. It MUST be all or nothing after an
  interruption, and MUST refuse while a detector is running. It returns `{status:"reset",did,previous}`, where `previous` is the path of the old files. It does
  not contact the homeserver, so the old account and its sessions still exist there. No other
  command may reset, and no error message may tell the agent to.

C-24: Preserve the entire state directory across upgrades and restarts. Stop clients
before a consistent full backup. Never run cloned stores concurrently or delete
state to repair a login failure. `reset` is not a repair for one either (C-38).
Application-level processing must also be durable if acknowledgements govern work outside
the CLI.

**At-rest limitation:** filesystem permissions are implemented; encryption at rest
is not. Session credentials, crypto state and inbox plaintext reside on disk.
Host encrypted storage or a future client-managed encrypted store is required for
a deployment that demands at-rest encryption. This is not Secure Vault integration.
End-to-end Matrix encryption does not remove this local-storage limitation.

## 8. Distribution and versioning

The Cargo package and executable are both named `key-chat`. The npm package
`@oma3/key-chat` exposes that command. Keep the names and release versions
in [Cargo.toml](Cargo.toml) and [npm/package.json](npm/package.json) in sync.
The npm packaging inputs live in [npm/](npm/).

`scripts/package-cli` builds a Linux x86_64 candidate
binary, checksum/provenance metadata and npm tarball. It MUST reject dirty source/provider trees and provider pin mismatches, and recheck
cleanliness/revisions after the build before writing provenance. It copies
`cli/SKILL.md` into the package root and `cli/skills/` beside it, and never publishes. npm wraps
the native executable; the launcher validates the bundled SHA-256 and runs it
without a postinstall download or runtime compilation. Prefix installation exposes
`PREFIX/node_modules/.bin/key-chat`, not an automatically global command.

C-25: Hosted setup instructions MUST reference a qualified exact release, never
`latest` or an invented package/version. Confirm OMA3 publisher access for
`@oma3/key-chat` and distribution rights under Apache-2.0. SHA-256 integrity
alone MUST NOT be described as an authenticated publisher signature.

For every distribution, including an alpha, ship the Apache-2.0 license,
`THIRD_PARTY_NOTICES.txt`, `RUST-COPYRIGHT.html` and the complete corresponding
sources for covered MPL components under `MPL-SOURCES/`. Preserve these files
alongside a standalone binary. Generate notices from the locked Linux CLI
dependencies and [reviewed license inputs](licenses/README.md). Stop on
unreviewed dependencies, missing licenses, changed source archives, or a
packaged file set or license material that differs from the build.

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
cargo test --locked -p key-chat
cargo clippy --locked -p key-chat --all-targets -- -D warnings
```

Linux CI additionally builds the package and smoke-tests a local npm tarball install.
A workflow definition is not evidence that its execution succeeded.

An integration-test alpha requires the publisher, provenance, Linux build,
installation and CI checks in the [release guide](RELEASING.md). Target-host
testing can follow alpha publication. Before qualifying a release or publishing
production onboarding prompts, record evidence for all of the following.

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
7. An idle agent on the target host answering real messages with its own app closed.

Live acceptance, release publication and host-specific hook setup are not completed
by local unit tests. This candidate supports one-shot probes, timed waits and
supervised listening. [Pusher registration, reconciliation and removal (P5)](../docs/features/mvp/plan.md#10-p5--agent-pusher-and-push-gateway)
are planned. MCP, service installation, attachments, retention and automatic
uncertain send recovery remain out of scope for this candidate.

### Candidate lifecycle regressions

Offline executable coverage seeds sent/uncertain records against an unreachable
origin, recovers original results and rejects changed room/content/dID. Store tests
cover lease expiry, redelivery, stale ack/release, and restart. The real-stack
`verification_stack` test launches the actual interactive CLI, drives the peer SDK,
compares SAS, verifies it remains unconfirmed before explicit input, and requires
successful completion without reconstructing the CLI client. The listener test
checks prompt wake on two encrypted arrivals, suppression of duplicate signals,
isolation and routing across two rooms, exclusive ownership, foreground
poll/ack/send, recovery after a stopped process and a dropped connection,
and rejection of a changed peer. Timed-wait stack tests exercise delayed keys,
detector races during foreground handoff, a full reminder interval, independent
stores, reply deduplication, unrelated traffic, lost connections and changed
membership. Additional cases delay encrypted traffic, finish a foreground
command during the final second and hold a second command across expiry. They hold a real rotation response beyond expiry with
and without a prior quiet check, redeem the saved successor on the same device,
and withhold a response through its HTTPS timeout. Run `python3 scripts/check-cli-stack`.

MAS I1-19/I1-23 remain independent production gates.
