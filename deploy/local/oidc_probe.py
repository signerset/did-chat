"""I1 only. Exercise our own identities against one disposable compose project."""
import base64
import hashlib
import json
from pathlib import Path
import re
import secrets
import time
from urllib.parse import parse_qs, urlencode, urljoin, urlsplit

import requests
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import padding
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from consent import CALLBACK, approval, login_grant


class InteractivePage(Exception):
    """Pinned MAS requested user interaction outside our consent form."""


def encoded(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def ok(response):
    require(response.status_code == 200, f"{urlsplit(response.url).path.split('/')[1]} HTTP {response.status_code}")
    return response.json()


def exercise(site, native, device_keys, *, expiry_only=False, compatibility=None):
    require(re.fullmatch(r"[a-z0-9-]+\.siwk\.test", site), "requires disposable local stack")
    mas = "https://mas." + site
    op = "https://op." + site
    api = "https://matrix." + site + "/_matrix/client/v3"
    provider = "01J00000000000000000000001"
    token_url = mas + "/oauth2/token"
    account = secrets.token_hex(16)
    failures = []
    callback = compatibility.get("callback", CALLBACK) if compatibility else CALLBACK
    if compatibility:
        account = compatibility["account"]

    def verdict(label, passed, detail):
        print(f"{label} {'PASS' if passed else 'FAIL'} {detail}", flush=True)
        if not passed:
            failures.append(label)

    def login(jar, sid, device, reset=False, retained_cookie=False):
        scope = "urn:mas:graphql:*" if reset else "urn:matrix:client:api:* urn:matrix:client:device:" + device
        verifier = secrets.token_urlsafe(48)
        state = secrets.token_urlsafe(32)
        params = dict(client_id=native, redirect_uri=callback, scope="openid " + scope, state=state,
                      response_type="code", code_challenge_method="S256",
                      code_challenge=encoded(hashlib.sha256(verifier.encode()).digest()))
        if reset and not retained_cookie:
            params["prompt"] = "login"
        url = mas + "/authorize?" + urlencode(params)
        proof = False
        submitted = False
        grant = None
        for _ in range(18):
            target = urlsplit(url)
            if target._replace(query="", fragment="").geturl() == callback:
                q = parse_qs(target.query, keep_blank_values=True)
                require(submitted and not target.fragment and q.get("state") == [state]
                        and len(q.get("code", [])) == 1 and q["code"][0]
                        and set(q) <= {"code", "state", "iss"}
                        and q.get("iss", [mas + "/"]) == [mas + "/"], "unexpected callback")
                tokens = ok(requests.post(token_url, timeout=10, allow_redirects=False, data={
                    "grant_type":"authorization_code","code":q["code"][0],"client_id":native,
                    "redirect_uri":callback,"code_verifier":verifier}))
                require(set(tokens.get("scope", params["scope"]).split()) == set(params["scope"].split()),
                        "unexpected granted permissions")
                return tokens
            origin = target.scheme + "://" + target.netloc
            require(origin in (mas, op) and not target.fragment, "untrusted redirect")
            if origin == op:
                require(target.path == "/authorize" and not proof, "unexpected provider step")
                proof = True
            expected = mas + "/consent/" + (grant or "")
            if compatibility and compatibility.get("no_cookies"):
                jar.cookies.clear()
            response = jar.get(url, timeout=10, allow_redirects=False,
                               headers={"X-I1-Enrollment":sid,"X-I1-Account":account} if origin == op else {})
            if compatibility and compatibility["reject"] and origin == mas and proof and not submitted:
                if response.status_code >= 400 or (response.status_code == 200 and url != expected):
                    raise InteractivePage(f"MAS refused at {target.path.split('/')[1]} HTTP {response.status_code}")
            if response.status_code == 403 and origin == op:
                raise PermissionError("upstream identity removed")
            if response.status_code == 200:
                if origin == mas and target.path == "/login":
                    raise InteractivePage("MAS returned its login page")
                require(url == expected and not submitted and (proof or retained_cookie), f"unexpected page under /{target.path.split('/')[1]}")
                fields = approval(response.text, url, mas, grant, state, callback)
                response = jar.post(expected, timeout=10, allow_redirects=False, data=fields)
                submitted = True
            require(response.status_code in (302,303,307), f"unexpected {target.path.split('/')[1]} HTTP {response.status_code}")
            url = urljoin(url, response.headers["Location"])
            if grant is None:
                grant = login_grant(url, mas, retained_cookie)
        raise RuntimeError("authorization redirect limit")

    def refresh(tokens):
        return requests.post(token_url, data={"client_id":native, "grant_type":"refresh_token",
                             "refresh_token":tokens["refresh_token"]}, timeout=10, allow_redirects=False)

    def matrix(method, path, tokens, **kwargs):
        return requests.request(method, api + path, timeout=12, allow_redirects=False,
            headers={"Authorization":"Bearer " + tokens["access_token"]}, **kwargs)

    def graphql(tokens, query, variables=None):
        return requests.post(mas + "/graphql", json={"query":query, "variables":variables or {}},
            headers={"Authorization":"Bearer " + tokens["access_token"]}, timeout=12, allow_redirects=False)

    def mark_removed(sid):
        (Path("/enrollments") / sid).touch(exist_ok=False)

    def deliver(sid=None, withheld=False):
        key = serialization.load_pem_private_key(Path("/fixture-only/op-signing.pem").read_bytes(), None)
        now = int(time.time())
        claims = dict(iss=op, aud="mas", iat=now, exp=now+60, jti=secrets.token_hex(16),
                      events={"http://schemas.openid.net/event/backchannel-logout":{}})
        if sid is None:
            claims["sub"] = hashlib.sha256(account.encode()).hexdigest()
        else:
            claims["sid"] = sid
        segments = ".".join(encoded(json.dumps(x).encode()) for x in ({"alg":"RS256","kid":"fixture"}, claims))
        signature = key.sign(segments.encode(), padding.PKCS1v15(), hashes.SHA256())
        response = requests.post(mas + "/upstream/backchannel-logout/" + provider,
                                 data={"logout_token":segments + "." + encoded(signature)}, timeout=10, allow_redirects=False,
                                 headers={"X-I1-Delivery":"withhold"} if withheld else {})
        require(response.status_code == (503 if withheld else 200), f"logout HTTP {response.status_code}")

    if compatibility:
        device = "I1" + secrets.token_hex(8).upper()
        try:
            enrollment = {"wrong-audience":"i1wrongaudience", "expired":"i1expired",
                          "unknown-kid":"i1unknownkid"}.get(compatibility["vector"], secrets.token_hex(12))
            tokens = login(requests.Session(), enrollment, device)
        except InteractivePage as exc:
            require(compatibility["reject"], str(exc))
            print("Stock OIDC compatibility:", compatibility["case"], str(exc), flush=True)
            return
        require(not compatibility["reject"], "MAS issued a token for a negative case")
        ident = ok(matrix("GET", "/account/whoami", tokens))
        expected = "@" + hashlib.sha256(account.encode()).hexdigest() + ":" + site
        require(ident["user_id"] == expected and ident["device_id"] == device, "unstable user/device")
        profile = ok(matrix("GET", "/profile/"+expected+"/displayname", tokens))
        require(profile["displayname"] == "Example", "unexpected imported display name")
        rotated = ok(refresh(tokens))
        require(rotated["access_token"] != tokens["access_token"]
                and rotated["refresh_token"] != tokens["refresh_token"], "expected MAS token rotation")
        require(ok(matrix("GET", "/account/whoami", rotated)) == ident, "refresh changed identity")
        tokens = rotated
        if compatibility.get("reauth"):
            keys = device_keys(expected, device)
            ok(matrix("POST","/keys/upload",tokens,json={"device_keys":keys}))
            another = login(requests.Session(), secrets.token_hex(12), device)
            require(ok(matrix("GET", "/account/whoami", another)) == ident, "device changed on sign-in")
            found = ok(matrix("POST","/keys/query",another,json={"device_keys":{expected:[device]}}))
            require(found["device_keys"][expected][device]["keys"] == keys["keys"], "fresh sign-in lost keys")
            devices = ok(matrix("GET", "/devices", another))["devices"]
            require([item["device_id"] for item in devices] == [device], "fresh sign-in added another device")
        print("Stock OIDC compatibility:", compatibility["case"], "signed in with the expected user and device", flush=True)
        return

    jars = [requests.Session() for _ in range(2)]
    a, b = [secrets.token_hex(16) for _ in jars]
    da, db = ["I1" + secrets.token_hex(8).upper() for _ in jars]
    ta = login(jars[0], a, da)
    tb = login(jars[1], b, db)
    who = "/account/whoami"
    me = ok(matrix("GET", who, ta))
    other = ok(matrix("GET", who, tb))
    user = me["user_id"]
    require(other["user_id"] == user and me["device_id"] == da and other["device_id"] == db, "identity mismatch")
    for tokens, device in ((ta,da),(tb,db)):
        ok(matrix("POST","/keys/upload",tokens,json={"device_keys":device_keys(user,device)}))
    ok(matrix("GET","/sync",ta,params={"timeout":0}))
    room = ok(matrix("POST","/createRoom",ta,json={}))["room_id"]
    ok(matrix("PUT","/rooms/"+room+"/send/m.room.message/i1",ta,json={"msgtype":"m.text","body":"I1"}))
    print("I1-12/13 PASS bound consent, two devices, one account, standard Matrix APIs",flush=True)

    # All key replacements target this fixture's own isolated Matrix account.
    def replace(tokens):
        public = base64.b64encode(Ed25519PrivateKey.generate().public_key().public_bytes_raw()).decode().rstrip("=")
        master = {"user_id":user,"usage":["master"],"keys":{"ed25519:"+public:public}}
        return matrix("POST","/keys/device_signing/upload",tokens,json={"master_key":master}).status_code

    reset_jar = requests.Session()
    reset = login(reset_jar, a, da, reset=True)
    owner = ok(graphql(reset, "{ currentUser { id } }"))["data"]["currentUser"]["id"]
    mutation = "mutation($id:ID!){allowUserCrossSigningReset(input:{userId:$id}){user{id}}}"
    def allowed(tokens):
        resp = graphql(tokens,mutation,{"id":owner})
        if resp.status_code in (401,403):
            return False
        result = ok(resp)
        return (result.get("data") or {}).get("allowUserCrossSigningReset") == {"user":{"id":owner}}
    if expiry_only:
        require(replace(ta) == 200 and replace(ta) == 401, "initial key and replacement precondition")
        require(allowed(reset), "owner approval failed")
        # Leave the allowance unused. Refresh the ordinary Matrix session so
        # the eventual UIA requirement cannot be explained by token expiry.
        started = time.monotonic()
        print("I1-19 measuring unused 10-minute Synapse allowance", flush=True)
        while time.monotonic() - started < 601:
            time.sleep(min(30, max(0, 601 - (time.monotonic() - started))))
            ta = ok(refresh(ta))
        ok(matrix("GET",who,ta))
        require(replace(ta) == 401, "replacement still allowed after ten minutes")
        print(f"I1-19 PASS unused allowance requires new approval at {time.monotonic()-started:.1f}s",flush=True)
        return
    verdict("I1-19 daily scope", not allowed(ta), "ordinary Matrix credential")
    initial = replace(ta)
    require(initial in (200,401) and replace(ta) == 401, "existing master key must require approval")
    require(allowed(reset) and replace(ta) == 200, "owner approval did not reach Synapse")
    require(replace(ta) == 401, "Synapse allowance not consumed")
    repeated = allowed(reset)
    verdict("I1-19 retained reset token", not repeated, f"second owner approval without new proof={repeated}")

    # No delivery for B. The upstream fixture denies new authorization immediately.
    ts = time.monotonic()
    mark_removed(b)
    deliver(b, withheld=True)
    print("I1-23 signed B logout received HTTP 503 at fixture ingress", flush=True)
    try:
        login(requests.Session(), b, db)
    except PermissionError:
        pass
    else:
        raise RuntimeError("removed B unexpectedly authenticated at the provider")
    mark_removed(a)
    deliver(a, withheld=True)
    retained_reset = refresh(reset)
    require(retained_reset.status_code in (200,400,401), "unexpected reset refresh response")
    if retained_reset.status_code == 200:
        reset = ok(retained_reset)
        reopened = allowed(reset)
        verdict("I1-19 removed enrollment", not reopened,
                f"refreshed reset credential opened allowance with logout withheld={reopened}")
    try:
        cookie_reset = login(reset_jar, a, da, reset=True, retained_cookie=True)
    except (PermissionError, InteractivePage):
        print("I1-19 reset cookie issued no grant after removal",flush=True)
    else:
        reopened = allowed(cookie_reset)
        verdict("I1-19 reset cookie",not reopened,f"cookie alone opened a reset after removal={reopened}")
    deliver(a)
    delivered = time.monotonic()
    access_denied = None
    rejected = refresh(ta)
    require(rejected.status_code in (200,400,401), "unexpected refresh response")
    verdict("I1-15 A refresh", rejected.status_code != 200, f"HTTP {rejected.status_code}")
    try:
        login(jars[0], a, da, retained_cookie=True)
    except (PermissionError, InteractivePage) as exc:
        print(f"I1-15 A cookie issued no grant: {exc}",flush=True)
    else:
        verdict("I1-15 A cookie", False, "received a new grant")
    if repeated:
        after = allowed(reset)
        verdict("I1-19 delivered logout", not after, f"retained reset token approval after logout={after}")
    original_ttl = tb["expires_in"]
    require(0 < original_ttl <= 60, "use a fresh feasibility fixture with a 60s access TTL")
    # Qualify what the pin actually enforces; a sampling deadline is never a bound.
    still_active = True
    elapsed = 0
    while elapsed <= original_ttl:
        refreshed = refresh(tb)
        if refreshed.status_code in (400,401):
            still_active = False
            break
        tb = ok(refreshed)
        ok(matrix("GET",who,tb))
        if access_denied is None:
            status = matrix("GET",who,ta).status_code
            require(status in (200,401,403), "unexpected Synapse result")
            if status != 200:
                access_denied = time.monotonic() - delivered
        elapsed = time.monotonic() - ts
        if elapsed <= original_ttl:
            time.sleep(min(10, original_ttl + 1 - elapsed))
    verdict("I1-15 A access", access_denied is not None, f"first observed denial after {access_denied}s")
    if still_active:
        ok(matrix("GET","/sync",tb,params={"timeout":0}))
        keys = ok(matrix("POST","/keys/query",tb,json={"device_keys":{user:[db]}}))
        require(db in keys["device_keys"][user], "unrelated device lost its keys")
        print("I1-15 PASS B still syncs with its own device keys",flush=True)
        devices = ok(matrix("GET","/devices",tb))["devices"]
        verdict("I1-15 A device", all(d["device_id"] != da for d in devices), "device listing from B")
    try:
        cookie_tokens = login(jars[1], b, "I1" + secrets.token_hex(8).upper(), retained_cookie=True)
    except (PermissionError, InteractivePage):
        cookie_session = False
    else:
        cookie_session = matrix("GET",who,cookie_tokens).status_code == 200
    print(f"I1-23 at {elapsed:.1f}s, access TTL={original_ttl}s, retained refresh={still_active}, "
          f"cookie obtained a fresh Matrix session={cookie_session}", flush=True)
    if still_active or cookie_session:
        verdict("I1-23", False, "observed continued access; no absolute session limit on this pin")
    else:
        failures.append("I1-23 absolute maximum unproven")

    # Account lock on fresh, individually authorized devices. Only this run's
    # synthetic subject is affected. Real did-login sends a sub-only logout at lock.
    lock_sessions = []
    for _ in range(2):
        jar = requests.Session()
        sid = secrets.token_hex(16)
        device = "I1" + secrets.token_hex(8).upper()
        tokens = login(jar,sid,device)
        require(ok(matrix("GET",who,tokens))["user_id"] == user, "wrong account before lock")
        lock_sessions.append((jar,sid,device,tokens))
    (Path("/enrollments") / (account + ".locked")).touch(exist_ok=False)
    try:
        login(requests.Session(), secrets.token_hex(16), "I1" + secrets.token_hex(8).upper())
    except PermissionError:
        pass
    else:
        raise RuntimeError("locked test account could start a new upstream sign-in")
    deliver()
    locked_at = time.monotonic()
    for jar,sid,device,tokens in lock_sessions:
        rejected = refresh(tokens)
        require(rejected.status_code in (200,400,401), "unexpected refresh response at lock")
        verdict("I1-15 account lock refresh", rejected.status_code != 200, f"HTTP {rejected.status_code}")
        try:
            login(jar,sid,device,retained_cookie=True)
        except (PermissionError, InteractivePage):
            pass
        else:
            verdict("I1-15 account lock cookie",False,"new grant issued")
        while time.monotonic() - locked_at <= original_ttl + 120:
            status = matrix("GET",who,tokens).status_code
            if status in (401,403):
                break
            require(status == 200, "unexpected account lock access result")
            time.sleep(1)
        verdict("I1-15 account lock access",status in (401,403),
                f"HTTP {status} at {time.monotonic()-locked_at:.1f}s")
    if failures:
        raise SystemExit("Stock MAS cutover blocked: " + ", ".join(failures))
