"""Persist member policy and import the settings emitted by pre-policy bundle releases."""
import json
import os
from pathlib import Path
import re
import tempfile

DEFAULT_FILE = Path(__file__).with_name("render-policy.default.json")
FILENAME = "render-policy.json"


def validate_policy(policy):
    expected = json.loads(DEFAULT_FILE.read_text())
    if not isinstance(policy, dict) or policy.keys() != expected.keys():
        raise ValueError(f"expected exactly these settings: {', '.join(expected)}")
    if not all(isinstance(value, str) for value in policy.values()):
        raise ValueError("each policy value must be a string")
    return policy


def read_policy(path):
    return validate_policy(json.loads(path.read_text()))


def recover_policy(output):
    # Accept a recovered policy only after render compares its nginx and Synapse
    # settings with the originals. In particular, an absent rate can mean 'off'.
    compose = (output / "compose.env").read_text()
    subnets = re.findall(r"^BUNDLE_BACKEND_SUBNET='([^']+)'$", compose, re.MULTILINE)
    if len(subnets) != 1:
        raise ValueError("expected one installed BUNDLE_BACKEND_SUBNET")
    nginx = (output / "proxy/nginx.conf").read_text()
    synapse = json.loads((output / "synapse/synapse.json").read_text())
    retention = synapse["retention"]
    jobs = retention.get("purge_jobs")
    policy = {
        "BUNDLE_BACKEND_SUBNET": subnets[0],
        "TRUSTED_PROXY_CIDRS": ",".join(re.findall(r"set_real_ip_from ([^;\s]+);", nginx)),
        "FEDERATION_MEMBERS": ",".join(synapse["federation_domain_whitelist"]),
        "RETENTION_WINDOW": retention["default_policy"]["max_lifetime"],
        "PURGE_INTERVAL": jobs[0]["interval"] if jobs else "",
    }
    for zone in ("provider", "mas", "matrix"):
        rate = re.search(rf"zone={zone}:10m rate=([0-9]+)r/s;", nginx)
        burst = re.search(rf"limit_req zone={zone} burst=([0-9]+) nodelay;", nginx)
        if bool(rate) != bool(burst):
            raise ValueError(f"incomplete installed {zone} limit")
        policy["INGRESS_" + zone.upper()] = f"{rate[1]}:{burst[1]}" if rate else "off"
    return validate_policy(policy), nginx, synapse


def write_policy(path, policy):
    temp = tempfile.NamedTemporaryFile("w", dir=path.parent, delete=False)
    try:
        with temp:
            json.dump(policy, temp, indent=2)
            temp.write("\n")
            temp.flush()
            os.fsync(temp.fileno())
        os.replace(temp.name, path)
    finally:
        Path(temp.name).unlink(missing_ok=True)
