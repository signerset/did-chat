# Homeserver secrets and rotation

Use this inventory with the release’s [deployment and upgrade procedure](README.md#upgrade-a-running-homeserver). A human operator creates, reads, copies and restores real secrets. Use private files, protected input and encrypted transfers. Keep secret values out of shell history, process arguments, command output, screenshots, backups of CI artifacts and incident tickets. Record environment, public key IDs, owners, backup version, activation time and test results.

Each operator keeps the recoverable original in its access-controlled vault or encrypted service snapshot, plus an independently protected offline backup. Private settings and rendered JSON both contain credentials. Restrict and back up both with the databases, provider-private volume, Synapse data, and source settings that produced the render. Test a restore away from public traffic. Rotate token-signing keys annually and on suspected compromise, including admission-token and APNs provider-token signers where deployed. Rotate other replaceable credentials on suspected exposure or a staff access change. Use the specific procedures below for the did-login subject secret and MAS database encryption key.

| Credential | Owner and active source | Rotation and proof |
| --- | --- | --- |
| MAS token signing | Homeserver, `mas/rsa.pem` and `mas/mas.json` → `secrets.keys` | Use the signing rollover below. |
| MAS encryption | Homeserver, `mas/mas.json` → `secrets.encryption` | Preserve with the MAS database. Follow the encryption procedure below. |
| MAS ↔ Synapse shared credential | Homeserver, MAS `matrix.secret` and Synapse `matrix_authentication_service.secret` | Generate one replacement, update both private JSON files, re-render and recreate both during one window. Verify fresh login, token introspection and sync before reopening traffic. |
| MAS → did-login client secret | Homeserver, MAS `upstream_oauth2.providers[].client_secret` and `broker.json`; provider stores a hash | Keep client ID, callback host, sector and subject type. During a controlled pause use the private did-login `change_service` operation with the complete existing registration and replacement secret. Update both files, render and recreate MAS. Verify a new code exchange returns the existing full Matrix user ID and the old secret is refused. `deploy/operator initialize` checks registration consistency; it does not rotate a mismatched secret. |
| Synapse federation signing | Homeserver, `data/server.signing.key` and historical public verifiers in `synapse/synapse.json` | Use the federation rollover below. |
| Synapse macaroon and form keys | Homeserver, `synapse/synapse.json` → `macaroon_secret_key`, `form_secret` | Generate separate replacements, update the private JSON, render and recreate Synapse. Prior guest tokens, short-term SSO tokens and unsubscribe links can become invalid. Reopen any interrupted consent form. Verify a fresh client session and sync. |
| PostgreSQL passwords | Database operator, `pg/{admin,mas,syn,provider}-password`. Consumers are PostgreSQL role `postgres`, MAS `database.uri`, Synapse `database.args.password` and did-login `provider/db-password` respectively | Follow database rotation below. |
| did-login signing keys and subject secret | Provider operator, `provider_private` volume and the `didlogin` database | Annual signing rollover. Change `subject.secret` only after exposure. Keep a separate encrypted offline copy of the 32-byte secret and independent issuer/generation check. Verify both recovered copies and restore the previously issued subject mappings before reopening sign-in. |
| did-login operator bearer | Provider operator, `provider/operator-credential` | Replace and recreate the provider, prove new acceptance and old refusal on the private listener. |
| Signup evaluation caller (required for production) | Provider operator holds the dedicated PKCS#8 key. Decision operator holds its public DID and issuer/action registration | Add public trust, switch provider, verify signup, withdraw old trust. Existing sign-in stays available during a decision outage. |
| Invitation issuer (staging and tests only) | Issuer operator. Test profile uses `admission-key.pem` outside containers; provider reads public `trusted-issuers.json` | Publish the replacement public key and distinct `kid` for the same issuer and quota, issue a fresh invitation, verify acceptance, then remove the old public entry after outstanding invitations expire. On exposure remove the old trust immediately. Keep file configuration and any provider `set_issuers` override in sync. The walkthrough’s test invitation helper uses the fixed `staging` kid; for that profile pause issuance and switch the private key and its matching public entry together. |
| Public TLS and ACME | TLS operator, certificate lineage, protected private key and ACME account | Follow [certificate renewal](README.md). On exposure reissue with a fresh key, revoke the exposed certificate, reload nginx and verify all four public names from outside the host. Preserve or replace ACME account credentials through the CA. |
| Sygnal APNs | App operator, separate `$PUSH_SETTINGS/apns.p8`, matching key ID/team/topic in `sygnal.json` | Save the one-time Apple download in the app vault, install the new key and key ID, restart Sygnal and verify a push on an authorized test device. Then revoke the old Apple key. Coordinate any other consumers of the same key before revocation. |


**Apply private configuration changes.** Run the release’s saved-policy render and force-recreate affected services so they reopen files and reload database-backed configuration. Check readiness, reload nginx after recreation, and use the external encrypted-message check. Use the established test accounts for continuity, in addition to any fresh signup. Roll back a failed planned rotation only to an uncompromised, coordinated snapshot. For an incident withdraw exposed trust and review sessions, cached verification keys and dependent credentials with their owners.

**did-login signing from the bundle.** Run [Session setup](README.md#session-setup) first. A human can use this function with the private operator listener. The bearer travels on standard input. Only a public key ID or a success status is printed.

```sh
provider_signing_op() {
  dc exec -T synapse python -c '
import json, sys, urllib.request
op, value = sys.argv[1:]
field = {"publish_key":"algorithm", "activate_key":"kid", "retire_key":"kid"}[op]
body = json.dumps({"operation":op, field:value}).encode()
request = urllib.request.Request("http://op:8091/admin/v1/operations", data=body,
    headers={"Content-Type":"application/json", "Authorization":"Bearer "+sys.stdin.read().strip()})
with urllib.request.urlopen(request, timeout=15) as response:
    print(json.load(response).get("kid", "ok"))
' "$1" "$2" < "$PRIVATE_SETTINGS/provider/operator-credential"
}
```

Run `provider_signing_op publish_key RS256`, record the new public ID and check that both public keys appear at the provider’s JWKS URI. After verifier caches refresh, run `provider_signing_op activate_key "$new_kid"`. A new test sign-in must verify with the new key. Check an outstanding token signed before the change. Activation automatically retires the old key for that algorithm.

**MAS signing.** In an isolated restore generate a new RSA key in a separate protected file and give it a unique `kid`. Use the ordered `secrets.keys` list to publish both. For equivalent RSA entries MAS 1.28 chooses the last equally matching key. Stage the replacement before the current entry first. Check both public keys through discovery, refresh verifier caches and confirm issuance still uses the original. Put the replacement last, re-render and recreate MAS. Verify a new ID token against its public key and an outstanding token against the previous key. After the old token lifetime and verifier cache window, remove the retired entry and recreate MAS. Repeat the proven sequence in the live maintenance window. A compromised signer also requires immediate verifier-side rejection and review of previously issued sessions. [MAS configuration](https://element-hq.github.io/matrix-authentication-service/reference/configuration.html#secrets)

**MAS encryption.** MAS 1.28 reads one 32-byte hex-encoded key. It protects existing database fields and cookies. Replacing the setting alone loses access to encrypted records. On a custody incident restrict access, preserve a coordinated encrypted backup with the original key, and rehearse an upstream-supported re-encryption or a separately approved migration in isolation. A fresh database rebuild can lose sessions and identity links; require a verified existing-user mapping, decryption and rollback test before a cutover. There is no qualified in-place rollover for this release. [MAS encryption setting](https://element-hq.github.io/matrix-authentication-service/reference/configuration.html#secrets)

**Federation signing.** Keep the Matrix server name. Quiesce signing, export the previous **public** key with Synapse’s `export_signing_key` tooling and record when it last signed (Unix milliseconds). Preserve that key ID, public key and `expired_ts` in `old_signing_keys`. Generate the replacement signing key with a distinct version, install it with its original ownership and permissions, render and restart. Inspect `/_matrix/key/v2/server` for the new current and old historical keys. Verify old event signatures and a newly signed event in an isolated peer test before retiring the previous private key from active use. [Synapse signing-key configuration](https://element-hq.github.io/synapse/latest/usage/configuration/config_documentation.html#old_signing_keys)

**Database passwords.** PostgreSQL reads the init directory only when it creates the cluster. Changing the files does not alter an existing role. In a maintenance window retain a working administrative connection, use an authorized private `psql` session and its non-echoing `\password <role>` prompt, and store the same replacement in its file and consumer settings. Rotate one role at a time. The database role names are `postgres`, `mas`, `synapse` and `didlogin`. Update only the password component of the MAS URI, preserving URI encoding. Re-render, reconnect the affected service and verify fresh **password-authenticated** connections, application readiness and refusal of the previous credential. A successful local trusted Unix-socket connection cannot verify a password. Preserve the provider connection limit.

**Decision-service custody.** The homeserver operator holds the caller’s private key. Give the decision operator its public DID, allowed action and exact issuer. Before withdrawing old trust, test an allowed signup, a denial, and sign-in by an existing account. The decision operator owns its internal credentials and backups. See did-root-auth’s [provider custody guide](https://github.com/signerset/did-root-auth/blob/HEAD/docs/operations/secrets.md) at the deployed revision.

### Post-quantum backup recipient

Use the native hybrid ML-KEM-768 + X25519 recipient for new staging backups. The commands here use age 1.4.0 on the VM and the offline recovery host. On Debian 13 the stable package is 1.2.1 and cannot handle this recipient. Install the upstream 1.4.0 release for the host architecture (or a compatible verified newer release), check its Sigsum proof using the project's instructions, and run `age --version` on both machines. The recovery host also needs `age-inspect` from that release. [age releases and verification](https://github.com/FiloSottile/age#installation) · [age 1.4.0](https://github.com/FiloSottile/age/releases/tag/v1.4.0) · [Debian 13 package](https://packages.debian.org/trixie/age)

On the **offline recovery host**, create the staging recovery identity in encrypted custody. Run once in a new protected directory. For an existing approved PQ recipient, use its public file and verify access to its offline identity. Keep an independent recoverable copy of the identity under the custodian’s controls.

```sh
(
  set -eu
  umask 077
  age-keygen -pq -o staging-backup.identity
  age-keygen -y -o staging-backup.recipient staging-backup.identity
)
```

Transfer only `staging-backup.recipient` to the VM and verify its contents against the custodian’s public copy over an independent channel. Set `recipients` to its path. The encryption block uses a single native `age1pq1…` public key. Keep the private identity offline and separate from the ciphertext and the VM. Apply the same recipient policy to every exported copy of the private settings, databases and provider volume. This protects backups independently of the TLS and Matrix encryption used by clients.

### Subject secret baseline

Compose mounts its project-scoped `provider_private` volume at `/var/lib/did-login` in `op`. The file `subject.secret` contains 32 raw bytes. After first initialization, establish the baseline before admitting accounts. For an existing installation, do this at the next coordinated backup using the verified running generation. Record issuer, generation, backup identifier and date. Record the active public signing key ID with `dc exec -T postgres psql -XAt -U postgres -d didlogin -c "SELECT kid FROM oidc_keys WHERE algorithm='RS256' AND state='active'"` for comparison on restore. Keep the check in an independent integrity-protected operator record, and the separate binary copy in offline encrypted custody with independent access.

Run [Session setup](README.md#session-setup) on the protected VM. Set `manifest` to a new file in the independent record. Use the checker from the clean provider checkout. If that checkout predates the checker, the block below fetches the reviewed revision when needed and extracts only the script. This leaves the running provider and its checkout in place. If the fetch cannot supply the object, obtain that exact revision from the operator’s trusted repository mirror before recording the baseline.

```bash
issuer="https://op.$(cat "$STATE/server-name")"
# Set manifest to a new path on the operator's protected record store.
(
  set -eu -o pipefail
  provider=/opt/did-root-auth
  checker="$provider/scripts/subject-secret-check"
  if [ ! -s "$checker" ]; then
    revision=b8fb2e948d8618d22129ae193550ffaceb919cf9
    object="$revision:scripts/subject-secret-check"
    git -C "$provider" cat-file -e "$object" 2>/dev/null || git -C "$provider" fetch origin "$revision"
    checker=$(mktemp "$STATE/subject-secret-check.XXXXXX")
    trap 'rm -f "$checker"' EXIT
    git -C "$provider" show "$object" > "$checker"
    test -s "$checker"
  fi
  test "$issuer" = "$(dc exec -T op printenv DID_LOGIN_ISSUER)"
  dc exec -T op cat /var/lib/did-login/subject.secret |
    python3 "$checker" record "$issuer" "${manifest:?set the new check path}"
)
```

For the fresh Debian staging walkthrough, use a short maintenance window for a cold, coordinated backup. Run [Session setup](README.md#session-setup) in Bash. Set `backup` and `bundle_backup` to **new** files on protected backup storage outside the live state directory, and `recipients` to the verified public recipient file. Keep tracing off. This example uses the installed Compose containers to identify the actual PostgreSQL and provider volumes. It includes the three databases, provider keys, Synapse data, MAS settings, evaluation caller, render settings and server name. Preserve release source, image IDs and any separately managed Certbot lineage and renewal material with the recovery record; protect exported private TLS material to the same standard.

```bash
(
  set -eu -o pipefail
  umask 077
  set -C
  . "$STATE/bundle/compose.env"
  recipient=$(cat "${recipients:?set the verified public recipient file}")
  case "$recipient" in age1pq1*) ;; *) echo 'Expected a native post-quantum age recipient.' >&2; exit 1 ;; esac
  : "${backup:?set a new subject-secret backup path}" "${bundle_backup:?set a new deployment backup path}"
  test "$backup" != "$bundle_backup" && test ! -e "$backup" && test ! -e "$bundle_backup" || exit 1
  dc exec -T op cat /var/lib/did-login/subject.secret | age -r "$recipient" > "$backup"
  pg=$(dc ps -q postgres)
  op=$(dc ps -q op)
  test -n "$pg" && test -n "$op" || exit 1
  dc stop -t 120
  test "$(docker inspect --format '{{.State.ExitCode}}' "$pg")" = 0
  docker run --rm --network none --read-only --user 0:0 \
    --volumes-from "$pg:ro" --volumes-from "$op:ro" \
    --mount "type=bind,src=$STATE,dst=/state,readonly" --entrypoint tar "$POSTGRES_IMAGE" \
    -cf - -C / var/lib/postgresql/data var/lib/did-login -C /state private bundle server-name |
    age -r "$recipient" > "$bundle_backup"
  dc up -d --wait
)
```

If the block fails, keep admission closed. Treat any partial output as unusable. If the services have stopped, restart them with `dc up -d --wait`, correct the problem and retry with new paths. Keep a complete encrypted copy off the VM.

On an **isolated recovery host**, retrieve the trusted check independently. Set `manifest`, the exact `issuer`, the pinned `checker` script, `offline_identity` and the paths to the two ciphertexts. Use a new directory on encrypted recovery storage as `restore_dir`. This Linux example uses root to preserve the ownership and permissions of database and provider files.

```bash
(
  set -eu -o pipefail
  umask 077
  mkdir -m 700 "${restore_dir:?set a new directory on encrypted recovery storage}"
  for file in "$backup" "$bundle_backup"; do
    age-inspect --json "$file" | python3 -c 'import json,sys; h=json.load(sys.stdin); sys.exit(0 if h["postquantum"]=="yes" and h["stanza_types"]==["mlkem768x25519"] else "Unexpected age recipient type")'
  done
  age -d -i "$offline_identity" "$backup" | python3 "$checker" verify "$issuer" "$manifest"
  age -d -i "$offline_identity" "$bundle_backup" |
    sudo tar --extract --numeric-owner --preserve-permissions --file=- --directory "$restore_dir"
  sudo cat "$restore_dir/var/lib/did-login/subject.secret" |
    python3 "$checker" verify "$issuer" "$manifest"
)
```

Require two successful checker results and successful decryption of the entire archive. On a separate, isolated Docker host, restore `private`, `bundle` and `server-name` at the original state path and restore the contents of `var/lib/postgresql/data` and `var/lib/did-login` into that recovery project’s empty `pgdata` and `provider_private` volumes. Preserve numeric ownership, use the recorded release, image and TLS/source paths, and keep external delivery and public traffic disabled. Start the recovered services, check database readiness, discovery, the recorded public signing key and MAS registration. For an existing installation also verify a known account’s exact Matrix user and device. For another snapshot method, check the restored volume before starting did-login:

```bash
(
  set -eu -o pipefail
  docker compose -p "${restore_project:?}" --env-file "${restore_env:?}" -f deploy/compose.yaml \
    run --rm -T --no-deps --entrypoint cat op /var/lib/did-login/subject.secret |
    python3 "$checker" verify "$issuer" "$manifest"
)
```

If a check fails, keep admission closed and locate the correct generation. Retain the original manifest. Record the verified generation, release, backup IDs and restore result, then remove temporary decrypted data from encrypted recovery storage according to the operator’s custody procedure.
