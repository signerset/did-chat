"""Private Synapse and MAS settings shared by bundle provisioning and local probes."""
import secrets

PROVIDER = "01J00000000000000000000001"
CLIENT = "01J00000000000000000000003"

def services(save, site, db, shared, broker_secret, feasibility=False):
    provider, client = PROVIDER, CLIENT
    def secret():
        return secrets.token_hex(32)
    save("synapse/synapse.json", {"server_name":site, "public_baseurl":f"https://matrix.{site}/",
        "pid_file":"/data/homeserver.pid","report_stats":False,"signing_key_path":"/data/server.signing.key",
        "media_store_path":"/data/media","macaroon_secret_key":secret(),"form_secret":secret(),
        "listeners":[{"port":8008,"type":"http","bind_addresses":["0.0.0.0"],
                      "resources":[{"names":["client","federation"],"compress":False}]}],
        "database":{"name":"psycopg2","args":{"host":"postgres","database":"synapse","user":"synapse","password":db["syn"]}},
        "matrix_authentication_service":{"enabled":True,"endpoint":"http://mas:8080/","secret":shared},
        "enable_registration":False,"password_config":{"enabled":False}})
    listener = lambda port, resources: {"name":str(port),"binds":[{"address":f"0.0.0.0:{port}"}],
                                        "resources":[{"name":r} for r in resources]}
    public = listener(8080,["discovery","human","oauth","compat","graphql"])
    if feasibility:
        public["resources"][-1]["undocumented_oauth2_access"] = True
    save("mas/mas.json", {"http":{"public_base":f"https://mas.{site}/","listeners":[
        public,listener(8081,["adminapi","health"])]},
        "database":{"uri":f"postgresql://mas:{db['mas']}@postgres/mas?sslmode=disable"},
        "matrix":{"kind":"synapse","homeserver":site,"endpoint":"http://synapse:8008","secret":shared},
        "secrets":{"encryption":secret(),"keys":[{"kid":"local","key_file":"/config/rsa.pem"}]},
        "passwords":{"enabled":False},"account":{"password_registration_enabled":False},
        **({"experimental":{"access_token_ttl":60}} if feasibility else {}),
        "clients":[{"client_id":client,"client_auth_method":"none","redirect_uris":["http://127.0.0.1:8877/cb" if feasibility else f"https://mas.{site}/native/callback"]}],
        "upstream_oauth2":{"providers":[{"id":provider,"issuer":f"https://op.{site}",
            "client_id":"mas","client_secret":broker_secret,"token_endpoint_auth_method":"client_secret_basic",
            **({} if feasibility else {"id_token_signed_response_alg":"RS256"}),
            "scope":"openid profile","pkce_method":"always","on_backchannel_logout":"logout_all",
            "claims_imports":{"skip_confirmation":True,"localpart":{"action":"require","template":"{{ user.sub }}","on_conflict":"fail"},
                              "displayname":{"action":"force","template":"{{ user.preferred_username or user.sub }}"},"email":{"action":"ignore"}}}]}})

def registration(site, secret):
    return {"client_secret":secret, "registration":dict(client_id="mas", authorization_code=True,
        subject_type="pairwise", algorithm="RS256", token_endpoint_auth_method="client_secret_basic",
        redirect_uris=[f"https://mas.{site}/upstream/callback/{PROVIDER}"],
        backchannel_logout_uri=f"https://mas.{site}/upstream/backchannel-logout/{PROVIDER}")}
