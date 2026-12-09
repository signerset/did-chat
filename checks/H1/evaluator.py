"""Return deterministic signup decisions only inside the disposable H1 network."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import base64
import hashlib
import json
import os
import ssl
import tempfile
import time

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

def check_caller(headers, raw, target, did):
    params = headers["Signature-Input"].removeprefix("authzen=")
    digest = "sha-256=:" + base64.b64encode(hashlib.sha256(raw).digest()).decode() + ":"
    if f'keyid="{did}"' not in params or headers["Content-Digest"] != digest:
        return False
    jwk = json.loads(base64.urlsafe_b64decode(did.removeprefix("did:jwk:") + "==="))
    key = Ed25519PublicKey.from_public_bytes(base64.urlsafe_b64decode(jwk["x"] + "="))
    message = f'"@method": POST\n"@target-uri": {target}\n"content-digest": {digest}\n"@signature-params": {params}'
    try:
        key.verify(base64.b64decode(headers["Signature"].removeprefix("authzen=:").removesuffix(":"), validate=True),
                   message.encode())
        return True
    except (InvalidSignature, ValueError):
        return False

class Decision(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        raw = self.rfile.read(int(self.headers["Content-Length"]))
        body = json.loads(raw)
        caller = os.getenv("EXPECTED_CALLER")
        if caller and not check_caller(self.headers, raw, f'https://{self.headers["Host"]}{self.path}', caller):
            self.send_error(403)
            return
        assert self.path == "/evaluation" and body["action"] == {"name": "signup"}
        held = Path("/signals/hold").exists()
        if held:
            with tempfile.NamedTemporaryFile(dir="/signals", prefix="pending-"):
                deadline = time.monotonic() + 5
                while Path("/signals/hold").exists() and time.monotonic() < deadline:
                    time.sleep(.01)
        offline = Path("/signals/offline").exists()
        denied = held or Path("/signals/deny").exists()
        if offline:
            Path("/signals/unavailable").touch()
        elif denied and not held:
            Path("/signals/denied").touch()
        response = json.dumps({} if offline else {"decision": not denied}).encode()
        self.send_response(503 if offline else 200)
        self.send_header("Content-Length", str(len(response)))
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(response)


server = ThreadingHTTPServer(("0.0.0.0", 8443), Decision)
tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
tls.load_cert_chain("/cert/cert.pem", "/cert/key.pem")
server.socket = tls.wrap_socket(server.socket, server_side=True)
server.serve_forever()
