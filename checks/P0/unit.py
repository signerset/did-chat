"""P0-01 runs through build/fmt/lint. Exercise P0-02 through P0-05 here."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)

def require(value, message):
    if not value:
        sys.exit(message)

for task in ("build", "fmt", "lint", "unit", "conformance", "stack", "acceptance", "ci"):
    empty = subprocess.run(["scripts/check", task, "--phase", "P999"], capture_output=True)
    require(empty.returncode == 3 and b"no tests" in empty.stdout, f"P0-02: {task}")

metadata = json.loads(run("cargo", "metadata", "--locked", "--no-deps",
                          "--format-version", "1", capture_output=True).stdout)
core = next(p for p in metadata["packages"] if p["name"] == "did-chat-core")
sdk = next(d for d in core["dependencies"] if d["name"] == "matrix-sdk")
require(sdk["req"] == "=0.19.1" and sdk["source"] == "registry+https://github.com/rust-lang/crates.io-index",
        "P0-03: matrix-sdk pin differs from the specification")
sign_in=next(d for d in core["dependencies"] if d["name"]=="did-login-client")
require(sign_in["req"]=="=0.1.0" and sign_in["path"].endswith("/did-root-auth/crates/did-login-client"),"P1-12: sign-in library pin differs")
rustc = run("rustc", "--version", capture_output=True, text=True).stdout.split()[1]
require(rustc == "1.100.0" and 'channel = "1.100.0"' in Path("rust-toolchain.toml").read_text(),
        "P0-03: Rust toolchain differs from pin")

for path in [".local/credentials", ".env", ".env.local", "secret.pem", "secret.key", "test.sqlite-wal"]:
    run("git", "check-ignore", "-q", "--no-index", path)
# Include untracked deliverables on unborn branches. Exclude working credentials and build output.
paths = run("git", "ls-files", "-c", "-o", "--exclude-standard", "-z", capture_output=True).stdout
with tempfile.TemporaryDirectory() as directory:
    for raw in filter(None, paths.split(b"\0")):
        source = Path(os.fsdecode(raw))
        if source.is_symlink():
            sys.exit(f"P0-04: review symlink before scanning {source}")
        if source.is_file():
            dest = Path(directory) / source
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, dest)
    run("gitleaks", "dir", "--no-banner", "--redact=100", directory)

workflow = Path(".github/workflows/ci.yml")
run("actionlint", str(workflow))
commands = [line.strip()[5:] for line in workflow.read_text().splitlines() if line.strip().startswith("run: ")]
pin_step = 'echo "revision=$(cat deploy/did-root-auth.rev)" >> "$GITHUB_OUTPUT"'
require(commands == [pin_step, "scripts/ci-tools", "scripts/check ci"], "P0-05: unexpected workflow commands")
pin = Path("deploy/did-root-auth.rev").read_text().strip()
require(len(pin) == 40 and all(c in "0123456789abcdef" for c in pin), "P0-05: invalid provider revision")
require(run("git", "-C", "../did-root-auth", "rev-parse", "HEAD", capture_output=True, text=True).stdout.strip() == pin,
        "P0-05: provider checkout differs from release pin")
for command in commands:
    require(command in Path("README.md").read_text(), f"P0-05: undocumented command {command}")
print("P0-02 through P0-05 passed")
