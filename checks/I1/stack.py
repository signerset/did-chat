"""Qualify the stock MAS profile using one isolated project, including a repeated startup."""
import json
import os
import re
import secrets
import socket
import subprocess
from pathlib import Path

stack = Path("deploy/local/stack")
instance = "gate-" + secrets.token_hex(6)
with socket.socket() as endpoint:
    endpoint.bind(("127.0.0.1",0))
    port = endpoint.getsockname()[1]
state = Path(".local/matrix-" + instance).resolve()
env = dict(os.environ, DID_CHAT_STACK_INSTANCE=instance, DID_CHAT_STACK_PORT=str(port),
           STATE=str(state), LOCAL_UID=str(os.getuid()), LOCAL_GID=str(os.getgid()),
           LOCAL_PORT=str(port), SITE=instance + ".siwk.test")
compose = ["docker","compose","-p","didchat-i1-" + instance,"-f","deploy/local/compose.yaml",
           "-f","deploy/local/compose.feasibility.yaml"]


def output(*args):
    return subprocess.check_output(compose+list(args),env=env,text=True).strip()


def run(action, *options, check=True, input=None):
    return subprocess.run([stack,action,"--feasibility",*options],env=env,check=check,input=input)


try:
    run("up")
    run("up")
    images = output("--profile","checks","config","--images").splitlines()
    assert images and all(re.fullmatch(r"[^\s@]+:[^\s@:]+@sha256:[0-9a-f]{64}",image) for image in images)
    collation = output("exec","-T","postgres","psql","-U","postgres","-d","synapse","-Atc",
                       "SELECT datcollate || ',' || datctype FROM pg_database WHERE datname=current_database()")
    assert collation == "C,C", "I1-03 unexpected database collation"
    syn = json.loads((state/"synapse/synapse.json").read_text())
    mas = json.loads((state/"mas/mas.json").read_text())
    assert syn["enable_registration"] is False and syn["password_config"]["enabled"] is False
    assert mas["passwords"]["enabled"] is False and mas["account"]["password_registration_enabled"] is False
    print("I1-01–03 passed",flush=True)
    results = [run("probe","--suite",suite,check=False).returncode
               for suite in ("oidc","reset-window")]
    from compatibility import check
    check(state, run, output)
finally:
    run("clean")
raise SystemExit(next((code for code in results if code),0))
