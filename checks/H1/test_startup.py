"""Check cross-UID certificate permissions and secret-safe failure reporting."""
from contextlib import redirect_stdout
from io import StringIO
import os
from pathlib import Path
import secrets
import shutil
import stat
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from diagnostics import report


class StartupTests(unittest.TestCase):
    def test_public_ca_is_readable_on_first_prepare_and_reuse(self):
        instance = "h1-perms-" + secrets.token_hex(8)
        state = Path(".local/oidc-" + instance)
        self.assertFalse(state.exists())
        self.addCleanup(shutil.rmtree, state, True)
        env = dict(os.environ, DID_CHAT_STACK_INSTANCE=instance)
        prepare = ["deploy/local/stack", "prepare"]
        subprocess.run(prepare, env=env, check=True)
        ca = state / "mas/ca.pem"
        original = ca.read_bytes()
        self.assertEqual(stat.S_IMODE(ca.stat().st_mode), 0o444)
        ca.chmod(0o600)
        subprocess.run(prepare, env=env, check=True)
        self.assertEqual(ca.read_bytes(), original)
        self.assertEqual(stat.S_IMODE(ca.stat().st_mode), 0o444)
        for path in (state, state / "mas", state / "tls/key.pem", state / "mas/rsa.pem"):
            self.assertEqual(path.stat().st_mode & 0o077, 0)

    def test_only_known_log_markers_and_container_state_are_printed(self):
        secret = "private-test-value"
        ids = {"op": "a" * 64, "postgres": "b" * 64, "mas": "c" * 64}

        def output(args, env):
            if "ps" in args:
                return ids.get(args[-1], "")
            if "inspect" in args:
                if args[-1] == ids["op"]:
                    return "exited exit=1 OOMKilled=false health=none"
                if args[-1] == ids["postgres"]:
                    return "running exit=0 OOMKilled=false health=healthy"
                return secret
            if args[-1] == ids["op"]:
                return 'Error: "cannot read logout CA"\nAuthorization: Bearer ' + secret
            return "password authentication failed for " + secret

        log = StringIO()
        with tempfile.TemporaryDirectory() as state, patch("diagnostics.capture", side_effect=output), redirect_stdout(log):
            report(["docker", "compose"], {"STATE": state})
        text = log.getvalue()
        self.assertIn("op: exited exit=1 OOMKilled=false health=none", text)
        self.assertIn("op logs: cannot read logout CA", text)
        self.assertIn("postgres: running exit=0 OOMKilled=false health=healthy", text)
        self.assertIn("postgres logs: password authentication failed", text)
        self.assertIn("mas: state unavailable", text)
        self.assertIn("evaluator: container absent or unavailable", text)
        self.assertNotIn(secret, text)


if __name__ == "__main__":
    unittest.main()
