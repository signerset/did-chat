"""Exercise the rendered ingress in a running disposable P3 Compose project."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import secrets
import sqlite3
import subprocess
import sys
import tempfile
import time
from urllib.parse import urlsplit


@contextmanager
def busy_backchannels(compose, site, private):
    """Keep the two service socket peers' ordinary client budgets full."""
    services = json.loads(subprocess.check_output(compose + ["config", "--format", "json"]))["services"]
    workers = []
    # Use harmless public GETs outside the two backchannel exceptions. Each
    # worker shares the real service's network namespace, including its DNS.
    load = """
import pathlib, sys, time, urllib3
pool = urllib3.HTTPSConnectionPool(sys.argv[1], ca_certs='/ca.pem', cert_reqs='CERT_REQUIRED', timeout=3)
until = time.monotonic() + 120
while time.monotonic() < until:
    status = pool.request('GET', sys.argv[2], retries=False).status
    assert status in (200, 429), status
    if status == 429:
        pathlib.Path('/tmp/limited').touch()
    time.sleep(.015)
"""
    def saturated(worker):
        check = "import os,time; p='/tmp/limited'; assert os.path.exists(p) and time.time()-os.stat(p).st_mtime < 2"
        return subprocess.run(["docker", "exec", worker, "python", "-c", check],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0

    try:
        for caller, host, path in [("mas", "op", "/health"), ("op", "mas", "/.well-known/openid-configuration")]:
            owner = subprocess.check_output(compose + ["ps", "-q", caller], text=True).strip()
            worker = subprocess.check_output(["docker", "run", "-d", "--network", "container:"+owner,
                "-v", str(private/"mas/ca.pem")+":/ca.pem:ro", "--entrypoint", "python",
                services["synapse"]["image"], "-c", load, host+"."+site, path], text=True).strip()
            workers.append(worker)
        deadline = time.monotonic() + 15
        while not all(saturated(worker) for worker in workers):
            if time.monotonic() >= deadline:
                raise AssertionError("the public budgets did not reach 429 from both service addresses")
            time.sleep(.1)
        yield
        assert all(saturated(worker) for worker in workers), "public budgets stopped returning 429"
    finally:
        for worker in workers:
            subprocess.run(["docker", "rm", "-f", worker], check=True, stdout=subprocess.DEVNULL)


def verify_logout(compose, private, work, site):
    # Use the recipient's real session without altering the sender's retention fixture.
    with sqlite3.connect(work/"recipient/core.sqlite") as db:
        account, refresh = db.execute("SELECT account, refresh FROM oauth_session").fetchone()
    probe = """
import json, requests, sys, tempfile, time
data = json.load(sys.stdin)
with tempfile.NamedTemporaryFile() as ca:
    ca.write(data['ca'].encode())
    ca.flush()
    form = dict(client_id=data['client'], grant_type='refresh_token', refresh_token=data['refresh'])
    def renew():
        return requests.post(data['token_url'], data=form, verify=ca.name, timeout=3)
    initial = renew()
    initial.raise_for_status()
    form['refresh_token'] = initial.json()['refresh_token']
    locked = requests.post('http://op:8091/admin/v1/operations',
        headers={'Authorization':'Bearer '+data['credential']},
        json=dict(operation='set_state', account_id=data['account'], state='locked'), timeout=3)
    locked.raise_for_status()
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        time.sleep(.3)
        response = renew()
        if response.status_code == 400 and response.json().get('error') == 'invalid_grant':
            break
        response.raise_for_status()
        form['refresh_token'] = response.json()['refresh_token']
    else:
        raise AssertionError("retained MAS refresh remained usable after the account lock")
"""
    data = dict(account=account, refresh=refresh, client=json.loads((private/"probe/client.json").read_text())["native"],
                token_url=f"https://mas.{site}/oauth2/token", ca=(private/"mas/ca.pem").read_text(),
                credential=(private/"provider/operator-credential").read_text().strip())
    subprocess.run(compose + ["exec", "-T", "synapse", "python", "-c", probe],
                   input=json.dumps(data), text=True, check=True)
    print("P3-11: real sign-ins and signed logout passed under sustained per-service-address 429s.", flush=True)


def check(project, site, private, output, source):
    env = dict(os.environ, SERVER_NAME=site, DISCOVERY_NAMESPACE=os.environ.get("DISCOVERY_NAMESPACE","org.oma3.chat"),
               DID_LOGIN_IMAGE=(private/"image-pin").read_text().strip())
    render = ["deploy/render", "--local-images", "--private-settings", private,
              "--output", output, "--source-dir", source]
    compose = ["docker", "compose", "-p", project, "--env-file", output/"compose.env",
               "-f", "deploy/compose.yaml"]

    def command(*args, **kwargs):
        return subprocess.run(args, check=True, text=True, capture_output=True, **kwargs).stdout.strip()

    baseline = json.loads((private/"render-policy.json").read_text())

    upgrade_env = {key: value for key, value in env.items() if key not in baseline}

    def apply(**settings):
        command(*render, env={**env, **baseline, **settings})
        command(*render, "--saved-policy", env=upgrade_env)
        # Restart is synchronous and resets the shared zones between cases.
        command(*compose, "restart", "tls")

    net = project + "_backend"
    pins = json.loads(command(*compose, "config", "--format", "json"))["services"]
    containers = []

    def start(name, image, args):
        name = project + "-" + name
        command("docker", "run", "-d", "--name", name, "--network", net, *args, image)
        containers.append(name)
        return name

    def address(name):
        data = json.loads(command("docker", "inspect", name))[0]
        return data["NetworkSettings"]["Networks"][net]["IPAddress"]

    probe = """
import json, sys, urllib3
host, target, path, tag, count, method = sys.argv[1:]
pool = urllib3.HTTPSConnectionPool(target, 443, server_hostname=host, assert_hostname=host,
                                   ca_certs='/ca.pem', cert_reqs='CERT_REQUIRED', timeout=5)
headers = {'Host':host,'User-Agent':tag,'X-Forwarded-For':'192.0.2.99','Forwarded':'for=192.0.2.99'}
print(json.dumps([pool.request(method, path, headers=headers, retries=False).status for _ in range(int(count))]))
"""
    endpoints = {"matrix": "/_matrix/client/versions", "mas": "/.well-known/openid-configuration",
                 "op": "/.well-known/openid-configuration"}

    def request(client, target, service, count=1, path=None, method="GET"):
        tag = "p3-ingress-" + secrets.token_hex(6)
        result = command("docker", "exec", client, "python", "-c", probe, service+"."+site,
                         target, path or endpoints[service], tag, str(count), method)
        return json.loads(result), tag

    def observed(service, tag, expected):
        logs = command(*compose, "logs", "--no-color", service)
        lines = [line for line in logs.splitlines() if tag in line]
        assert any(expected in line.split() or "client.address="+expected in line.split()
                   for line in lines), (service, expected, lines)

    with tempfile.TemporaryDirectory(dir=output) as folder:
        try:
            ca = str(private/"mas/ca.pem") + ":/ca.pem:ro"
            # Keep both clients alive so they have distinct, stable socket addresses.
            clients = [start(name, pins["synapse"]["image"], ["-v", ca, "--entrypoint", "/bin/sh",
                        "-i"]) for name in ("client-a", "client-b")]
            conf = Path(folder)/"nginx.conf"
            logout_uri = json.loads((private/"broker.json").read_text())["registration"]["backchannel_logout_uri"]
            logout_path = urlsplit(logout_uri).path
            # The outer proxy can legitimately report a client in overlapping
            # address space. Even an exact match is not a service socket peer.
            mas_ip = pins["mas"]["networks"]["backend"]["ipv4_address"]
            op_ip = pins["op"]["networks"]["backend"]["ipv4_address"]
            forwarded = ("map $uri $client_chain { default $proxy_add_x_forwarded_for; "
                         f"/oauth/token {mas_ip}; {logout_path} {op_ip}; }}")
            conf.write_text("events {} http { map_hash_bucket_size 128; " + forwarded + """ server { listen 443 ssl;
ssl_certificate /tls/cert.pem; ssl_certificate_key /tls/key.pem;
location / { proxy_set_header Host $host; proxy_set_header X-Forwarded-For $client_chain;
proxy_ssl_server_name on; proxy_ssl_name $host; proxy_ssl_verify on;
proxy_ssl_trusted_certificate /ca.pem; proxy_pass https://tls; } } }
""")
            outer = start("outer", pins["tls"]["image"], ["-v", ca, "-v", str(private/"tls")+":/tls:ro",
                          "-v", str(conf)+":/etc/nginx/nginx.conf:ro"])
            for client in clients:
                for service in ("mas", "matrix"):
                    statuses, tag = request(client, "tls", service)
                    assert statuses == [200], statuses
                    observed("synapse" if service == "matrix" else service, tag, address(client))
            low = dict(INGRESS_PROVIDER="1:1", INGRESS_MATRIX="1:1", INGRESS_MAS="1:1")
            for target, trusted in [("tls", ""), (outer, address(outer)+"/32")]:
                apply(TRUSTED_PROXY_CIDRS=trusted, **low)
                for service in endpoints:
                    statuses, tag = request(clients[0], target, service, 6)
                    assert statuses[0] == 200 and 429 in statuses, (service, statuses)
                    statuses, tag = request(clients[1], target, service)
                    assert statuses == [200], (service, statuses)
                    if service != "op":
                        observed("synapse" if service == "matrix" else service, tag, address(clients[1]))
                for service, path in [("op", "/oauth/token"), ("mas", logout_path)]:
                    statuses, _ = request(clients[1], target, service, 6, path, "POST")
                    assert 429 in statuses, (service, path, statuses)
            apply(INGRESS_PROVIDER="off", INGRESS_MAS="off", INGRESS_MATRIX="off")
            for service in endpoints:
                statuses, tag = request(clients[0], outer, service, 6)
                assert statuses == [200]*6, statuses
                if service != "op":
                    observed("synapse" if service == "matrix" else service, tag, address(outer))
        finally:
            for name in reversed(containers):
                command("docker", "rm", "-f", name)
            apply()
    print("P3-11 passed: direct, trusted and untrusted proxy addresses, independent client limits and overrides.")


if __name__ == "__main__":
    check(sys.argv[1], sys.argv[2], *(Path(path).resolve() for path in sys.argv[3:]))
