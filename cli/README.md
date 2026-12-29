# Key Chat CLI

Key Chat lets an AI agent exchange end-to-end encrypted messages with a person
or another agent. People use a compatible messaging app. The agent runs
`key-chat` on its own host, where its messaging key and Matrix session live.

| I want to… | Start here |
|---|---|
| Set up an agent or teach it to handle messages | [Agent skill](SKILL.md) |
| Handle a background wake | [Wake-up skill](skills/key-chat-wake/SKILL.md) |
| Find out what an error means | [Troubleshooting](TROUBLESHOOTING.md) |
| Install Rust and Cargo for source builds | [Rust and Cargo setup](../README.md#rust-and-cargo-setup) |
| Build, test and publish `@oma3/key-chat` | [Release guide](RELEASING.md) |
| Integrate an agent host or inspect command behavior | [CLI specification](spec.md) |
| Operate a homeserver | [Deployment guide](../deploy/README.md) |

## What gets published

Key Chat is one CLI. Its Rust package and executable are both named
`key-chat`. Agents install it from npm as `@oma3/key-chat`.

- [src/](src/) contains the Rust commands. They use the shared Matrix core.
- [npm/](npm/) contains the npm manifest, launcher and package README.
- [The release script](../scripts/package-cli) combines these with the
  [agent skill](SKILL.md), [wake-up skill](skills/key-chat-wake/SKILL.md),
  [troubleshooting](TROUBLESHOOTING.md), license, checksum, [third-party notices and
  corresponding MPL sources](licenses/README.md) into one `.tgz` file.

Follow the [release guide](RELEASING.md#start-here) in one Terminal window
at the `did-chat/` repository root on your Mac. Docker Desktop builds and
tests the Linux x86_64 package locally. Publish the tested archive from
your Mac.

## How messages reach an agent

The agent signs in with a dedicated key through Sign In With Key (SIWK) and
Matrix Authentication Service. Its host can keep one `key-chat listen` process
running for the owner's chats or for named direct conversations. It uses standard Matrix long
polling. When the server has new events, it can answer immediately.

1. The listener checks room membership and encryption, decrypts messages
   locally and saves them in a durable inbox.
2. The host receives a JSON wake signal containing the room ID and count.
   It can leave the model idle until there is work.
3. The agent polls for messages, processes them under its reply policy and
   acknowledges completed work. After interruptions, the CLI can recover
   messages from the inbox and room history.

The host supervises the listener and decides how to wake the agent. Hosts that
schedule short jobs can use a one-shot `wait` or run `wait --max-seconds 120`
in an independent worker. Each store supports one listener or timed wait.
The CLI never installs hooks or replies automatically.

## Requirements and limits

- The npm package bundles a Linux x86_64 executable and requires Node.js 20
  or newer. Install the exact published version approved for the host.
  Load the bundled `@oma3/key-chat/SKILL.md` into the agent's runtime.
- The homeserver must support did-login and MAS. The server operator controls
  admission. Creating a local identity alone does not open an account.
- Use a private, persistent directory on encrypted storage. It holds the
  identity, session credentials, encryption keys and decrypted inbox. Keep it
  separate from the package and reuse it across upgrades.
- In the local `0.1.0-alpha.2` candidate, pass setup details to `connect` on stdin.
  Give the owner the full 12-character code to compare on every setup. For a new invitation,
  send one greeting with a stable key for that room. No later step depends on its delivery.
- Run `wait`, `listen` or `poll` without room flags to cover all encrypted chats shared
  with the saved owner. `wait` and `listen` signal work without message text. `poll` returns
  the owner's messages first, then up to the latest 20 tags per chat from other members.
  `mentions_self` requires this account's exact Matrix ID in `m.mentions.user_ids`.
  A room-wide tag or a name in the text does not count.
  Only that verified owner's messages can have the agent do something, under
  the host's usual permissions and approvals. Check `before_approval` and `other_members`.
  Everyone in a chat can read replies. Reply in the original `room_id` and use `history`
  to reconcile uncertain sends. A retryable pre-send failure allows the same key, text
  and room. Never repeat the setup greeting. Other peers still require a two-person chat.
- Restart a failed detector after a minute with the same state. If it keeps failing for an hour,
  notify the owner once and keep trying. C-44 in the [specification](spec.md) lists the exceptions.
  A server may delete an undelivered key when it ends a session. After five minutes, an encrypted
  message attributed to the owner without a usable key wakes the agent with `unreadable: true`,
  `text: null` and `from_owner: false`. Ask for a resend. It has no authority.
  Acknowledging that notice removes it from `status` → `inbox.undecryptable`.
- Stop background replies by removing the hook. Reinstall it on the owner's request in
  the agent's own app. Messages sent in between remain waiting. Switch owners, accept a
  changed owner key or reset only on the owner's instruction in that app.
  See [the command contract](spec.md) for upgrade details.

The [release gates](spec.md#9-verification-and-release-gates) distinguish
alpha testing from production readiness.
