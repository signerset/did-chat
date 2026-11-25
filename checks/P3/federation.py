"""Exchange signed federation requests between two isolated, TLS-delegated Synapse servers."""
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess

tag=secrets.token_hex(4)
names=["fed-a-"+tag,"fed-b-"+tag]
sites=[n+".siwk.test" for n in names]
net="didchat-peers-"+tag
states=[Path(".local/personal-"+n).resolve() for n in names]
def run(cmd,**kwargs):
    return subprocess.run(cmd,check=True,**kwargs)
def stack(i,action):
    run(["deploy/local/stack",action],env=dict(os.environ,DID_CHAT_STACK_INSTANCE=names[i],DID_CHAT_STACK_PORT=ports[i]))
def container(i,service):
    return "didchat-personal-"+names[i]+"-"+service+"-1"
ports=[]
for _ in names:
    with socket.socket() as sock:
        sock.bind(("127.0.0.1",0))
        ports.append(str(sock.getsockname()[1]))
probe = """import sys, requests
from pathlib import Path
from signedjson.key import read_signing_keys
from signedjson.sign import sign_json
origin, destination=sys.argv[1:]
uri='/_matrix/federation/v1/user/devices/@federation-check:'+destination
with Path('/data/server.signing.key').open() as stream:
    key=read_signing_keys(stream)[0]
message=sign_json(dict(method='GET',uri=uri,origin=origin,destination=destination),origin,key)
kid,sig=next(iter(message['signatures'][origin].items()))
header=f'X-Matrix origin="{origin}",destination="{destination}",key="{kid}",sig="{sig}"'
result=requests.get('https://matrix.'+destination+uri,headers={'Authorization':header},verify='/config/peer-ca.pem',timeout=20)
print(result.status_code,result.json().get('errcode','OK'))
"""
def request(src,dst):
    return run(["docker","exec","-i",container(src,"synapse"),"python","-",sites[src],sites[dst]],
               input=probe,text=True,capture_output=True).stdout.strip()
try:
    run(["docker","network","create","--internal",net],stdout=subprocess.DEVNULL)
    subnet=json.loads(run(["docker","network","inspect",net],capture_output=True).stdout)[0]["IPAM"]["Config"][0]["Subnet"]
    for i in (0,1):
        stack(i,"prepare")
    for i in (0,1):
        peer=1-i
        trust=states[i]/"synapse/peer-ca.pem"
        trust.write_bytes((states[peer]/"mas/ca.pem").read_bytes())
        path=states[i]/"synapse/synapse.json"
        cfg=json.loads(path.read_text())
        # Only one direction admits the other server. Both use their own real signing keys.
        cfg.update(federation_domain_whitelist=[sites[peer]] if i else ["unlisted.siwk.test"],
                   federation_custom_ca_list=["/config/peer-ca.pem"],ip_range_whitelist=[subnet],
                   trusted_key_servers=[])
        path.write_text(json.dumps(cfg))
        proxy=states[i]/"tls/nginx.conf"
        proxy.write_text(proxy.read_text().replace("server_name matrix."+sites[i]+";",
            "server_name matrix."+sites[i]+" "+sites[i]+"; location = /.well-known/matrix/server { default_type application/json; return 200 '{\"m.server\":\"matrix."+sites[i]+":443\"}'; }"))
        stack(i,"up")
        run(["docker","network","connect","--alias",sites[i],"--alias","matrix."+sites[i],net,container(i,"tls")])
        run(["docker","network","connect",net,container(i,"synapse")])
    admitted=request(0,1)
    denied=request(1,0)
    print("P3-09 signed two-server federation: listed =",admitted,"unlisted =",denied,flush=True)
    assert admitted=="200 OK",admitted
    assert denied.startswith("403 "),denied
finally:
    for i in (0,1):
        if states[i].exists():stack(i,"clean")
    run(["docker","network","rm",net],stdout=subprocess.DEVNULL)
