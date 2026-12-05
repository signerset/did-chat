"""Return deterministic signup decisions only inside the disposable H1 network."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import json
import ssl
import tempfile
import time


class Decision(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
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
