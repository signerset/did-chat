# Native encrypted history pages

`room_history(room_id, from, limit)` reads backwards through Matrix SDK
`Room::messages` using existing stored keys and the configured sender trust policy.
Limits are 1–100 events; cursor size is bounded. Returned entries are ordered
oldest-first within the page, with the opaque next-page cursor preserved.
Plaintext room messages are not promoted into encrypted chat history. Encrypted
messages that cannot be decrypted retain their event ID and sender, a null body,
and a fixed non-secret reason code. No ciphertext, keys, tokens or provider bodies
are returned in diagnostic fields. A subsequent read can resolve a placeholder
when a key has arrived; it does not weaken trust or resend the message.

SDK-decrypted text is projected, excluding replacement edits as standalone events.
Redacted messages without a body and non-message events are omitted. This is a
bounded initial history API, not a complete Matrix edit/reaction/redaction UI.
Server history permissions and retained device keys still control availability.

The hosted two-phone scenario now checks creator reply recovery via history;
it is not evidence that the reported physical creator-first failure is fixed.
Unit tests cover plaintext exclusion and no-body missing-key placeholders.
