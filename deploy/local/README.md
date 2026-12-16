# Local Matrix deployment

`deploy/local/stack up` builds real did-login from the sibling did-root-auth checkout and starts it with stock MAS, Synapse, PostgreSQL and the TLS proxy on loopback port 18543. It records the local provider digest in the instance’s `image-pin` file, registers MAS privately and waits for discovery. `--second` uses separate state, credentials and a network on port 18544. `deploy/local/stack stop` preserves local state. `deploy/local/stack clean` removes the named disposable instance.

The stack verifies that the manifest reference resolves locally to the build it just tagged. Older Docker APIs can supply the manifest through `RepoDigests` even when `Descriptor` is absent. If the build has only an image ID, the stack starts a disposable Distribution registry on the Docker engine’s loopback, transfers the image through it, and removes the registry and its volume after verifying the digest. Compose can then use the local digest with pulling disabled.

The default local provider allows open signup for disposable tests. Discovery uses `org.oma3.chat.did_login`. For a hosted server follow the [operator walkthrough](../README.md).

## Isolated MAS feasibility fixture

Run `deploy/local/stack up --feasibility` with Docker Compose v2, Python 3 and OpenSSL. It starts an isolated upstream OIDC fixture in place of did-login. `deploy/local/stack probe --feasibility --suite oidc` checks the bound consent, session and logout behavior. Use `--suite reset-window` for the unused Synapse allowance and `--suite compatibility` for the additional OIDC cases. `scripts/check stack --phase I1` reports a failure on the pinned stock MAS because I1-19 and I1-23 fail. See the [measured results](../../docs/research/i1-stock-mas.md).

The one-server project binds TLS on loopback port 18443. `--second` starts a separately named homeserver on 18444, with its own databases, trust material, volumes, and Compose network. The probe container resolves the disposable TLS names inside its project's network. PostgreSQL and both admin APIs remain internal. Each run of the behavioral probe uses a fresh synthetic user. The fixture issues signed OIDC responses for disposable subjects.

`deploy/local/stack stop --feasibility` retains the database and signing keys. `deploy/local/stack clean --feasibility` discards that instance's volumes and generated files. Add `--second` to operate on the second instance.
