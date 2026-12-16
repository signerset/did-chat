"""I1 probes exercise the pinned peers through their HTTP interfaces."""
import base64
import json
import os
from pathlib import Path
import secrets
import sys
import time
from urllib.parse import urlsplit
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey

import requests

site = os.environ["SITE"]
mas = "https://mas." + site
matrix = "https://matrix." + site
op = "https://op." + site
session = requests.Session()

def call(method, url, *, expected=(200,), **kwargs):
    resp = session.request(method,url,timeout=12,allow_redirects=False,**kwargs)
    if resp.status_code not in expected:
        raise RuntimeError(f"{method} {urlsplit(url).path} returned {resp.status_code}")
    return resp

def ready():
    for origin in (mas,op):
        assert call("GET",origin+"/.well-known/openid-configuration").json()["issuer"].rstrip("/") == origin
    assert call("GET",matrix+"/_matrix/client/versions").json()["versions"]

def oidc_ready():
    ready()
    doc = call("GET", matrix + "/.well-known/matrix/client").json()
    assert doc["m.homeserver"]["base_url"] == matrix
    assert doc["org.oma3.chat.did_login"] == {"base_url": op, "mode": "oidc", "client_id": "mas"}

def unpadded(raw):
    return base64.b64encode(raw).decode().rstrip("=")

def device_keys(user, device):
    signing = Ed25519PrivateKey.generate()
    keys = {"user_id":user, "device_id":device,
        "algorithms":["m.olm.v1.curve25519-aes-sha2","m.megolm.v1.aes-sha2"],
        "keys":{"ed25519:"+device:unpadded(signing.public_key().public_bytes_raw()),
                "curve25519:"+device:unpadded(X25519PrivateKey.generate().public_key().public_bytes_raw())}}
    raw = json.dumps(keys,sort_keys=True,separators=(",",":")).encode()
    keys["signatures"]={user:{"ed25519:"+device:unpadded(signing.sign(raw))}}
    return keys

def oidc(expiry_only=False, compatibility=None):
    from oidc_probe import exercise
    client = json.loads(Path("/config/client.json").read_text())
    exercise(site, client["native"], device_keys, expiry_only=expiry_only, compatibility=compatibility)

{"ready":ready,"oidc-ready":oidc_ready,"compatibility":lambda: oidc(compatibility=json.load(sys.stdin)), "oidc":oidc,"reset-window":lambda: oidc(True)}[sys.argv[1]]()
