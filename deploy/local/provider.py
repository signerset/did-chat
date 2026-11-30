"""Disposable OIDC peer for I1. Synthetic identities isolated by probe run and one fixed MAS client."""
import base64
import hashlib
import hmac
import json
import re
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
import secrets
import time
from urllib.parse import parse_qs, urlencode, urlsplit
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec, padding
from cryptography.hazmat.primitives.asymmetric.utils import decode_dss_signature

cfg = json.loads(Path("/config/provider.json").read_text())
issuer = cfg["issuer"]
key = serialization.load_pem_private_key(Path("/config/rsa.pem").read_bytes(), None)
ec_key = ec.generate_private_key(ec.SECP256R1())
codes = {}

def b64(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()

def segment(obj):
    return b64(json.dumps(obj,separators=(",",":")).encode())

def jwt(claims, enrollment):
    case = {"i1wrongaudience":"wrong-audience", "i1expired":"expired", "i1unknownkid":"unknown-kid"}.get(enrollment)
    if case == "wrong-audience":
        claims["aud"] = "different-client"
    elif case == "expired":
        claims.update(iat=claims["iat"]-3600, exp=claims["iat"]-1800)
    alg = cfg.get("algorithm", "RS256")
    kid = "unpublished" if case == "unknown-kid" else ("fixture" if alg == "RS256" else "fixture-ec")
    data = segment({"alg":alg,"kid":kid,"typ":"JWT"}) + "." + segment(claims)
    if alg == "ES256":
        r, s = decode_dss_signature(ec_key.sign(data.encode(), ec.ECDSA(hashes.SHA256())))
        signature = r.to_bytes(32, "big") + s.to_bytes(32, "big")
    else:
        signature = key.sign(data.encode(), padding.PKCS1v15(), hashes.SHA256())
    return data + "." + b64(signature)

class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def reply(self, data, status=200):
        body = json.dumps(data).encode()
        self.send_response(status)
        self.send_header("Content-Type","application/json")
        self.send_header("Cache-Control","no-store")
        self.send_header("Content-Length",str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        path = urlsplit(self.path)
        if path.path == "/.well-known/openid-configuration":
            self.reply({"issuer":issuer,"authorization_endpoint":issuer+"/authorize","token_endpoint":issuer+"/token",
                "jwks_uri":issuer+"/jwks","response_types_supported":["code"],"subject_types_supported":["pairwise"],
                "id_token_signing_alg_values_supported":["RS256","ES256"],"token_endpoint_auth_methods_supported":["client_secret_basic"],
                "code_challenge_methods_supported":["S256"],"scopes_supported":["openid","profile"]})
        elif path.path == "/jwks":
            numbers=key.public_key().public_numbers()
            enc=lambda v:b64(v.to_bytes((v.bit_length()+7)//8,"big"))
            point=ec_key.public_key().public_numbers()
            self.reply({"keys":[{"alg":"ES256","kty":"EC","crv":"P-256","kid":"fixture-ec","use":"sig",
                      "x":b64(point.x.to_bytes(32,"big")),"y":b64(point.y.to_bytes(32,"big"))},{"alg":"RS256","kty":"RSA","use":"sig","kid":"fixture","e":enc(numbers.e),"n":enc(numbers.n)}]})
        elif path.path == "/authorize":
            q=parse_qs(path.query)
            if any(q.get(k)!=[v] for k,v in {"response_type":"code","client_id":cfg["client_id"],
                "redirect_uri":cfg["redirect"],"code_challenge_method":"S256"}.items()) or not all(len(q.get(k,[]))==1 for k in ("state","code_challenge")):
                return self.reply({"error":"invalid_request"},400)
            enrollment = self.headers.get("X-I1-Enrollment", "fixtureenrollment")
            account = self.headers.get("X-I1-Account", "fixtureaccount")
            if not re.fullmatch(r"[a-z0-9]{1,64}", account) or not re.fullmatch(r"[a-z0-9]{1,64}", enrollment):
                return self.reply({"error":"invalid_request"},400)
            if (Path("/enrollments") / enrollment).exists() or (Path("/enrollments") / (account + ".locked")).exists():
                return self.reply({"error":"access_denied"},403)
            code=secrets.token_urlsafe(32)
            codes[code]=(q,int(time.time())+60,enrollment,account)
            self.send_response(302)
            self.send_header("Location",cfg["redirect"]+"?"+urlencode({"code":code,"state":q["state"][0],"iss":issuer}))
            self.end_headers()
        else:
            self.reply({},404)

    def do_POST(self):
        auth=base64.b64encode((cfg["client_id"]+":"+cfg["secret"]).encode()).decode()
        if self.path!="/token" or not hmac.compare_digest(self.headers.get("Authorization",""),"Basic "+auth):
            return self.reply({"error":"invalid_client"},401)
        body=parse_qs(self.rfile.read(int(self.headers["Content-Length"])).decode())
        q,deadline,enrollment,account=codes.pop(body.get("code",[""])[0],({},0,"",""))
        now=int(time.time())
        if deadline < now or body.get("grant_type")!=["authorization_code"] or body.get("redirect_uri")!=[cfg["redirect"]] or q.get("code_challenge") != [b64(hashlib.sha256(body.get("code_verifier",[""])[0].encode()).digest())]:
            return self.reply({"error":"invalid_grant"},400)
        claims={"iss":issuer,"sub":hashlib.sha256(account.encode()).hexdigest(),"aud":cfg["client_id"],
                "iat":now,"exp":now+120,"auth_time":now,"sid":enrollment,"preferred_username":"Example"}
        if "nonce" in q:
            claims["nonce"]=q["nonce"][0]
        self.reply({"id_token":jwt(claims,enrollment),"access_token":secrets.token_urlsafe(32),"expires_in":120,"token_type":"Bearer"})

HTTPServer(("0.0.0.0",8090),Handler).serve_forever()
