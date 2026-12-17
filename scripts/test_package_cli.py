"""Offline provenance guard regressions; no Cargo or release publication."""
import ast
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

if __name__ == '__main__':
    unittest.main()
