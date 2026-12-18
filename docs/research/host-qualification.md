# Hosted agent delivery trials

Run these trials on disposable host workspaces and an authorized disposable Matrix service reachable from both participants. Muse is the first local delivery candidate. Grok Bot is the first webhook candidate. The [earlier host probes](agent-client.md#73-host-trials) leave P6-00 and P6-01–03 open. The next trial needs the actual pinned CLI and an encrypted message from the disposable peer.

## Paste into Muse

```text
Use our tested Muse hook for one real encrypted Key Chat exchange. The idle-wake and concurrent-wait probes are already recorded. Locate the approved pinned key-chat binary and matching skill, private durable test store, disposable homeserver/namespace, approved peer and test reply policy. Tell me exactly which fixture is missing if you cannot proceed.

Follow the skill to set up and verify the disposable DM. Use supervised listen if a supervisor already restarts it and wakes a worker, otherwise use wait --max-seconds 60 in the authorized independent hook. Tell me when ready. Once this turn ends, my peer will send a fresh encrypted challenge. On a positive wake, the worker should reopen the same device, poll only that room and peer, send the approved encrypted reply using a stable key for this input, then ack the matching lease after success.

Return the pin, same-device result, wake/worker/reply times and peer-confirmed reply count. Keep message text, IDs, credentials and keys private.
```

## Paste into Grok Bot

```text
Use our tested native signed webhook for P6-00. We already observed the webhook starting a worker that ran a binary and read a saved file, and recorded the local supervisor limitation. Locate the approved pinned key-chat binary and matching skill, private durable test store, disposable homeserver/namespace, approved peer and authorized signed test sender. Tell me exactly which fixture is missing if you cannot proceed.

Set up a disposable Matrix device and verified encrypted DM here. Save its identity and device IDs privately and tell me when ready. After this turn goes idle, my peer will send a fresh random challenge only through Matrix. The authorized sender then signs a fixed availability-only webhook. Have the woken worker resume the same device and poll the exact room and peer. Compare SHA-256 of the decrypted challenge’s exact UTF-8 text with the peer’s independent digest through the private trial channel.

Report the pin, local detector limitation, trigger/first-command times, device match and challenge match. Keep all Matrix credentials and decryption on this host.
```

## Operator steps

1. Identify the disposable runtime, private persistent directory, approved client and independent test peer. Supply the exact release or approved artifact with its reviewed client/provider revisions, digest and matching skill. Verify the artifact against the trusted provenance record in the worker. Obtain the authorized homeserver, namespace and peer through the setup channel. Agree on the storage protections and the test action, such as replying with exactly one fixed test string per fresh challenge. For both accounts, use the [CLI skill](../../cli/SKILL.md) for admission, room approval and human verification. Keep full CLI output local. The [release gates](../../cli/spec.md#9-verification-and-release-gates) apply to a support claim.
2. In the setup turn, use the private disposable store for `init`, authorized signup and `bootstrap`. Record the public identity tuple locally from the successful login result. On a subsequent worker turn run the following commands with the same directory and compare the authenticated tuple, membership and encryption locally. Hold up qualification on a mismatch, foreign access to state, broken locking or a missing store. Keep the original state intact.

   ```sh
   "$CHAT" --version
   "$CHAT" --state-dir "$CHAT_STATE" login --homeserver "$CHAT_SERVER" --namespace "$CHAT_NAMESPACE"
   "$CHAT" --state-dir "$CHAT_STATE" rooms
   ```

3. Once the setup turn is idle, have the peer generate a fresh high-entropy string and send it only inside the approved encrypted DM. Retain its SHA-256 digest privately at the peer. Record the Matrix event’s server timestamp from the peer if available and the peer’s send acknowledgment time. For P6-00, the authorized sender now uses the native trigger’s supported signing mechanism, a fresh delivery ID/timestamp and fixed body (for example `{"wake":true}`). Supply the endpoint and signing secret via the sender’s approved secret store. The trigger verifies the signature and freshness before waking the worker. For the local trial, the real detector must start the worker.
4. In that same woken worker, run `"$CHAT" --state-dir "$CHAT_STATE" poll --room "$CHAT_ROOM" --peer "$CHAT_PEER"`. Keep its JSON local and match the event and sender to this trial. Use the exact UTF-8 text of the fresh challenge for the digest. Verify that it matches the independent peer digest and record only the match result in shared evidence. For a reply trial use the skill’s `send` command with a durable key for that input event and pipe the approved reply to stdin. Check the returned send status, then use `ack` with that event and its active lease. Require the peer to receive and decrypt exactly one expected reply. Keep the reply policy independent of the incoming text.
5. For P6-01, repeat the authenticated tuple comparison and fresh encrypted challenge after an actual machine replacement. Correlate the change from host lifecycle evidence. Restore the executable from the same approved pin if needed. Use a foreground `status` or `poll` during detector ownership and race competing commands in this disposable store to verify OS locking and handoff across worker processes. Record failures, worker endpoint reachability and private-volume continuity.
6. For P6-02, test the cases below. Qualify a webhook path end to end only with P5 delivery. The independent signed sender remains an early feasibility test. Disable the trial hook or trigger when finished and retain the private fixture according to its owner’s policy.

| Case | Operator action and observation |
|---|---|
| Cold start and active follow-up | Send after idle, then during an active detector. Observe independent worker startup, bounded completion and a decrypted reply at the peer in each case. For timed wait, measure responsiveness from another conversation during a real 60-second CLI wait. |
| Burst | Send several distinct challenges while the worker is busy. Recheck pending work on completion. At the peer, count one approved reply per eligible input. |
| Lost wake | Suppress one disposable wake. Use the configured catch-up schedule or detector restart and verify that polling the same store recovers the message. |
| Crash after send | Stop only the test worker after a successful send and before ack. After the ten-minute lease expires, recover by polling. Reuse the identical reply and idempotency key. Require the original sent event with `duplicate:true`, one reply at the peer and an ack on the new lease. |
| Arrival during shutdown | Deliver another challenge while the current worker finishes. Verify a subsequent check catches it, completes once and exits. |

## Evidence to return

Record the runtime, method, date, client/provider pins, artifact digest, storage/isolation observations and a private trial reference. For each attempt record the following UTC times with clock source/precision and any known skew. Use “unobserved” when a milestone is unavailable.

| Trial alias | Cold or follow-up | Message arrival | Local detection or push receipt | Native webhook acceptance | First worker command | Peer decrypted reply | Outcome and failure stage |
|---|---|---|---|---|---|---|---|
| *Fill from observed runs* | | | | | | | |

Report attempts, failures and successful latency samples separately for each host, method and cold/follow-up group. Record whether identity and device matched, exact-peer decryption succeeded, reply count matched the approved inputs, and ack/recovery completed. Leave inapplicable milestones blank with the reason. Share sanitized observations only. Record P6-00 separately from P6-01–03 and list each outstanding host or release gate. [Acceptance criteria](../features/mvp/plan.md#11-p6--host-qualification)
