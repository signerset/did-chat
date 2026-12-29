"""Run SDK acceptance against a fresh stock OIDC environment."""
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
instance = "sdk-"+secrets.token_hex(5)
site = instance+".siwk.test"
state = Path(".local/oidc-"+instance).resolve()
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
        run(["cargo","test","--locked","-p","did-chat-ffi","--lib","--","--ignored","--exact","reauthorization::session_ends","--nocapture"])
        test("sdk_lifecycle")
        test("two_phone_room")
        test("inviter_first_after_acceptance")
        test("invited_peer_reads_offline_greeting")
        test("der_statement_roundtrip")
        test("resume_ignores_profile_outage")
        # Snapshot the fixture before the peer ever creates a master key. Keep the
        # observer's verified local store when the server and peer restore that snapshot.
        # This exercises an actual remote identity change without a reset-approval API.
        env["CHAT_TEST_RESTORE_STAGE"]="snapshot"
        test("peer_identity_continuity")
        project="didchat-oidc-"+instance
        synapse=project+"-synapse-1"
        run(["docker","stop",synapse])
        run(["docker","exec",project+"-postgres-1","psql","-X","-v","ON_ERROR_STOP=1","-U","postgres",
             "-c","CREATE DATABASE synapse_backup WITH TEMPLATE synapse OWNER synapse"])
        run(["deploy/local/stack","up"])
        env["CHAT_TEST_RESTORE_STAGE"]="verify"
        test("peer_identity_continuity")
        run(["docker","stop",synapse])
        # A live observer has already consumed stream positions past the backup.
        # Keep sequences monotonic so new events are visible to that observer.
        psql = ["docker","exec","-i",project+"-postgres-1","psql","-XAt","-v","ON_ERROR_STOP=1","-U","postgres"]
        query = """SELECT format('SELECT setval(%L,%s);',
                   format('%I.%I',schemaname,sequencename),last_value)
                   FROM pg_sequences WHERE schemaname='public' AND last_value IS NOT NULL"""
        positions = subprocess.check_output(psql+["-d","synapse","-c",query],env=env)
        subprocess.run(psql+["-d","synapse_backup"],env=env,input=positions,check=True,stdout=subprocess.DEVNULL)
        settings=state/"synapse/synapse.json"
        config=json.loads(settings.read_text())
        config["database"]["args"]["database"]="synapse_backup"
        settings.write_text(json.dumps(config))
        run(["deploy/local/stack","up"])
        env["CHAT_TEST_RESTORE_STAGE"]="restored"
        test("peer_identity_continuity")
        well_known = state/"tls/matrix-client.json"
        # The renderer installs discovery read-only. This isolated fixture
        # deliberately mutates the document for negative discovery probes.
        well_known.chmod(0o644)
        original = json.loads(well_known.read_text())
        mismatch = json.loads(well_known.read_text())
        mismatch["org.oma3.chat.did_login"]["client_id"] = "another-service"
        well_known.write_text(json.dumps(mismatch))
        test("reject_wrong_broker")
        well_known.write_text(json.dumps(original))
        proxy = state/"tls/nginx.conf"
        host = "server_name op."+site+";"
        route = """location = /authorize {
          proxy_set_header Host $host;
          proxy_set_header X-Forwarded-Proto https;
          proxy_set_header Accept-Encoding "";
          sub_filter_types application/json;
          sub_filter '"issuer":"https://op.SITE"' '"issuer":"https://foreign.siwk.test"';
          proxy_pass http://op:8090;
        }""".replace("SITE", site)
        config = proxy.read_text()
        assert host in config
        proxy.write_text(config.replace(host, host+" "+route))
        run(["docker","exec",project+"-tls-1","nginx","-c","/config/nginx.conf","-s","reload"])
        test("reject_wrong_broker")
        for extension in [None,{"mode":"unknown"},{"mode":"oidc"}]:
            doc = json.loads(well_known.read_text())
            doc.pop("org.oma3.chat.did_login",None)
            if extension is not None: doc["org.oma3.chat.did_login"]=extension
            well_known.write_text(json.dumps(doc))
            test("reject_profile")
finally:
    run(["deploy/local/stack","clean"])
