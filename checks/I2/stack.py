"""Exercise real did-login, broker login, enrollment continuity and scoped logout."""
from pathlib import Path
import json
import os
import secrets
import socket
import sqlite3
import subprocess
import tempfile

instance="i2-"+secrets.token_hex(5)
state=Path(".local/oidc-"+instance).resolve()
with socket.socket() as socket_:
    socket_.bind(("127.0.0.1",0))
    port=str(socket_.getsockname()[1])
env=dict(os.environ,DID_CHAT_STACK_INSTANCE=instance,DID_CHAT_STACK_PORT=port,CHAT_TEST_SITE=instance+".siwk.test",
         CHAT_TEST_PORT=port,CHAT_TEST_CA=str(state/"mas/ca.pem"),RUST_MIN_STACK="8388608")
def run(*cmd):
    subprocess.run(cmd,env=env,check=True)
def test(name):
    run("cargo", "test", "--locked", "-p", "did-chat-core", "--test", "matrix",
        "--", "--ignored", "--exact", name, "--nocapture")


def check_provider_readiness(container):
    # Exercise the exact probe Docker installed, including its non-200 path.
    assert container["State"].get("Health", {}).get("Status") == "healthy", "op did not pass its healthcheck"
    kind, *command = container["Config"]["Healthcheck"]["Test"]
    assert kind == "CMD" and command
    probe = ["docker", "exec", container["Id"], *command]
    psql = ["docker", "exec", "didchat-oidc-" + instance + "-postgres-1",
            "psql", "-X", "-v", "ON_ERROR_STOP=1", "-U", "postgres", "-d", "postgres", "-c"]
    run(*probe)
    # Only this disposable project's did-login role loses database access.
    run(*psql, "ALTER ROLE didlogin NOLOGIN")
    try:
        status = subprocess.check_output(
            ["docker", "exec", "didchat-oidc-" + instance + "-synapse-1", "python", "-c",
             "import http.client; c = http.client.HTTPConnection('op', 8090, timeout=3); "
             "c.request('GET', '/ready'); print(c.getresponse().status)"], text=True).strip()
        assert status == "503", f"expected a live provider returning 503, got {status}"
        result = subprocess.run(probe, env=env, timeout=10)
        assert result.returncode == 1, "readiness accepted an unavailable provider or could not execute"
    finally:
        run(*psql, "ALTER ROLE didlogin LOGIN")
    run(*probe)
    print("Provider healthcheck passed, rejected HTTP 503 during database denial, then passed again", flush=True)


def operator(operation, expected=200, **fields):
    # Only did-login's own operator is used, over the isolated Compose network.
    script = """import json, sys
from urllib.error import HTTPError
from broker import operator
try:
    operator(**json.load(sys.stdin))
    print(200)
except HTTPError as exc:
    print(exc.code)
"""
    credentials = (state/"provider/operator-credential").read_text()
    command = ["docker","compose","-f","deploy/local/compose.yaml","-f","deploy/local/compose.oidc.yaml",
               "-p","didchat-oidc-"+instance,"run","--rm","-T","--no-deps","--entrypoint","python","probe","-c",
               "import sys; sys.path.insert(0, '/probes')\n"+script]
    compose_env = dict(env, STATE=str(state), SITE=env["CHAT_TEST_SITE"], LOCAL_PORT=port,
                       LOCAL_UID=str(os.getuid()), LOCAL_GID=str(os.getgid()), PROVIDER_IMAGE="didchat-provider:"+instance)
    out = subprocess.check_output(command, env=compose_env, text=True,
                                  input=json.dumps(dict(credential=credentials,operation=operation,**fields)))
    assert out.strip() == str(expected), (operation,out)


try:
    run("deploy/local/stack","up")
    run("deploy/local/stack","probe")
    container = json.loads(subprocess.check_output(
        ["docker","inspect","didchat-oidc-"+instance+"-op-1"]))[0]
    mounted = {mount["Destination"] for mount in container["Mounts"]}
    assert mounted == {"/run/provider/db-password","/run/provider/trusted-issuers.json",
                       "/run/provider/operator-credential","/run/chat-ca.pem","/var/lib/did-login"}
    assert container["Path"] == "/usr/local/bin/did-login"
    pin = (state/"image-pin").read_text().strip()
    assert "@sha256:" in pin and container["Config"]["Image"] == pin
    assert container["Image"] == subprocess.check_output(
        ["docker", "image", "inspect", "--format", "{{.Id}}", pin], text=True).strip()
    check_provider_readiness(container)
    with tempfile.TemporaryDirectory(dir=state) as work:
        env["CHAT_TEST_STORE"]=work
        test("provider_matrix_lifecycle")
        broker=json.loads((state/"broker.json").read_text())
        reg=broker["registration"]
        changed=dict(reg, redirect_uris=["https://other.siwk.test/callback"])
        operator("change_service",409, registration=changed)
        operator("change_service",409, registration=dict(reg, subject_type="public"))
        missing=dict(reg,client_id="incomplete")
        del missing["backchannel_logout_uri"]
        operator("register_service",400, registration=missing)
        operator("remove_service",client_id=reg["client_id"])
        operator("register_service",**broker)
        env["SIGNUP_MODES"]="approval"
        run("deploy/local/stack","up")
        test("relink_after_registration")
        env["CHAT_TEST_STATE"]="pending"
        test("approval_and_lock")
        account=(Path(work)/"pending-account").read_text()
        for state_name in ("active","locked"):
            operator("set_state",account_id=account,state=state_name)
            if state_name == "locked":
                with sqlite3.connect(Path(work)/"replacement/core.sqlite") as db:
                    enrolled = db.execute("SELECT account FROM oauth_session").fetchone()[0]
                operator("set_state",account_id=enrolled,state="locked")
            env["CHAT_TEST_STATE"]=state_name
            test("approval_and_lock")
finally:
    run("deploy/local/stack","clean")
print("Stock I2 local checks passed. Production I2-18 and I2-20 remain blocked by I1-23 and I1-19.")
