"""Exercise the digest-pinned full fallback using disposable user, device and service state."""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import time

instance="ci-"+secrets.token_hex(5)
site=instance+".siwk.test"
state=Path(".local/personal-"+instance).resolve()
project="didchat-personal-"+instance
with socket.socket() as sock:
    sock.bind(("127.0.0.1",0))
    port=str(sock.getsockname()[1])
env=dict(os.environ,DID_CHAT_STACK_INSTANCE=instance,DID_CHAT_STACK_PORT=port)
def run(args,**kwargs):
    return subprocess.run(args,env=env,check=True,**kwargs)
def profile():
    run(["node","checks/I2/profile.mjs",site,port,state/"mas/ca.pem"])
def conformance():
    run(["docker","exec",project+"-op-1","/usr/local/bin/matrix-conformance"])
try:
    run(["deploy/local/stack","up"])
    pin=(state/"image-pin").read_text()
    info=json.loads(subprocess.check_output(["docker","inspect",project+"-op-1"]))[0]
    assert info["Config"]["Image"]==pin and "@sha256:" in pin
    key=(state/"provider/mas-client.pem").read_bytes()
    operator_volume=next(m["Name"] for m in info["Mounts"] if m["Destination"]=="/var/lib/did-login")
    for service in ["op","synapse","mas","tls","postgres"]:
        container=project+"-"+service+"-1"
        details=json.loads(subprocess.check_output(["docker","inspect",container]))[0]
        binds=[Path(m["Source"].removeprefix("/host_mnt")) for m in details["Mounts"] if m["Type"]=="bind"]
        assert any((state/"provider/mas-client.pem").is_relative_to(source) for source in binds)==(service=="op")
        assert any(m.get("Name")==operator_volume for m in details["Mounts"])==(service=="op")
        assert key not in json.dumps(details).encode()
        logs=subprocess.check_output(["docker","logs",container],stderr=subprocess.STDOUT)
        assert key not in logs
    config=json.loads((state/"provider/integration.json").read_text())
    for mode in ["oidc","reset_only"]:
        refusal=subprocess.run(["docker","exec","-i","-e","DID_CHAT_INTEGRATION_CONFIG=/dev/stdin",project+"-op-1","/usr/local/bin/did-chat-login"],
            input=json.dumps(dict(config,profile=mode)).encode(),capture_output=True)
        assert refusal.returncode and b"personal_sessions" in refusal.stderr
    refusal=subprocess.run(["docker","exec","-e","DID_LOGIN_SIGNUP_MODES=approval",project+"-op-1","/usr/local/bin/did-chat-login"],capture_output=True)
    assert refusal.returncode and b"approval needs an integration" in refusal.stderr
    print("I2-05/10/19 operator credential isolation, immutable local image and profile enforcement passed",flush=True)
    # The reset deadline is a real ten-minute Synapse interval. During it the provider
    # may restart without altering Synapse's clock or the other service user's grants.
    with ThreadPoolExecutor(max_workers=2) as threads:
        reset=threads.submit(profile)
        contract=threads.submit(conformance)
        contract.result()
        run(["node","checks/I2/crash.mjs",instance,port,state])
        reset.result()
finally:
    run(["deploy/local/stack","clean"])
