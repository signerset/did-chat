# Local Matrix deployment

`deploy/local/stack up` builds and starts the full personal-session integration selected by I1 on loopback port 18543. `--second` uses a separate database, credentials and network on 18544. Keep the did-root-auth checkout beside did-chat so the pinned local crates are available to Cargo and Docker BuildKit. The provider image starts by the digest saved in the instance’s `image-pin` file. `deploy/local/stack stop` preserves local state. `deploy/local/stack clean` removes the named disposable instance.

The local profile uses open signup for testing. The test discovery namespace is `test.siwk`. Its disposable Synapse operator bearer has a 24-hour lifetime. Production credential delivery and namespace assignment remain external.

# Disposable Matrix peers

Run `deploy/local/stack up --feasibility` with Docker Compose v2, Python 3, and OpenSSL available. `deploy/local/stack probe --feasibility --suite oidc` follows the MAS redirect chain through the fixture provider. It exits unsuccessfully if the native client receives an interactive page. `deploy/local/stack probe --feasibility --suite personal` uses the MAS admin API and exercises the resulting credentials against Synapse. Run the repeatable gate with `scripts/check stack --phase I1`.

The one-server project binds TLS on loopback port 18443. `--second` starts a separately named homeserver on 18444, with its own databases, trust material, volumes, and Compose network. The probe container resolves the disposable TLS names inside its project's network. PostgreSQL and both admin APIs remain internal. Each run of the behavioral probe uses a fresh synthetic user. The fixture provider signs for a single test identity.

`deploy/local/stack stop --feasibility` retains the database and signing keys. `deploy/local/stack clean --feasibility` discards that instance's volumes and generated files. Add `--second` to operate on the second instance.
