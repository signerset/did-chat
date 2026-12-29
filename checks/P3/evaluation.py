"""Switch an issuer-admitted bundle in place, using only its operator configuration."""
import os
from pathlib import Path
import subprocess


def verify_evaluation(run, compose, render, env, network, work, private, fixture_image):
    site = env["SERVER_NAME"]
    issuer = "https://op." + site
    checker = Path("../did-root-auth/scripts/subject-secret-check")
    check = work / "subject.check"
    def subject_check(action):
        with subprocess.Popen(compose + ["exec", "-T", "op", "cat", "/var/lib/did-login/subject.secret"],
                              stdout=subprocess.PIPE, env=env) as source:
            run([checker, action, issuer, check], stdin=source.stdout)
            assert source.wait() == 0

    subject_check("record")
    cert = work / "decision-cert"
    cert.mkdir()
    def openssl(*args):
        run(["openssl", *args], stderr=subprocess.DEVNULL)
    openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-subj", "/CN=Test Decision CA",
            "-addext", "basicConstraints=critical,CA:TRUE", "-out", work / "ca.pem", "-keyout", work / "ca.key")
    openssl("req", "-new", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=decision.test",
            "-keyout", cert / "key.pem", "-out", work / "decision.csr")
    extensions = work / "decision.ext"
    extensions.write_text("basicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:decision.test\n")
    openssl("x509", "-req", "-days", "1", "-in", work / "decision.csr", "-CA", work / "ca.pem",
            "-CAkey", work / "ca.key", "-set_serial", "1", "-extfile", extensions, "-out", cert / "cert.pem")
    key = work / "caller.pem"
    run(["openssl", "genpkey", "-algorithm", "ED25519", "-out", key])
    # Keep an unused issuer token across the switch to exercise an invitation-only client.
    with (work / "outstanding-invitation").open("wb") as invitation:
        run(["deploy/operator", "invite", "--private-settings", private], stdout=invitation)
    configured = run(["deploy/operator", "configure-evaluation", "--private-settings", private,
                      "--evaluation-url", "https://decision.test:8443/evaluation", "--caller-key", key,
                      "--evaluation-ca", work / "ca.pem"], capture_output=True, text=True)
    caller = configured.stdout.strip().split()[-1]
    assert caller.startswith("did:jwk:")
    run([*render, "--saved-policy"])
    run([*compose, "up", "-d", "--no-deps", "op"])
    run([*compose, "exec", "-T", "tls", "nginx", "-c", "/config/nginx.conf", "-s", "reload"])
    subject_check("verify")
    # Resume the account admitted with an invitation before the evaluator even starts.
    testenv = {**env, "CHAT_TEST_SITE": site, "CHAT_TEST_PORT": env["HTTPS_BIND"].rsplit(":", 1)[1], "CHAT_TEST_CA": str(private / "mas/ca.pem"),
               "CHAT_TEST_STORE": str(work), "RUST_MIN_STACK": "8388608"}
    test = ["cargo", "test", "--locked", "-p", "did-chat-core", "--test", "matrix", "--", "--exact", "--ignored"]
    subprocess.run([*test, "issuer_account_after_evaluation_switch"], env=testenv, check=True)

    signals = work / "signals"
    signals.mkdir()
    name = "decision-" + site.split(".")[0]
    run(["docker", "run", "--detach", "--name", name, "--network", network,
         "--network-alias", "decision.test", "--user", f"{os.getuid()}:{os.getgid()}",
         "-v", f"{cert}:/cert:ro", "-v", f"{signals}:/signals",
         "-v", f"{Path('checks/H1/evaluator.py').resolve()}:/fixture.py:ro",
         "-e", "EXPECTED_CALLER=" + caller, "--entrypoint", "python", fixture_image, "/fixture.py"])
    try:
        subprocess.run([*test, "signup_requires_an_explicit_fresh_attempt"],
                       env={**testenv, "CHAT_TEST_STORE": str(work / "agents")}, check=True)
    except subprocess.CalledProcessError:
        run(["docker", "logs", "--tail", "12", name])
        raise
    finally:
        run(["docker", "rm", "--force", name])
