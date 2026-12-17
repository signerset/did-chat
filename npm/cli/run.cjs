#!/usr/bin/env node
'use strict';
const {spawnSync} = require('node:child_process');
const {readFileSync} = require('node:fs');
const {createHash} = require('node:crypto');
const {join} = require('node:path');
if (process.platform !== 'linux' || process.arch !== 'x64') {
  console.error('This release supports Linux x86_64 only.'); process.exit(1);
}
const binary = join(__dirname, 'bin', 'did-chat');
try {
  const expected = readFileSync(join(__dirname, 'SHA256SUMS'), 'utf8').trim().split(/\s+/)[0];
  const actual = createHash('sha256').update(readFileSync(binary)).digest('hex');
  if (!/^[a-f0-9]{64}$/.test(expected) || actual !== expected) throw new Error('checksum');
} catch {
  console.error('did-chat binary missing or checksum mismatch. Reinstall the exact qualified package.'); process.exit(1);
}
const result = spawnSync(binary, process.argv.slice(2), {stdio: 'inherit'});
if (result.error) { console.error('Unable to start did-chat.'); process.exit(1); }
process.exit(result.status ?? 1);
