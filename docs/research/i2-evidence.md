# Matrix integration evidence

## Stock MAS with the real provider, 2026-11-30

`scripts/check stack --phase I2` built the sibling provider release image, used a private PostgreSQL database for each service and exercised the pinned MAS and Synapse over local TLS. MAS authenticated to did-login with `client_secret_basic`. The public native client used authorization code with S256 PKCE and an HTTPS fragment callback.

| Case | Observation |
|---|---|
| I2-04, I2-10–11, I2-19 | Trusted discovery, a digest-addressed generic provider, headless signed login, SDK sync and the stock-only bundle worked. P1 also rejected unrelated discovery modes. The local build recorded its image digest. The staging release subsequently recorded its provider pin in `deploy/did-root-auth.rev`. |
| I2-12, I2-14 | Two enrolled keys reached one Matrix user with distinct devices. On delivered logout the removed signup key lost refresh and fresh sign-in, and could not register the account again. The replacement kept its device keys and synced. The real account-lock check requires denial of both remaining enrolled devices and the separately activated approval-mode account. |
| I2-13 | A pending signup received `account_pending` instead of a Matrix session. The same signer synced after the operator activated the account. After locking, refresh and fresh authentication failed. |
| I2-15–16 | The provider rejected a change of redirect host or subject type (409), and a registration missing its logout URI (400). After deleting, re-registering and reapplying MAS’s original registration, another enrolled device signed in to the original 64-character lowercase-hex Matrix localpart. |
| I2-17 | The independent did-root-auth P7 TLS test refused both a mismatched client ID and a foreign issuer. P1 repeats the checks through the native core. |
| I2-18, I2-20 | Blocked for production by I1-23 and I1-19 respectively. The application returns `ResetUnavailable` locally. Successful rejection of an application reset does not meet server-side reset acceptance. |

## Personal-session prototype (2026-11-24)

Local validation used unmodified MAS 1.28.0 and Synapse 1.165.0 with PostgreSQL 17.7 and the PostgreSQL-backed did-login. The prototype used the sibling repository’s did-login and integration-conformance crates at version 0.1.0. Each test deployment started the image by its local manifest digest and recorded that digest in its private instance directory. The admin client used an ES256 assertion to obtain a MAS admin token. MAS held only the client’s public JWK. The separate Synapse admin bearer stayed in the provider’s private volume.

| Check | Observed result |
|---|---|
| `matrix-conformance` in the disposable provider | Passed the shared integration contract against MAS and Synapse. The runner kept calling whoami on a rotated credential through the documented propagation interval. Device identity and lookups survived regeneration. A revoked session and its Matrix device disappeared. |
| `node checks/I2/crash.mjs i2-validation 18545 .local/personal-i2-validation` | Passed process termination after MAS user creation, session creation, revocation and device removal, before did-login persisted its next step. Retrying signup found exactly one user, one session and one Matrix device. Reconciliation completed removal. An abandoned signup left the MAS account locked, the session revoked and the name unavailable. |
| Native P-256 client | The sibling did-login-client obtained an actual Matrix personal session through trusted local TLS and a platform-style DER signer. |
| `checks/I2/profile.mjs` | The homeserver advertised the complete fallback at its trusted base URL. A different key and wrong signed request type could not authorize reset. Two enrolled keys reached one Matrix user. After removal, the original key and retained personal credential failed, and the replacement device remained. After the ten-minute Synapse allowance expired, uploading another master key again required approval (HTTP 401). |

At that revision, `scripts/check stack --phase I2` created its own instance, checked key and volume isolation, refused an incompatible mode, ran the conformance tests, waited through Synapse’s reset window and cleaned up the instance. Personal sessions had no MAS refresh token. The observed lock behavior required the prototype to refuse approval-mode signup at startup. The code was removed on 2026-11-30 (`8eb274d`). [O19](../features/mvp/spec.md#12-open-decisions) records the open design question.
