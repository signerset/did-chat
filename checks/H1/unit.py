"""Exercise the core's consent checks and deterministic signup retry clock."""
import os
import subprocess
import sys
import tempfile

subprocess.run([sys.executable, "checks/H1/test_startup.py"], check=True)
subprocess.run(["cargo", "test", "--locked", "-p", "did-chat-core", "-p", "did-chat-ffi", "--lib"], check=True)


# A missing runtime must fail the acceptance gate before either package is built.
with tempfile.TemporaryDirectory() as empty_path:
    env = dict(os.environ, PATH=empty_path)
    env.pop("JAVA_HOME", None)
    result = subprocess.run([sys.executable, "checks/P2/acceptance.py"], env=env,
                            capture_output=True, text=True)
    assert result.returncode != 0 and "H1-06 incomplete" in result.stderr, result

subprocess.run(["cargo", "test", "--locked", "-p", "did-chat-cli"], check=True)
