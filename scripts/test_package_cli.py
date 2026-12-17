"""Offline provenance guard regressions; no Cargo or release publication."""
import ast
import hashlib
import json
import os
import platform
import runpy
import select
import shutil
import signal
from unittest.mock import patch
import subprocess
import tempfile
import unittest
from pathlib import Path

source = Path(__file__).with_name('package-cli').read_text()
function = next(n for n in ast.parse(source).body if isinstance(n, ast.FunctionDef) and n.name == 'clean_revision')
namespace = {'subprocess': subprocess}
exec(compile(ast.Module(body=[function], type_ignores=[]), 'package-cli', 'exec'), namespace)
clean_revision = namespace['clean_revision']

class SourceGuardTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.git('init', '-q')
        self.git('config', 'user.name', 'Test')
        self.git('config', 'user.email', 'test@example.invalid')
        (self.root/'source').write_text('original')
        self.git('add', 'source')
        self.git('commit', '-qm', 'fixture')

    def tearDown(self):
        self.temp.cleanup()

    def git(self, *args):
        return subprocess.check_output(['git', *args], cwd=self.root, text=True).strip()

    def test_clean_revision_is_exact(self):
        self.assertEqual(clean_revision(self.root), self.git('rev-parse', 'HEAD'))

    def test_modified_tracked_source_rejected(self):
        (self.root/'source').write_text('modified')
        with self.assertRaises(SystemExit):
            clean_revision(self.root)

    def test_staged_source_rejected(self):
        (self.root/'source').write_text('modified')
        self.git('add', 'source')
        with self.assertRaises(SystemExit):
            clean_revision(self.root)

    def test_untracked_source_rejected(self):
        (self.root/'new-source').write_text('untracked')
        with self.assertRaises(SystemExit):
            clean_revision(self.root)

@unittest.skipUnless(platform.system() == 'Linux' and platform.machine() == 'x86_64'
                     and shutil.which('node'), 'launcher requires Linux x86_64 with Node.js')
class LauncherTests(unittest.TestCase):
    def test_stop_reaches_native_listener_and_tampering_fails_closed(self):
        with tempfile.TemporaryDirectory() as temporary:
            package = Path(temporary)
            wrapper = package / 'run.cjs'
            shutil.copy2(Path(__file__).resolve().parents[1] / 'npm/cli/run.cjs', wrapper)
            binary = package / 'bin/key-chat'
            binary.parent.mkdir()
            binary.write_text('#!/bin/sh\necho "$1"\nexec sleep 30\n')
            binary.chmod(0o700)
            digest = hashlib.sha256(binary.read_bytes()).hexdigest()
            (package / 'SHA256SUMS').write_text(digest + '  bin/key-chat\n')
            command = ['node', str(wrapper), 'listen']
            with subprocess.Popen(command, stdout=subprocess.PIPE) as launcher:
                try:
                    self.assertTrue(select.select([launcher.stdout], [], [], 10)[0])
                    self.assertEqual(launcher.stdout.readline(), b'listen\n')
                    launcher.terminate()
                    # The inherited stdout stays open until the native child exits.
                    launcher.communicate(timeout=5)
                    self.assertEqual(launcher.returncode, -signal.SIGTERM)
                finally:
                    if launcher.poll() is None:
                        launcher.kill()
            binary.write_text('#!/bin/sh\necho unverified\n')
            result = subprocess.run(command, capture_output=True, timeout=10)
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(result.stdout, b'')
            self.assertIn(b'checksum mismatch', result.stderr)

class RepackagingTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which('npm'), 'npm required for tarball regression')
    def test_old_then_new_package_leaves_only_exact_new_artifact(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / 'chat'
            (root / 'scripts').mkdir(parents=True)
            (root / 'cli').mkdir()
            skill = Path(__file__).resolve().parents[1].joinpath('cli/SKILL.md').read_text()
            (root / 'cli/SKILL.md').write_text(skill)
            license_text = Path(__file__).resolve().parents[1].joinpath('LICENSE').read_text()
            (root / 'LICENSE').write_text(license_text)
            (root / 'deploy').mkdir()
            (root / 'deploy/did-root-auth.rev').write_text('fixture-revision')
            (root / 'npm/cli').mkdir(parents=True)
            (root / 'target/release').mkdir(parents=True)
            real_output = subprocess.check_output
            real_run = subprocess.run
            def output(args, **kwargs):
                if args[0] == 'git':
                    return '' if 'status' in args else 'fixture-revision'
                return real_output(args, **kwargs)
            def run(args, **kwargs):
                if args[0] == 'cargo' or '/target/release/' in str(args[0]):
                    return subprocess.CompletedProcess(args, 0)
                return real_run(args, **kwargs)
            script = root / 'scripts/package-cli'
            package = root / 'npm/cli/package.json'
            release = root / '.local/cli-release'
            with patch.dict(os.environ, {'CARGO_TARGET_DIR': str(root / 'target')}), \
                 patch('platform.system', return_value='Linux'), \
                 patch('platform.machine', return_value='x86_64'), \
                 patch('subprocess.check_output', side_effect=output), \
                 patch('subprocess.run', side_effect=run):
                for command, name in [('did-chat', '@oma3/did-chat-cli'), ('key-chat', '@oma3/key-chat')]:
                    script.write_text(source.replace('key-chat', command))
                    (root / 'target/release' / command).write_bytes(b'fixture-only')
                    package.write_text(json.dumps({'name': name, 'version': '0.1.0-alpha.1',
                        'bin': {command: 'bin/' + command}, 'license': 'Apache-2.0', 'files': ['bin', 'SHA256SUMS', 'SKILL.md', 'LICENSE']}))
                    runpy.run_path(str(script), run_name='__main__')
                    filename = (release / 'npm-tarball.txt').read_text().strip()
                    self.assertEqual([p.name for p in release.glob('*.tgz')], [filename])
                    if command == 'did-chat':
                        old_tarball = filename
                        (release / 'obsolete-file').write_text('old')
                self.assertFalse((release / old_tarball).exists())
                self.assertFalse((release / 'did-chat-linux-x86_64').exists())
                self.assertFalse((release / 'package/bin/did-chat').exists())
                self.assertFalse((release / 'obsolete-file').exists())
                prefix = root / 'installed'
                real_run(['npm', 'install', '--offline', '--ignore-scripts', '--prefix', str(prefix),
                          str(release / filename)], check=True, stdout=subprocess.DEVNULL)
                self.assertTrue((prefix / 'node_modules/.bin/key-chat').exists())
                self.assertFalse((prefix / 'node_modules/.bin/did-chat').exists())
                self.assertEqual((prefix / 'node_modules/@oma3/key-chat/SKILL.md').read_text(), skill)
                self.assertEqual((prefix / 'node_modules/@oma3/key-chat/LICENSE').read_text(), license_text)
                self.assertEqual((release / 'LICENSE').read_text(), license_text)
                self.assertEqual(json.loads((prefix / 'node_modules/@oma3/key-chat/package.json').read_text())['license'], 'Apache-2.0')

if __name__ == '__main__':
    unittest.main()
