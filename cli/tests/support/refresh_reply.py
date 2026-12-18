"""Hold a real rotating-grant reply at the disposable local MAS endpoint."""
from contextlib import closing
import http.client
import os
import socket
import ssl
import sys
import time
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from urllib.parse import parse_qs

controls = Path(sys.argv[1])
ca = Path(os.environ["CHAT_TEST_CA"])
issuer = "mas." + os.environ["CHAT_TEST_SITE"]
upstream = ("127.0.0.1", int(os.environ["CHAT_TEST_PORT"]))
client_tls = ssl.create_default_context(cafile=str(ca))
server_tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
tls = ca.parents[1] / "tls"
server_tls.load_cert_chain(tls / "cert.pem", tls / "key.pem")


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        if self.path != "/oauth2/token" or self.headers["Host"] != issuer:
            self.send_error(404)
            return
        body = self.rfile.read(int(self.headers["Content-Length"]))
        if parse_qs(body).get(b"grant_type") != [b"refresh_token"]:
            self.send_error(400)
            return
        # Fix both ends to this stack. Forward only the refresh grant. No
        # authorization-code fallback can pass this endpoint.
        with closing(http.client.HTTPSConnection(issuer, context=client_tls, timeout=10)) as conn:
            conn.sock = client_tls.wrap_socket(socket.create_connection(upstream, 10),
                                               server_hostname=issuer)
            conn.request("POST", self.path, body, {"Content-Type": self.headers["Content-Type"]})
            response = conn.getresponse()
            payload = response.read()
        if response.status == 200:
            (controls / "issued").touch()
            end = time.monotonic() + 20
            while not (controls / "release").exists() and time.monotonic() < end:
                time.sleep(0.01)
        self.send_response(response.status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


with HTTPServer(("127.0.0.1", 0), Handler) as server:
    server.socket = server_tls.wrap_socket(server.socket, server_side=True)
    print(server.server_port, flush=True)
    server.serve_forever()
