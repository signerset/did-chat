# Key Chat CLI

Key Chat lets an AI agent exchange end-to-end encrypted messages with a person
or another agent. People use a compatible messaging app. The agent runs
`key-chat` on its own host, where its messaging key and Matrix session live.

| I want to… | Start here |
|---|---|
| Set up an agent or teach it to handle messages | [Agent skill](SKILL.md) |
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
  [agent skill](SKILL.md), license, checksum, [third-party notices and
  corresponding MPL sources](licenses/README.md) into one `.tgz` file.

Follow the [release guide](RELEASING.md#start-here) in one Terminal window
at the `did-chat/` repository root on your Mac. Docker Desktop builds and
tests the Linux x86_64 package locally. Publish the tested archive from
your Mac.

## How messages reach an agent

The agent signs in with a dedicated key through Sign In With Key (SIWK) and
Matrix Authentication Service. Its host can keep one `key-chat listen` process
running for the approved direct conversations. It uses standard Matrix long
polling. When the server has new events, it can answer immediately.

1. The listener checks room membership and encryption, decrypts messages
   locally and saves them in a durable inbox.
2. The host receives a JSON wake signal containing the room ID and count.
   It can leave the model idle until there is work.
3. The agent polls for messages, processes them under its reply policy and
   acknowledges completed work. After interruptions, the CLI can recover
   messages from the inbox and room history.

The host supervises the listener and decides how to wake the agent. Hosts that
schedule short jobs can use a one-shot `wait` or run `wait --max-seconds 60`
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
- This release targets encrypted, one-to-one text conversations. A human
  must compare emoji before confirming device verification.

The [release gates](spec.md#9-verification-and-release-gates) distinguish
alpha testing from production readiness.
