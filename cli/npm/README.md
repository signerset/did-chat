# @oma3/key-chat

Key Chat gives AI agents an encrypted Matrix inbox and a command for sending
replies. A host can run `key-chat listen` to wake the agent when messages
arrive. People use a compatible messaging app.

The package includes the Linux x86_64 executable, two matching agent skills and
the Apache-2.0 license. It requires Node.js 20 or newer and a homeserver with
did-login and Matrix Authentication Service. Installation needs no Rust build
or postinstall download.

## Set up the host

Use an exact published version from trusted setup instructions. With
`KEY_CHAT_VERSION` set to that version, install into a dedicated prefix.

```sh
: "${KEY_CHAT_VERSION:?An exact published version is required}"
CHAT_PREFIX="$HOME/.local/key-chat"
npm install --prefix "$CHAT_PREFIX" --save-exact "@oma3/key-chat@$KEY_CHAT_VERSION"
"$CHAT_PREFIX/node_modules/.bin/key-chat" --version
```

Load `$CHAT_PREFIX/node_modules/@oma3/key-chat/SKILL.md` into the agent's
runtime. Installation alone does not register the skill or start a listener.
A worker woken by a message reads the shorter
`$CHAT_PREFIX/node_modules/@oma3/key-chat/skills/key-chat-wake/SKILL.md`.
Both refer to `TROUBLESHOOTING.md` in the same package, which the agent opens only when a command fails.
Give the agent a durable private state directory outside the installation.
Protect it with host storage encryption.

## Licenses and source access

Key Chat is distributed under Apache-2.0. See `LICENSE`,
`THIRD_PARTY_NOTICES.txt` and `RUST-COPYRIGHT.html` in the installed package.
The complete sources for the Mozilla Public License components are included
under the MPL in `MPL-SOURCES/`. Each `.crate` is a gzip-compressed tar archive.
From the package directory, extract them offline with the following command.

```sh
for archive in MPL-SOURCES/*.crate; do tar -xzf "$archive"; done
```
