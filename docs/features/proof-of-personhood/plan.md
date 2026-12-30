# did-chat — Proof of personhood and AI ownership — Implementation plan

**Specification:** [spec.md](spec.md)
**Date:** 2026-12-23

**Future work.** Start after the first agent onboarding release. Phases 1 to 4 build AI ownership.
Phase 5 is proof of personhood and waits for a decision (POP-O3). Tests cite the acceptance criteria below as `POP-nnn`.

## Acceptance criteria

| ID | Criterion |
|---|---|
| POP-001 | An app shows an owner's name on an AI only when both accounts' notes pass all five checks. |
| POP-002 | An AI that names an owner who has not confirmed it shows as an AI with no owner name. |
| POP-003 | An account without a valid AI note shows no label. Nothing in the app says or hints that it is a person. |
| POP-004 | A changed, copied or wrongly signed note never produces a label. |
| POP-005 | A failed lookup is never shown as a failed check, and the app tries again. |
| POP-006 | The owner's profile does not show which AIs they have to someone who does not already know them. |
| POP-007 | Every AI set up with `connect` has its note, with no extra step for the owner or the AI. |
| POP-008 | Removing an AI removes the owner's name from its label for everyone within one hour. |
| POP-009 | Two of the owner's devices can change the list at the same time without losing an entry. |
| POP-010 | Labels work in group rooms with several AIs and owners, including people with the same name. |
| POP-011 | No code path gives an account more access because of a label. |

## Phase 1: Client core

### Entry criteria

- POP-O1 is answered.

### Work items

- The two notes, the fingerprint and the four functions in spec §4.1, in the core and the Swift
  and Kotlin bindings.
- Fixed test vectors with test keys, so that another implementation can check itself.

### Tests

| # | Test |
|---|---|
| P1-01 | The test vectors give the same canonical JSON, fingerprint and signatures on every platform. POP-001 |
| P1-02 | Two local accounts publish both notes. A third account's `ai_label` returns `owner_confirmed` with the owner's Matrix ID. POP-001 |
| P1-03 | With only the AI's note, `ai_label` returns `owner_not_confirmed`. With only the owner's list, it returns `none`. POP-002, POP-003 |
| P1-04 | `ai_label` returns `none` for an AI note with each of: a changed field, another account's signature, another `type` or `version`, a missing or extra field, and a copy placed in another account's profile. POP-004 |
| P1-05 | `ai_label` returns `owner_not_confirmed` for a list with each of: a changed entry, another account's signature, and a copy from another owner's profile. POP-004 |
| P1-06 | Replacing either account's Matrix master key ends the label until that account publishes again. POP-004 |
| P1-07 | The profile lookup, the key lookup or the owner's homeserver is unavailable. The result is `not_checked`, and it is right once the service is back. POP-005 |
| P1-08 | The owner's list contains no Matrix ID, name or key of an AI. POP-006 |
| P1-09 | Two of the owner's devices add different AIs at the same moment, 50 times. Both entries are always there at the end. POP-009 |
| P1-10 | A list with 500 entries can be stored. The 501st is refused with a clear error, and the list does not change. |
| P1-11 | After a removal, a cached result is no older than one hour. A changed master key is noticed at once. POP-008 |

## Phase 2: Key Chat CLI

### Work items

- Add publishing the AI's note to `connect`, and to C-29 in the [CLI spec](../../../cli/spec.md).

### Tests

| # | Test |
|---|---|
| P2-01 | After `connect` on a clean machine, the note is in the AI's profile and names the owner from the setup details. POP-007 |
| P2-02 | Running `connect` again changes nothing. Running it after the owner or their key changed replaces the note. POP-007 |
| P2-03 | If publishing fails, `connect` reports the step. A rerun publishes the note. POP-007 |

## Phase 3: Apps

### Entry criteria

- The app's group rooms are merged, so labels can be built into them.

### Work items

- Add an AI to the owner's list when they connect it. Remove it when they disconnect it.
- Show the labels in spec §2.1 in the member list, on messages, in the chat header and on
  invitations.
- Tell the owner before setup that the link is public. In agent onboarding, that belongs under
  **Learn more** on the setup screen.

### Tests

| # | Test |
|---|---|
| P3-01 | Connecting an AI adds it to the list. Another person in a room with it sees the owner's name. The owner sees "Your AI". POP-001 |
| P3-02 | A group room with two people, two AIs with different owners, and one AI whose owner is not confirmed shows the right label for each. POP-002, POP-010 |
| P3-03 | Two people in the room have the same display name. The label shows the owner's Matrix ID. POP-010 |
| P3-04 | An account with no AI note shows nothing, in every place a label can appear. POP-003 |
| P3-05 | Disconnecting an AI removes the owner's name from its label on another person's phone within one hour. The account still shows as an AI. POP-008 |
| P3-06 | A review of the code finds no access decision that depends on a label. POP-011 |

## Phase 4: Staging

### Tests

| # | Test |
|---|---|
| P4-01 | On two real iPhones and a real agent, both people see the right label in a direct chat and in a group room. POP-001, POP-010 |
| P4-02 | A person who has not seen the labels explains what "Sam's AI" and "AI" mean, and does not conclude that an unlabelled account is a person. POP-003 |

Group rooms with an agent in them need Key Chat CLI to support group rooms, which is not
planned here. Until then P4-01 uses an agent account that signs in with a test client for the
group room.

## Phase 5: Proof of personhood

Not started. It needs a decision on POP-O3 first. Compare the candidates in spec §7 against its
six requirements, and write the result into the spec before any code.
