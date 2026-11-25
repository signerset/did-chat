"""Verify the local Matrix stack and exercise the complete personal-session gate."""
import json
import os
import re
import subprocess
from pathlib import Path

stack = Path("deploy/local/stack")
for attempt in range(2):
    subprocess.run([stack, "up","--feasibility"], check=True)
state = Path(".local/matrix-one").resolve()
env = dict(os.environ, STATE=str(state), LOCAL_UID=str(os.getuid()), LOCAL_GID=str(os.getgid()),
           LOCAL_PORT="18443", SITE="one.siwk.test")
compose = ["docker", "compose", "-p", "didchat-i1-one", "-f", "deploy/local/compose.yaml"]
def output(*args):
    return subprocess.check_output(compose+list(args), env=env, text=True).strip()

images = output("--profile", "checks", "config", "--images").splitlines()
assert images and all(re.fullmatch(r"[^\s@]+:[^\s@:]+@sha256:[0-9a-f]{64}", image) for image in images)
collation = output("exec", "-T", "postgres", "psql", "-U", "postgres", "-d", "synapse", "-Atc",
                   "SELECT datcollate || ',' || datctype FROM pg_database WHERE datname=current_database()")
assert collation == "C,C", "I1-03 unexpected database collation"
syn = json.loads((state/"synapse/synapse.json").read_text())
mas = json.loads((state/"mas/mas.json").read_text())
assert syn["enable_registration"] is False and syn["password_config"]["enabled"] is False
assert mas["passwords"]["enabled"] is False and mas["account"]["password_registration_enabled"] is False
print("I1-01–03 passed", flush=True)
subprocess.run([stack,"probe","--feasibility","--suite","personal"], check=True)
