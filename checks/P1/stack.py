"""Run SDK acceptance against a fresh complete personal-session environment."""
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
instance = "sdk-"+secrets.token_hex(5)
site = instance+".siwk.test"
state = Path(".local/personal-"+instance).resolve()
with socket.socket() as port_socket:
    port_socket.bind(("127.0.0.1",0))
    port = str(port_socket.getsockname()[1])
env = dict(os.environ,DID_CHAT_STACK_INSTANCE=instance,DID_CHAT_STACK_PORT=port,
           CHAT_TEST_SITE=site,CHAT_TEST_PORT=port,CHAT_TEST_CA=str(state/"mas/ca.pem"),
           RUST_MIN_STACK="8388608")
def run(cmd):
    subprocess.run(cmd,env=env,check=True)
try:
    run(["deploy/local/stack","up"])
    with tempfile.TemporaryDirectory(dir=state) as directory:
        env["CHAT_TEST_STORE"]=directory
        def test(name):
            run(["cargo","test","--locked","-p","did-chat-core","--test","matrix","--","--ignored","--exact",name,"--nocapture"])
        test("sdk_lifecycle")
        well_known = state/"tls/matrix-client.json"
        for extension in [None,{"mode":"unknown"},{"mode":"oidc","client_id":"mas"}]:
            doc = json.loads(well_known.read_text())
            doc.pop("test.siwk.did_login",None)
            if extension is not None: doc["test.siwk.did_login"]=extension
            well_known.write_text(json.dumps(doc))
            test("reject_profile")
finally:
    run(["deploy/local/stack","clean"])
