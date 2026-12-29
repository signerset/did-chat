"""Compile generated consumers and inspect native package contents on this host."""
from collections import deque
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import platform
import shutil
import ssl
import subprocess
import threading
import zipfile
import tempfile

statuses = [429, 500, 501, 502, 503, 504, 599, 404]


class Edge(BaseHTTPRequestHandler):
    def do_GET(self):
        base = f"https://localhost:{self.server.server_port}"
        if self.path == "/.well-known/matrix/client":
            if self.server.pending:
                self.send_response(self.server.pending.popleft())
                self.send_header("Content-Type", "text/html")
                self.send_header("Retry-After", "13")
                self.end_headers()
                self.wfile.write(b"<html>private fixture body</html>")
                return
            doc = {"m.homeserver": {"base_url": base}, "org.oma3.chat.did_login": {
                "mode": "oidc", "base_url": base, "client_id": "service"}}
        elif self.path == "/.well-known/openid-configuration":
            doc = {"issuer": base, "siwk_versions_supported": ["1"], "authorization_endpoint": base+"/authorize"}
            for route in ("register", "key_authorization", "key_enrollment", "key_removal", "authorize"):
                doc[f"siwk_{route}_endpoint"] = base + "/" + route
        elif self.path == "/_matrix/client/v1/auth_metadata":
            doc = {"issuer": base, "authorization_endpoint": base+"/authorize", "token_endpoint": base+"/token"}
        else:
            self.send_error(404)
            return
        body = json.dumps(doc).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        self.server.posts += 1
        self.send_error(500, "local signer failures must stop before a signed request is sent")

    def log_message(self, *_):
        pass


def swift_consumer(tmp):
    if platform.system() == "Darwin":
        return ["scripts/package-native", "apple"]
    # Exercise the same Swift source against the host library on Linux.
    generated = Path(".local/native/generated").resolve()
    library = Path("target/debug").resolve()
    flags = ["-I", tmp, "-Xcc", "-fmodule-map-file=" + str(generated/"DidChatFFI.modulemap"),
             "-L", str(library), "-ldid_chat_ffi", "-Xlinker", "-rpath", "-Xlinker", str(library)]
    subprocess.run(["swiftc", *flags, "-emit-library", "-emit-module", "-module-name", "DidChat",
                    "-emit-module-path", Path(tmp, "DidChat.swiftmodule"), generated/"DidChat.swift",
                    "-o", Path(tmp, "libDidChat.so")], check=True)
    swift = [Path(tmp, "consumer")]
    subprocess.run(["swiftc", *flags, "-parse-as-library", "-L", tmp, "-lDidChat", "-Xlinker", "-rpath",
                    "-Xlinker", tmp, "checks/P2/consumer/Sources/Consumer/Consumer.swift", "-o", *swift], check=True)
    return swift


def exercise_consumers(tmp, commands):
    vectors = str(Path(tmp, "codes.txt").resolve())
    subprocess.run(["cargo", "test", "--locked", "-p", "did-chat-core", "--lib",
                    "display_only_code_fixture_and_reference_bit_stream"],
                   env=dict(os.environ, DID_CHAT_CODE_VECTORS=vectors), check=True)
    ca = Path(tmp, "ca.pem")
    def openssl(*args):
        subprocess.run(["openssl", *args], cwd=tmp, check=True, capture_output=True)
    openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-subj", "/CN=Test CA",
            "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign,cRLSign",
            "-keyout", "ca.key", "-out", "ca.pem")
    openssl("req", "-new", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=localhost",
            "-keyout", "edge.key", "-out", "edge.csr")
    Path(tmp, "extensions").write_text("subjectAltName=DNS:localhost,IP:127.0.0.1\nbasicConstraints=critical,CA:FALSE\n"
                                       "extendedKeyUsage=serverAuth\nkeyUsage=critical,digitalSignature,keyEncipherment\n"
                                       "authorityKeyIdentifier=keyid,issuer\nsubjectKeyIdentifier=hash\n")
    openssl("x509", "-req", "-in", "edge.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial",
            "-days", "1", "-extfile", "extensions", "-out", "edge.pem")
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain(Path(tmp, "edge.pem"), Path(tmp, "edge.key"))
    with HTTPServer(("127.0.0.1", 0), Edge) as server:
        server.socket = tls.wrap_socket(server.socket, server_side=True)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            for command in commands:
                server.pending, server.posts = deque(statuses), 0
                with tempfile.TemporaryDirectory(dir=tmp) as store:
                    env = dict(os.environ, DID_CHAT_ERROR_FIXTURE=f"https://localhost:{server.server_port}",
                               DID_CHAT_ERROR_CA=str(ca), DID_CHAT_ERROR_STORE=store, DID_CHAT_CODE_VECTORS=vectors)
                    subprocess.run(command, env=env, check=True)
                if server.pending or server.posts:
                    raise RuntimeError(f"{command[0]} did not finish the error cases or sent an unexpected signed request")
        finally:
            server.shutdown()


def main():
    # H1-06 needs actual callbacks from both languages.
    java = Path(os.environ["JAVA_HOME"], "bin", "java") if os.environ.get("JAVA_HOME") else shutil.which("java")
    if not java or not Path(java).is_file() or not os.access(java, os.X_OK) or subprocess.run(
            [java, "-version"], capture_output=True).returncode:
        raise SystemExit("H1-06 incomplete: the Kotlin consumer requires a working host Java 21 runtime (JAVA_HOME or PATH).")
    subprocess.run(["scripts/package-native", "kotlin"], check=True)
    with tempfile.TemporaryDirectory() as tmp:
        exercise_consumers(tmp, [swift_consumer(tmp), ["kotlin/consumer/build/install/consumer/bin/consumer"]])
    native=Path(".local/native")
    lib=next(Path("kotlin/build/libs").glob("*.jar"))
    with zipfile.ZipFile(lib) as jar:
        paths=jar.namelist()
        assert any(p.endswith("Messenger.class") for p in paths)
        assert any(p.endswith((".dylib",".so")) for p in paths)
        assert not any(p.endswith((".pem",".p8",".sqlite",".key")) for p in paths)
        # The generated wrapper's dependency metadata and native library contain no app secrets.
        with tempfile.TemporaryDirectory(dir=native) as directory:
            for name in paths:
                if name.endswith((".properties",".xml",".json",".MF")):
                    Path(directory,Path(name).name).write_bytes(jar.read(name))
            subprocess.run(["gitleaks","dir","--no-banner","--redact=100",directory],check=True)
    assert "matrix-sdk-ffi" not in Path("ffi/Cargo.toml").read_text()
    manifest=Path("Package.swift").read_text()
    assert ".binaryTarget" in manifest and "url:" not in manifest and "checksum:" not in manifest
    for filename in ["kotlin-sha256.json"]+(["apple-sha256.json"] if platform.system()=="Darwin" else []):
        assert all(Path(p).is_file() for p in json.loads((native/filename).read_text()))
    print("P2 generated bindings, package inventory and local consumer checks passed")


if __name__ == "__main__":
    main()
