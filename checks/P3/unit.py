"""Exercise operator invitations, policy persistence and legacy migration."""
import base64
import json
import os
from pathlib import Path
import subprocess
import tempfile

with tempfile.TemporaryDirectory() as temp:
    work = Path(temp)
    private, source, output = (work / name for name in ("private", "source", "rendered"))
    source.mkdir()
    (source / "manifest.json").write_text("[]")
    defaults = json.loads(Path("deploy/render-policy.default.json").read_text())
    env = {k: v for k, v in os.environ.items() if k not in defaults}
    env.update(SERVER_NAME="chat.example.org", DID_LOGIN_IMAGE="sha256:" + "a" * 64)
    subprocess.run(["deploy/operator", "prepare", "--server-name", env["SERVER_NAME"], "--test-accounts", "2",
                    "--private-settings", private], check=True, stderr=subprocess.DEVNULL)
    invite = ["deploy/operator", "invite", "--private-settings", private]
    def encoded_did(jwk):
        raw = json.dumps(jwk, separators=(",", ":")).encode()
        return "did:jwk:" + base64.urlsafe_b64encode(raw).rstrip(b"=").decode()

    def claims(*args):
        token = subprocess.check_output([*invite, *args], text=True).strip()
        _, payload, _ = token.split(".")
        return json.loads(base64.urlsafe_b64decode(payload + "=" * (-len(payload) % 4)))

    public_key = {"crv": "Ed25519", "kty": "OKP", "x": "11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo"}
    subject = encoded_did(public_key)
    bound = claims("--subject", subject)
    phone = encoded_did({"crv": "P-256", "kty": "EC", "x": "1Ze8og0vnDVv8k3P6awIVUSHYfqjOj1NiwTgLy1zzZE",
                         "y": "PkFJjl-mASwCDF_Fw9t3bwMSVaH2T2qWVLg6QnybUhI"})
    assert claims("--subject", phone)["sub"] == phone
    unbound = claims()
    assert bound["sub"] == subject and "sub" not in unbound
    assert bound["jti"] != unbound["jti"]
    for payload in (bound, unbound):
        assert payload["exp"] - payload["iat"] == 240
        assert payload["iss"] == env["SERVER_NAME"] and payload["aud"] == "https://op." + env["SERVER_NAME"]
    for invalid in ("", " " + subject, "did:web:example.org", "did:jwk:!", subject + "=",
                    encoded_did(dict(reversed(list(public_key.items())))), encoded_did({**public_key, "d": "private"}),
                    encoded_did({**public_key, "x": public_key["x"][:-1]})):
        result = subprocess.run([*invite, "--subject", invalid], capture_output=True)
        assert result.returncode != 0 and not result.stdout and b"--subject" in result.stderr
    print("P3-13: exact invitation subject, unbound default, expiry and invalid inputs passed.", flush=True)

    policy = private / "render-policy.json"
    assert json.loads(policy.read_text()) == defaults
    custom = {
        "BUNDLE_BACKEND_SUBNET": "10.34.128.0/24",
        "TRUSTED_PROXY_CIDRS": "192.0.2.0/24,2001:db8::/64",
        "INGRESS_PROVIDER": "7:21", "INGRESS_MAS": "off", "INGRESS_MATRIX": "31:62",
        "FEDERATION_MEMBERS": "first.example.org,second.example.org",
        "RETENTION_WINDOW": "12d", "PURGE_INTERVAL": "6h",
    }
    def render(*, destination=output, overrides=None, failure=None, saved_only=False):
        result = subprocess.run(["deploy/render", "--certbot", "--local-images", "--private-settings", private,
                                 "--output", destination, "--source-dir", source] + (["--saved-policy"] if saved_only else []),
                                env={**env, **(overrides or {})}, capture_output=True, text=True)
        if failure:
            assert result.returncode and failure in result.stderr, result.stderr
        else:
            assert result.returncode == 0, result.stderr

    def installed(directory):
        return [(directory / name).read_bytes() for name in ("proxy/nginx.conf", "synapse/synapse.json",
                                                              "mas/mas.json", "compose.env", "proxy/client.json")]

    # A pre-discovery policy stays usable. No implicit service identity, even
    # when the operator has selected a homeserver and a provider.
    old = defaults.copy()
    del old["MESSAGING_SERVICE_DID"]
    policy.write_text(json.dumps(old))
    render(saved_only=True)
    document = output / "proxy/client.json"
    login = {"base_url": "https://op.chat.example.org", "mode": "oidc", "client_id": "mas"}
    assert json.loads(document.read_text())["org.oma3.chat.did_login"] == login
    service_did = "did:web:independent.example.org"
    custom["MESSAGING_SERVICE_DID"] = service_did
    render(overrides=custom)
    before = installed(output)
    advertised = {"m.homeserver": {"base_url": "https://matrix.chat.example.org"},
                  "org.oma3.chat.did_login": {**login, "service_did": service_did}}
    assert json.loads(document.read_text()) == advertised
    for bad in (subject, "did:web:LOCAL.test", "did:web:localhost", "did:web:-invalid.test", "did:web:127.0.0.1",
                "did:web:example.org%3A443", "did:web:example.org:path", "did:web:example.org/", service_did + "\n"):
        render(overrides={"MESSAGING_SERVICE_DID": bad}, failure="MESSAGING_SERVICE_DID")
    render(saved_only=True, overrides={"MESSAGING_SERVICE_DID": ""}, failure="conflict with --saved-policy")
    assert installed(output) == before
    assert json.loads(policy.read_text()) == custom and (policy.stat().st_mode & 0o077) == 0
    nginx = before[0].decode()
    synapse = json.loads(before[1])
    assert "set_real_ip_from 192.0.2.0/24;" in nginx and "set_real_ip_from 2001:db8::/64;" in nginx
    assert "zone=provider:10m rate=7r/s" in nginx and "zone=mas:10m" not in nginx
    assert synapse["federation_domain_whitelist"] == ["first.example.org", "second.example.org"]
    assert synapse["retention"]["purge_jobs"] == [{"interval": "6h"}]
    render(saved_only=True)
    render(saved_only=True, overrides={"INGRESS_MAS": "20:60"}, failure="conflict with --saved-policy")
    assert installed(output) == before and json.loads(policy.read_text()) == custom
    render(destination=work / "next-release")
    assert installed(work / "next-release")[:3] == before[:3]
    assert json.loads((work / "next-release/proxy/client.json").read_text()) == advertised

    # Simulate a legacy installation. A missing or unfamiliar artifact must never
    # seed the policy with defaults or overwrite the evidence needed to recover.
    policy.unlink()
    compose_env = output / "compose.env"
    compose_env.unlink()
    render(failure="could not recover")
    assert not policy.exists() and not compose_env.exists()
    compose_env.write_bytes(before[3])
    conf = output / "proxy/nginx.conf"
    conf.write_bytes(before[0].replace(b"real_ip_recursive on;", b"real_ip_recursive off;"))
    unfamiliar = installed(output)
    render(failure="does not reproduce")
    assert not policy.exists() and installed(output) == unfamiliar
    conf.write_bytes(before[0])
    render(overrides={"FEDERATION_MEMBERS": ""}, failure="without overrides")
    assert not policy.exists() and installed(output) == before
    render()
    assert json.loads(policy.read_text()) == custom and installed(output) == before

    # An omitted value survives. An explicitly empty list or purge interval clears it.
    changes = {"FEDERATION_MEMBERS": "", "TRUSTED_PROXY_CIDRS": "", "PURGE_INTERVAL": "", "INGRESS_MAS": "15:45"}
    render(overrides=changes)
    render()
    assert json.loads(policy.read_text()) == {**custom, **changes}
    after = installed(output)
    assert b"set_real_ip_from" not in after[0] and b"zone=mas:10m rate=15r/s;" in after[0]
    assert json.loads(after[1])["federation_domain_whitelist"] == []
    assert "purge_jobs" not in json.loads(after[1])["retention"]
    saved = policy.read_bytes()
    render(overrides={"INGRESS_PROVIDER": "broken"}, failure="INGRESS_PROVIDER")
    assert installed(output) == after and policy.read_bytes() == saved
    policy.write_text("{}")
    render(failure="expected exactly")
    assert installed(output) == after and policy.read_text() == "{}"
    policy.write_bytes(saved)
    render(overrides={"MESSAGING_SERVICE_DID": ""})
    assert json.loads(document.read_text())["org.oma3.chat.did_login"] == login
    render(overrides={"MESSAGING_SERVICE_DID": service_did})

    url = "https://decision.example.org/access/v1/evaluation"
    caller = ["deploy/operator", "caller-did", "--caller-key"]
    for invalid in (work / "missing.pem", private / "mas/rsa.pem", policy):
        result = subprocess.run([*caller, invalid], capture_output=True)
        assert result.returncode and not result.stdout and b"invalid caller key" in result.stderr
    assert not (work / "missing.pem").exists()
    for algorithm in ("ED25519", "EC"):
        key = work / "EC.pem" if algorithm == "EC" else private / "pending-evaluation/caller.pem"
        if algorithm == "ED25519":
            key.parent.mkdir(mode=0o700)
        opts = ["-pkeyopt", "ec_paramgen_curve:P-256"] if algorithm == "EC" else []
        subprocess.run(["openssl", "genpkey", "-algorithm", algorithm, *opts, "-out", key], check=True)
        original = key.read_bytes()
        expected = subprocess.check_output(["node", "-e", """
            const {createPublicKey} = require('node:crypto');
            const {crv,kty,x,y} = createPublicKey(require('node:fs').readFileSync(process.argv[1])).export({format:'jwk'});
            console.log('did:jwk:'+Buffer.from(JSON.stringify({crv,kty,x,y})).toString('base64url'));
        """, key], text=True).strip()
        for _ in range(2):
            assert subprocess.check_output([*caller, key], text=True) == expected + "\n"
        assert key.read_bytes() == original
        if algorithm == "EC":
            private = work / "fresh-evaluation"
            command = ["deploy/operator", "prepare", "--server-name", env["SERVER_NAME"]]
        else:
            command = ["deploy/operator", "configure-evaluation"]
            assert not (private / "evaluation").exists()
            assert claims("--subject", subject)["sub"] == subject
            mismatch = subprocess.run([*command, "--private-settings", private, "--caller-key", key,
                                       "--evaluation-url", url, "--expected-caller-did", phone], capture_output=True)
            assert mismatch.returncode and not mismatch.stdout and b"does not match" in mismatch.stderr
            assert not (private / "evaluation").exists() and key.read_bytes() == original
            assert claims("--subject", subject)["sub"] == subject
            command += ["--expected-caller-did", expected]
        command += ["--private-settings", private, "--caller-key", key, "--evaluation-url"]
        wrong = subprocess.run(command + ["http://decision.example.org/eval"], capture_output=True)
        assert wrong.returncode and not (private / "evaluation").exists()
        result = subprocess.check_output(command + [url], text=True)
        assert result.strip().endswith(expected)
        assert (private / "evaluation/caller.pem").read_bytes() == original
        refused = subprocess.run(["deploy/operator", "invite", "--private-settings", private], capture_output=True)
        assert refused.returncode and not refused.stdout and b"without an invitation" in refused.stderr
        if algorithm == "EC":
            render(overrides={"MESSAGING_SERVICE_DID": service_did})
        render(saved_only=True)
        assert json.loads(document.read_text()) == advertised
        compose = ["docker", "compose", "--env-file", output / "compose.env", "-f", "deploy/compose.yaml",
                   "config", "--format", "json"]
        services = json.loads(subprocess.check_output(compose, env=env))["services"]
        op = services["op"]["environment"]
        assert op["DID_LOGIN_SIGNUP_MODES"] == "evaluation" and op["DID_LOGIN_EVALUATION_URL"] == url
        assert "DID_LOGIN_EVALUATION_CA_FILE" not in op
        mounts = [(name, v) for name, s in services.items() for v in s["volumes"]
                  if v["source"] == str((private / "evaluation/caller.pem").resolve())]
        assert len(mounts) == 1 and mounts[0][0] == "op" and mounts[0][1]["read_only"]
        assert mounts[0][1]["target"] == op["DID_LOGIN_EVALUATION_KEY_FILE"]
        (private / "evaluation/caller.pem").unlink()
        render(failure="invalid evaluation settings")
        (private / "evaluation").rename(private / "missing-evaluation")
        render(failure="installed evaluation settings missing")

print("P3-13: service discovery, persisted settings, legacy import, evaluation caller DIDs and provider-only mounts passed.")
