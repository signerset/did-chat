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
client = json.loads(Path("/config/client.json").read_text())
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

def wait_rejection(url, headers, limit):
    start=time.monotonic()
    while time.monotonic()-start <= limit:
        response=call("GET",url,headers=headers,expected=(200,401,403))
        if response.status_code != 200:
            return time.monotonic()-start
        time.sleep(0.5)
    raise RuntimeError("credential still usable after the asserted bound")

def personal():
    cfg=call("GET",mas+"/.well-known/openid-configuration").json()
    def admin_auth():
        # Token/cache measurements can outlive the fixture management token.
        token=call("POST",cfg["token_endpoint"],auth=(client["client_id"],client["client_secret"]),
                   data={"grant_type":"client_credentials","scope":"urn:mas:admin"}).json()["access_token"]
        return {"Authorization":"Bearer "+token}
    admin="http://mas:8081/api/admin/v1"
    def add(path, data):
        return call("POST",admin+path,json=data,headers=admin_auth(),expected=(200,201)).json()["data"]
    username="probe"+secrets.token_hex(5)
    user=add("/users",{"username":username})
    device="I1"+secrets.token_hex(6).upper()
    scope="urn:matrix:client:api:* urn:matrix:client:device:"+device
    personal=add("/personal-sessions",{"actor_user_id":user["id"],"scope":scope,"expires_in":180,"human_name":"I1 device"})
    bearer={"Authorization":"Bearer "+personal["attributes"]["access_token"]}
    api=matrix+"/_matrix/client/v3"
    me=call("GET",api+"/account/whoami",headers=bearer).json()
    assert me["user_id"]=="@"+username+":"+site and me["device_id"]==device
    print("I1-04 personal session reaches its provisioned Matrix device",flush=True)
    call("GET",api+"/sync",headers=bearer,params={"timeout":0})
    keys=device_keys(me["user_id"],device)
    call("POST",api+"/keys/upload",json={"device_keys":keys},headers=bearer)
    room=call("POST",api+"/createRoom",json={},headers=bearer).json()["room_id"]
    send_url=api+"/rooms/"+room+"/send/m.room.message/i1"
    message={"msgtype":"m.text","body":"I1"}
    event=call("PUT",send_url,json=message,headers=bearer).json()["event_id"]
    print("I1-05 sync, keys, createRoom, send passed",flush=True)
    found=call("GET",admin+"/users/by-username/"+username,headers=admin_auth()).json()["data"]
    assert found["id"]==user["id"]
    sessions=call("GET",admin+"/personal-sessions",params={"filter[actor_user]":user["id"],"filter[scope]":"urn:matrix:client:device:"+device},headers=admin_auth()).json()["data"]
    assert [s["id"] for s in sessions]==[personal["id"]] and device in sessions[0]["attributes"]["scope"]
    print("I1-09 account and device-scoped session lookup passed",flush=True)
    resource="/personal-sessions/"+personal["id"]
    rotated=add(resource+"/regenerate",{"expires_in":240})
    current={"Authorization":"Bearer "+rotated["attributes"]["access_token"]}
    assert call("GET",api+"/account/whoami",headers=current).json()==me
    assert call("PUT",send_url,json=message,headers=current).json()["event_id"]==event
    print("I1-06 repeated send across regeneration returned the same event",flush=True)
    got=call("POST",api+"/keys/query",json={"device_keys":{me["user_id"]:[device]}},headers=current).json()
    assert got["device_keys"][me["user_id"]][device]["keys"]==keys["keys"]
    elapsed=wait_rejection(api+"/account/whoami",bearer,124)
    print(f"I1-07 device keys preserved; old token rejected after {elapsed:.1f}s",flush=True)

    # Use a separate, short-lived admin personal session with the documented
    # Synapse scope. Keep the target user's Matrix device ordinary.
    operator=add("/users",{"username":"admin"+secrets.token_hex(5)})
    elevated=add("/personal-sessions",{"actor_user_id":operator["id"],"scope":"urn:matrix:client:api:* urn:synapse:admin:*","expires_in":180,"human_name":"I1 operator"})
    syn_admin={"Authorization":"Bearer "+elevated["attributes"]["access_token"]}
    user_admin="http://synapse:8008/_synapse/admin/v1/users/"+me["user_id"]
    master=unpadded(Ed25519PrivateKey.generate().public_key().public_bytes_raw())
    payload={"master_key":{"user_id":me["user_id"],"usage":["master"],"keys":{"ed25519:"+master:master}}}
    call("POST",api+"/keys/device_signing/upload",json=payload,headers=current)
    allowance=call("POST",user_admin+"/_allow_cross_signing_replacement_without_uia",headers=syn_admin,json={}).json()
    assert allowance["updatable_without_uia_before_ms"] > time.time()*1000
    print("I1-11 Synapse accepted the scoped admin credential for reset approval",flush=True)

    # Expiry case deliberately sends no revoke or regenerate for this session.
    short=add("/personal-sessions",{"actor_user_id":user["id"],"scope":"urn:matrix:client:api:* urn:matrix:client:device:I1EXP","expires_in":5,"human_name":"I1 expiry"})
    retained={"Authorization":"Bearer "+short["attributes"]["access_token"]}
    call("GET",api+"/account/whoami",headers=retained)
    expired=wait_rejection(api+"/account/whoami",retained,128)
    call("POST",admin+resource+"/revoke",headers=admin_auth(),json={},expected=(200,204))
    device_url="http://synapse:8008/_synapse/admin/v2/users/"+me["user_id"]+"/devices/"+device
    separate_delete=call("GET",device_url,headers=syn_admin,expected=(200,404)).status_code==200
    if separate_delete:
        call("DELETE",device_url,headers=syn_admin,json={})
    call("GET",device_url,headers=syn_admin,expected=(404,))
    rejected=wait_rejection(api+"/account/whoami",current,124)
    print(f"I1-08 device deleted (separate admin call: {separate_delete}); revoked token rejected after {rejected:.1f}s; retained 5s token rejected after {expired:.1f}s under use",flush=True)

    lock_session=add("/personal-sessions",{"actor_user_id":user["id"],"scope":scope,"expires_in":160,"human_name":"I1 lock"})
    lock_token={"Authorization":"Bearer "+lock_session["attributes"]["access_token"]}
    call("GET",api+"/account/whoami",headers=lock_token)
    call("POST",admin+"/users/"+user["id"]+"/lock",headers=admin_auth(),json={})
    regenerate=call("POST",admin+"/personal-sessions/"+lock_session["id"]+"/regenerate",
        headers=admin_auth(),json={"expires_in":160},expected=(201,400,403,422))
    after_lock=call("GET",api+"/account/whoami",headers=lock_token,expected=(200,401,403))
    print(f"I1-10 after lock: whoami HTTP {after_lock.status_code}; regeneration HTTP {regenerate.status_code}",flush=True)
    if after_lock.status_code==200 or regenerate.status_code==201:
        print("Approval mode unavailable for this integration",flush=True)

def oidc(expiry_only=False):
    from oidc_probe import exercise
    exercise(site, client["native"], device_keys, expiry_only=expiry_only)

{"ready":ready,"personal":personal,"oidc":oidc,"reset-window":lambda: oidc(True)}[sys.argv[1]]()
