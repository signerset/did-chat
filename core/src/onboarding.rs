//! Account binding for setup. The caller owns the connection decision.
//! A display code is never an input to any verification function.
use crate::{Chat, Client, Error, Login, Result, RoomId, UserId};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD_NO_PAD as B64, URL_SAFE_NO_PAD as URL},
};
use did_login_client::{PlatformSignature, Signer};
use did_sig::PublicKey;
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;

const FIELD: &str = "org.oma3.chat.account_key";
const TYPE: &str = "matrix-account-key+jwt";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountKey {
    pub did: String,
    pub master: String,
    pub code: String,
}
impl AccountKey {
    fn new(did: String, master: String) -> Self {
        let code = short_code(&did);
        Self { did, master, code }
    }
}

pub fn short_code(did: &str) -> String {
    let hash = Sha256::digest(did.as_bytes());
    let bits = u64::from_be_bytes(hash[..8].try_into().unwrap()) >> 4;
    let mut code = String::with_capacity(14);
    for i in (0..12).rev() {
        if i == 7 || i == 3 {
            code.push('-');
        }
        code.push(b"0123456789ABCDEFGHJKMNPQRSTVWXYZ"[((bits >> (5 * i)) & 31) as usize] as char);
    }
    code
}

pub fn valid_master(key: &str) -> bool {
    B64.decode(key).is_ok_and(|bytes| bytes.len() == 32)
}
pub fn valid_user(user: &str) -> bool {
    UserId::parse(user).is_ok()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    alg: String,
    typ: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Claims {
    iss: String,
    sub: String,
    matrix_master_public_key: String,
}

fn algorithm(did: &str) -> Result<(PublicKey, &'static str)> {
    let key = PublicKey::from_did(did).map_err(|_| Error::Invalid)?;
    if key.canonical_did() != did {
        return Err(Error::Invalid);
    }
    let alg = match key {
        PublicKey::Ed25519(_) => "EdDSA",
        PublicKey::P256(_) => "ES256",
    };
    Ok((key, alg))
}

fn signed_account(user: &str, jws: &str) -> Option<AccountKey> {
    if jws.len() > 4096 || !valid_user(user) {
        return None;
    }
    let (input, sig) = jws.rsplit_once('.')?;
    let (h, p) = input.split_once('.')?;
    let header: Header = serde_json::from_slice(&URL.decode(h).ok()?).ok()?;
    let claims: Claims = serde_json::from_slice(&URL.decode(p).ok()?).ok()?;
    let (key, alg) = algorithm(&claims.iss).ok()?;
    if header.alg != alg
        || header.typ != TYPE
        || claims.sub != user
        || !valid_master(&claims.matrix_master_public_key)
    {
        return None;
    }
    let signature: [u8; 64] = URL.decode(sig).ok()?.try_into().ok()?;
    key.verify(input.as_bytes(), &signature).ok()?;
    Some(AccountKey::new(claims.iss, claims.matrix_master_public_key))
}

pub fn check_statement(did: &str, user: &str, master: &str, jws: &str) -> bool {
    signed_account(user, jws).is_some_and(|a| a.did == did && a.master == master)
}

async fn statement(signer: &dyn Signer, did: &str, user: &str, master: &str) -> Result<String> {
    let (_, alg) = algorithm(did)?;
    let header = URL.encode(json!({"alg":alg,"typ":TYPE}).to_string());
    let payload =
        URL.encode(json!({"iss":did,"sub":user,"matrix_master_public_key":master}).to_string());
    let input = format!("{header}.{payload}");
    let sig = match signer
        .sign(input.as_bytes())
        .await
        .map_err(|_| Error::Verification)?
    {
        PlatformSignature::Raw(bytes) => bytes,
        PlatformSignature::P256Der(der) if alg == "ES256" => p256::ecdsa::Signature::from_der(&der)
            .map_err(|_| Error::Verification)?
            .to_bytes()
            .into(),
        _ => return Err(Error::Invalid),
    };
    let jws = format!("{input}.{}", URL.encode(sig));
    check_statement(did, user, master, &jws)
        .then_some(jws)
        .ok_or(Error::Verification)
}

impl Login {
    pub fn has_account(&self) -> Result<bool> {
        self.check_account(self.did())?;
        crate::account_store(&self.directory)?
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM trusted_account WHERE account IS NOT NULL)",
                [],
                |r| r.get(0),
            )
            .map_err(|_| Error::Storage)
    }
    pub fn provider(&self) -> &str {
        self.device.base_url().as_str()
    }
}

fn device_in_query<'a>(data: &'a Value, user: &str, id: &str) -> Result<Option<&'a Value>> {
    let devices = data["device_keys"].as_object().ok_or(Error::Verification)?;
    match devices.get(user) {
        Some(list) => Ok(list.as_object().ok_or(Error::Verification)?.get(id)),
        None => Ok(None),
    }
}

fn master_of(data: &Value, user: &str) -> Result<String> {
    let object = &data["master_keys"][user];
    let keys = object["keys"].as_object().ok_or(Error::Verification)?;
    let key = keys
        .values()
        .next()
        .and_then(Value::as_str)
        .ok_or(Error::Verification)?;
    if object["user_id"] != user
        || object["usage"] != json!(["master"])
        || keys.len() != 1
        || !valid_master(key)
        || !keys.contains_key(&format!("ed25519:{key}"))
    {
        return Err(Error::Verification);
    }
    Ok(key.into())
}

fn accepted(value: &Value) -> Result<()> {
    if !value.is_object()
        || value
            .get("failures")
            .is_some_and(|v| !v.as_object().is_some_and(|map| map.is_empty()))
    {
        return Err(Error::Verification);
    }
    Ok(())
}

impl Login {
    // Profile repair uses the same redirect-disabled transport and token,
    // without holding the Matrix client or cross-process crypto-store lock.
    async fn matrix_json(&self, token: &str, path: &[&str], body: Option<Value>) -> Result<Value> {
        let mut url = self.homeserver.clone();
        url.path_segments_mut()
            .map_err(|_| Error::Invalid)?
            .pop_if_empty()
            .extend(["_matrix", "client", "v3"])
            .extend(path);
        let http = &self.http;
        let read = body.is_none();
        let req = match body {
            Some(body) if path[0] == "profile" => http.put(url).json(&body),
            Some(body) => http.post(url).json(&body),
            None => http.get(url),
        };
        let response = req.bearer_auth(token).send().await?;
        if read && response.status() == 404 && path[0] == "profile" {
            return Ok(Value::Null);
        }
        if response.status().is_server_error() || response.status().as_u16() == 429 {
            let seconds = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            return Err(Error::MatrixUnavailable(Duration::from_secs(seconds)));
        }
        if response.status() == 401 {
            // HTML, gateway authentication and other Matrix errors are not
            // evidence that our rotating credential should be used.
            return match response.json::<Value>().await {
                Ok(body) if body["errcode"] == "M_UNKNOWN_TOKEN" => Err(Error::UnknownToken),
                _ => Err(Error::Verification),
            };
        }
        if !response.status().is_success() {
            return Err(Error::Verification);
        }
        Ok(response.json().await?)
    }
    // No local crypto store means we cannot prove continuity with any
    // previously published device under the same ID. Check before restore
    // can cause the SDK to upload a newly generated key.
    pub(crate) async fn require_unused_device(
        &self,
        token: &str,
        user: &str,
        id: &str,
    ) -> Result<()> {
        let data = self.query(token, user).await?;
        if device_in_query(&data, user, id)?.is_some() {
            return Err(Error::DeviceKeysChanged);
        }
        Ok(())
    }
    async fn query(&self, token: &str, user: &str) -> Result<Value> {
        let data = self
            .matrix_json(
                token,
                &["keys", "query"],
                Some(json!({"device_keys":{(user):[]}})),
            )
            .await?;
        accepted(&data)?;
        Ok(data)
    }
    async fn publish(&self, token: &str, user: &str, own: &AccountKey) -> Result<()> {
        if master_of(&self.query(token, user).await?, user)? != own.master {
            return Err(Error::VerifiedUserChangedIdentity);
        }
        let profile = self
            .matrix_json(token, &["profile", user, FIELD], None)
            .await?;
        let matches = |s: &str| check_statement(&own.did, user, &own.master, s);
        let existing = profile[FIELD].as_str().filter(|s| matches(s));
        let db = crate::account_store(&self.directory)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS account_statement(
            id INTEGER PRIMARY KEY CHECK(id=1), jws TEXT NOT NULL
        )",
        )
        .map_err(|_| Error::Storage)?;
        let saved: Option<String> = db
            .query_row("SELECT jws FROM account_statement WHERE id=1", [], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|_| Error::Storage)?;
        // Neither the cache nor the profile can choose the account's issuer.
        let jws = if let Some(s) = existing {
            s.to_owned()
        } else if let Some(s) = saved.as_ref().filter(|s| matches(s)) {
            s.clone()
        } else if self.did() == own.did {
            statement(self.signer.as_ref(), &own.did, user, &own.master).await?
        } else {
            // A second enrollment can restore a checked copy but cannot
            // substitute its own signer for the account's signup key.
            return Err(Error::Verification);
        };
        if saved.as_ref() != Some(&jws) {
            db.execute(
                "INSERT OR REPLACE INTO account_statement VALUES(1,?1)",
                [&jws],
            )
            .map_err(|_| Error::Storage)?;
        }
        drop(db);
        if existing.is_none() {
            let updated = self
                .matrix_json(token, &["profile", user, FIELD], Some(json!({(FIELD):jws})))
                .await?;
            if !updated.is_object() {
                return Err(Error::Verification);
            }
        }
        Ok(())
    }
}

// Only read local SDK state here. Network lookups use a snapshot outside
// both locks and must agree with this verified identity before publication.
async fn local_master(c: &Client) -> Result<String> {
    let local = c
        .encryption()
        .get_user_identity(c.user_id().ok_or(Error::Invalid)?)
        .await
        .map_err(|_| Error::Verification)?
        .ok_or(Error::Verification)?;
    if !local.is_verified() {
        return Err(Error::VerifiedUserChangedIdentity);
    }
    local
        .master_key()
        .get_first_key()
        .map(|k| k.to_base64())
        .ok_or(Error::Verification)
}

impl Chat {
    async fn matrix_json(&self, c: &Client, path: &[&str], body: Option<Value>) -> Result<Value> {
        self.login
            .matrix_json(&c.access_token().ok_or(Error::Invalid)?, path, body)
            .await
    }
    async fn query(&self, c: &Client, user: &str) -> Result<Value> {
        self.login
            .query(&c.access_token().ok_or(Error::Invalid)?, user)
            .await
    }
    pub async fn master_public_key(&self, user: &str) -> Result<String> {
        UserId::parse(user).map_err(|_| Error::Invalid)?;
        self.read_identity(async |c| {
            let master = master_of(&self.query(c, user).await?, user)?;
            if user == self.user_id() && local_master(c).await? != master {
                return Err(Error::VerifiedUserChangedIdentity);
            }
            Ok(master)
        })
        .await
    }

    pub async fn set_display_name(&self, name: &str) -> Result<()> {
        self.with_client(async |c| {
            // Updating a profile can fan out membership events to every
            // joined room. A reconnect with the same name needs no write.
            let profile = self
                .matrix_json(c, &["profile", self.user_id(), "displayname"], None)
                .await?;
            if profile["displayname"].as_str() != Some(name) {
                c.account().set_display_name(Some(name)).await?;
            }
            Ok(())
        })
        .await
    }

    /// Publish for setup or explicit repair. Only a statement signed by the
    /// permanent signup identity can represent this account, even when the
    /// current session uses a different enrolled key.
    pub async fn publish_account_key(&self) -> Result<AccountKey> {
        // Keep profile I/O outside the runtime and SDK locks. On an explicit
        // rejection recheck the live master and existing statement from scratch.
        let mut rejected = None;
        loop {
            let (generation, token, master) = {
                let mut slot = self.runtime.write().await;
                self.refresh(rejected, &mut slot).await?;
                let running = slot.as_ref().ok_or(Error::Invalid)?;
                let c = &running.client;
                let _guard = c.encryption().spin_lock_store(Some(30000)).await?;
                (
                    running.generation,
                    c.access_token().ok_or(Error::Invalid)?,
                    local_master(c).await?,
                )
            };
            let own = AccountKey::new(self.account.clone(), master);
            match self.login.publish(&token, self.user_id(), &own).await {
                Err(Error::UnknownToken) if rejected.is_none() => rejected = Some(generation),
                result => return result.map(|()| own),
            }
        }
    }

    pub(crate) async fn repair_account_key(&self) {
        let mut repair = self.repair.lock().await;
        if repair.as_ref().is_some_and(|task| !task.is_finished()) {
            return;
        }
        let (login, runtime) = (self.login.clone(), self.runtime.clone());
        let (user, did) = (self.user_id.clone(), self.account.clone());
        // Never rotate credentials in a background task. Sample the current
        // session on each attempt and cancel the worker when the chat closes.
        *repair = Some(tokio_util::task::AbortOnDropHandle::new(tokio::spawn(
            async move {
                let mut delay = Duration::from_secs(1);
                loop {
                    let snapshot = async {
                        let state = runtime.read().await;
                        let c = &state.as_ref().ok_or(Error::Invalid)?.client;
                        let enc = c.encryption();
                        let _guard = enc.spin_lock_store(Some(30000)).await?;
                        if !enc
                            .cross_signing_status()
                            .await
                            .is_some_and(|s| s.is_complete())
                        {
                            return Ok(None);
                        }
                        let key = AccountKey::new(did.clone(), local_master(c).await?);
                        Result::Ok(Some((c.access_token().ok_or(Error::Invalid)?, key)))
                    }
                    .await;
                    let retry = match snapshot {
                        Ok(None) => return, // bootstrap schedules its own repair
                        Ok(Some((token, key))) => match login.publish(&token, &user, &key).await {
                            Ok(()) | Err(Error::VerifiedUserChangedIdentity) => return,
                            Err(Error::MatrixUnavailable(minimum)) => delay.max(minimum),
                            Err(_) => delay,
                        },
                        Err(_) => delay,
                    };
                    tokio::time::sleep(retry).await;
                    delay = (delay * 2).min(Duration::from_secs(60));
                }
            },
        )));
    }

    pub async fn invitation_sender(&self, room: &str) -> Result<String> {
        let id = RoomId::parse(room).map_err(|_| Error::Invalid)?;
        self.with_room_client(async |c| {
            Ok(c.get_room(&id)
                .ok_or(Error::Room)?
                .invite_details()
                .await?
                .inviter_id
                .to_string())
        })
        .await
    }

    /// None means absent or invalid. Network failures and changed keys
    /// are separate outcomes. Onboarding additionally pins the expected DID.
    pub async fn account_key(&self, user: &str) -> Result<Option<AccountKey>> {
        UserId::parse(user).map_err(|_| Error::Invalid)?;
        self.read_identity(async |c| {
            let profile = self.matrix_json(c, &["profile", user, FIELD], None).await?;
            let Some(key) = profile[FIELD]
                .as_str()
                .and_then(|s| signed_account(user, s))
            else {
                return Ok(None);
            };
            if user == self.user_id() {
                if key.did != self.account_id() {
                    return Ok(None);
                }
                if key.master != local_master(c).await? {
                    return Err(Error::VerifiedUserChangedIdentity);
                }
            }
            if master_of(&self.query(c, user).await?, user)? != key.master {
                return Err(Error::VerifiedUserChangedIdentity);
            }
            Ok(Some(key))
        })
        .await
    }

    pub async fn check_account_key(&self, user: &str, did: &str) -> Result<Option<String>> {
        Ok(self
            .account_key(user)
            .await?
            .filter(|a| a.did == did)
            .map(|a| a.master))
    }

    /// User acceptance applies to the precise identity shown in the UI.
    pub async fn accept_account_key(&self, user: &str, did: &str, expected: &str) -> Result<()> {
        if self.check_account_key(user, did).await?.as_deref() != Some(expected) {
            return Err(Error::VerifiedUserChangedIdentity);
        }
        self.verify_account_key(user, expected).await
    }

    pub(crate) async fn check_master(&self, c: &Client, user: &str, expected: &str) -> Result<()> {
        if user == self.user_id() || master_of(&self.query(c, user).await?, user)? != expected {
            return Err(Error::VerifiedUserChangedIdentity);
        }
        Ok(())
    }

    /// Require both the current keys/query response and the SDK's cryptographic
    /// validation. Never sign a different key that appeared during comparison.
    pub(crate) async fn pinned(
        &self,
        c: &Client,
        user: &str,
        expected: &str,
        sign: bool,
    ) -> Result<()> {
        let id = UserId::parse(user).map_err(|_| Error::Invalid)?;
        let encryption = c.encryption();
        let ((), identity) = tokio::try_join!(self.check_master(c, user, expected), async {
            encryption
                .request_user_identity(&id)
                .await?
                .ok_or(Error::Verification)
        })?;
        if identity
            .master_key()
            .get_first_key()
            .map(|k| k.to_base64())
            .as_deref()
            != Some(expected)
        {
            return Err(Error::VerifiedUserChangedIdentity);
        }
        if identity.is_verified() {
            return if sign {
                self.confirm_uploaded(c, user, expected, None).await
            } else {
                Ok(())
            };
        }
        if !sign {
            return Err(Error::Verification);
        }
        identity.verify().await.map_err(|err| match err {
            matrix_sdk::encryption::identities::ManualVerifyError::Http(e) => {
                Error::Matrix(e.into())
            }
            _ => Error::Verification,
        })?;
        let (updated, ()) = tokio::try_join!(
            async {
                encryption
                    .request_user_identity(&id)
                    .await?
                    .ok_or(Error::Verification)
            },
            self.confirm_uploaded(c, user, expected, None),
        )?;
        if !updated.is_verified()
            || updated
                .master_key()
                .get_first_key()
                .map(|k| k.to_base64())
                .as_deref()
                != Some(expected)
        {
            return Err(Error::Verification);
        }
        Ok(())
    }

    // The SDK's manual verification API discards the HTTP 200 response body.
    // Read back the signed object, then require an explicit successful receipt
    // for that same signature. Never accept local trust alone as proof of upload.
    async fn confirm_uploaded(
        &self,
        c: &Client,
        user: &str,
        master: &str,
        device: Option<&str>,
    ) -> Result<()> {
        let own = self.user_id();
        let data = if device.is_some() {
            self.query(c, user).await?
        } else {
            let data = self
                .matrix_json(
                    c,
                    &["keys", "query"],
                    Some(json!({"device_keys":{(user):[],(own):[]}})),
                )
                .await?;
            accepted(&data)?;
            data
        };
        if master_of(&data, user)? != master {
            return Err(Error::VerifiedUserChangedIdentity);
        }
        let (id, object) = match device {
            Some(id) => (id, &data["device_keys"][user][id]),
            None => (master, &data["master_keys"][user]),
        };
        let mut signed = object.clone();
        let signing = if device.is_some() {
            &data["self_signing_keys"][own]
        } else {
            &data["user_signing_keys"][own]
        };
        let kid = signing["keys"]
            .as_object()
            .and_then(|keys| keys.keys().next())
            .ok_or(Error::Verification)?;
        let sig = signed["signatures"][own][kid]
            .as_str()
            .ok_or(Error::Verification)?;
        signed["signatures"] = json!({(own):{(kid):sig}});
        signed
            .as_object_mut()
            .ok_or(Error::Verification)?
            .remove("unsigned");
        let response = self
            .matrix_json(
                c,
                &["keys", "signatures", "upload"],
                Some(json!({(user):{(id):signed}})),
            )
            .await?;
        accepted(&response)
    }

    pub async fn verify_account_key(&self, user: &str, expected: &str) -> Result<()> {
        self.with_client(async |c| self.pinned(c, user, expected, true).await)
            .await
    }
    pub async fn require_account_key(&self, user: &str, expected: &str) -> Result<()> {
        self.read_identity(async |c| self.pinned(c, user, expected, false).await)
            .await
    }

    // MAS can remove the public device record while the SDK still has the
    // original account, sessions and signed device document. Use the public
    // document and the normal Matrix endpoints. Never replace a different key.
    pub(crate) async fn republish_device(&self, c: &Client) -> Result<()> {
        let enc = c.encryption();
        let user = self.user_id();
        let id = self.device_id();
        let remote = self.query(c, user).await?;
        let current = device_in_query(&remote, user, id)?;
        let ed = enc.ed25519_key().await.ok_or(Error::Storage)?;
        let curve = enc
            .curve25519_key()
            .await
            .ok_or(Error::Storage)?
            .to_base64();
        let matches_device = |d: &Value| {
            d["device_id"] == id
                && d["user_id"] == user
                && d["keys"][format!("ed25519:{id}")] == ed
                && d["keys"][format!("curve25519:{id}")] == curve
        };
        if current.is_some_and(|d| !matches_device(d)) {
            return Err(Error::DeviceKeysChanged);
        }
        let Some(device) = enc.get_own_device().await.map_err(|_| Error::Storage)? else {
            // The first sign-in may have been interrupted before the
            // SDK finished initializing its device.
            if !enc
                .cross_signing_status()
                .await
                .is_some_and(|s| s.is_complete())
            {
                return Ok(());
            }
            return Err(Error::Storage);
        };
        let doc = device.as_device_keys();
        let mut signed = serde_json::to_value(doc).map_err(|_| Error::Verification)?;
        if !matches_device(&signed) {
            return Err(Error::DeviceKeysChanged);
        }
        let complete = enc
            .cross_signing_status()
            .await
            .is_some_and(|s| s.is_complete());
        if complete && master_of(&remote, user)? != local_master(c).await? {
            return Err(Error::DeviceKeysChanged);
        }
        if current.is_none() {
            doc.check_self_signature()
                .map_err(|_| Error::Verification)?;
            signed
                .as_object_mut()
                .ok_or(Error::Verification)?
                .remove("unsigned");
            self.matrix_json(c, &["keys", "upload"], Some(json!({"device_keys":signed})))
                .await?;
        }
        // A sync refreshes the server's one-time key count and lets the SDK
        // replenish the pool using private keys in its own crypto store.
        c.sync_once(matrix_sdk::config::SyncSettings::default().timeout(Duration::ZERO))
            .await?;
        if complete {
            self.complete_signing(c).await?;
        }
        let check = self.query(c, user).await?;
        let published =
            device_in_query(&check, user, id)?.ok_or(Error::MatrixUnavailable(Duration::ZERO))?;
        if !matches_device(published) {
            return Err(Error::DeviceKeysChanged);
        }
        let counts = self
            .matrix_json(c, &["keys", "upload"], Some(json!({})))
            .await?;
        if counts["one_time_key_counts"]["signed_curve25519"]
            .as_u64()
            .unwrap_or(0)
            == 0
        {
            return Err(Error::MatrixUnavailable(Duration::ZERO));
        }
        Ok(())
    }

    pub(crate) async fn complete_signing(&self, c: &Client) -> Result<()> {
        let enc = c.encryption();
        let me = c.user_id().ok_or(Error::Invalid)?;
        let remote = self.query(c, me.as_str()).await?;
        let existing = remote["master_keys"].get(me.as_str()).is_some();
        if !existing {
            // false in OlmMachine::bootstrap_cross_signing reuses an existing
            // private identity after an interrupted upload.
            enc.bootstrap_cross_signing(None).await?;
        }
        let identity = enc
            .request_user_identity(me)
            .await?
            .ok_or(Error::Verification)?;
        let master = identity
            .master_key()
            .get_first_key()
            .ok_or(Error::Verification)?
            .to_base64();
        if !identity.is_verified()
            || !enc
                .cross_signing_status()
                .await
                .is_some_and(|s| s.is_complete())
        {
            return Err(Error::Verification);
        }
        let device = enc
            .get_own_device()
            .await
            .map_err(|_| Error::Verification)?
            .ok_or(Error::Verification)?;
        if existing && !device.is_cross_signed_by_owner() {
            device.verify().await.map_err(|_| Error::Verification)?;
            enc.request_user_identity(me).await?;
        }
        if !enc
            .get_own_device()
            .await
            .map_err(|_| Error::Verification)?
            .is_some_and(|d| d.is_cross_signed_by_owner())
        {
            return Err(Error::Verification);
        }
        self.confirm_uploaded(c, me.as_str(), &master, Some(self.device_id()))
            .await
    }
}

impl Chat {
    pub async fn invite_again(&self, room: &str, peer: &str) -> Result<()> {
        let room = RoomId::parse(room).map_err(|_| Error::Invalid)?;
        let user = UserId::parse(peer).map_err(|_| Error::Invalid)?;
        self.with_client(async |c| {
            c.get_room(&room)
                .ok_or(Error::Room)?
                .invite_user_by_id(&user)
                .await?;
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer as _, SigningKey};

    #[test]
    fn display_only_code_fixture_and_reference_bit_stream() {
        let fixture = "did:jwk:eyJjcnYiOiJQLTI1NiIsImt0eSI6IkVDIiwieCI6Il9jaXRlWVViMW5lQUE5eU5wNm85RmVkS1Q5WW9XZnUxLXZzM0xGWHg0WEkiLCJ5IjoiU3JoSGNYM3FBV29OQTcyMHVoSm9jOC00Wl9jZkp2T2piS2lSX1VFeXVkMCJ9";
        assert_eq!(short_code(fixture), "JR4R-4J2H-CQVW");
        let mut vectors = String::new();
        for i in 0..1002 {
            let did = if i == 0 {
                fixture.to_owned()
            } else {
                let seed = if i == 1 { [13; 32] } else { rand::random() };
                PublicKey::Ed25519(SigningKey::from_bytes(&seed).verifying_key()).canonical_did()
            };
            let bits: String = Sha256::digest(did.as_bytes())[..8]
                .iter()
                .map(|n| format!("{n:08b}"))
                .collect();
            let expected: String = bits.as_bytes()[..60]
                .chunks(5)
                .map(|s| {
                    let n = usize::from_str_radix(std::str::from_utf8(s).unwrap(), 2).unwrap();
                    b"0123456789ABCDEFGHJKMNPQRSTVWXYZ"[n] as char
                })
                .collect();
            let code = short_code(&did);
            assert_eq!(code.replace('-', ""), expected);
            vectors.push_str(&format!("{did} {code}\n"));
        }
        if let Some(path) = std::env::var_os("DID_CHAT_CODE_VECTORS") {
            std::fs::write(path, vectors).unwrap();
        }
    }
    #[test]
    fn binds_statement_type_algorithm_subject_and_key() {
        let key = SigningKey::from_bytes(&[13; 32]);
        let did = PublicKey::Ed25519(key.verifying_key()).canonical_did();
        let user = "@agent:example.org";
        let master = B64.encode([4; 32]);
        let payload =
            URL.encode(json!({"iss":did,"sub":user,"matrix_master_public_key":master}).to_string());
        for (header, expected) in [
            (json!({"alg":"EdDSA","typ":TYPE}), true),
            (json!({"alg":"EdDSA","typ":"JWT"}), false),
            (json!({"alg":"ES256","typ":TYPE}), false),
            (json!({"alg":"EdDSA","typ":TYPE,"kid":did}), false),
        ] {
            let input = format!("{}.{payload}", URL.encode(header.to_string()));
            let jws = format!(
                "{}.{}",
                input,
                URL.encode(key.sign(input.as_bytes()).to_bytes())
            );
            assert_eq!(check_statement(&did, user, &master, &jws), expected);
            assert!(!check_statement(&did, user, &B64.encode([5; 32]), &jws));
            assert!(!check_statement(&did, "@other:example.org", &master, &jws));
            assert!(!check_statement(&did, user, &master, &format!("{jws}x")));
        }
        for payload in [
            json!({"sub":user,"matrix_master_public_key":master}),
            json!({"iss":did,"sub":user,"matrix_master_public_key":master,"extra":true}),
            json!({"iss":format!("{did}="),"sub":user,"matrix_master_public_key":master}),
            json!({"iss":did,"sub":user}),
            json!({"iss":did,"matrix_master_public_key":master}),
        ] {
            let input = format!(
                "{}.{}",
                URL.encode(json!({"alg":"EdDSA","typ":TYPE}).to_string()),
                URL.encode(payload.to_string())
            );
            let compact = format!(
                "{}.{}",
                input,
                URL.encode(key.sign(input.as_bytes()).to_bytes())
            );
            assert!(signed_account(user, &compact).is_none());
        }
        let p = p256::ecdsa::SigningKey::from_slice(&[42; 32]).unwrap();
        let did = PublicKey::P256(*p.verifying_key()).canonical_did();
        let payload =
            URL.encode(json!({"iss":did,"sub":user,"matrix_master_public_key":master}).to_string());
        let input = format!(
            "{}.{payload}",
            URL.encode(json!({"alg":"ES256","typ":TYPE}).to_string())
        );
        let sig: p256::ecdsa::Signature = p.sign(input.as_bytes());
        let jws = format!("{input}.{}", URL.encode(sig.to_bytes()));
        assert!(check_statement(&did, user, &master, &jws));
        assert!(!check_statement(&did, user, &master, "not.a.statement"));
    }
    #[test]
    fn partial_upload_fails_closed() {
        assert!(accepted(&json!({"failures":{}})).is_ok());
        for failed in [
            json!({"@user:example.org":{"device":{"errcode":"M_INVALID_SIGNATURE"}}}),
            json!({"unknown":{}}),
            json!(null),
        ] {
            assert!(accepted(&json!({"failures":failed})).is_err())
        }
    }
}
