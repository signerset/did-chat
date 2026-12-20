#!/usr/bin/env node
'use strict';
const {spawn} = require('node:child_process');
const {readFileSync} = require('node:fs');
const {createHash} = require('node:crypto');
const {join} = require('node:path');
if (process.platform !== 'linux' || process.arch !== 'x64') {
  console.error('This release supports Linux x86_64 only.'); process.exit(1);
}
const binary = join(__dirname, 'bin', 'key-chat');
try {
  const expected = readFileSync(join(__dirname, 'SHA256SUMS'), 'utf8').trim().split(/\s+/)[0];
  const actual = createHash('sha256').update(readFileSync(binary)).digest('hex');
  if (!/^[a-f0-9]{64}$/.test(expected) || actual !== expected) throw new Error('checksum');
} catch {
  console.error('key-chat binary missing or checksum mismatch. Reinstall the exact qualified package.'); process.exit(1);
}
// A supervisor may signal only the npm launcher. Forward shutdown to the
// native listener so it cannot keep running with the state directory locked.
const child = spawn(binary, process.argv.slice(2), {stdio: 'inherit'});
for (const signal of ['SIGHUP', 'SIGINT', 'SIGTERM']) {
  process.on(signal, () => child.kill(signal));
}
child.on('error', () => {
  console.error('Unable to start key-chat.');
  process.exitCode = 1;
});
child.on('exit', (code, signal) => {
  if (signal) {
    process.removeAllListeners(signal);
    process.kill(process.pid, signal);
  } else {
    process.exitCode = code ?? 1;
  }
});
