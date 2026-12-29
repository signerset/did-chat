"""Offline provenance guard regressions; no Cargo or release publication."""
import ast
from contextlib import nullcontext
import hashlib
import io
import json
import os
import platform
import re
import runpy
import select
import shutil
import signal
from unittest.mock import patch
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path
import cli_licenses

CLI = Path(__file__).resolve().parents[1] / 'cli'
GUIDES = ('SKILL.md', 'skills/key-chat-wake/SKILL.md', 'TROUBLESHOOTING.md')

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
        # Disposable fixture commits must never prompt for the publisher's signing key.
        self.git('commit', '--no-gpg-sign', '-qm', 'fixture')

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
    def test_prepack_requires_every_guide(self):
        with tempfile.TemporaryDirectory() as temporary:
            package = Path(temporary)
            binary = package / 'bin/key-chat'
            binary.parent.mkdir()
            shutil.copy2('/bin/true', binary)  # Real Linux ELF for the non-executing verifier.
            digest = hashlib.sha256(binary.read_bytes()).hexdigest()
            (package / 'SHA256SUMS').write_text(digest + '  bin/key-chat\n')
            archive = package / 'MPL-SOURCES/fixture.crate'
            archive.parent.mkdir()
            archive.write_bytes(b'source')
            digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            (package / 'THIRD_PARTY_NOTICES.txt').write_text(
                f'  Source MPL-SOURCES/fixture.crate  SHA-256 {digest}\n')
            for name in ['LICENSE', 'RUST-COPYRIGHT.html']:
                (package / name).write_text('fixture')
            shutil.copy2(CLI / 'npm/verify.cjs', package)
            for guide in GUIDES:
                (package / guide).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(CLI / guide, package / guide)
            command = ['node', 'verify.cjs']
            subprocess.run(command, cwd=package, check=True)
            for guide in GUIDES:
                with self.subTest(guide=guide):
                    path = package / guide
                    path.unlink()
                    for state in ['missing', 'empty']:
                        with self.subTest(state=state):
                            if state == 'empty':
                                path.touch()
                            result = subprocess.run(command, cwd=package, capture_output=True)
                            self.assertNotEqual(result.returncode, 0)
                            self.assertIn(guide.encode(), result.stderr)
                    shutil.copy2(CLI / guide, path)

    def test_stop_reaches_native_listener_and_tampering_fails_closed(self):
        with tempfile.TemporaryDirectory() as temporary:
            package = Path(temporary)
            wrapper = package / 'run.cjs'
            shutil.copy2(Path(__file__).resolve().parents[1] / 'cli/npm/run.cjs', wrapper)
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

class LicenseTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.name = 'example-1.0.0'
        self.folder = Path(temp.name) / 'src/index' / self.name
        self.folder.mkdir(parents=True)
        self.package = {'name': 'example', 'manifest_path': str(self.folder / 'Cargo.toml'),
                        'license': 'MPL-2.0', 'license_file': None}
        self.archive = cli_licenses.archive_path(self.folder)
        self.archive.parent.mkdir(parents=True)

    def crate(self, files):
        with tarfile.open(self.archive, 'w:gz') as tar:
            for name, data in files.items():
                path = self.folder / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
                entry = tarfile.TarInfo(self.name + '/' + name)
                entry.size = len(data)
                tar.addfile(entry, io.BytesIO(data))
        return hashlib.sha256(self.archive.read_bytes()).hexdigest()

    def test_nested_notices_and_corresponding_source(self):
        digest = self.crate({'LICENSE': b'MPL', 'vendor/NOTICE': b'credit', 'src/lib.rs': b'original'})
        terms, source_file = cli_licenses.read_crate(self.name, self.package, digest, None)
        self.assertEqual(terms, {'LICENSE': 'MPL', 'vendor/NOTICE': 'credit'})
        self.assertEqual(source_file, self.archive.read_bytes())
        (self.folder / 'src/lib.rs').write_bytes(b'changed')
        with self.assertRaisesRegex(ValueError, 'sources differ'):
            cli_licenses.read_crate(self.name, self.package, digest, None)
        with self.assertRaisesRegex(ValueError, 'Cargo.lock'):
            cli_licenses.read_crate(self.name, self.package, '0'*64, None)

    def test_missing_license_and_wrong_supplement_version_fail(self):
        digest = self.crate({'.cargo_vcs_info.json': b'{"git":{"sha1":"changed"}}'})
        with self.assertRaisesRegex(ValueError, 'Missing license'):
            cli_licenses.read_crate(self.name, self.package, digest, None)
        with self.assertRaisesRegex(ValueError, 'Review upstream'):
            cli_licenses.read_crate(self.name, self.package, digest, ['LICENSE', 'old'])

    def test_graph_change_requires_review(self):
        with patch.object(cli_licenses, 'packages', return_value={self.name: self.package}):
            with self.assertRaisesRegex(ValueError, 'dependencies changed'):
                cli_licenses.generate()

class RepackagingTests(unittest.TestCase):
    def assert_installed_guides(self, installed):
        # P5-34. Resolve paths from each installed file, including the nested
        # wake skill, and check fragments against the simple Markdown headings.
        guides = {(installed / name).resolve() for name in GUIDES}
        for name in GUIDES:
            path = (installed / name).resolve()
            self.assertEqual(path.read_bytes(), (CLI / name).read_bytes())
            links = set()
            for href in re.findall(r'\]\(([^)]+)\)', path.read_text()):
                relative, _, fragment = href.partition('#')
                target = (path.parent / relative).resolve() if relative else path
                self.assertIn(target, guides, href)
                links.add(target)
                if fragment:
                    headings = re.findall(r'^#+ (.+)$', target.read_text(), re.M)
                    anchors = {re.sub(r'[^\w -]', '', h.lower()).replace(' ', '-') for h in headings}
                    self.assertIn(fragment, anchors, href)
            self.assertTrue(guides - {path} <= links, f'{name} must link to both other guides')

    @unittest.skipUnless(shutil.which('npm'), 'npm required for tarball regression')
    def test_old_then_new_package_leaves_only_exact_new_artifact(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / 'chat'
            (root / 'scripts').mkdir(parents=True)
            (root / 'cli').mkdir()
            for guide in GUIDES:
                (root / 'cli' / guide).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(CLI / guide, root / 'cli' / guide)
            license_text = Path(__file__).resolve().parents[1].joinpath('LICENSE').read_text()
            (root / 'LICENSE').write_text(license_text)
            (root / 'deploy').mkdir()
            (root / 'deploy/did-root-auth.rev').write_text('fixture-revision')
            (root / 'cli/npm').mkdir(parents=True)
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
            package = root / 'cli/npm/package.json'
            release = root / '.local/cli-release'
            materials = {'LICENSE': license_text.encode(), 'THIRD_PARTY_NOTICES.txt': b'notices',
                         'RUST-COPYRIGHT.html': b'rust'}
            for line in (CLI / 'licenses/reviewed.txt').read_text().splitlines():
                if 'MPL-2.0' in line:
                    materials[f'MPL-SOURCES/{line.split()[0]}.crate'] = b'source'
            with patch.dict(os.environ, {'CARGO_TARGET_DIR': str(root / 'target')}), \
                 patch.object(cli_licenses, 'generate', return_value=materials), \
                 patch('platform.system', return_value='Linux'), \
                 patch('platform.machine', return_value='x86_64'), \
                 patch('subprocess.check_output', side_effect=output), \
                 patch('subprocess.run', side_effect=run):
                for command, name in [('did-chat', '@oma3/did-chat-cli'), ('key-chat', '@oma3/key-chat')]:
                    script.write_text(source.replace('key-chat', command))
                    (root / 'target/release' / command).write_bytes(b'fixture-only')
                    if command == 'did-chat':
                        package.write_text(json.dumps({'name': name, 'version': '0.1.0-alpha.1',
                            'bin': {command: 'bin/' + command}, 'files': ['bin', 'SHA256SUMS', 'LICENSE']}))
                    else:
                        # Exercise the real file allowlist in a portable, non-executing fixture.
                        npm = Path(__file__).resolve().parents[1] / 'cli/npm'
                        manifest = json.loads((npm / 'package.json').read_text())
                        package.write_text(json.dumps({k: manifest[k] for k in
                                                       ('name', 'version', 'bin', 'license', 'files')}))
                        for file in ['README.md', 'run.cjs']:
                            shutil.copy2(npm / file, package.parent / file)
                    with (patch.object(cli_licenses, 'verify_tarball') if command == 'did-chat' else nullcontext()):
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
                for name in materials:
                    with self.subTest(name=name), self.assertRaisesRegex(ValueError, 'Incorrect packaged'):
                        cli_licenses.verify_tarball(release / filename, {**materials, name: b'wrong'})
                with self.assertRaisesRegex(ValueError, 'missing release files'):
                    cli_licenses.verify_tarball(release / filename, {**materials, 'MPL-SOURCES/missing.crate': b''})
                prefix = root / 'installed'
                real_run(['npm', 'install', '--offline', '--ignore-scripts', '--prefix', str(prefix),
                          str(release / filename)], check=True, stdout=subprocess.DEVNULL)
                self.assertTrue((prefix / 'node_modules/.bin/key-chat').exists())
                self.assertFalse((prefix / 'node_modules/.bin/did-chat').exists())
                installed = prefix / 'node_modules/@oma3/key-chat'
                self.assert_installed_guides(installed)
                with patch.object(cli_licenses, 'ROOT', root):
                    for guide in GUIDES:
                        reviewed = root / 'cli' / guide
                        reviewed.write_text('changed since packing')
                        with self.subTest(guide=guide), self.assertRaisesRegex(ValueError, 'Incorrect packaged guide'):
                            cli_licenses.verify_tarball(release / filename, materials)
                        shutil.copy2(CLI / guide, reviewed)
                expected = set(re.findall(r'^package/\S+$', (CLI / 'RELEASING.md').read_text(), re.M))
                with tarfile.open(release / filename) as tar:
                    self.assertEqual(set(tar.getnames()), expected)
                    incomplete = root / 'missing-guide.tgz'
                    with tarfile.open(incomplete, 'w:gz') as bad:
                        for entry in tar.getmembers():
                            if entry.name != 'package/TROUBLESHOOTING.md':
                                bad.addfile(entry, tar.extractfile(entry))
                with self.assertRaisesRegex(ValueError, 'missing release files.*TROUBLESHOOTING'):
                    cli_licenses.verify_tarball(incomplete, materials)
                self.assertEqual((prefix / 'node_modules/@oma3/key-chat/LICENSE').read_text(), license_text)
                self.assertEqual((release / 'LICENSE').read_text(), license_text)
                for name, data in materials.items():
                    self.assertEqual((release / name).read_bytes(), data)
                    self.assertEqual((prefix / 'node_modules/@oma3/key-chat' / name).read_bytes(), data)
                self.assertEqual(json.loads((prefix / 'node_modules/@oma3/key-chat/package.json').read_text())['license'], 'Apache-2.0')

if __name__ == '__main__':
    unittest.main()
