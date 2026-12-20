"""Validate the production definition with real upstream images and private local TLS fixtures."""
from ingress import busy_backchannels, verify_logout
from evaluation import verify_evaluation

import json
import os
from pathlib import Path
import secrets
import shutil
import socket
import ssl
import subprocess
import tempfile
import time

instance = "p3-" + secrets.token_hex(4)
site = instance + ".siwk.test"
root = Path(".").resolve()
fixture = root / ".local" / ("oidc-" + instance)
with socket.socket() as sock:
    sock.bind(("127.0.0.1", 0))
    port = str(sock.getsockname()[1])
env = dict(os.environ, DID_CHAT_STACK_INSTANCE=instance, SERVER_NAME=site, DISCOVERY_NAMESPACE="org.oma3.chat",
           FEDERATION_MEMBERS="", HTTPS_BIND="127.0.0.1:" + port)
env.pop("MESSAGING_SERVICE_DID", None)
def run(args, **kwargs):
    return subprocess.run(args, env=env, check=True, **kwargs)
def query(sql):
    return run(compose+["exec","-T","postgres","psql","-XAt","-U","postgres","-d","synapse","-c",sql],
               capture_output=True,text=True).stdout.strip()
with tempfile.TemporaryDirectory(dir=root/".local") as folder:
    work = Path(folder)
    private = work/"operator"
    output = work/"settings"
    source = work/"sources"
    compose = ["docker","compose","-p","didchat-"+instance,"--env-file",str(output/"compose.env"),"-f","deploy/compose.yaml"]
    render = ["deploy/render","--private-settings",private,"--output",output,"--source-dir",source,"--local-images"]
    try:
        run(["deploy/local/stack","image"])
        env["DID_LOGIN_IMAGE"] = run(["docker","image","inspect","--format","{{.Id}}",
                                     (fixture/"image-pin").read_text()],capture_output=True,text=True).stdout.strip()
        # Leave quota for the unused invitation carried across the evaluation switch.
        run(["deploy/operator","prepare","--server-name",site,"--test-accounts","6","--private-settings",private])
        # Only the local HTTPS certificate and probe metadata come from the disposable fixture.
        shutil.copytree(fixture/"tls", private/"tls", dirs_exist_ok=True)
        shutil.copytree(fixture/"probe", private/"probe")
        (private/"image-pin").write_text(env["DID_LOGIN_IMAGE"])
        cache = os.environ.get("DID_CHAT_SOURCE_CACHE")
        run(["deploy/package-source",source] + (["--cache",cache] if cache else []))
        without = dict(env)
        del without["SERVER_NAME"]
        refused = subprocess.run(render,env=without,capture_output=True)
        assert refused.returncode and b"SERVER_NAME is required" in refused.stderr
        run(render)
        public_config = json.loads(run(compose+["config","--format","json"],capture_output=True).stdout)["services"]
        assert all(service["restart"] == "unless-stopped" for service in public_config.values())
        assert not public_config["op"]["environment"].get("DID_LOGIN_LOGOUT_CA_FILE")
        assert public_config["mas"]["environment"]["SSL_CERT_FILE"] == "/etc/ssl/certs/ca-certificates.crt"
        shutil.copyfile(fixture/"mas/ca.pem", private/"mas/ca.pem")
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
        run(compose+["up","-d","--wait","--wait-timeout","120"])
        initialize = ["deploy/operator","initialize","--project-name","didchat-"+instance,"--env-file",output/"compose.env","--private-settings",private]
        run(initialize)
        run(initialize)
        assert query("SELECT rolconnlimit FROM pg_roles WHERE rolname='didlogin'") == "24"
        # Rehearse upgrading a cluster created before the provider had a role budget.
        query("ALTER ROLE didlogin CONNECTION LIMIT -1")
        query("ALTER ROLE didlogin CONNECTION LIMIT 24")
        assert query("SELECT rolconnlimit FROM pg_roles WHERE rolname='didlogin'") == "24"
        assert query("SELECT datcollate || '/' || datctype FROM pg_database WHERE datname='synapse'")=="C/C"
        ca = work/"client-ca.pem"
        shutil.copyfile(private/"mas/ca.pem", ca)
        ca.chmod(0o444)
        network = ["--network", "didchat-"+instance+"_backend"]
        ca_mount = ["-v", f"{ca}:/etc/ssl/certs/ca-certificates.crt:ro"]
        public_check = ["docker", "run", "--rm", *network, *ca_mount, "-e", "SSL_CERT_FILE=/etc/ssl/certs/ca-certificates.crt",
                        "-v", f"{root}/deploy/check-public:/check-public:ro",
                        "-v", f"{root}/deploy/render_policy.py:/render_policy.py:ro", "--entrypoint", "python",
                        public_config["synapse"]["image"], "/check-public", site]
        run(public_check)
        # Publish the registered identity while invitations still work. Neither
        # the homeserver name nor the issuer determines this value.
        service_did = "did:web:independent.example.org"
        expected = [*public_check, "--service-did", service_did]
        missing = subprocess.run(expected, env=env, capture_output=True)
        assert missing.returncode and b"missing or unexpected service_did" in missing.stderr
        subprocess.run(render, env={**env, "MESSAGING_SERVICE_DID": service_did}, check=True)
        run([*render, "--saved-policy"])
        run(expected)

        run(["cargo","test","--no-run","--locked","-p","did-chat-core","--test","matrix"])
        client_image = "didchat-check:"+instance
        run(["docker","buildx","build","--load","-t",client_image,"--build-context","provider=../did-root-auth",
             "-f","deploy/check-client.Dockerfile","."])

        def discovery_failure(server_name, trust, reason):
            result = subprocess.run(["docker", "run", "--rm", "-i", *network, *trust, client_image, server_name],
                                    env=env, input="unused-one\nunused-two\n", capture_output=True, text=True)
            assert result.returncode and f"https://matrix.{server_name}/.well-known/matrix/client" in result.stderr, result.stderr
            assert reason in result.stderr.lower(), result.stderr

        discovery_failure("nonexistent.invalid", ca_mount, "dns")
        discovery_failure(site, [], "certificate")
        document = output/"proxy/client.json"
        original = document.read_bytes()
        try:
            document.unlink()
            discovery_failure(site, ca_mount, "http 404")
            document.write_text(json.dumps({"m.homeserver": {"base_url": "https://matrix."+site}}))
            document.chmod(0o644)
            discovery_failure(site, ca_mount, "missing org.oma3.chat.did_login")
        finally:
            document.write_bytes(original)
            document.chmod(0o644)
        invitations = [run(["deploy/operator","invite","--private-settings",private], capture_output=True).stdout
                       for _ in range(2)]
        run(["docker","run","--rm","-i", *network, *ca_mount, client_image,site],
            input=b"".join(invitations))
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
        verify_evaluation(run, compose, render, env, "didchat-"+instance+"_backend", work, private, public_config["synapse"]["image"])
        run(expected)
        # Exercise the Certbot layout, including symlink replacement on renewal.
        certroot = work/"letsencrypt"
        live = certroot/"live"/site
        archive = certroot/"archive"/site
        live.mkdir(parents=True)
        archive.mkdir(parents=True)
        for name, file in [("fullchain", "cert"), ("privkey", "key")]:
            shutil.copyfile(private/f"tls/{file}.pem", archive/f"{name}1.pem")
            (live/f"{name}.pem").symlink_to(f"../../archive/{site}/{name}1.pem")
        env["CERTBOT_ROOT"] = str(certroot)
        run(render+["--certbot"])
        cert_compose = compose+["-f","deploy/compose.certbot.yaml"]
        run(cert_compose+["up","-d","--no-deps","--wait","tls"])
        def certificate():
            return ssl.get_server_certificate(("127.0.0.1", int(port)))
        assert certificate().strip() == (archive/"fullchain1.pem").read_text().strip()
        run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN="+site,
             "-keyout",archive/"privkey2.pem","-out",archive/"fullchain2.pem"], stderr=subprocess.DEVNULL)
        # Model Certbot's Linux-side renames. Docker Desktop may cache a macOS-side
        # symlink replacement even though the Linux mount still sees the old link.
        image = json.loads(run(cert_compose+["config","--format","json"],capture_output=True).stdout)["services"]["tls"]["image"]
        rotate = 'for name in fullchain privkey; do ln -s "../../archive/$1/${name}2.pem" "$name.next"; mv -Tf "$name.next" "$name.pem"; done'
        run(["docker","run","--rm","--network","none","-v",str(live)+":/live","-w","/live","--entrypoint","sh",
             image,"-ec",rotate,"renew",site])
        cert_path = f"/etc/letsencrypt/live/{site}/fullchain.pem"
        renewed = (archive/"fullchain2.pem").read_text().strip()
        assert run(cert_compose+["exec","-T","tls","cat",cert_path],capture_output=True,text=True).stdout.strip() == renewed
        assert cert_path in (output/"proxy/nginx.conf").read_text()
        for action in (["-t"], ["-s","reload"]):
            run(cert_compose+["exec","-T","tls","nginx","-c","/config/nginx.conf",*action])
        for _ in range(30):
            if certificate().strip() == (archive/"fullchain2.pem").read_text().strip():
                break
            time.sleep(.1)
        else:
            raise AssertionError("nginx did not serve the renewed certificate")
        print("P3-13 operator bootstrap, invitations and local Certbot renewal passed.", flush=True)
    finally:
        if (output/"compose.env").exists():
            run(compose+["down","--volumes","--remove-orphans"])
        if fixture.exists():shutil.rmtree(fixture)

run(["python3","checks/P3/federation.py"])
run(["python3","checks/P3/push.py"])
