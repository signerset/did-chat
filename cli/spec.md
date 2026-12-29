# Key Chat command-mode CLI specification

Local candidate `0.1.0-alpha.2`. Updated 2026-12-28.

The published `0.1.0-alpha.1` lacks the setup and owner commands. The local candidate adds
C-29 through C-45, the C-16 message fields and the installed wake-up skill. C-38 is an
independent offline operation. Package qualification and host acceptance remain open.
This candidate uses 12-character codes and an account-wide owner pin. It watches all
shared encrypted rooms, supports a one-way greeting before join and handles transient
detector failures. The host controls background replies by installing or removing its hook.
`connect` with a setup token is the only way to add an agent. Other members can wake the agent with an exact Matrix user mention (C-43).
The candidate implements C-44 recovery and C-45 notices. See the MVP plan for local evidence and outstanding checks.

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
  `connect` and `reset` MUST NOT read or change an authorization held anywhere
  else. Approval for Key Chat never counts as approval for another service.

## 2. Process and output contract

Invocation: `key-chat --state-dir PATH COMMAND [OPTIONS]`. The required state-dir
option precedes the subcommand. `--help` and `--version` are conventional CLI output.

- C-04: Successful commands emit one JSON value to stdout, except `listen`. It emits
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
  then fail safely on contention. While a detector renews its session they wait until that is done,
  up to 30 seconds more. The renewal handoff ends only after the detector releases the store.
  Recheck the store lock before declaring contention. Every command reports a store that stays busy as `state_busy_retry_later`
  with `retryable: true`.
  Never remove lock files for recovery. Foreground async execution has a 120-second
  timeout except for `connect`, which allows up to 600 seconds for registration, fresh sign-in,
  key publication and invitation on a slow server. Timed detection uses C-19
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
- C-10: `login --homeserver URL --namespace VALUE` signs in again to the account that
  `connect` created, with the same identity. It MUST bind the exact homeserver, namespace and
  dID before network operations. URL must be an HTTPS origin without userinfo/query/fragment.
  An incompatible binding MUST fail.
- C-11: Only `connect` creates an account. It needs a setup token (C-29). `login` MUST NOT
  sign up. If the identity has no account, it fails and changes nothing on the server.
- C-12: `status` is local and reports `{did,configured,inbox}`. `configured` MUST
  NOT be interpreted as admission, active session or connected-peer confirmation.
  `inbox.undecryptable` counts unacknowledged messages without a readable body, including
  those still waiting for keys (C-45). Acknowledging a notice removes it from this count.

## 4. Room and setup operations

- `rooms`: synchronizes then returns `rooms[]` with `room_id`, `name`, `membership`
  and `encryption`. Enum strings currently follow core Debug casing.
- `invite --peer ID --operation-id ID`: delegates encrypted retry-safe DM creation
  to `create_dm_once`; returns `{did,user_id,room_id,invited}`. Persist/reuse the
  operation ID after uncertainty. A returned room is not proof of peer acceptance.
- `join --room ID`: explicit acceptance, returns `{room_id,status:"joined"}`.
- `leave --room ID`: returns `{room_id,status:"leave_requested"}`; subsequent
  membership synchronization is required to confirm the effect.

- `connect --name NAME [--switch-owner ID] [--accept-owner-key]`: sets up an agent from one block
  of setup details (C-29 to C-32 and C-35).
- `reset [--confirm CODE]`: replaces the Key Chat identity and keeps the saved owner (C-38).
- `history --room ID [--peer ID] [--limit N]`: shows the latest messages in a room (C-39).

C-13: The caller MUST obtain appropriate authorization for invites/join/leave and
MUST independently confirm the intended peer/room. C-42 defines the only automatic join. Core trust defaults MUST remain
in force. The CLI marks only the saved owner's account as verified, after the key check in C-32.
It MUST NOT mark any other account as verified, or accept a name or an incoming event as proof.

- C-29: `connect` reads one JSON object from stdin with exactly `setup_token`,
  `registration_url`, `homeserver`, `owner_matrix_user_id` and
  `owner_matrix_master_public_key` (32 bytes of standard unpadded base64). The token is 32
  bytes of unpadded base64url. Refuse input over 8 KiB. The CLI creates or reuses the
  identity, checks the saved owner and deployment, validates discovery, sends the token and dID
  to `registration_url`, signs up or signs in, completes the Matrix cross-signing keys,
  publishes the account key statement, sets the display name, checks the owner's key and invites the
  owner. It returns `{status,name,short_code,did,user_id,room_id}`, with `status` `invited` or
  `connected`. The short code and the account key statement are defined for every account in
  [did-chat §8.5](../docs/features/mvp/spec.md#85-short-codes). `connect` MUST NOT invite the owner
  until the homeserver has accepted the statement, because their app cannot check the agent
  without it. No other command waits for the statement.
  Persist the homeserver, namespace, identity and discovered issuer before the first
  registration request. A failed or unconfirmed registration keeps that deployment
  binding. A new token for the same deployment can resume setup. A token for a
  different deployment cannot move that identity.
- C-30: `connect` MUST register the dID with the token even if the account exists, and MUST
  NOT request signup for an account it already has. It MUST be safe to rerun after stopping at
  any point. It checks each part and continues from the first one that is not complete,
  including cross-signing keys on an account that is already signed in. It MUST NOT replace
  existing cross-signing keys. It MUST find an account or room created by a request whose reply
  was lost, and MUST NOT create a second account.
  - **Which room.** `connect` uses a room of the owner's (C-42) with no other member, or one with
    an open invitation to them. If there are several, it uses the one with the latest message. If
    there is none, it creates one. Rooms with other members, rooms that either side has left and
    invitations that the owner declined do not count and MUST NOT make `connect` fail, however
    many there are.
  - **After a failed creation.** `connect` reports the failure with any retry delay, and the next
    `connect` MUST be able to create the room. After a `4xx`, `429` included, nothing was created.
    After a lost reply or a `5xx`, that is not certain, so the next `connect` syncs first and
    creates a room only if it finds none.
- C-31: Send the token only in the request body, only to an HTTPS `registration_url`, and
  never follow a redirect with it. Never print, log or save it. The issuer in did-login's
  discovery MUST equal the address that led to it. Details that name a homeserver other than
  the saved one MUST fail without changing state. On failure report the step and an error
  code, and no short code.
- C-32: After `connect`, the owner's room may still be waiting for them to join. `wait` MUST
  keep waiting for this invitation until join or deadline. Until verified, a plain
  `wait` uses the timed detector with a single 120-second deadline from command entry.
  Only the detector decides expiry (C-19), including the renewal allowance (C-28). A
  confirmed quiet check returns `wake:false` even when the owner has yet to join. The hook repeats quiet waits
  and `listen` stays active. Once they join, the first `wait`, `listen` or `poll` to see it checks
  that their Matrix master public key equals the saved one and marks the account verified.
  A scheduled `wait --max-seconds 120` may be the first command to see the owner join. Both forms
  probe the newest messages under the verified key without advancing the history cursor. After
  a quiet verification the timed hook continues to its deadline and reconciles the other pages
  on its next scan. Joining and verification MUST NOT signal a wake. Only a message does. A host
  without a hook needs only `poll`.
  If the owner declines before their account has ever been verified, `wait` and `listen` fail with
  `invitation_declined`. The hook stops on that error. The next `connect` creates a new room.
- C-35: `connect` saves the owner's account on the configured homeserver: its Matrix ID and its
  Matrix master public key. A state directory has at most one saved owner at a time, and any number
  of chats with them (C-42). Until the first one is verified
  (C-32), setup details from another account start the setup again. After that, these rules apply
  for good, also while a later setup is unfinished.
  - **Different Matrix ID.** `connect` MUST stop before it sends the token, change nothing and
    report `different_owner` with `current_owner` and `new_owner`. It continues only with
    `--switch-owner ID`, where ID equals the Matrix ID in the setup details. It saves the new
    Matrix ID and key in place of the old ones only after the new key passes the check. The
    agent's identity and account stay the same. `reset` never changes the saved owner. A switch
    asks nothing of the old account, so it also works when that account is closed or gone.
  - **Same Matrix ID, different key.** `connect` MUST stop before it sends the token, change nothing
    and report `owner_key_change`. With `--accept-owner-key` it continues and saves the new key.
  - **The owner's new phone.** An owner who recovers their account on another phone keeps the same
    Matrix ID and master public key. The saved owner still matches, so the CLI does nothing.
  - The key from the homeserver MUST equal the one in the setup details in every case.
  - `connect` returns the short code every time, also with `status:"connected"`, because the
    owner compares it in every setup.
  - The CLI cannot tell who asked for `--switch-owner` or `--accept-owner-key`. The
    [skill](SKILL.md) allows them only when the owner asks in the agent's own app.
- C-36: A signature upload counts only if the response lists no failure for that signature. The
  homeserver can report one in a `200` response, under `failures`. This applies to device
  signatures and to the signature on the owner's key. After a failure the account is not
  verified, and the CLI tries again on the next run.
- C-42: **The owner's chats.** They are all the encrypted rooms on the configured homeserver that
  this account and the saved owner have both joined, with or without other members. There can be
  several at once, and the owner can start more at any time.
  - **Coverage.** Without `--room` and `--peer`, `wait`, `listen` and `poll` cover all of them,
    including rooms that start while a detector is running. Before an owner is saved, both flags are
    required. With the flags, a command covers only the rooms named.
  - **Separate records.** Cursors, inbox state, leases, acknowledgements and outbound records are
    kept for each room. Work waiting in one room MUST NOT hide or delay another's for good.
  - **Automatic join.** `wait`, `listen` and `poll` accept an invitation only if the sender is the
    saved owner, that account is verified and its Matrix master public key has not changed. If the
    room then turns out to be unencrypted, they leave it and read nothing from it. If leaving
    fails, they save that and try again until it succeeds, also after a restart. Until then they
    neither read nor send there. They never accept any other invitation.
  - **One room's problem stays in that room.** An invitation that cannot be joined, a room that
    cannot be left and a room that cannot be read MUST NOT stop or delay the owner's other chats. A
    changed owner key is different. It stops all of them (C-33).
    - **What counts.** A room cannot be read if its request is refused, gets no answer or gets an
      unusable one, such as broken JSON, a redirect or a web page. Only an answer that says that the
      session has ended concerns the whole account.
    - **No error for one room.** Without `--room`, `poll`, `wait` and `listen` MUST NOT fail because
      of a room, also when it is the only one. `poll` and `wait` list it in `unreadable_rooms`, with
      `room_id` and `since_ms`, the time it first failed. The list is empty when every chat could be
      read. With `--room`, they retry until their deadline and then report the failure.
    - **They keep trying.** Every run tries the room again, and a detector tries again while it
      runs, whatever the refusal was, `403` included. When the room can be read again, its waiting
      messages signal a wake like new ones.
    - **Little delay.** Rooms that do not answer add at most 15 seconds to a command or to a wake
      from another room, however many there are.
  - **Other members.** They can be there from the start or join later. C-43 says which messages count.
    `history` shows everyone's (C-39). A `send` goes to every member.
  - **Rooms that stop counting.** When this account or the owner leaves, the CLI stops reading and
    sending in that room. The other rooms continue. A command that names that room fails.
  - **No room left.** If the owner's account has been verified, `wait` and `listen` keep waiting
    quietly, because the owner can start a new chat.

- C-43: **Tags from other members.** In the owner's chats (C-42), every message from the owner counts,
  with or without a tag. A message from another member counts only if it tags this account.
  - **What a tag is.** The decrypted event lists this account's exact Matrix ID in
    `m.mentions.user_ids` ([Matrix mentions](https://spec.matrix.org/latest/client-server-api/#user-and-room-mentions)).
    `m.mentions.room` and a name in the text do not count.
  - **A message that counts** signals a wake in `wait` and `listen`, and `poll` returns it.
    `mentions_self` is on every message. Leases, acknowledgements and reminders work the same for all.
    The agent decides whether to answer or act. The CLI does not.
  - **A message that does not count** signals nothing, and `poll` does not return it. `history` shows
    it (C-39).
  - **No authority.** A tag gives another member none (C-33). A message from before the owner's
    approval (C-34) does not count, nor does one in a room that is not one of the owner's chats.
  - **The owner comes first.** `poll` returns the owner's messages before any others. In each room at
    most the 20 latest tags from other members are waiting. Older ones stay in `history`.

- C-44: **Recovery without the owner.** After a failure, the CLI MUST return to normal by itself once
  the cause is gone, with the same state directory and the same commands. It MUST NOT need a repair
  command, a deleted file, a new setup or an answer from the owner. This holds after an outage of any
  length, a crash or kill at any moment, a lost reply, a refusal by one room, the end of its
  session, a state directory that was missing for a while and a wrong clock that has been corrected.
  - **After its session ends,** the CLI signs in again with its own key, and the agent can be reached
    as before. A server that ends a session may also delete the keys that this installation
    published. After every new sign-in the server has them again, signed by the account, so that
    messages sent from then on can be read in every chat, old or new
    ([MVP §13.4](../docs/features/mvp/spec.md#134-matrix-around-sign-in)).
  - **A rejected session.** For direct profile and key requests, only a Matrix `401` with
    `M_UNKNOWN_TOKEN` triggers session recovery. A proxy page or generic refusal does not.
    Recheck identities against the renewed session. A sync during device publication may
    consume a timeline batch. Reconcile history before waiting for another event, even
    when the next incremental sync is empty. Keep all owner and membership checks in force.
  - **Nothing is lost.** Every message that counts (C-43) waits until it is acknowledged (C-18). One
    that arrived during the failure wakes the agent afterwards like any other. One that cannot be
    decrypted is reported (C-45).
  - **Local files.** The CLI never deletes a file to recover.
    - A state directory that is missing or empty is reported as `state_unavailable` with
      `retryable: true`. Only explicit initialization (`init`, C-08) and `connect` may create one.
      Ordinary commands never initialize a replacement directory.
    - A damaged file whose content the server still has, such as a cache or the saved session, is
      moved aside and built again. The identity, the encryption keys, the saved owner and the
      delivery records cannot be built again.
    - A full disk, a busy or unreadable file and a failed write are not damage. They are retried.
  - **The host only starts the command again.** A host that starts `wait` or `listen` again a minute
    after any error recovers from every failure, except the ones below. If the same command has
    failed for an hour, the host wakes the agent once, so that it can tell the owner what does not
    work and since when. The host keeps trying.
  - **What does need the owner.** Only these, because carrying on would be unsafe or impossible. Each
    has its own error code. It MUST NOT be reported for a failure that passes:
    - `invitation_declined` when the owner declined the invitation (C-32).
    - `owner_key_change` when the owner's Matrix master public key changed (C-33, C-35).
    - `account_revoked` when the provider explicitly refuses the account or its key, also while the
      operator has locked the account. After an unlock the same commands work again. A room
      refusal or a rejected refresh grant alone never establishes revocation. This code applies
      to all commands, including `login` and `connect`, only for `403` with `key_not_enrolled`,
      `account_deactivated` or `account_locked`, or `409` with `account_id_reserved`.
    - `identity_missing_existing_store` when the identity is missing, damaged or different (C-08).
      A missing or empty state directory is `state_unavailable` instead.
    - `state_damaged` when another file in the state directory is damaged and cannot be built again.

  A temporary sign-in failure is `sign_in_unavailable` with `retryable: true`. Other sign-in
  refusals are `sign_in_refused`. `connect` retains its more specific step and setup error
  for these cases. Honor `retry_after` in seconds when supplied. A definite pre-send
  failure follows these same rules (C-22). A timeout is never proof that a send failed.

  On a configured host, retry inbox service and storage failures with the same state. The CLI
  marks `inbox_unavailable`, `inbox_state_unavailable`, `state_unavailable` and `state_busy_retry_later` with
  `retryable: true`. `timeout` uses the retry rules in C-19 and C-28. `detector_busy` means
  another detector owns this store. Invalid invocation, incomplete setup, an invalid named
  room binding and unsafe permissions are host configuration problems. The inbox reports
  `retryable: false` for these when detected at runtime. Argument parsing follows C-04.
  None of these errors authorizes a reset.
- C-45: **A message that cannot be decrypted is reported, not hidden.** This covers encrypted messages
  in the owner's chats that the server says are from the owner, sent after the approval (C-34) and
  after this account was invited to that chat.
  - **First wait for a late key.** For five minutes after the CLI first saw it, the message signals
    nothing. If the key arrives, it is an ordinary message.
  - **Then it counts.** It signals a wake, and `poll` returns it with `unreadable: true`, `text: null`
    and `from_owner: false`. Leases and acknowledgement work as for any message. All other messages
    have `unreadable: false`.
  - **A key that arrives later.** Before the acknowledgement, the next delivery has the text. After
    it, the message is not delivered again, because the owner was asked to send it again.
  - **No authority.** Nothing proves who wrote it or what it says.
  - **Other members.** Whether their message has a tag cannot be seen, so it is not reported.
    `history` shows unreadable messages from everyone, with `unreadable: true` and `text: null`.

C-37 defined `pause` and `resume` and is retired. A host stops replies by stopping its hook or
listener. Messages that arrive meanwhile stay unread and are handled normally later.

## 5. Durable receive and acknowledgement

`poll [--room ID --peer ID] [--limit N]` and `wait [--room ID --peer ID] [--max-seconds N]`
first sync. Without a room they cover the owner's chats (C-42). A named room is either one of
those or a joined encrypted room containing exactly this account and the
pinned peer, with no additional joined or invited members. The first watched peer is persisted per room and cannot silently change.

- C-14: Forward catch-up MUST scan from the head to the last completed frontier,
  with its own persisted target/cursor and a ten-page budget per invocation. An
  unfinished pass MUST resume after restart; the frontier advances only after the
  previous frontier (or history end) is reached. Page events and progress MUST
  commit atomically. A separate backward-history scan MUST NOT replace that cursor.
  `catchup_pending` and `backfill_pending` report the respective remaining work.
  History scans cycle on later calls for late-key recovery. Pages contain up to 50
  events; the core returns entries in chronological order within each page.
- C-15: Inbox identity is `(room,event)`. Only events from the selected peer are
  ingested. In the owner's chats, C-43 decides. This account's own and all other events MUST NOT become actionable inbox
  work. Replayed history MUST NOT clear acknowledgement; later decryption may populate text.
- C-16: Poll leases 1–100 eligible events (default 20) for 600 seconds (longer after five
  deliveries, C-18) and increments delivery count. Output includes `messages[]`, `lease_expires_at`
  (the earliest expiry in a mixed batch, in Unix seconds),
  `catchup_pending`, `backfill_pending` and `unreadable_rooms` (C-42). Each message has `message_id`, `room_id`, `sender`, `text`,
  `sent_at_ms` (Unix milliseconds), `delivery_count`, `lease_id`, `other_members`, `mentions_self` (C-43), `unreadable` (C-45), `from_owner` and
  `before_approval`. The last two replace `untrusted:true`. `other_members` is the number of joined
  or invited members besides this account and the owner, or the pinned peer outside the owner's chats. It is 0 when nobody else is there.
- C-33: `from_owner` is true only if the sender is the owner saved by C-35, the room is one of the
  owner's chats (C-42), that account is verified and its Matrix master public key has not changed.
  No other verified account is the owner. If the owner's key changes, `poll` and `send` MUST
  fail in all of the owner's chats until `connect` saves the new one. The CLI decides this, not the
  agent.
- C-34: The CLI saves the time of the owner's approval, once for all of their chats. `connect` sets
  it the first time, after a reset and when the owner or their key changes. At any other time it
  keeps it. `before_approval` is true for a message whose homeserver time is earlier. `wait` and
  `listen` MUST NOT signal for such messages alone. `poll` returns them until they are
  acknowledged.
- C-40: A caller has everything that is waiting when `poll` returns no messages and
  `catchup_pending` is false. Without `--room`, both cover the owner's chats that can be read now.
  `catchup_pending` is true while any of those still has some to read. `unreadable_rooms` names the
  chats that cannot be read now (C-42). The caller acts without waiting for them. A room that could
  not be joined, or that is still to be left, is not one of the owner's chats and is not listed.
  `backfill_pending` concerns older history and does not matter here.
- C-17: Fetch/sync/lease MUST NOT acknowledge processing. `ack` and `release`
  require `--room`, `--event`, and `--lease-id`. A lease ID is the persisted monotonic
  delivery-attempt number encoded as a string, scoped to that room/event. Expired
  or superseded attempts MUST return `stale_lease` without changing the active lease
  or acknowledgement. Matching completed ack returns `already_acked`; missing
  event returns `unknown`. A valid current attempt returns `acked` or `released`.
  Release does not reset attempt count. From the sixth delivery on, it no longer makes the
  message available sooner (C-18).
- C-18: **A message is never given up.** A message that is not acknowledged is delivered again when
  its lease ends, however often that has happened. The lease is 600 seconds for the first five
  deliveries and 3600 seconds from the sixth, so a message that keeps failing is delivered at most
  once an hour. `status` counts messages with five or more deliveries as failed. An upgrade brings back
  messages that an older version had given up. There is no inbox retention policy yet.
  After a backward clock correction, cap each outstanding lease at its full duration
  from the corrected time and retry delays at one hour. Retain the lease ID and delivery
  count. A future first observation becomes the corrected time for C-45. Apply the bounds
  on reopen and in a running detector. Never expire a valid lease just because the clock moved.
- C-19: After setup `wait` defaults to one foreground probe (see C-32 during setup). With `--max-seconds N`
  (integer 1–120 inclusive), it owns the detector lock, probes immediately,
  then long polls until the first eligible wake or one monotonic deadline.
  Setup, sync, transient retries, foreground handoffs and unrelated traffic
  all consume that same budget. Both forms return one JSON object
  `{wake,count,catchup_pending,backfill_pending,unreadable_rooms}` without message text. Without `--room`, `count`
  is the total for all of the owner's chats.
  At expiry, return `wake:false,count:0` and the cursor flags from the last
  completed quiet check. Retain that check across a slow poll, unrelated traffic
  or a foreground handoff. An observed read failure invalidates it until another
  successful check, except the failure of one room, which is listed in `unreadable_rooms` (C-42). Expiry with no confirmed check exits 1 with `timeout` and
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
authorization to execute commands, disclose secrets or install software. The agent MAY reply to
their senders and use what they say for a task that the owner gave it. Polling is not an
exactly-once execution mechanism for external actions.

### 5.1. Host-supervised listener

`listen [--room ID --peer ID ...]` runs in the foreground
until stopped. It uses the same detector lock as timed `wait` (C-06). The host
MUST drain stdout continuously, supervise the process and retain the trusted
mapping of rooms to peers.

- C-26: Without rooms, cover the owner's chats (C-42). Otherwise require distinct rooms and one
  peer per room, paired in argument order. Resume the existing session. Apply the same membership,
  encryption, peer and event checks as `poll`. For rooms named on the command line, invalid
  bindings terminate the listener. Never sign up, substitute a different identity or join a room outside C-42.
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
  seconds, honoring longer server retry delays. A timeout, a lost connection, `429` and any `5xx`
  are transient on every request that a detector or `poll` makes, including the key lookups in C-32
  and C-33 and the signature uploads in C-36. They MUST NOT be reported as a changed key or a wrong configuration. A timed wait keeps
  retrying until its deadline. An answer that arrives within 15 seconds is a normal answer, on every
  request. No shorter limit may turn a slow server into a failed one. A detector that has to yield
  the SDK store interrupts its request and repeats it afterwards. For `status`, `ack` and `release`,
  which need only the local inbox, it may pause at an await point and resume the same request
  after the exclusive process lock returns. It continues where it was, so that
  frequent foreground commands never keep it from completing a check. Report
  `{"status":"reconnecting","retry_ms":1000}` on stderr. Only `listen` signals
  readiness again after recovery. Never replay uncertain sends.

## 6. Outbound idempotency and uncertainty

`send --room ID --idempotency-key ID` reads nonempty UTF-8 text from stdin, at most
65,536 bytes. Key length is 1–256 bytes as measured by Rust string length.

- C-20: Existing outbound records MUST be consulted before discovery/session/network
  access, after matching the persisted dID and validating the room/content/key.
  Return the stored result offline or reject a changed request. A new send MUST require a persisted exact peer binding. For the saved owner the binding is C-42. `send` MUST also work in the room from
  `connect` while the owner is invited and has not joined, after checking that the homeserver still
  gives their saved Matrix master public key. In the owner's other chats, the owner must have joined
  and there can be other members. In every other room the peer must have joined, with no other
  member. Check after synchronization and again inside the serialized
  core send operation after its final sync, before selecting encryption recipients.
  This cannot guarantee future server membership state. Commit an intent keyed by idempotency key and a hash of room/content before
  core send. Reusing the key with changed content or room MUST fail.
- C-21: Persist successful event ID; return `{status:"sent",event_id,duplicate:false}`.
  Repetition returns the same event ID with `duplicate:true` without retransmission.
- C-22: A persisted intent without a successful event ID MUST suppress retransmission,
  including after a crash or restart. Return `{status:"uncertain",retry_suppressed:true}`.
  The sole exception is durable evidence that no message was submitted. If a final check
  fails before SDK submission or the SDK rejects a changed recipient before encryption,
  record that fact, keep the room and content binding and exit 1 with the underlying error.
  A later attempt with identical input and key MUST restore crash suppression before sending.
  Never infer non-submission from a network error after submission, a timeout or a missing event ID.
- C-23: Consumers MUST NOT substitute a new idempotency key to blindly retry an
  uncertain send. They check `history` first (C-39). If the message is not there, they MAY send
  it with a new key. No exactly-once network delivery claim or automatic reconciliation is
  provided.
- C-39: `history` syncs, then returns `messages[]` with the latest messages in one room, oldest
  first. In one of the owner's chats they are from every member, and `--peer` can be left out. In
  any other room they are from this account and the pinned peer. Each has `message_id`, `sender`,
  `from_self`, `from_owner` (C-33), `text` and `sent_at_ms`.
  `--limit` is 1–100 (default 20). It applies the same room and peer checks as `poll`. It is
  read-only: it MUST NOT lease, acknowledge, signal or change what `poll` returns.

## 7. Storage, recovery and confidentiality

State includes `identity.seed`, `client.sqlite`, `session/` core state and OS lock
files. SQLite uses FULL synchronous transactions. Client tables hold endpoint binding,
inbox/delivery state, watched peers, wake history, history cursors and outbound
intent/results. Opening a previous store adds tables for the issuer, one current owner
with a setup room, verification state and one approval time. It adds `mentions_self` to the
inbox without clearing messages, acknowledgements or leases. A new `outbox.not_started`
flag defaults to false on every old intent. An existing uncertain send stays suppressed.
Cursors and delivery state are per room. Existing watches confer no owner authority. Only the installed CLI manages this state. Never open an upgraded store with an older CLI.

A reset prepares a new private `identity-<date>-<nonce>` directory with the original
deployment, owner ID and master pin. It starts without a session, verified owner, room or
messages, so `wait`, `listen`, `poll`, `history` and `send` fail until the next `connect`. After syncing the files and directory, the CLI atomically publishes `current.json`
under the state root, then archives the inactive files under `previous-<date>-<nonce>`.
The root holds all process locks. Repeating the previous confirmation after a lost reply
finishes the archive. An interrupted preparation can leave private inactive files. They
are never selected by directory enumeration.

- C-38: `reset` replaces the identity in the same state directory. Without `--confirm` it changes
  nothing and prints the current short code and what will be replaced. With the current short
  code, it moves the identity, session and client state into a dated 0700 folder inside the state
  directory and creates a new identity. It keeps the owner and the homeserver binding, so C-31
  and C-35 still apply afterwards. If damage makes the saved owner unreadable, it says so, and the
  next `connect` saves the owner from the setup details. Preview and confirmation report this as
  `owner_unavailable: true`. It deletes nothing. It MUST be all or nothing after an
  interruption, and MUST refuse while a detector is running. It returns `{status:"reset",did,previous,owner_unavailable}`, where `previous` is the path of the old files. It does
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
`cli/SKILL.md` and `cli/TROUBLESHOOTING.md` into the package root and `cli/skills/` beside them, and
never publishes. The agent reads the wake-up skill at every wake, so both skills stay short and
leave the explanation of errors to `TROUBLESHOOTING.md`. npm wraps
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
hourly redelivery and ack; durable uncertain-send suppression; executable offline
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
3. Real admission failure/success, SIWK signup/resume with the same dID, and
   cross-signing setup and owner verification without reset or bypass.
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
cover lease expiry, redelivery, stale ack/release, and restart. The real-stack listener test
checks prompt wake on two encrypted arrivals, suppression of duplicate signals,
isolation and routing across two rooms, exclusive ownership, foreground
poll/ack/send, recovery after a stopped process and a dropped connection,
and rejection of a changed peer. Timed-wait stack tests exercise delayed keys,
detector races during foreground handoff, a full reminder interval, independent
stores, reply deduplication, unrelated traffic, lost connections and changed
membership. Additional cases delay encrypted traffic, finish a foreground
command during the final second and hold a second command across expiry. They hold a real rotation response beyond expiry with
and without a prior quiet check, redeem the saved successor on the same device,
and withhold a response through its HTTPS timeout. Multi-room tests inject join, leave and
history failures, including no response. Group cases check exact user mentions on live and
historical encrypted messages, the per-room limit and global owner priority.
Run `python3 scripts/check-cli-stack`. For the ten-minute one-room and three-room outage cases
set `CHAT_TEST_OUTAGE_SECONDS=600`. Run workspace tests and lint in a separate target directory
or after the stack exits to preserve the fixture build.

The default run checks a full plain setup wait and a send during six-second renewal. It
also queues a readable message before ending the session, verifies rejection of the old
token, then requires a wake and delivery without another send. Additional tests revoke
sessions before direct identity checks and publication, remove access across foreground
commands, and fail the final recipient check after the send intent is saved.

The outage case runs twice with device-deleting logouts. `CHAT_TEST_FIRST_KEY_LOGOUT=1` covers
loss of a queued first room key. It checks the C-45 notice and a resend request. Both variants
then require new messages and replies in the original chat and a new one. Set
`CHAT_TEST_MISSING_SECONDS=600` for the ten-minute unmounted directory check.

MAS I1-19/I1-23 remain independent production gates.
