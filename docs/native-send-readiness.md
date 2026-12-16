# Fresh membership before encrypted sends

The phone report on 2026-12-16 distinguishes first inviter send after acceptance
(server accepted, receiver missing) from second send (received). Sending before
acceptance also worked. This is evidence of a timing-sensitive failure, not yet
proof of a specific missing-key cause.

The wrapper previously used cached membership to send. Matrix SDK 0.19.1
`ensure_room_encryption_ready` only fetches members when the member cache is
incomplete. A complete cache can predate acceptance. It does await dirty/untracked
device-key queries and room-key sharing before encrypting and uploading.

`send_text` now processes a non-long-poll incremental sync under the same runtime
and crypto-store serialization as the subsequent SDK send. Sync failure stops the
send; post-sync membership/encryption are rechecked. No arbitrary sleep, message
resend, trust relaxation, forced key rotation, or store reset is introduced.
The SDK still owns key distribution. A successful key upload is not a recipient
acknowledgement or delivery receipt. A newly joined member arriving after the sync
snapshot remains subject to normal Matrix history-visibility and SDK handling.

`inviter_first_after_acceptance` is registered in P1 stack acceptance. It primes
the inviter member cache before joining, then syncs only the invitee, sends the
first post-acceptance message, and requires that exact event to decrypt before
sending a second. It repeats with a pre-acceptance send and checks history.
This real-stack regression must run on an available disposable MAS/Synapse fixture;
compilation alone does not qualify it. Physical reproduction remains necessary.

Receiver-side late-key replay is a separate risk: the current message callback
publishes decrypted room-message events only. History refresh can retry stored
events with subsequently available keys. This send-side ordering change does
not claim to implement automatic replay or prove which side lost the phone event.
