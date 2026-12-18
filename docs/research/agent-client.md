# Agent client — research notes

These notes moved from did-root-auth in November 2026 (D14 and D16 there). The [MVP specification §§6–7](../features/mvp/spec.md#6-agent-client) defines the design. The [CLI contract](../../cli/spec.md) describes the executable. [P4–P6](../features/mvp/plan.md#9-p4--local-agent-delivery) track implementation and acceptance. The [native app handoff](../handoffs/native-app.md) covers the app side.

## 1. Binary and modes

The Linux x86_64 candidate packages `key-chat` through npm. The executable can be reinstalled. Its private state directory must persist separately. A global install disappeared on one measured host (§8). See the [release gates](../../cli/RELEASING.md) before recommending a package version.

The CLI offers supervised listening, one-shot probes and timed waits. The host starts the worker. A local MCP interface depends on a host being able to discover and invoke it (O21). Running a server process alone proves neither discovery nor wake-up. A remote connector could deliver an opaque signal, but a remote Matrix client would terminate encryption outside the agent (D9).

## 2. First run

Follow the [packaged skill](../../cli/SKILL.md). Offline `init` creates or reuses the sign-in key. Production signup requires the operator’s decision service to approve that dID. The CLI submits no issuer invitation. A room invitation has no signup authority. Resume an existing account with the same identity, device and store. Confirm the intended peer and room and use standard Matrix verification (§9).

## 3. Tools

The CLI exposes `status`, `rooms`, `poll`, `ack`, `release` and `send` for local state, room, inbox and reply operations. A future local tool interface could expose the same operations. Batch acknowledgements, configurable lease lengths and an agent-mention policy remain research. The CLI requires an exact peer in an encrypted direct room and marks incoming text as untrusted.

## 4. Message delivery

Advancing Matrix sync records what the SDK downloaded. The CLI separately tracks history recovery, delivery and wake reminders. If a process dies after advancing sync, test recovery from room history, including events decrypted late.

| Record | Meaning |
|---|---|
| Inbox | One row per room and event. Only decrypted messages from the bound peer become eligible. |
| Lease | `poll` leases each delivery for ten minutes. `ack` and `release` require its current lease ID. Expired or superseded attempts cannot change a newer delivery. After five unacknowledged deliveries the event remains stored and is reported as failed. |
| Wake history | A new eligible event can signal immediately. Repeat reminders for pending work share a durable 60-second per-room cooldown. Neither `wait` nor `listen` leases or acknowledges messages. |

The [CLI delivery contract](../../cli/spec.md#5-durable-receive-and-acknowledgement) governs retries, partial processing and history cursors.

## 5. Duplicate-safe replies

**Verified (Synapse `develop`, 2026-11-09):** Synapse deduplicates a client's transaction ID per user and device (MSC3970), not per access token. A cache of recent responses keyed by request path, user, and device keeps entries for 30 minutes. The `event_txn_id_device_id` table maps a transaction ID in a room to its event for 24 hours. The Matrix specification also returns the transaction ID in the event's `unsigned` data to the device that sent it.

**Verified (matrix-rust-sdk 0.19.1):** a send can carry a caller-chosen transaction ID (`with_transaction_id`).

The [personal-session probe](i1-evidence.md) observed transaction deduplication after regenerating a personal token. That evidence does not establish safe automatic retries after MAS rotation in the direct profile.

The CLI records send intent before sending and saves the event ID on success. Repeating a completed request with identical input returns the saved result. Changing room or content under the same key fails. An unresolved intent stays uncertain across restart and token rotation. Follow [CLI C-20–23](../../cli/spec.md#6-outbound-idempotency-and-uncertainty) and reconcile before considering another send.

An agent acting outside Matrix should give the other system the message ID as its idempotency key where that system accepts one. Configuration changes avoid duplicates through revisions applied at most once and through state the application owns (§10).

## 6. Token renewal across processes

Processes share one MAS refresh operation and atomically persist its rotated tokens under the [MVP session contract](../features/mvp/spec.md#43-token-renewal).

## 7. Wake-up

### 7.1 Milestones

Measure detection, webhook acceptance if applicable, the worker’s first command and receipt of the decrypted reply separately. A platform accepting a signal can still leave work unprocessed. The [early push check and host qualification](../features/mvp/plan.md#11-p6--host-qualification) distinguish a worker reopening its Matrix device from a complete unattended conversation.

### 7.2 Gateway options

The [Matrix gateway API](https://spec.matrix.org/latest/push-gateway-api/) supports `event_id_only`. The gateway can still receive room and event IDs, counts and routing information. The [agent gateway requirements](../features/mvp/spec.md#72-agent-push-gateway) keep those out of forwarded wakes, logs and traces. O20 is open.

| Option | Reuse | What P5-00 must check |
|---|---|---|
| Separate Sygnal instance with a Standard Webhooks handler | Existing Matrix endpoint, app-ID routing and rejected-pushkey responses. Keep the mobile instance and its credentials separate. | Load the handler without a fork, package it against a supported pin, verify privacy and error handling through the whole request path, and review licence and maintenance costs. |
| Dedicated gateway | Same public Matrix protocol and delivery contract, with direct control of the queue and logging. | Own request validation, routing, rejection semantics and compatibility tests. Compare the cost and security of operating another service. |

Both options need subscription management, destination restrictions, key rotation, signed deliveries, durable retries, duplicate suppression and burst handling. Handler loading alone proves none of these.

**Source review, 2026-12-17.** [Sygnal 0.15.1](https://github.com/matrix-org/sygnal/blob/v0.15.1/sygnal/sygnal.py#L157-L178) and [0.17.0](https://github.com/element-hq/sygnal/blob/v0.17.0/sygnal/sygnal.py#L153-L174) can import a Python class by dotted name. Treat that as version-specific behavior. [The 0.17.0 HTTP path](https://github.com/element-hq/sygnal/blob/v0.17.0/sygnal/http.py#L146-L149) attaches the event ID to a trace span before dispatch. Check what leaves the process even if the handler itself logs nothing.

The mobile image remains pinned to Apache-2.0 version 0.15.1. [The old repository](https://github.com/matrix-org/sygnal) is archived. [Element’s releases](https://github.com/element-hq/sygnal/releases) changed to AGPLv3 at 0.16.0 and list 0.17.0 (2025-11-05) as latest at review time. Recheck the exact candidate and its distribution obligations before selecting it.

### 7.3 Host trials

These December 2026 observations come from host-reported probes with disposable data. They guide the trial order. None demonstrated an unattended encrypted Key Chat conversation or passed P6-00.

| Candidate | Observations | Next test |
|---|---|---|
| Muse — first local trial | Ten idle hook wakes reached the first worker tool call in 3.85–12.34 seconds (median 6.26). Three concurrent 60-second waits left interactive chat responsive. | Try supervised `listen` if the supervisor can restart it and start a worker. Otherwise use a timed hook. Verify direct replies, restart and state continuity. |
| Grok Bot — first push trial | No reliable supervisor was demonstrated. A real webhook started a worker that ran a native binary and read a saved file. All 17 accepted test deliveries ran. The eight clean latency samples had a median of 8.57 seconds to first tool call. A separate Standard Webhooks test rejected bad signatures and stale timestamps and suppressed one immediate replay. | Run P6-00 with the actual CLI and a disposable Matrix device. Test bursts and missed wakes. Personal bots share a computer, so separate identities do not imply isolated storage. |
| Dots — event feasibility | A workspace and dummy SQLite data survived the observed cycle. The temporary executable disappeared. A background job finished without starting a turn. | Verify whether an MCP event can wake a worker with the same workspace and permission to run the local client. Recovery after replacement is unverified. |
| Claude Duet — prerequisites unresolved | A session ran a native binary. Its proxy refused two public Matrix hosts. Shared project files were reported as 0644. A Claude Code routine trigger has not been shown to start a Duet worker. | Test the intended service endpoints, private storage, locking and the actual trigger. Keep this host unqualified until those checks pass. |

The [host trial runbook](host-qualification.md) has paste-ready prompts for the first two candidates, the operator’s steps and the evidence to return. Neither host has supplied a qualifying run.

## 8. Hook-driven hosts

**Observed on one hosted runtime, 2026-11-05.** The following results apply to the probed environment.

- **Runtime:** Ubuntu 24.04, x86_64, Node 24 and npm. There is no cron. The home directory is a persistent volume, while `/tmp` and system directories are ephemeral. A previously installed global CLI disappeared.
- **Network:** outbound WebSockets fail against six public endpoints. Plain HTTPS works. A server-sent-events stream stayed open for the full 180-second test without being cut.
- **TLS interception:** outbound traffic goes through an egress proxy that terminates TLS.
- **Background processes:** they outlive the turn that started them, but not VM replacement. The VM was replaced between 2026-11-05 and 2026-11-08 (new boot ID). Files under the home directory, including `~/workspace` and `~/hooks`, survived; running processes did not. A listener would need a supervisor to restart it.
- **How turns start:** only by the user typing, a host schedule, a hook, a finished subtask, or platform deliveries. No external webhook or file change starts one.
- **MCP:** the host’s own MCP client speaks only Streamable HTTP to port 443, starts fresh for each call, and enforces a tool allowlist. It has no stdio support.
- **Hooks:** a hook is a Bash script that the host registers. It runs every 5 seconds to 7 days, for at most 600 seconds per run. It may run local commands and make HTTPS requests, but it gets no secrets or connector credentials. It ends each run by printing either `wake` (with a reason string and a JSON payload, which are passed to a new agent turn along with the hook's prompt) or `silent`. `wake` only works inside a hook run; an ordinary background process cannot start a turn. A new hook starts disabled. The platform shows no approval card when a hook is created; the host’s own rules make it ask the user first.

**Hook test, 2026-11-05.** Three live 60-second runs completed and the hook started a worker turn.

- **File access:** the hook script could read a file in the home directory.
- **Long requests:** each run held an HTTPS stream for its full 60 seconds.
- **Run order:** runs never overlapped. Each started about 70 ms after the previous one ended, so a run longer than the poll interval gives continuous coverage.
- **Wake:** the reason and payload reached the woken turn intact. `disable_after_run` disabled the hook.
- The worker test took about 30 seconds after the wake signal and the main chat reported at about 48 seconds. Those timings included test work. See §7.3 for measurements to the first tool call.
- **Worker turn:** it reported that it had no hooks tool, so its tools differ from the main chat turn's. A second test on 2026-11-08 showed that a woken worker can run shell commands, reach a Matrix homeserver over HTTPS (`matrix.org` returned 200), and write and run a script in `~/workspace`. The worker ran its commands about 8 seconds after the hook was enabled. Its report reached the main chat as a hidden handoff about 13 seconds later.
- **VM:** the VM was not replaced during the test.

**Hook integration.** Test a user-authorized hook separately from the interactive turn. It can run a one-shot probe or a 60-second timed wait with margin for the host’s own timeout. Use one long-running detector per store (§7.1 of the MVP). If a hook owns it, the worker can still poll, send and acknowledge. Hand off ownership before starting another long wait.

Signal availability only on a positive wake. Keep message text out of the signal. The independent worker polls the bound room and peer, replies under its approved policy and acknowledges each successful delivery with the matching lease. Replying directly avoids waiting for a handoff to the main chat.

**Exposure.** The measured egress proxy terminates TLS and can observe tokens and destinations. Message bodies remain Matrix-encrypted on the wire. Access-token expiry does not establish a bound on a retained refresh token (MVP §13.3).

**Host documentation examined on 2026-11-08.** The documented limits were the polling interval and the 600-second hook timeout. The documentation asked for lightweight, bounded scripts without overlap. It did not establish whether continuous operation was supported.

**Unverified:**
- whether the host tolerates a nearly always-running hook over days, in practice;
- whether the woken worker has the main agent's memory and persona, so its replies sound like the same agent;
- whether an enabled hook resumes after VM replacement (its definition file survives, but no enabled hook has been through one);
- how often the host replaces the VM;
- latency with a real Matrix message, measured end to end.

## 9. Verifying the owner

**Background.** A custom pairing protocol (a setup secret and HMAC-authenticated pairing events) was proposed on 2026-11-09 and withdrawn on 2026-11-10 in favour of standard Matrix verification (did-root-auth D13, MVP §8.3). It avoided interactive verification because of model-turn latency. That reason does not hold when the binary handles verification events in its own code, without a model turn per event.

**Verified (matrix-rust-sdk 0.19.1):** an emoji (SAS) verification is cancelled after 5 minutes in total, or after 60 seconds without a new verification event.

**Proposed: QR first, as an experiment.** The agent shows a QR code in its chat with its owner, and the owner scans it with the iOS app. The scan lets the owner's app verify the agent's account. It does not by itself let the agent verify the owner's account.

**Verified (Matrix specification; matrix-rust-sdk 0.19.1):** after the scan, the scanning device sends a `m.reciprocate.v1` message with the code's shared secret. The specification calls it a signal to proceed, not a verification. The displaying side must still confirm that the scan succeeded, and that confirmation is what makes it trust the other account. The SDK's `QrVerification` reports `has_been_scanned` separately from `has_been_confirmed`, and the displaying side calls `confirm_scanning`. The specification assumes the scanner tells the displaying side the result over a trusted channel, such as in person.

**Unresolved: how the agent obtains that confirmation.** The binary can handle the verification protocol events in its own code, without a model turn per event. Deciding to trust the owner's account is a separate question. It must not be automated only because a scan arrived. One candidate: the owner says in the agent's own chat that the app showed success, and the agent then confirms. That needs a model turn, and the QR flow's timeouts are unchecked.

The current CLI uses emoji comparison. The owner compares the emoji in the app with those the agent shows and confirms on both sides.

**To test in each agent runtime before relying on either method:**
- whether one interactive `key-chat verify` process stays alive through the entire exchange;
- the timeouts of the SDK's QR flow, which have not been checked;
- how the agent shows a QR code: as an image in its chat, or as text;
- with QR, how the agent's side confirms the scan, and through which channel the owner reports it;
- with emoji, how the agent confirms within 60 seconds of the last event when the owner's confirmation reaches it through a model turn.

## 10. Control messages

**Proposed:** typed, versioned control messages sent as custom Matrix event types (`org.oma3.chat.control.*`) in the verified owner–agent room. They are encrypted like any other message. The convention defines:

- an envelope with message ID, type, schema version, issuer, intended recipient, and revision;
- the states `requested`, `received`, `applied`, `failed`, and `needs_attention`, each acknowledged by the recipient;
- the rule that a recipient applies a revision at most once, applies revisions in order, validates before applying, and acknowledges only actual completion.

Receivers accept a control message only when all three checks of MVP §5 pass (device, account verification, and connection), the account has not changed identity since it was verified, the message arrived in the connection's room, the sender is authorized for that message type, and it is addressed to them. Ordinary chat text never triggers configuration changes or command execution, and no security-sensitive change depends on a language model's interpretation.

Each state acknowledgment is sent with an idempotency key derived from the message ID, revision, and state (§5), so a retried acknowledgment does not post twice. A recipient that receives a revision it has already applied acknowledges it again without reapplying it.

The authoritative current configuration and reconciliation state live in each application's own storage, outside chat history, so recovery works after missed or expired messages and offline periods: on reconnect, the recipient asks for the current revision.

The proposed envelope and state machine carry application-defined messages. The consuming application defines its setup payloads and reconciliation semantics (MVP §11).

## 11. Candidate test scenarios

These scenarios originated in did-root-auth §16.1. The CLI contract and MVP plan determine current acceptance. QR and control-message cases are exploratory.

| Area | Scenario | Expected result |
|---|---|---|
| Tokens | The iOS app and its extension find the token expired at the same time | One MAS refresh (§6). Both processes load the same stored credential generation |
| Tokens | On the measured host, `wait` and a worker command need a token at the same time | One coordinated MAS refresh (§6) |
| Tokens | A renewal's response is lost | Recover under MVP §4.3 and resume on the same device and crypto store |
| Tokens | The lease holder crashes during renewal | Another process can resume once the per-device lock is released |
| Tokens | A stale writer returns after another process has advanced the credential generation | It is discarded; the stored token is unchanged |
| Delivery | A worker crashes after fetching messages, before acknowledging | Unfinished messages become eligible again after lease expiry, subject to the delivery limit and reminder cooldown |
| Delivery | Two workers fetch at the same time | Serialize foreground calls. Never lease the same event to both workers at once |
| Delivery | A worker acknowledges half of a batch | The other half is delivered again after the lease expires, or at once after `release` |
| Delivery | A worker repeats an acknowledgment, or acknowledges after its lease expired | A completed acknowledgement is idempotent. An expired or superseded attempt returns `stale_lease` |
| Delivery | A message is delivered 5 times without an acknowledgment | It becomes `failed`, `status` reports it, and it wakes the agent no more |
| Replies | A worker replies, then crashes before acknowledging | The next worker's reply returns `duplicate: true`; the room has one reply |
| Replies | A send is `uncertain`, and the token is renewed before the retry | The CLI suppresses retransmission and reports uncertainty |
| Replies | A send's outcome is still unknown after 24 hours | It stays `uncertain`; nothing is resent automatically |
| Verification | The owner scans the agent's QR code | The owner's app verifies the agent's account. The agent's account verifies the owner's only after the agent's side confirms the scan, by a method still to be chosen (§9). Protocol events need no model turn. |
| Verification | The agent replaces its identity after connecting | The owner's app shows the agent as unverified and sends no control messages until it is verified again |
| Control | A revision is delivered twice | It is applied once; the repeated acknowledgment uses the same key and posts once |

## 12. Open questions

| Question | Current proposal |
|---|---|
| Which standard verification method agents use (MVP O9) | QR scanned by the owner first, as an experiment; test both (§9) |
| How an agent confirms that its owner scanned its QR code | Unresolved; must not be automatic on scan alone (§9) |
| How long to keep inbox and outbox records | No client pruning policy yet. Assess retention separately from the ten-minute delivery lease |
| Whether a hook-woken worker can act as the same agent (memory and persona) | Test on the measured host (§8) |
