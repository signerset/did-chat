"""Inject setup interruptions on the loopback-only disposable Matrix stack."""
from contextlib import closing
import http.client
import base64
import json
import os
import socket
import sqlite3
import ssl
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import unquote, urlsplit, parse_qs

controls = Path(sys.argv[1])
ca = Path(os.environ["CHAT_TEST_CA"])
site = os.environ["CHAT_TEST_SITE"]
upstream = ("127.0.0.1", int(os.environ["CHAT_TEST_PORT"]))
client = ssl.create_default_context(cafile=str(ca))
server_tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
tls = ca.parents[1] / "tls"
server_tls.load_cert_chain(tls / "cert.pem", tls / "key.pem")


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, status, data, headers=()):
        self.send_response(status)
        for key, value in headers:
            if key.lower() in ("content-type", "content-encoding", "location", "set-cookie", "retry-after"):
                self.send_header(key, value)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        try:
            self.wfile.write(data)
        except (BrokenPipeError, ConnectionResetError, ssl.SSLEOFError):
            pass  # Interrupted requests are part of the handoff test.

    def do_GET(self):
        host = self.headers["Host"]
        if host not in ("op." + site, "matrix." + site, "mas." + site):
            return self.send_error(404)
        body = self.rfile.read(int(self.headers.get("Content-Length", "0")))
        mode = (controls / "mode").read_text()
        # Hold only an incremental long poll, before it reaches Synapse.
        # Release after the test queues an event and ends the old session.
        if mode == "gate-sync" and urlsplit(self.path).path.endswith("/sync"):
            query = parse_qs(urlsplit(self.path).query)
            if int(query.get("timeout", ["0"])[0]) > 0:
                (controls / "waiting").touch()
                for _ in range(500):
                    if (controls / "mode").read_text() != mode:
                        break
                    time.sleep(0.02)
        if (mode == "publish-stall" and self.command == "PUT"
                and self.path.endswith("/org.oma3.chat.account_key")):
            (controls / mode).touch()
            time.sleep(32)
            return
        if (mode == "no-matrix" and host == "matrix." + site
                or mode == "no-login" and host == "op." + site):
            (controls / mode).touch()
            return self.reply(503, b'{"error":"temporarily_unavailable"}', [("Content-Type", "application/json")])
        if mode == "cursor" and "/messages" in self.path:
            headers = [("Content-Type", "application/json")]
            if "from=rejected" in self.path:
                (controls / "rejected").touch()
                return self.reply(400, b'{"errcode":"M_INVALID_PARAM","error":"bad cursor"}', headers)
            if "from=stuck" in self.path:
                (controls / "stuck").touch()
                return self.reply(200, b'{"start":"stuck","end":"stuck","chunk":[]}', headers)
        if mode == "slow-6" and host == "mas." + site and self.path.endswith("/oauth2/token"):
            (controls / "renewing").touch()
            time.sleep(6)
        if mode.startswith("slow-") and host == "matrix." + site:
            if "/messages" in self.path:
                (controls / "slow-history").touch()
            time.sleep(int(mode.split("-")[1]))
        if mode.startswith("fault-"):
            _, op, status = mode.split("-")
            url = unquote(self.path)
            target = (controls / "deny-room").read_text()
            if any(room in url for room in target.splitlines()) and ((op == "join" and ("/join/" in url or url.endswith("/join")))
                    or (op == "leave" and url.endswith("/leave"))
                    or (op == "read" and "/messages" in url)):
                hit = controls / "fault"
                if not hit.exists():
                    hit.touch()
                if status == "broken":
                    return self.reply(200, b'{')
                if status == "incomplete":
                    return self.reply(200, b'{"wrong":true}')
                if status == "redirect":
                    return self.reply(308, b"", [("Location", "/not-a-room")])
                if status == "html":
                    return self.reply(401, b"<html>not Matrix</html>", [("Content-Type", "text/html")])
                if status == "delay":
                    time.sleep(1)
                elif status == "stall":
                    time.sleep(32)
                    return
                else:
                    code = int(status)
                    error = {429: "M_LIMIT_EXCEEDED", 403: "M_FORBIDDEN"}.get(code, "M_UNAVAILABLE")
                    headers = [("Content-Type", "application/json")]
                    if code == 429:
                        headers.append(("Retry-After", "2"))
                    return self.reply(code, json.dumps({"errcode": error, "error": "fixture"}).encode(), headers)
        if (mode == "history-denied" and "/rooms/" + (controls / "deny-room").read_text()
                + "/messages" in unquote(self.path)
                or mode == "join-denied" and ("/join/" in self.path or self.path.endswith("/join"))
                or mode == "leave-denied" and self.path.endswith("/leave")
                or mode == "publish-denied" and self.command == "PUT" and self.path.endswith("/org.oma3.chat.account_key")):
            (controls / mode).touch()
            return self.reply(403, b'{"errcode":"M_FORBIDDEN","error":"fixture"}',
                              [("Content-Type", "application/json")])
        if mode.startswith("block-"):
            _, status, endpoint = mode.split("-", 2)
            if self.path.endswith(endpoint):
                (controls / "blocked").touch()
                if status == "stall":
                    for _ in range(200):
                        if (controls / "mode").read_text() != mode:
                            break
                        time.sleep(0.05)
                else:
                    return self.reply(int(status), b'{"errcode":"M_UNAVAILABLE","error":"fixture"}',
                                      [("Content-Type", "application/json")])
        if mode.startswith("create-") and self.path.endswith("/createRoom"):
            code = int(mode.split("-")[1])
            if not code:
                self.close_connection = True
                return
            return self.reply(code, b'{"errcode":"M_LIMIT_EXCEEDED","error":"fixture","retry_after_ms":2000}',
                              [("Content-Type", "application/json"), ("Retry-After", "2")])
        if mode.startswith("brief-") and mode[6:] in self.path:
            start = controls / "interruption"
            start.touch(exist_ok=True) if not start.exists() else None
            if time.time() - start.stat().st_mtime < 1.5:
                return self.reply(503, b'{"errcode":"M_UNAVAILABLE","error":"fixture"}',
                                  [("Content-Type", "application/json")])
        if mode == "issuer" and host == "op." + site and self.path.endswith("/openid-configuration"):
            return self.reply(200, b'{"issuer":"https://wrong.example.invalid"}',
                              [("Content-Type", "application/json")])
        sending = "/send/m.room.encrypted/" in self.path
        if mode == "before-send" and sending:
            return self.reply(403, b'{"errcode":"M_FORBIDDEN","error":"test"}',
                              [("Content-Type", "application/json")])
        if self.path == "/fixture/register":
            registration = json.loads(body)
            if set(registration) != {"token", "subject"} or registration["subject"]["type"] != "did":
                return self.reply(400, b"{}")
            errors = {"expired": (410, "setup_token_expired"), "used": (409, "setup_token_used"),
                      "busy": (429, "rate_limited"), "outage": (503, "unavailable")}
            if mode in errors:
                status, code = errors[mode]
                return self.reply(status, json.dumps({"error": {"code": code}}).encode(),
                                  [("Content-Type", "application/json"), ("Retry-After", "7")])
        if mode == "denied" and self.path.endswith("/did-root-auth/v1/register"):
            return self.reply(403, b'{"error":"registration_denied"}',
                              [("Content-Type", "application/json")])
        if mode == "last-pin" and self.path.endswith("/keys/query"):
            # Fail only after the CLI has durably reserved this idempotency key.
            path = controls / "agent" / "client.sqlite"
            with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
                if db.execute("SELECT 1 FROM outbox WHERE key='last-pin'").fetchone():
                    (controls / "checked-pin").touch()
                    return self.reply(503, b'{"errcode":"M_UNKNOWN","error":"unavailable"}',
                                      [("Content-Type", "application/json")])
        if mode == "changed" and self.path.endswith("/keys/query"):
            key = base64.b64encode(bytes([9]) * 32).decode().rstrip("=")
            masters = {user: {"user_id": user, "usage": ["master"], "keys": {"ed25519:" + key: key}}
                       for user in json.loads(body)["device_keys"]}
            return self.reply(200, json.dumps({"master_keys": masters}).encode(),
                              [("Content-Type", "application/json")])
        if mode == "refuse" and self.path.endswith("/keys/signatures/upload"):
            failed = {u: {k: {"errcode": "M_INVALID_SIGNATURE"} for k in keys}
                      for u, keys in json.loads(body).items()}
            (controls / "refused").touch()
            return self.reply(200, json.dumps({"failures": failed}).encode(),
                              [("Content-Type", "application/json")])
        with closing(http.client.HTTPSConnection(host, context=client, timeout=20)) as conn:
            # This replaces HTTPSConnection's socket, so it also replaces its
            # read timeout. A full ten-second /sync must get its real response.
            conn.sock = client.wrap_socket(socket.create_connection(upstream, 30), server_hostname=host)
            conn.request(self.command, self.path, body, dict(self.headers))
            response = conn.getresponse()
            data = response.read()
            if mode == "other-device" and self.path.endswith("/keys/query") and response.status == 200:
                value = json.loads(data)
                agent = (controls / "agent-id").read_text()
                for device, keys in value.get("device_keys", {}).get(agent, {}).items():
                    (controls / "substituted").touch()
                    keys["keys"]["ed25519:" + device] = base64.b64encode(bytes([7]) * 32).decode().rstrip("=")
                data = json.dumps(value).encode()
            if response.status == 200 and (
                    mode == "kill-refresh" and self.path == "/oauth2/token"
                    or mode == "kill-join" and ("/join/" in self.path or self.path.endswith("/join"))
                    or mode == "kill-leave" and self.path.endswith("/leave")
                    or mode == "kill-poll" and "/messages" in self.path
                    or mode == "kill-send" and sending):
                (controls / mode).touch()
                time.sleep(25)
                return
            if mode == "after-send" and sending and response.status == 200:
                # The server accepted the event, but the client never gets its event ID.
                return self.reply(200, b'{}', [("Content-Type", "application/json")])
            for name, suffix in (("signup", "/did-root-auth/v1/register"), ("room", "/createRoom")):
                if self.path.endswith(suffix) and response.status == 200:
                    with (controls / name).open("a") as f:
                        f.write("1")
                    if mode == name:
                        return self.reply(502, b"{}")
            self.reply(response.status, data, response.getheaders())

    do_PUT = do_GET
    do_POST = do_GET


with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
    server.socket = server_tls.wrap_socket(server.socket, server_side=True)
    print(server.server_port, flush=True)
    server.serve_forever()
