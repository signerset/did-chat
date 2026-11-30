"""Additional OIDC conformance cases on the isolated I1 fixture."""
import hashlib
import json
import secrets


def check(state, run, output):
    mas_path = state/"mas/mas.json"
    op_path = state/"op/provider.json"
    mas = json.loads(mas_path.read_text())
    op = json.loads(op_path.read_text())
    mas["clients"][0]["redirect_uris"].append("test.siwk.app:/callback")
    def replace(path, value):
        temporary = path.with_suffix(".next")
        temporary.write_text(value)
        temporary.replace(path)

    def counts():
        query = "SELECT count(*), count(*) FILTER (WHERE finished_at IS NULL) FROM oauth2_sessions"
        values = output("exec","-T","postgres","psql","-XAt","-U","postgres","-d","mas","-c",query)
        return tuple(map(int,values.split("|")))

    failures = []
    for algorithm in ("RS256", "ES256"):
        mas["upstream_oauth2"]["providers"][0]["id_token_signed_response_alg"] = algorithm
        op["algorithm"] = algorithm
        replace(mas_path, json.dumps(mas))
        replace(op_path, json.dumps(op))
        output("restart", "mas", "op")
        run("up")
        for case in ("valid", "wrong-audience", "expired", "unknown-kid", "no-cookies", "private-uri", "collision"):
            account = secrets.token_hex(16)
            settings = dict(case=algorithm+" "+case, vector=case, account=account, reject=case not in ("valid","private-uri"),
                            no_cookies=case=="no-cookies", reauth=case=="valid")
            if case == "private-uri":
                settings["callback"]="test.siwk.app:/callback"
            if case == "collision":
                username = hashlib.sha256(account.encode()).hexdigest()
                output("exec","-T","mas","/usr/local/bin/mas-cli","manage","register-user","-c","/config/mas.json",
                       "--yes",username)
            before = counts() if not settings["reject"] else None
            if run("probe","--suite","compatibility", check=False, input=json.dumps(settings).encode()).returncode:
                failures.append(settings["case"])
            elif before is not None:
                after = counts()
                print(settings["case"], "MAS sessions added (total, active):",
                      tuple(new-old for old,new in zip(before,after)), flush=True)
    if failures:
        raise AssertionError("Stock OIDC compatibility failures: " + ", ".join(failures))
