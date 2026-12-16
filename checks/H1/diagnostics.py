"""Emit fixed startup diagnostics from this disposable Compose project."""
from pathlib import Path
import re
import subprocess


# Emit only these fixed phrases. Database messages may contain SQL parameters,
# and other services may log request paths, tokens or connection strings.
LOG_MARKERS = {
    "op": ("cannot read logout CA", "invalid logout CA", "cannot configure logout transport",
           "cannot read issuer key file", "invalid issuer key file", "cannot read database password file",
           "provider database migration failed", "cannot open provider private directory",
           "cannot check provider private store", "cannot read operator credential",
           "cannot read evaluation key", "cannot read evaluation CA", "invalid evaluation CA"),
    "postgres": ("database system is ready to accept connections", "password authentication failed",
                 "permission denied", "no space left on device", "database system is starting up"),
    "synapse": ("permission denied", "connection refused", "error during startup"),
    "mas": ("permission denied", "connection refused", "error connecting to database"),
    "tls": ("host not found in upstream", "connection refused", "permission denied"),
    "evaluator": ("PermissionError", "FileNotFoundError", "address already in use"),
}


def capture(args, env):
    try:
        result = subprocess.run(args, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                text=True, errors="replace", timeout=5)
    except (OSError, subprocess.TimeoutExpired):
        return None
    return result.stdout.strip() if result.returncode == 0 else None


def report(compose, env):
    ca = Path(env["STATE"]) / "mas/ca.pem"
    try:
        stat = ca.stat()
        print(f"H1 public CA: uid={stat.st_uid} gid={stat.st_gid} mode={stat.st_mode & 0o777:04o}", flush=True)
    except OSError:
        print("H1 public CA: unavailable", flush=True)
    for service, markers in LOG_MARKERS.items():
        cid = capture([*compose, "ps", "--all", "--quiet", service], env)
        if not cid or not re.fullmatch("[0-9a-f]{12,64}", cid):
            print(f"H1 {service}: container absent or unavailable", flush=True)
            continue
        fmt = ("{{.State.Status}} exit={{.State.ExitCode}} OOMKilled={{.State.OOMKilled}} "
               "health={{if .State.Health}}{{.State.Health.Status}}{{else}}none{{end}}")
        state = capture(["docker", "inspect", "--format", fmt, cid], env)
        shape = (r"(?:created|running|paused|restarting|removing|exited|dead) exit=-?[0-9]+ "
                 r"OOMKilled=(?:true|false) health=(?:none|starting|healthy|unhealthy)")
        if not state or not re.fullmatch(shape, state):
            state = "state unavailable"
        print(f"H1 {service}: {state}", flush=True)
        logs = capture(["docker", "logs", "--tail", "80", cid], env)
        if logs is None:
            print(f"H1 {service} logs: unavailable", flush=True)
            continue
        matched = [marker for marker in markers if marker.lower() in logs.lower()]
        print(f"H1 {service} logs: {', '.join(matched) or 'no recognized startup message'}", flush=True)
