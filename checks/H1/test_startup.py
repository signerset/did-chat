"""Check cross-UID fixture permissions and secret-safe failure reporting."""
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
    def test_public_files_and_private_keys_on_first_prepare_and_reuse(self):
        instance = "h1-perms-" + secrets.token_hex(8)
        state = Path(".local/oidc-" + instance)
        self.assertFalse(state.exists())
        self.addCleanup(shutil.rmtree, state, True)
        env = dict(os.environ, DID_CHAT_STACK_INSTANCE=instance)
        prepare = ["deploy/local/stack", "prepare"]
        subprocess.run(prepare, env=env, check=True)
        modes = {
            state: 0o700,
            state / "tls": 0o711,
            state / "tls/matrix-client.json": 0o444,
            state / "tls/key.pem": 0o600,
            state / "tls/nginx.conf": 0o600,
            state / "mas/ca.pem": 0o444,
            state / "mas": 0o700,
            state / "mas/rsa.pem": 0o600,
        }

        def check_modes():
            for path, expected in modes.items():
                with self.subTest(path=path.name):
                    self.assertEqual(stat.S_IMODE(path.stat().st_mode), expected)

        check_modes()
        public = [state / "mas/ca.pem", state / "tls/matrix-client.json"]
        original = [path.read_bytes() for path in public]
        for path in public:
            path.chmod(0o600)
        (state / "tls").chmod(0o700)
        (state / "tls/key.pem").chmod(0o640)
        subprocess.run(prepare, env=env, check=True)
        check_modes()
        self.assertEqual([path.read_bytes() for path in public], original)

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
