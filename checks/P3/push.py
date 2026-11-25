"""Smoke a separately configured APNs gateway with locally generated disposable material."""
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import time

pin=json.loads(Path("deploy/images.json").read_text())["sygnal"]
with tempfile.TemporaryDirectory(dir=".local") as temp:
    path=Path(temp).resolve()
    with socket.socket() as sock:
        sock.bind(("127.0.0.1",0))
        port=sock.getsockname()[1]
    name="didchat-push-"+secrets.token_hex(4)
    env=dict(os.environ,PUSH_SETTINGS=str(path),PUSH_BIND="127.0.0.1:"+str(port),SYGNAL_IMAGE=f"{pin['upstream']}:{pin['version']}@{pin['digest']}")
    compose=["docker","compose","-f","deploy/sygnal.yaml","-p",name]
    def run(cmd,**kwargs):return subprocess.run(cmd,env=env,check=True,**kwargs)
    config=json.loads(Path("deploy/sygnal-config.json.example").read_text())
    app=config["apps"].pop("APP_BUNDLE_ID")
    app.update(key_id="DISPOSABLE",team_id="DISPOSABLE",topic="test.siwk.ios")
    config["apps"]["test.siwk.ios"]=app
    (path/"sygnal.json").write_text(json.dumps(config))
    run(["openssl","genpkey","-algorithm","EC","-pkeyopt","ec_paramgen_curve:P-256","-out",path/"apns.p8"])
    # An unknown app ID has no push backend and must reject the disposable identifier locally.
    import urllib.request
    body=json.dumps({"notification":{"devices":[{"app_id":"test.siwk.unconfigured","pushkey":"disposable-no-device"}]}}).encode()
    probe=urllib.request.Request(f"http://127.0.0.1:{port}/_matrix/push/v1/notify",data=body,headers={"Content-Type":"application/json"})
    try:
        run(compose+["up","-d"])
        for _ in range(30):
            try:
                with urllib.request.urlopen(probe,timeout=2) as res:
                    if json.load(res)=={"rejected":["disposable-no-device"]}:break
            except urllib.error.HTTPError as e:
                print("Sygnal probe HTTP",e.code,e.read(160),flush=True)
                raise
            except OSError:time.sleep(0.5)
        else:
            logs=run(compose+["logs","--no-color","sygnal"],capture_output=True,text=True).stdout
            for line in logs.splitlines():
                if any(term in line for term in ["Error:", "Exception:", "CRITICAL", "FATAL", "unrecognised", "not found"]):
                    print(line,flush=True)
            raise SystemExit("Sygnal did not accept the unconfigured-app probe")
        print("P3 app-side Sygnal Compose smoke passed; zero push recipients")
    finally:
        run(compose+["down","--volumes"])
