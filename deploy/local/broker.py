"""Initialize a did-login through its private operator listener."""
import json
import sys
import time
from urllib.error import HTTPError
from urllib.request import Request, urlopen


def operator(credential, operation, **fields):
    body = json.dumps(dict(operation=operation, **fields)).encode()
    request = Request("http://op:8091/admin/v1/operations", data=body, headers={
        "Content-Type": "application/json", "Authorization": "Bearer " + credential})
    with urlopen(request, timeout=10) as response:
        return json.load(response)


def wait_ready():
    for _ in range(60):
        try:
            with urlopen("http://op:8090/ready", timeout=2):
                break
        except OSError:
            time.sleep(1)
    else:
        raise SystemExit("did-login readiness timed out")


def configure(payload):
    wait_ready()
    with urlopen("http://op:8090/jwks", timeout=5) as response:
        keys = json.load(response)["keys"]
    credential = payload["credential"]
    if not payload.get("active", keys):
        kid = payload.get("pending") or operator(credential, "publish_key", algorithm="RS256")["kid"]
        operator(credential, "activate_key", kid=kid)
    try:
        operator(credential, "register_service", **payload["service"])
    except HTTPError as exc:
        if exc.code != 409 or json.load(exc).get("error") != "registration_conflict":
            raise
        if "active" not in payload:
            operator(credential, "change_service", **payload["service"])


if __name__ == "__main__":
    if sys.argv[1:] == ["--ready"]:
        wait_ready()
    else:
        configure(json.load(sys.stdin))
