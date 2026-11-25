"""Configure only the selected personal-session deployment in a new, private local instance."""
import json
import secrets
import subprocess

def prepare(stage,site,admin_client):
    def read(name):
        return json.loads((stage/name).read_text())
    def write(name,data):
        (stage/name).write_text(json.dumps(data))
    private=stage/"provider"
    private.mkdir(mode=0o700)
    # Only this directory is mounted into the provider. MAS receives the public JWK.
    subprocess.run(["openssl","genpkey","-algorithm","EC","-pkeyopt","ec_paramgen_curve:P-256","-out",private/"mas-client.pem"],check=True)
    jwk=json.loads(subprocess.check_output(["node","--input-type=module","-e",
        "import{createPublicKey}from'node:crypto';import{readFileSync}from'node:fs';console.log(JSON.stringify(createPublicKey(readFileSync(process.argv[1])).export({format:'jwk'})))",str(private/"mas-client.pem")],text=True))
    jwk.update(kid="did-chat-operator",alg="ES256",use="sig")
    mas=read("mas/mas.json")
    del mas["upstream_oauth2"]
    mas["clients"]=[dict(client_id=admin_client,client_auth_method="private_key_jwt",jwks=dict(keys=[jwk]))]
    write("mas/mas.json",mas)
    # These are generated I1-only inputs, never mounted into this profile.
    for name in ["op/provider.json","op/rsa.pem","probe/client.json"]:
        (stage/name).unlink(missing_ok=True)
    pwd=secrets.token_hex(32)
    (private/"db-password").write_text(pwd)
    (stage/"pg/provider-password").write_text(pwd)
    (stage/"pg/provider-password").chmod(0o444)
    (private/"operator-credential").write_text(secrets.token_hex(32))
    config=dict(profile="personal_sessions",server_name=site,mas_issuer=f"https://mas.{site}",
        mas_token_endpoint=f"https://mas.{site}/oauth2/token",mas_admin="http://mas:8081/api/admin/v1",
        synapse_admin="http://synapse:8008/_synapse/admin",mas_client_id=admin_client,mas_signing_key="/run/provider/mas-client.pem",
        mas_kid="did-chat-operator",synapse_credential_file="/var/lib/did-login/synapse-operator",ca_file="/run/chat-ca.pem",discovery_namespace="test.siwk")
    write("provider/integration.json",config)
    wellknown={"m.homeserver":{"base_url":f"https://matrix.{site}"},"test.siwk.did_login":{"base_url":f"https://op.{site}","mode":"personal_sessions"}}
    write("tls/matrix-client.json",wellknown)
    path=stage/"tls/nginx.conf"
    text=path.read_text()
    marker=f"server_name matrix.{site};"
    text=text.replace(marker,marker+"\n          location = /.well-known/matrix/client { default_type application/json; alias /config/matrix-client.json; }")
    path.write_text(text)
