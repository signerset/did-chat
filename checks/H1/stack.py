"""Run signup isolation and agent setup with real did-login, MAS and Synapse."""
from pathlib import Path
import os
import secrets
import socket
import subprocess
import time

instance = "h1-" + secrets.token_hex(4)
state = Path(".local/oidc-" + instance).resolve()
site = instance + ".siwk.test"
with socket.socket() as sock:
    sock.bind(("127.0.0.1", 0))
    port = str(sock.getsockname()[1])
env = dict(os.environ, DID_CHAT_STACK_INSTANCE=instance, DID_CHAT_STACK_PORT=port,
           CHAT_TEST_STORE=str(state/"clients"), CHAT_TEST_SITE=site, CHAT_TEST_PORT=port,
           CHAT_TEST_CA=str(state/"mas/ca.pem"), LOCAL_UID=str(os.getuid()), LOCAL_GID=str(os.getgid()),
           STATE=str(state), SITE=site, LOCAL_PORT=port, RUST_MIN_STACK="8388608",
           PROVIDER_IMAGE="didchat-provider:"+instance)
compose = ["docker", "compose", "-p", "didchat-oidc-"+instance, "-f", "deploy/local/compose.yaml",
           "-f", "deploy/local/compose.oidc.yaml", "-f", "checks/H1/compose.yaml"]
def run(*cmd, **kwargs):
    return subprocess.run(cmd, env=env, check=True, **kwargs)

def check_isolation(test_command):
    signals = state / "signals"
    with subprocess.Popen(test_command, env=env) as client:
        while not (signals / "sample-slots").exists():
            if client.poll() is not None:
                raise RuntimeError("Matrix test exited before the capacity measurement")
            time.sleep(.02)
        # The clients are waiting on the evaluator. Sample their database use
        # before expiring one ticket in this disposable project's database.
        psql = [*compose, "exec", "-T", "postgres", "psql", "-XqAt", "-v", "ON_ERROR_STOP=1",
                "-U", "postgres", "-d", "didlogin", "-c"]
        usage = run(*psql, """
            SELECT (SELECT count(*) FROM signup_evaluation_slots WHERE expires_at > clock_timestamp()),
                   (SELECT count(*) FROM pg_stat_activity WHERE usename='didlogin'),
                   (SELECT rolconnlimit FROM pg_roles WHERE rolname='didlogin')
        """, capture_output=True, text=True).stdout.strip()
        assert usage == "4|0|24", f"unexpected slots, provider connections and role limit: {usage}"
        print("H1-03: 4 occupied decision slots, 0 provider database connections, role limit 24",
              flush=True)
        did = run(*psql, """
            UPDATE signup_evaluation_slots SET expires_at=clock_timestamp()
            WHERE slot=1 AND expires_at > clock_timestamp() RETURNING did
        """, capture_output=True, text=True).stdout.strip()
        assert did.startswith("did:jwk:")
        marker = signals / "expired.tmp"
        marker.write_text(did)
        marker.rename(signals / "expired")
        if client.wait():
            raise subprocess.CalledProcessError(client.returncode, test_command)

try:
    run("deploy/local/stack", "up")
    env["PROVIDER_IMAGE"] = (state / "image-pin").read_text().strip()
    (state/"signals").mkdir()
    run("openssl", "genpkey", "-algorithm", "ED25519", "-out", state/"evaluation.pem")
    (state/"evaluation.pem").chmod(0o444)  # Readable by provider UID inside its private mount.
    run(*compose, "up", "-d", "--no-deps", "evaluator", "op")
    run(*compose, "run", "--rm", "-T", "--no-deps", "--entrypoint", "python", "probe", "/probes/broker.py", "--ready")
    run(*compose, "exec", "-T", "tls", "nginx", "-c", "/config/nginx.conf", "-s", "reload")
    client = ["cargo", "test", "--locked", "-p", "did-chat-core", "--test", "matrix", "--", "--ignored", "--exact"]
    check_isolation([*client, "returning_users_during_admission", "--nocapture"])
    run(*client, "agent_setup_retries_cancels_and_resumes", "--nocapture")
except subprocess.CalledProcessError:
    subprocess.run([*compose, "logs", "--tail", "12", "evaluator"], env=env)
    raise
finally:
    run("deploy/local/stack", "clean")
