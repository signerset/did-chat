'use strict';
const {readFileSync, readdirSync, statSync} = require('node:fs');
const {createHash} = require('node:crypto');
const {join} = require('node:path');
const binary = join(__dirname, 'bin/key-chat');
const bytes = readFileSync(binary);
if (bytes.subarray(0,4).toString('hex') !== '7f454c46' || bytes[4] !== 2 || bytes[5] !== 1 || bytes.readUInt16LE(18) !== 62) throw new Error('Expected Linux x86_64 ELF');
if (!(statSync(binary).mode & 0o111)) throw new Error('Binary must be executable');
const expected = readFileSync(join(__dirname, 'SHA256SUMS'), 'utf8').trim().split(/\s+/)[0];
if (createHash('sha256').update(bytes).digest('hex') !== expected) throw new Error('Checksum mismatch');
for (const file of ['SKILL.md', 'TROUBLESHOOTING.md', 'skills/key-chat-wake/SKILL.md', 'LICENSE', 'THIRD_PARTY_NOTICES.txt', 'RUST-COPYRIGHT.html']) {
  if (!readFileSync(join(__dirname, file)).length) throw new Error('Missing ' + file);
}
const notices = readFileSync(join(__dirname, 'THIRD_PARTY_NOTICES.txt'), 'utf8');
const sources = [...notices.matchAll(/^  Source MPL-SOURCES\/([\w.+-]+\.crate)  SHA-256 ([0-9a-f]{64})$/gm)];
if (!sources.length || sources.length !== readdirSync(join(__dirname, 'MPL-SOURCES')).length) {
  throw new Error('Incomplete MPL source set');
}
for (const [, name, digest] of sources) {
  const archive = readFileSync(join(__dirname, 'MPL-SOURCES', name));
  if (createHash('sha256').update(archive).digest('hex') !== digest) throw new Error('Incorrect source for ' + name);
}
