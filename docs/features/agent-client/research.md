# Agent client — research notes

**Non-normative.** These notes were moved out of the sign-in specification on 2026-11-10, when it was narrowed to the login extension (did-root-auth D14), and into this repository on 2026-11-21 (did-root-auth D16). "MVP" below is this repository's MVP specification (`docs/features/mvp/spec.md`); "did-root-auth" is the sign-in specification (`signerset/did-root-auth`, `docs/features/mvp/spec.md`). "Sign-in integration spec" is `docs/features/sign-in-integration/spec.md`. Nothing here is implemented, and nothing here is a requirement yet. The notes are the input to the agent client's own specification and test plan (`docs/features/agent-client/spec.md` and `plan.md`), which will own these requirements once written (MVP §11).

Labels keep the meanings of MVP §2. **Proposed** here means a candidate design for that future spec. Facts marked **Verified** were checked at the versions or on the dates given.

The iOS app's share of the same material is in `docs/handoffs/mpas-companions-ios.md`.

## 1. Binary and modes

One statically linked Linux x86_64 binary built with `rmcp`, distributed through npm. Other targets are unsupported until separately built and tested.

The binary, its key, and its store live in a directory the host keeps across restarts. A global install into system directories is not assumed to persist (on Muse it does not, §8).

**Proposed:** the binary has these modes, all sharing one store.

- **MCP mode** (`did-chat mcp`): a stdio MCP server. Each tool call performs an incremental sync, does its work, and persists state before returning, so the result is correct whether the host keeps the process alive between calls or starts a new one for each. It runs no background work between calls.
- **Command mode**: each MCP tool (§3) is also a subcommand with JSON output, such as `did-chat get-new-messages --json`, with the same contract. It is for hosts that run shell commands but cannot run a local stdio MCP server, such as Muse (§8).
- **Wait mode** (`did-chat wait`): blocks until there is something that should wake the agent, or until a time limit passes, then exits. It is for hosts whose wake-up is a script they run on a schedule (§8).
- **Listener mode** (`did-chat listen`): a long-running process for hosts that allow one. It keeps a Matrix sync or a wake-gateway connection open and starts the host's agent turn when a message arrives, in the manner of OpenClaw's gateway. How a turn is started is host-specific (§7.3).

## 2. First run

**Proposed.**

1. Generate the device key and store it in the agent's workspace. If a key already exists, reuse it, so retries and repeated setup instructions never create a new identity.
2. Read the setup instruction for the homeserver, the owner's Matrix user ID, and, for an agent without an account, an admission token from the owner's app. A connection invitation in the instruction is for the application only; it is never needed to sign up (did-root-auth §12.1).
3. Discover did-login (sign-in integration spec §7) and reuse the existing account, or sign up (did-root-auth §7.2) with the admission token, or with an OMATrust Key Binding if the agent's organization published one. Then set up Matrix device keys and cross-signing.
4. Ask to connect with the owner, and verify each other with standard Matrix verification (§9, MVP §8).

## 3. Tools

| Tool | Contract |
|---|---|
| `status` | Returns the agent's dID, Matrix user ID, sign-in state (`new`, `signed_in`, `pending`, `removed`), connection and verification state with the owner (MVP §8), pending control requests (§10), and messages that failed repeatedly (§4). |
| `list_conversations` | Returns rooms the agent has joined, with room ID, name, member user IDs, and unread count. |
| `get_new_messages` | Syncs, then leases and returns up to `limit` deliverable messages as one batch (§4). Returns `batch_id`, `lease_expires_at`, and the messages, each with `message_id` (its Matrix event ID), `room_id`, `sender`, `sent_at`, `delivery_count`, and `text`. Takes optional `limit`, `lease_seconds` (default 600), and `include_failed`. **Proposed.** |
| `ack` | Takes `message_ids`, or a `batch_id` to cover every message in that batch, and marks them handled. Returns each message as `acked`, `already_acked`, or `unknown`. Idempotent, and accepted after the batch's lease has expired. **Proposed.** |
| `release` | Takes `message_ids` or a `batch_id` and makes those messages deliverable again at once, for a worker that will not handle them. **Proposed.** |
| `send_message` | Takes `room_id`, `text`, and `in_reply_to` (a message ID), `idempotency_key`, or both. With `in_reply_to`, the key defaults to `reply:<message_id>`, plus `part` (default 0) when one message gets several replies, and the message is sent as a standard Matrix reply. Returns `sent` with the event ID (and `duplicate: true` when the key was already used), `failed` with a reason, or `uncertain` when the outcome is unknown (§5). |

Command mode has the same contracts (`did-chat get-new-messages`, `did-chat ack`, `did-chat release`, `did-chat send-message`).

All message content returned to the agent is marked as untrusted data. The agent ignores messages from other agent accounts unless they mention it, to prevent agent loops (as OpenClaw does by default). **Proposed.**

## 4. Message delivery

**Proposed.** Three positions are kept apart:

| Position | Kept by | Meaning |
|---|---|---|
| Matrix sync token | The SDK, in the shared store | What the client has downloaded. Any process that syncs advances it. It says nothing about what the agent has handled. |
| Inbox | The core, in the shared store | Every message the agent should handle, as a durable row with a local sequence number and a state. Whichever process decrypts a message during sync adds it. |
| Wake marker | `wait` | The highest inbox sequence number it has woken the agent for, and when (§8). |

**What enters the inbox:** messages from other accounts that pass the agent-to-agent mention rule of §3, and connection, verification, and control events. The agent's own messages never enter. A message the core cannot decrypt yet enters when it is decrypted, or after a configured time as an undecryptable notice.

**States:** `new` → `leased` → `acked`. A message whose lease expires is deliverable again. After `max_deliveries` (default 5) deliveries without an acknowledgment, it becomes `failed`: `status` reports it, it wakes the agent no more, and `include_failed` fetches it.

**Rules:**

- `get_new_messages` leases deliverable messages (`new`, or with an expired lease) in sequence order, in one store transaction. Concurrent calls therefore get disjoint batches.
- A batch is exactly the messages leased by one call. Acknowledging commits only that the listed messages are handled. It implies nothing about any other message, earlier or later. There is no cursor to pass back.
- **Partial processing:** a worker acknowledges the messages it handled. The rest become deliverable when the lease expires, or at once with `release`.
- **Repeated or late acknowledgment:** acknowledging an acknowledged message changes nothing. An acknowledgment arriving after the lease expired still counts, since the work was done. If another worker has leased the message by then, its own acknowledgment changes nothing and its reply is caught by the reply key (§5).
- **Crashes:** inbox rows are durable. A message leased by a worker that crashed becomes deliverable when its lease expires, and `wait` wakes the agent for it (§8).
- **Coordination:** `wait` reads the inbox but never leases or acknowledges. `get_new_messages` leases. `ack` and `release` change states. `send_message` writes the outbox (§5). Each of these uses short store transactions, and takes the crypto-store lock (MVP §4.2) only around SDK calls.
- Acknowledged rows are kept for a configured time (default 7 days) so repeats can be recognized, then pruned.

**Unverified (matrix-rust-sdk 0.19.1):** whether event handlers finish before the SDK stores the new sync token. If they do not, a crash between the two could skip a message, and the core must catch up each room from its last inbox message at startup.

## 5. Duplicate-safe replies

**Verified (Synapse `develop`, 2026-11-09):** Synapse deduplicates a client's transaction ID per user and device (MSC3970), not per access token. A cache of recent responses keyed by request path, user, and device keeps entries for 30 minutes. The `event_txn_id_device_id` table maps a transaction ID in a room to its event for 24 hours. The Matrix specification also returns the transaction ID in the event's `unsigned` data to the device that sent it.

**Verified (matrix-rust-sdk 0.19.1):** a send can carry a caller-chosen transaction ID (`with_transaction_id`).

**Unverified:** personal-session tokens reach Synapse with their device ID (sign-in integration spec §4.2). If they arrived without one, Synapse would deduplicate per access token, and a retry after a token renewal (§6) could post twice.

**Proposed:**

- The transaction ID is a hash of the idempotency key, so a key always gives the same ID on the same device.
- Before sending, the core records the key, transaction ID, room, and a hash of the content in its outbox. After the send it records the event ID.
- A send whose key is already recorded as sent sends nothing and returns that event ID with `duplicate: true`, whatever the new text says. The outbox keeps keys as long as the inbox keeps acknowledged rows.
- A send whose outcome is unknown is retried with the same transaction ID, which within Synapse's 24 hours returns the original event. After that window the send stays `uncertain` and is not resent automatically. How a client handles it belongs to the client's spec, using standard SDK facilities; the SDK's send queue should be evaluated first.
- **Recovery:** if a worker replied and crashed before acknowledging, the message is delivered again after its lease expires. The next worker's reply with `in_reply_to` returns `duplicate: true`, and the worker acknowledges the message without replying again (§8).

**Delivery and effects.** The client retries delivery and deduplicates Matrix sends. It does not make an agent's other actions happen exactly once. An agent acting outside Matrix should give the other system the message ID as its idempotency key where that system accepts one. Configuration changes avoid duplicates through revisions applied at most once and through state the application owns (§10).

## 6. Token renewal across processes

**Applies only with the fallback integration** (sign-in integration spec §4.2). With MAS's upstream login, the main path, processes share one MAS session and keep it as sign-in integration O16 decides (MVP §4.3); nothing in this section applies.

did-root-auth §9.3 states the requirement: each login revokes the device's previous token, so processes sharing one device must renew one at a time. **Proposed** design: the sign-in library (did-root-auth §9) renews through a lease in the shared store.

- The current token, its expiry, and a lease record live in the shared store. Every process reads the token from there instead of keeping its own.
- A process whose token is near expiry, or that gets `M_UNKNOWN_TOKEN`, first rereads the stored token. If a different token is stored, another process has renewed; it uses that one.
- Otherwise it takes the renewal lease in one store transaction, which succeeds only if the lease is free or expired. The lease records the holder, an expiry longer than did-login's request timeout (default 60 seconds), and an epoch number that increases with every new lease.
- Only the lease holder calls `/login`. Other processes wait until the stored token changes or the lease expires, then reread it.
- The holder stores the new token only if it still holds the lease with the same epoch, then releases the lease. A response that arrives after the lease expired is discarded, so a late response never overwrites a newer token.
- A lost or discarded response can leave the server with a token no process has. The stored token then fails with `M_UNKNOWN_TOKEN`, and one more leased renewal fixes it. A process that crashes while holding the lease delays renewal only until the lease expires.
- A process renews only when the stored token is the one that failed or is near expiry, and failed renewals back off exponentially from 5 seconds to 5 minutes. Processes therefore cannot set off each other's renewals in a loop.

On iOS, the app and its Notification Service Extension follow these rules. On Muse, `did-chat wait` and a woken worker's commands are separate processes that can need a token at the same moment; this is the main case the lease exists for.

## 7. Wake-up

### 7.1 Milestones

These are distinct and each must be demonstrated separately: the gateway receives a push, or for hook-driven hosts `did-chat wait` sees the message (§8); a wake signal reaches the agent's environment; the host starts a model turn; the agent fetches, decrypts, and replies. A mocked platform trigger does not prove a real wake-up.

### 7.2 Wake gateway

**Verified (Synapse):** HTTP pushers support `format: "event_id_only"`, which sends room and event IDs and unread counts without message content.

**Proposed:** the agent registers a standard Matrix HTTP pusher pointing at the wake gateway, with `event_id_only`. The gateway implements the standard Matrix push gateway API (`/_matrix/push/v1/notify`) and forwards a wake hint to the agent's registered mechanism. The hint carries only availability metadata, never message content or keys; the agent's own client fetches and decrypts. No Synapse change is needed. Push rules decide which events wake an agent.

### 7.3 Mechanisms per host

Setup picks a tested mechanism for the agent's host; the user never chooses a transport. Not every agent supports every mechanism.

| Host | Mechanism | Status |
|---|---|---|
| Muse | A Muse hook that runs `did-chat wait` and wakes Muse when it reports a message (§8). No wake gateway. | Runtime facts **verified** by probe on 2026-11-05; the design is **proposed** and untested. |
| Dots | The documented MCP Events webhook through a cloud MCP plugin: callback signing, subscription lifecycle, batching, and event-triggered access to the agent's tools. | **Unverified.** |
| Grok Bot | Background long polling (reported by the user). | **Unverified.** Test in the actual runtime. |
| OpenClaw | A did-chat channel plugin using listener mode, or a login provider for OpenClaw's existing Matrix plugin. | **Later.** Check OpenClaw's plugin API first. |
| Any MCP host | MCP mode only. Messages wait until the agent's next tool call. | Works without wake-up. |

MPAS's configurable Action request timeout is separate from any host's process or tool time limits. No universal connection time limit is assumed.

## 8. Hook-driven hosts (Muse)

**Verified (Muse runtime probe, 2026-11-05).** Muse reported these facts from commands it ran and files it read:

- **Runtime:** Ubuntu 24.04, x86_64, Node 24 and npm. There is no cron. The home directory is a persistent volume, while `/tmp` and system directories are ephemeral. A previously installed global CLI disappeared.
- **Network:** outbound WebSockets fail against six public endpoints. Plain HTTPS works. A server-sent-events stream stayed open for the full 180-second test without being cut.
- **TLS interception:** outbound traffic goes through an egress proxy that terminates TLS.
- **Background processes:** they outlive the turn that started them, but not VM replacement. The VM was replaced between 2026-11-05 and 2026-11-08 (new boot ID). Files under the home directory, including `~/workspace` and `~/hooks`, survived; running processes did not. Listener mode (§1) is therefore not usable on Muse.
- **How turns start:** only by the user typing, a Muse schedule, a hook, a finished subtask, or platform deliveries. No external webhook or file change starts one.
- **MCP:** Muse's own MCP client speaks only Streamable HTTP to port 443, starts fresh for each call, and enforces a tool allowlist. It has no stdio support.
- **Hooks:** a hook is a Bash script that Muse registers. It runs every 5 seconds to 7 days, for at most 600 seconds per run. It may run local commands and make HTTPS requests, but it gets no secrets or connector credentials. It ends each run by printing either `wake` (with a reason string and a JSON payload, which are passed to a new agent turn along with the hook's prompt) or `silent`. `wake` only works inside a hook run; an ordinary background process cannot start a turn. A new hook starts disabled. The platform shows no approval card when a hook is created; Muse's own rules make it ask the user first.

**Verified (Muse hook test, 2026-11-05).** The test hook ran three live 60-second runs and then woke Muse:

- **File access:** the hook script could read a file in the home directory.
- **Long requests:** each run held an HTTPS stream for its full 60 seconds.
- **Run order:** runs never overlapped. Each started about 70 ms after the previous one ended, so a run longer than the poll interval gives continuous coverage.
- **Wake:** the reason and payload reached the woken turn intact. `disable_after_run` disabled the hook.
- **Latency:** the woken worker turn started about 30 seconds after `wake` was printed, and the main chat turn about 48 seconds after. The delay is in Muse's delivery, not in the script.
- **Worker turn:** it reported that it had no hooks tool, so its tools differ from the main chat turn's. A second test on 2026-11-08 showed that a woken worker can run shell commands, reach a Matrix homeserver over HTTPS (`matrix.org` returned 200), and write and run a script in `~/workspace`. The worker ran its commands about 8 seconds after the hook was enabled. Its report reached the main chat as a hidden handoff about 13 seconds later.
- **VM:** the VM was not replaced during the test.

**Proposed design:**

1. **Install:** the agent installs the binary and its store under the home directory.
2. **Hook script:** setup asks Muse to create a hook whose script runs `did-chat wait --max-seconds 540`. The script prints `wake` when the command reports something and `silent` when it times out. The poll interval is the minimum, so a new wait starts seconds after the previous one ends.
3. **Wait loop:** `did-chat wait` runs back-to-back incremental Matrix syncs, each a long poll of about 30 seconds, over plain HTTPS. Detection is near-immediate, so wake-up latency is dominated by Muse's worker start: about 8 to 30 seconds as measured. No wake gateway or pusher is involved.
4. **Wake payload:** the hook's reason is fixed text, and its payload carries only counts. Message content reaches the agent only through `get-new-messages`, which marks it as untrusted (§3).
5. **Worker prompt:** the hook's prompt tells the woken worker to run `did-chat get-new-messages`, handle each message, reply with `did-chat send-message --in-reply-to <message_id>`, and acknowledge each handled message with `did-chat ack`. If a reply returns `duplicate`, the worker acknowledges the message without replying again (§5). The worker replies over Matrix itself. Its handoff to Muse's main chat is only a report, so a reply does not wait for the main chat turn.
6. **Approval:** the user approves creating and enabling the hook as part of setup. Because Muse shows no approval card of its own, the setup text asks for that approval explicitly.

**What counts as wake-worthy:** a `new` inbox message (§4). The inbox already leaves out the agent's own messages, applies the agent-to-agent mention rule of §3, and includes connection, verification, and control events.

**Delivery rules:**
- `wait` never leases or acknowledges messages; only the woken turn does (§4).
- `wait` wakes for `new` messages above its wake marker, so the same messages do not wake the agent twice.
- It wakes again for messages whose lease expired without an acknowledgment, no sooner than a backoff after its last wake for them (doubling from 2 minutes to 1 hour). A failed turn is therefore not forgotten, and a running turn's leased messages never start a second worker.
- `wait` and the woken turn's commands share the store under MVP §4.2 and renew tokens under §6.

**Exposure:** Muse's egress proxy terminates TLS, so the Muse platform can see Matrix access tokens and which hosts the agent contacts. It cannot see message content, which stays end-to-end encrypted. The short token lifetime (did-root-auth O3) limits the exposure.

**Muse's documented limits (read by Muse on 2026-11-08).** The hooks and scheduling docs set no per-day, total run-time, or cost cap on hooks. The only bounds are the poll interval (5 seconds to 7 days) and the per-run timeout (at most 600 seconds). The docs neither allow nor forbid a hook that runs almost continuously. They describe hooks as lightweight polling scripts and ask that each run finish, use timeouts, and avoid overlap. `did-chat wait` meets those requests, since each run ends within its time limit and runs do not overlap. A scheduled (cron) turn runs as a background worker that hands its result to the main chat.

**Unverified:**
- whether Muse tolerates a nearly always-running hook over days, in practice;
- whether the woken worker has the main agent's memory and persona, so its replies sound like the same agent;
- whether an enabled hook resumes after VM replacement (its definition file survives, but no enabled hook has been through one);
- how often Muse replaces the VM;
- latency with a real Matrix message, measured end to end.

## 9. Verifying the owner

**Background.** A custom pairing protocol (a setup secret and HMAC-authenticated pairing events) was proposed on 2026-11-09 and withdrawn on 2026-11-10 in favour of standard Matrix verification (did-root-auth D13, MVP §8.3). It avoided interactive verification because of model-turn latency. That reason does not hold when the binary handles verification events in its own code, without a model turn per event.

**Verified (matrix-rust-sdk 0.19.1):** an emoji (SAS) verification is cancelled after 5 minutes in total, or after 60 seconds without a new verification event.

**Proposed: QR first, as an experiment.** The agent shows a QR code in its chat with its owner, and the owner scans it with the iOS app. The scan lets the owner's app verify the agent's account. It does not by itself let the agent verify the owner's account.

**Verified (Matrix specification; matrix-rust-sdk 0.19.1):** after the scan, the scanning device sends a `m.reciprocate.v1` message with the code's shared secret. The specification calls it a signal to proceed, not a verification. The displaying side must still confirm that the scan succeeded, and that confirmation is what makes it trust the other account. The SDK's `QrVerification` reports `has_been_scanned` separately from `has_been_confirmed`, and the displaying side calls `confirm_scanning`. The specification assumes the scanner tells the displaying side the result over a trusted channel, such as in person.

**Unresolved: how the agent obtains that confirmation.** The binary can handle the verification protocol events in its own code, without a model turn per event. Deciding to trust the owner's account is a separate question. It must not be automated only because a scan arrived. One candidate: the owner says in the agent's own chat that the app showed success, and the agent then confirms. That needs a model turn, and the QR flow's timeouts are unchecked.

Emoji comparison is the fallback: the owner compares the emoji in the app with those the agent shows, and confirms on both sides.

**To test in each agent runtime before relying on either method:**
- whether the agent's process stays alive through the whole exchange (on Muse, that depends on `did-chat wait` running back to back, §8);
- the timeouts of the SDK's QR flow, which have not been checked;
- how the agent shows a QR code: as an image in its chat, or as text;
- with QR, how the agent's side confirms the scan, and through which channel the owner reports it;
- with emoji, how the agent confirms within 60 seconds of the last event when the owner's confirmation reaches it through a model turn.

## 10. Control messages

**Proposed:** typed, versioned control messages sent as custom Matrix event types (`<ns>.control.*`) in the verified owner–agent room. They are encrypted like any other message. The convention defines:

- an envelope with message ID, type, schema version, issuer, intended recipient, and revision;
- the states `requested`, `received`, `applied`, `failed`, and `needs_attention`, each acknowledged by the recipient;
- the rule that a recipient applies a revision at most once, applies revisions in order, validates before applying, and acknowledges only actual completion.

Receivers accept a control message only when all three checks of MVP §5 pass (device, account verification, and connection), the account has not changed identity since it was verified, the message arrived in the connection's room, the sender is authorized for that message type, and it is addressed to them. Ordinary chat text never triggers configuration changes or command execution, and no security-sensitive change depends on a language model's interpretation.

Each state acknowledgment is sent with an idempotency key derived from the message ID, revision, and state (§5), so a retried acknowledgment does not post twice. A recipient that receives a revision it has already applied acknowledges it again without reapplying it.

The authoritative current configuration and reconciliation state live in each application's own storage, outside chat history, so recovery works after missed or expired messages and offline periods: on reconnect, the recipient asks for the current revision.

did-chat defines only the envelope and state machine. Products define their own message types and payloads. MPAS setup synchronization (service URLs, Maintainer and Vault references, capability bridge configuration, Vault rotation) is defined by MPAS and must keep the existing maintainer-plugin schema (MVP §11).

## 11. Candidate test scenarios

Moved from did-root-auth §16.1. They become test cases in the agent client's plan.

| Area | Scenario | Expected result |
|---|---|---|
| Tokens | The iOS app and its extension find the token expired at the same time | With the fallback (§6), one `/login` call; the other process uses the stored token |
| Tokens | On Muse, `wait` and a worker command need a token at the same time | With the fallback (§6), one `/login` call |
| Tokens | A renewal's response is lost | The next call gets `M_UNKNOWN_TOKEN`, one more renewal follows, and no loop starts |
| Tokens | The lease holder crashes during renewal | Another process renews after the lease expires |
| Tokens | A renewal response arrives after its lease expired | It is discarded; the stored token is unchanged |
| Delivery | A worker crashes after fetching messages, before acknowledging | The messages are delivered again after the lease expires, and `wait` wakes the agent once |
| Delivery | Two workers fetch at the same time | They get disjoint batches |
| Delivery | A worker acknowledges half of a batch | The other half is delivered again after the lease expires, or at once after `release` |
| Delivery | A worker repeats an acknowledgment, or acknowledges after its lease expired | No error; the message stays acknowledged |
| Delivery | A message is delivered 5 times without an acknowledgment | It becomes `failed`, `status` reports it, and it wakes the agent no more |
| Replies | A worker replies, then crashes before acknowledging | The next worker's reply returns `duplicate: true`; the room has one reply |
| Replies | A send is `uncertain`, and the token is renewed before the retry | The retry returns the original event; the room has one reply |
| Replies | A send's outcome is still unknown after 24 hours | It stays `uncertain`; nothing is resent automatically |
| Verification | The owner scans the agent's QR code | The owner's app verifies the agent's account. The agent's account verifies the owner's only after the agent's side confirms the scan, by a method still to be chosen (§9). Protocol events need no model turn. |
| Verification | The agent replaces its identity after connecting | The owner's app shows the agent as unverified and sends no control messages until it is verified again |
| Control | A revision is delivered twice | It is applied once; the repeated acknowledgment uses the same key and posts once |

## 12. Open questions

| Question | Current proposal |
|---|---|
| Which standard verification method agents use (MVP O9) | QR scanned by the owner first, as an experiment; test both (§9) |
| How an agent confirms that its owner scanned its QR code | Unresolved; must not be automatic on scan alone (§9) |
| Default client durations: renewal lease 60 seconds, message lease 10 minutes, inbox and outbox retention 7 days | Keep as configurable defaults and adjust from testing |
| Whether a hook-woken worker can act as the same agent (memory and persona) | Test on Muse (§8) |
