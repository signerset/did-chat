"""Validate the operator's saved did-login evaluation profile."""
import base64
import json
import subprocess
from urllib.parse import urlsplit


def read_evaluation(directory):
    settings = json.loads((directory / "settings.json").read_text())
    if (not isinstance(settings, dict) or set(settings) != {"url", "private_ca"}
            or not isinstance(settings["url"], str) or not isinstance(settings["private_ca"], bool)):
        raise ValueError("expected url and private_ca in evaluation/settings.json")
    url = settings["url"]
    target = urlsplit(url)
    if (not url.startswith("https://") or not target.hostname or target.username is not None
            or not target.path or target.port == 443 or target.netloc != target.netloc.lower()
            or any(part.lower().replace("%2e", ".") in (".", "..") for part in target.path.split("/"))
            or "#" in url or "\\" in url or not url.isascii() or any(ord(c) <= 32 or ord(c) == 127 for c in url)
            or "'" in url or "$" in url):
        raise ValueError("expected an exact HTTPS evaluation URL without user information or fragment")
    did = caller_did(directory / "caller.pem")
    if settings["private_ca"]:
        subprocess.run(["openssl", "x509", "-in", directory / "ca.pem", "-noout"], check=True)
    return settings, did


def caller_did(key):
    """Return the public caller DID without configuring an evaluation profile."""
    if not key.read_bytes().startswith(b"-----BEGIN PRIVATE KEY-----"):
        raise ValueError("evaluation caller key must be an unencrypted PKCS#8 PEM")
    public = subprocess.check_output(["openssl", "pkey", "-in", key, "-passin", "pass:", "-pubout",
                                      "-outform", "DER"])
    # SubjectPublicKeyInfo prefixes for Ed25519 and uncompressed prime256v1.
    ed = bytes.fromhex("302a300506032b6570032100")
    ec = bytes.fromhex("3059301306072a8648ce3d020106082a8648ce3d03010703420004")
    def encode(raw):
        return base64.urlsafe_b64encode(raw).rstrip(b"=").decode()
    if public.startswith(ed) and len(public) == len(ed) + 32:
        jwk = dict(crv="Ed25519", kty="OKP", x=encode(public[-32:]))
    elif public.startswith(ec) and len(public) == len(ec) + 64:
        jwk = dict(crv="P-256", kty="EC", x=encode(public[-64:-32]), y=encode(public[-32:]))
    else:
        raise ValueError("evaluation requires an Ed25519 or P-256 caller key")
    return "did:jwk:" + encode(json.dumps(jwk, separators=(",", ":")).encode())
