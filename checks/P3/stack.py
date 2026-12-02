"""Validate the production definition with real upstream images and private local TLS fixtures."""
from ingress import busy_backchannels, verify_logout

import json
import os
from pathlib import Path
import secrets
import shutil
import socket
import subprocess
import tempfile
import time

instance = "p3-" + secrets.token_hex(4)
site = instance + ".siwk.test"
root = Path(".").resolve()
private = root / ".local" / ("oidc-" + instance)
with socket.socket() as sock:
    sock.bind(("127.0.0.1", 0))
    port = str(sock.getsockname()[1])
env = dict(os.environ, DID_CHAT_STACK_INSTANCE=instance, SERVER_NAME=site, DISCOVERY_NAMESPACE="test.siwk",
           FEDERATION_MEMBERS="", HTTPS_BIND="127.0.0.1:" + port)
def run(args, **kwargs):
    return subprocess.run(args, env=env, check=True, **kwargs)
def query(sql):
    return run(compose+["exec","-T","postgres","psql","-XAt","-U","postgres","-d","synapse","-c",sql],
               capture_output=True,text=True).stdout.strip()
with tempfile.TemporaryDirectory(dir=root/".local") as folder:
    work = Path(folder)
    output = work/"settings"
    source = work/"sources"
    compose = ["docker","compose","-p","didchat-"+instance,"--env-file",str(output/"compose.env"),"-f","deploy/compose.yaml"]
    render = ["deploy/render","--private-settings",private,"--output",output,"--source-dir",source,"--local-images"]
    try:
        run(["deploy/local/stack","image"])
        env["DID_LOGIN_IMAGE"] = (private/"image-pin").read_text()
        cache = os.environ.get("DID_CHAT_SOURCE_CACHE")
        run(["deploy/package-source",source] + (["--cache",cache] if cache else []))
        without = dict(env)
        del without["SERVER_NAME"]
        refused = subprocess.run(render,env=without,capture_output=True)
        assert refused.returncode and b"SERVER_NAME is required" in refused.stderr
        run(render)
        nginx = (output/"proxy/nginx.conf").read_text()
        for name, rate, burst in [("matrix", 50, 100), ("mas", 20, 60), ("provider", 10, 30)]:
            assert f"zone={name}:10m rate={rate}r/s;" in nginx
            assert f"limit_req zone={name} burst={burst} nodelay;" in nginx
        for setting, value in [("TRUSTED_PROXY_CIDRS", "0.0.0.0/0"), ("INGRESS_MAS", "0:1"),
                               ("BUNDLE_BACKEND_SUBNET", "192.168.1.0/30")]:
            result = subprocess.run(render, env={**env, setting: value}, capture_output=True)
            assert result.returncode and setting.encode() in result.stderr
            assert (output/"proxy/nginx.conf").read_text() == nginx
        config = output/"synapse/synapse.json"
        assert json.loads(config.read_text())["retention"]["default_policy"]["max_lifetime"] == "7d"
        env.update(RETENTION_WINDOW="15s",PURGE_INTERVAL="2s")
        run(render)
        settings = json.loads(config.read_text())
        assert settings["retention"]["default_policy"]["max_lifetime"]=="15s"
        assert settings["federation_domain_whitelist"]==[]
        run(["openssl","genpkey","-algorithm","ED25519","-out",work/"issuer.pem"])
        pem=run(["openssl","pkey","-in",work/"issuer.pem","-pubout"],capture_output=True,text=True).stdout
        trust = private/"provider/trusted-issuers.json"
        trust.chmod(0o644)
        trust.write_text(json.dumps([dict(issuer="disposable",kid="test",alg="EdDSA",limit=5,public_pem=pem)]))
        trust.chmod(0o444)
        run(compose+["up","-d","--wait","--wait-timeout","120"])
        payload=dict(credential=(private/"provider/operator-credential").read_text(),service=json.loads((private/"broker.json").read_text()))
        script=(root/"deploy/local/broker.py").read_text()
        run(compose+["exec","-T","synapse","python","-c",script],input=json.dumps(payload).encode())
        assert query("SELECT datcollate || '/' || datctype FROM pg_database WHERE datname='synapse'")=="C/C"
        run(["cargo","test","--no-run","--locked","-p","did-chat-core","--test","matrix"])
        with busy_backchannels(compose, site, private):
            run(["node","checks/P3/lifecycle.mjs",site,port,private,work])
            data=json.loads((work/"measurement.json").read_text())
            # IDs below are server-generated. Pass SQL literals with standard quoting.
            def lit(s): return "'" + s.replace("'","''") + "'"
            room = lit(data["room"])
            before = lit(data["before"])
            sql = "SELECT count(*) FROM event_json WHERE event_id="+before
            snapshot=work/"before-purge.sql"
            with snapshot.open("wb") as dest:
                run(compose+["exec","-T","postgres","pg_dump","-U","postgres","--data-only","--table=event_json","synapse"],stdout=dest)
            assert data["before"].encode() in snapshot.read_bytes()
            verify_logout(compose, private, work, site)
        for _ in range(60):
            if query(sql)=="0": break
            time.sleep(1)
        else: raise AssertionError("Synapse purge job did not remove the measured timeline event")
        counts = {
            "state":query("SELECT count(*) FROM current_state_events WHERE room_id="+room),
            "last_event":query("SELECT count(*) FROM event_json WHERE event_id="+lit(data["last"])),
            "to_device":query("SELECT count(*) FROM device_inbox WHERE user_id="+lit(data["user"])),
            "media_metadata":query("SELECT count(*) FROM local_media_repository WHERE media_id="+lit(data["media"].split("/")[-1])),
            "push_actions":query("SELECT count(*) FROM event_push_actions WHERE room_id="+room),
            "push_summary":query("SELECT count(*) FROM event_push_summary WHERE room_id="+room),
            "replication_peers":query("SELECT count(*) FROM pg_stat_replication")
        }
        assert int(counts["state"]) and int(counts["media_metadata"])
        data_files=list((private/"data/media/local_content").rglob("*"))
        logs=run(["docker","logs","didchat-"+instance+"-synapse-1"],stdout=subprocess.PIPE,stderr=subprocess.STDOUT).stdout
        print("P3-06 after purge:", json.dumps(dict(counts, deleted_message=0,
            media_files=sum(p.is_file() for p in data_files), backup_preserved=data["before"].encode() in snapshot.read_bytes(),
            synapse_log_lines=len(logs.splitlines()), log_contains_event_id=data["before"].encode() in logs,
            log_contains_message_body=b"disposable retention measurement" in logs)),flush=True)
        run(["python3", "checks/P3/ingress.py", "didchat-"+instance, site, private, output, source])
    finally:
        if (output/"compose.env").exists():
            run(compose+["down","--volumes","--remove-orphans"])
        if private.exists():shutil.rmtree(private)

run(["python3","checks/P3/federation.py"])
run(["python3","checks/P3/push.py"])
