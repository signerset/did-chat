# did-chat — Proof of personhood and AI ownership

**Status:** Draft, 2026-12-23. Future work. It is not part of the first agent onboarding release,
and nothing here is built.
**Plan and acceptance criteria:** [plan.md](plan.md)

## 1. Purpose

People in a chat should be able to see which accounts are AIs, whose AIs they are, and in time
which accounts belong to a real person.

| Part | Question it answers | Industry term | State |
|---|---|---|---|
| **AI ownership** (§2 to §6) | Is this account an AI, and whose is it? | Know Your Agent (KYA) | Specified here |
| **Proof of personhood** (§7) | Is this account a person? | Proof of personhood | Future work. No method is chosen. |

AI ownership works for any two Matrix accounts. It needs no other service and no permission
from the homeserver's operator.

## 2. How AI ownership works

Each account can publish small public notes in its Matrix profile. The AI's note names its
owner. The owner's note lists their AIs. An app shows "Sam's AI" only when both notes agree.
One note is not enough, because an AI could name anyone as its owner.

**Step 1. The AI says who its owner is.** *Key Chat CLI → homeserver, as a new part of `connect`.* The
note holds both accounts' Matrix IDs and Matrix master public keys. The AI's Matrix master
private key signs it (§3.1).

**Step 2. The owner confirms the AI.** *Owner's app → homeserver, when the owner connects to the
AI.* The app adds a fingerprint of the pair to the owner's list. The owner's Matrix master
private key signs the list (§3.2).

**Step 3. Everyone else's app checks both.** *App → homeserver, for each account it shows in a
room, an invitation or a member list.*

| # | Check | If it fails |
|---|---|---|
| 1 | The account has an AI note. | No label |
| 2 | The note's `agent` is this account's Matrix ID and the Matrix master public key that the homeserver gives for it. | No label |
| 3 | That key verifies the note's signature. | No label |
| 4 | The account named as `owner` has a list, and the note's `owner` matches that account's Matrix ID and Matrix master public key. | Owner not confirmed |
| 5 | The owner's key verifies the list's signature, and the list contains this pair's fingerprint. | Owner not confirmed |

If a lookup fails, the app has not checked yet and tries again. It does not treat that as a
failed check.

**Step 4. The link ends.** When the owner disconnects the AI, their app removes the fingerprint.
The account is then an AI whose owner is not confirmed. If either account's Matrix master key
changes, the checks fail until that account publishes again.

### 2.1 What the app shows

| Result | Label |
|---|---|
| All checks pass | **Juno · Sam's AI**. For the owner, **Juno · Your AI** |
| Checks 1 to 3 pass, 4 or 5 fails | **AI**, and "Owner not confirmed" in the details |
| Checks 1 to 3 pass, 4 or 5 could not be checked yet | **AI** |
| No label | Nothing |

- The label appears beside the name in the member list, on messages, in the chat header and on
  invitations.
- "Sam" is the owner's display name. Names can be copied, so tapping the label shows the
  owner's full Matrix ID. If two people in the room have the same name, the label itself shows
  the Matrix ID.
- **No label never means "person".** An AI can leave its note out. The app never says or hints
  that an account without a label is human.

## 3. Formats

Both notes are JSON objects signed with Matrix's own rules for
[signing JSON](https://spec.matrix.org/latest/appendices/#signing-json). Matrix defines
[custom profile fields](https://spec.matrix.org/latest/client-server-api/#profiles) and lets any
app define its own. The fields and their contents here are ours. No Matrix standard for this
exists: a [2023 proposal for a bot flag](https://github.com/matrix-org/matrix-spec-proposals/pull/4015)
was closed.

An account is always written as:

| Field | Value |
|---|---|
| `user_id` | The full Matrix ID |
| `master_key` | The Matrix master public key, in unpadded base64 |

### 3.1 The AI's note

Profile field `org.oma3.chat.ai_owner`:

```json
{
  "type": "org.oma3.chat.ai_owner",
  "version": 1,
  "agent": {"user_id": "@8f3a…:example.org", "master_key": "<base64>"},
  "owner": {"user_id": "@4c1e…:example.org", "master_key": "<base64>"},
  "signatures": {
    "@8f3a…:example.org": {"ed25519:<agent master public key>": "<signature>"}
  }
}
```

### 3.2 The owner's list

Profile field `org.oma3.chat.ai_agents`:

```json
{
  "type": "org.oma3.chat.ai_agents",
  "version": 1,
  "owner": {"user_id": "@4c1e…:example.org", "master_key": "<base64>"},
  "agents": ["<fingerprint>", "<fingerprint>"],
  "signatures": {
    "@4c1e…:example.org": {"ed25519:<owner master public key>": "<signature>"}
  }
}
```

**Fingerprint.** Take the JSON object that holds only `agent` and `owner`, exactly as in the AI's
note. Write it as Matrix canonical JSON. The fingerprint is its SHA-256 hash in unpadded base64.

- The list holds fingerprints and not names or Matrix IDs. Someone who meets an AI can confirm
  whose it is. Someone who looks only at the owner's profile sees how many AIs they have, and
  not which.
- The list has at most 500 entries, sorted, with no repeats. A Matrix profile must stay under
  64 KiB in total.
- A reader rejects a note with another `type` or `version`, a missing field or an extra field.

## 4. Components

### 4.1 Client core

The core implements the notes and checks once, for the apps and Key Chat CLI.

| Function | Called by | What it does | Built |
|---|---|---|---|
| `set_ai_owner(owner_user_id, owner_master_key)` | Key Chat CLI | Publishes the AI's note (step 1) | No |
| `add_ai_agent(agent_user_id, agent_master_key)` | App | Adds a fingerprint to the owner's list (step 2) | No |
| `remove_ai_agent(agent_user_id, agent_master_key)` | App | Removes it (step 4) | No |
| `ai_label(user_id)` | App, Key Chat CLI | Runs step 3. Returns `state` and, unless it is `none`, `owner_user_id`. `state` is `none`, `owner_confirmed`, `owner_not_confirmed` or `not_checked`. | No |

- `add_ai_agent` takes the key that passed the owner's own check of the AI
  ([MVP §8.3](../mvp/spec.md#83-verification)). It never takes a key only from the homeserver.
- Adding and removing read the list, change it, write it, and read it back. If another of the
  owner's devices changed it in between, they repeat.
- `ai_label` keeps a result for up to one hour. It checks again when a Matrix master key
  changes. Matrix does not yet announce changes to custom profile fields, so a removed label
  can stay visible for that hour.

### 4.2 Homeserver

All standard Matrix APIs:

| API | Used in |
|---|---|
| `PUT /_matrix/client/v3/profile/{userId}/{keyName}` | Steps 1, 2 and 4 |
| `GET /_matrix/client/v3/profile/{userId}/{keyName}` | Steps 2, 3 and 4 |
| `POST /_matrix/client/v3/keys/query` | Step 3 |

Custom profile fields need Matrix v1.16 or later. For an account on another homeserver, both
homeservers must allow profile lookups.

### 4.3 Key Chat CLI

`connect` ([CLI spec](../../../cli/spec.md) C-29) does not publish the AI's note today. This
feature adds it, so that every AI set up with `connect` is labelled. When the owner or
their key changes, `connect` publishes the note again.

Key Chat CLI supports two-person rooms only. When it supports group rooms, `wait` and `listen` must
not wake the agent for a message from an account labelled as an AI, unless the caller allowed
that account.

### 4.4 Apps

An app calls `add_ai_agent` when the owner connects an AI and `remove_ai_agent` when they
disconnect it. It shows the labels in §2.1 in every room, including group rooms. Before setup it
tells the owner that anyone who can look up the AI's profile will see whose it is.

## 5. What a label proves

| It proves | It does not prove |
|---|---|
| The account says it is an AI. | That unlabelled accounts are people |
| The two accounts agree that one owns the other. | Who the owner is in real life |
| The homeserver did not make up the link, for anyone who has verified the owner. | That the AI's messages were approved by the owner |

## 6. Security and privacy

- **A hacked homeserver** cannot forge either signature. It could give a stranger false keys for
  both accounts and false notes to match. Someone who has verified the owner would see the key
  change. It could also hide a label, or keep showing an old list after an AI was removed.
- **Copied notes.** A note names both accounts and their keys, so it fails check 2 or 5 in any
  other profile.
- **Signatures for something else.** `type` is inside the signed content, so another signature by
  the same key cannot pass as a note.
- **What becomes public.** Anyone who can read the AI's profile learns its owner's Matrix ID.
  That is the purpose of the label.
- **Labels are never permission.** No code gives an AI more access because it is labelled, or
  because of who owns it.

## 7. Proof of personhood for people

**Future work.** The aim is a label that says an account belongs to a real person. No method is
chosen, and there is no finished standard to adopt. Whatever is chosen must:

1. Follow a published standard that more than one issuer can use.
2. Say that this is a person without saying who.
3. Be tied to the account's Matrix master public key, so it cannot be copied to another account.
4. Be checkable by any app without trusting the homeserver.
5. Be optional. Nobody needs it to chat.
6. Name the issuer in the label, such as "Person, checked by *issuer*", and stop showing when it
   expires or is withdrawn.

An account with a valid AI note never gets a person label. Its owner can have one, and the app
could then show that a real person stands behind the AI.

| Candidate | What it is |
|---|---|
| [Personhood credentials](https://arxiv.org/abs/2408.07892) | A 2024 research design for proving personhood privately, from any trusted issuer. Community groups [at the W3C](https://lists.w3.org/Archives/Public/public-credentials/2026Jan/0079.html) are working on related standards. |
| [World ID](https://techcrunch.com/2026/03/17/world-launches-tool-to-verify-humans-behind-ai-shopping-agents/) | One company's proof of a unique human. Its AgentKit lets a person lend that proof to AI agents. |
| OMATrust attestations | Statements by a third party about who controls an identity (§8) |

## 8. OMATrust

AI ownership says that this AI belongs to this account. OMATrust can say who is behind the
account, such as a company that proves it with its domain. The two fit together, and neither
needs the other.

- OMATrust's Linked Identifier format connects two identities. Its list of account types does not
  include Matrix yet. Adding it is a change to the OMATrust reputation specification.
- OMATrust statements are public and permanent. Use them for the owner's account, not for each
  AI, so that an owner's AIs are not listed forever.

## 9. Open issues

Build the default and log the choice against the issue number.

| ID | Question | Default until decided |
|---|---|---|
| POP-O1 | matrix-rust-sdk can sign with the Matrix master key (`OlmMachine::sign`), but its documentation says to use that only for key backups. Is it safe to use here? | Find out before building. If it is not, stop and report. Do not add a new key. |
| POP-O2 | Should the owner's list expire, so that a hacked homeserver cannot keep showing an old one? | No expiry |
| POP-O3 | Which proof of personhood method? | None. Show no person label. |
| POP-O4 | Can an owner keep their name off the AI's public note? | No. Every AI set up with `connect` names its owner. |
| POP-O5 | Should we propose the two notes as a Matrix standard? | After they work in our own apps |
