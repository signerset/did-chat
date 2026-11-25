//! The selected Matrix personal-session integration. The provider owns these credentials.
use async_trait::async_trait;
use did_login::integration::*;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use rand::{RngCore, rngs::OsRng};
use reqwest::{Client, Method, Response, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    env, fs,
    path::PathBuf,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Mutex;
use url::Url;
type Failure = ServiceError;
const RESET: ExtensionRoute = ExtensionRoute {
    path: "/did-root-auth/v1/cross-signing/allow-reset",
    request_type: "AllowCrossSigningResetRequest",
};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub profile: String,
    pub server_name: String,
    pub mas_issuer: Url,
    pub mas_token_endpoint: Url,
    pub mas_admin: Url,
    pub synapse_admin: Url,
    pub mas_client_id: String,
    pub mas_signing_key: PathBuf,
    pub mas_kid: String,
    pub synapse_credential_file: PathBuf,
    pub ca_file: Option<PathBuf>,
    pub discovery_namespace: String,
}
pub struct MatrixIntegration {
    config: Config,
    http: Client,
    signing_key: EncodingKey,
    access: Mutex<Option<(Instant, String)>>,
}
fn segment<'a>(v: &'a Value, key: &str) -> Result<&'a str, Failure> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(Failure::Unavailable)
}
fn status(code: StatusCode) -> Failure {
    match code.as_u16() {
        404 => Failure::Missing,
        409 => Failure::Conflict,
        400 | 422 => Failure::Unsupported,
        _ => Failure::Unavailable,
    }
}
fn append(base: &Url, parts: &[&str]) -> Result<Url, Failure> {
    let mut u = base.clone();
    {
        let mut path = u.path_segments_mut().map_err(|_| Failure::Unavailable)?;
        path.pop_if_empty();
        for item in parts {
            path.push(item);
        }
    }
    Ok(u)
}
fn localpart(name: &str) -> Result<&str, Failure> {
    if name.is_empty()
        || name.len() > 200
        || name.starts_with('_')
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".=-_/+".contains(&b))
    {
        return Err(Failure::Unsupported);
    }
    Ok(name)
}
fn clock() -> Result<i64, Failure> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .map_err(|_| Failure::Unavailable)
}
fn unique() -> String {
    let mut bytes = [0; 16];
    OsRng.fill_bytes(&mut bytes);
    format!("{:032x}", u128::from_be_bytes(bytes))
}
impl MatrixIntegration {
    pub fn from_environment() -> Result<Self, &'static str> {
        let file = env::var_os("DID_CHAT_INTEGRATION_CONFIG")
            .ok_or("Matrix integration configuration required")?;
        let raw = fs::read(file).map_err(|_| "cannot read Matrix integration configuration")?;
        let config: Config =
            serde_json::from_slice(&raw).map_err(|_| "invalid Matrix integration configuration")?;
        Self::new(config)
    }
    pub fn new(config: Config) -> Result<Self, &'static str> {
        if config.profile != "personal_sessions"
            || config.server_name.is_empty()
            || config.discovery_namespace.is_empty()
            || config.mas_client_id.is_empty()
            || config.mas_kid.is_empty()
        {
            return Err("expected full personal_sessions profile");
        }
        if config.mas_issuer.scheme() != "https"
            || config.mas_token_endpoint.origin() != config.mas_issuer.origin()
            || [
                &config.mas_issuer,
                &config.mas_token_endpoint,
                &config.mas_admin,
                &config.synapse_admin,
            ]
            .iter()
            .any(|u| {
                u.host().is_none()
                    || !matches!(u.scheme(), "http" | "https")
                    || !u.username().is_empty()
                    || u.password().is_some()
                    || u.query().is_some()
                    || u.fragment().is_some()
            })
        {
            return Err("invalid Matrix endpoint configuration");
        }
        let mut builder = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10));
        if let Some(path) = &config.ca_file {
            let pem = fs::read(path).map_err(|_| "cannot read local CA")?;
            builder = builder.tls_certs_merge([
                reqwest::Certificate::from_pem(&pem).map_err(|_| "invalid local CA")?
            ]);
        }
        let pem =
            fs::read(&config.mas_signing_key).map_err(|_| "cannot read MAS client signing key")?;
        let signing_key =
            EncodingKey::from_ec_pem(&pem).map_err(|_| "invalid MAS client signing key")?;
        Ok(Self {
            config,
            http: builder.build().map_err(|_| "invalid Matrix transport")?,
            signing_key,
            access: Mutex::new(None),
        })
    }
    async fn admin_token(&self) -> Result<String, Failure> {
        let mut access = self.access.lock().await;
        if let Some((until, token)) = &*access
            && Instant::now() < *until
        {
            return Ok(token.clone());
        }
        let now = clock()?;
        let mut h = Header::new(Algorithm::ES256);
        h.kid = Some(self.config.mas_kid.clone());
        h.typ = Some("client-authentication+jwt".into());
        let claims = json!({"iss":self.config.mas_client_id,"sub":self.config.mas_client_id,"aud":self.config.mas_issuer.as_str().trim_end_matches('/'),"iat":now,"exp":now+60,"jti":unique()});
        let assertion = jsonwebtoken::encode(&h, &claims, &self.signing_key)
            .map_err(|_| Failure::Unavailable)?;
        let form = [
            ("grant_type", "client_credentials"),
            ("scope", "urn:mas:admin"),
            ("client_id", self.config.mas_client_id.as_str()),
            (
                "client_assertion_type",
                "urn:ietf:params:oauth:client-assertion-type:jwt-bearer",
            ),
            ("client_assertion", &assertion),
        ];
        let response = self
            .http
            .post(self.config.mas_token_endpoint.clone())
            .form(&form)
            .send()
            .await
            .map_err(|_| Failure::Unavailable)?;
        if !response.status().is_success() {
            return Err(Failure::Unavailable);
        }
        let data: Value = response.json().await.map_err(|_| Failure::Unavailable)?;
        let token = segment(&data, "access_token")?.to_owned();
        let lifetime = data["expires_in"]
            .as_u64()
            .unwrap_or(60)
            .clamp(1, 3600)
            .saturating_sub(5);
        *access = Some((
            Instant::now() + Duration::from_secs(lifetime),
            token.clone(),
        ));
        Ok(token)
    }
    async fn mas(
        &self,
        method: Method,
        parts: &[&str],
        query: &[(&str, &str)],
        body: Option<Value>,
    ) -> Result<Value, Failure> {
        let url = append(&self.config.mas_admin, parts)?;
        let mut req = self
            .http
            .request(method, url)
            .bearer_auth(self.admin_token().await?)
            .query(query);
        if let Some(body) = body {
            req = req.json(&body);
        }
        let reply = req.send().await.map_err(|_| Failure::Unavailable)?;
        if !reply.status().is_success() {
            if reply.status() == StatusCode::UNAUTHORIZED {
                *self.access.lock().await = None;
            }
            return Err(status(reply.status()));
        }
        if reply.status() == StatusCode::NO_CONTENT {
            return Ok(Value::Null);
        }
        let data: Value = reply.json().await.map_err(|_| Failure::Unavailable)?;
        data.get("data").cloned().ok_or(Failure::Unavailable)
    }
    async fn lookup(&self, name: &str) -> Result<Value, Failure> {
        self.mas(
            Method::GET,
            &["users", "by-username", localpart(name)?],
            &[],
            None,
        )
        .await
    }
    fn user(&self, name: &str) -> ServiceUser {
        ServiceUser(format!("@{}:{}", name, self.config.server_name))
    }
    fn name<'a>(&self, user: &'a ServiceUser) -> Result<&'a str, Failure> {
        let (name, server) = user
            .0
            .strip_prefix('@')
            .and_then(|s| s.split_once(':'))
            .ok_or(Failure::Conflict)?;
        if server != self.config.server_name {
            return Err(Failure::Conflict);
        }
        localpart(name)
    }
    async fn actor(&self, user: &ServiceUser) -> Result<String, Failure> {
        Ok(segment(&self.lookup(self.name(user)?).await?, "id")?.into())
    }
    fn credential(data: &Value, ttl: u32) -> Result<Credential, Failure> {
        let attr = &data["attributes"];
        let mut devices = segment(attr, "scope")?
            .split_ascii_whitespace()
            .filter_map(|s| s.strip_prefix("urn:matrix:client:device:"));
        let device = devices
            .next()
            .filter(|s| !s.is_empty())
            .ok_or(Failure::Conflict)?;
        if devices.next().is_some() {
            return Err(Failure::Conflict);
        }
        Ok(Credential {
            session: SessionId(segment(data, "id")?.into()),
            device: DeviceId(device.into()),
            token: segment(attr, "access_token")?.into(),
            expires_in: ttl,
        })
    }
    async fn synapse(
        &self,
        method: Method,
        parts: &[&str],
        body: Option<Value>,
    ) -> Result<Response, Failure> {
        let secret = fs::read_to_string(&self.config.synapse_credential_file)
            .map_err(|_| Failure::Unavailable)?;
        let mut req = self
            .http
            .request(method, append(&self.config.synapse_admin, parts)?)
            .bearer_auth(secret.trim_end());
        if let Some(body) = body {
            req = req.json(&body);
        }
        let reply = req.send().await.map_err(|_| Failure::Unavailable)?;
        if reply.status().is_success() {
            Ok(reply)
        } else {
            Err(status(reply.status()))
        }
    }
    /// Local/operator bootstrap. The new dedicated service user has no device sign-in.
    pub async fn bootstrap_operator(&self) -> Result<(), Failure> {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        if self.config.synapse_credential_file.exists() {
            return Err(Failure::Conflict);
        }
        let username = format!("didchat-admin-{}", unique());
        let user = self
            .mas(
                Method::POST,
                &["users"],
                &[],
                Some(json!({"username":username})),
            )
            .await?;
        let session=self.mas(Method::POST,&["personal-sessions"],&[],Some(json!({"actor_user_id":segment(&user,"id")?,"scope":"urn:matrix:client:api:* urn:synapse:admin:*","expires_in":86400,"human_name":"Disposable did-chat operator"}))).await?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&self.config.synapse_credential_file)
            .map_err(|_| Failure::Unavailable)?;
        file.write_all(segment(&session["attributes"], "access_token")?.as_bytes())
            .map_err(|_| Failure::Unavailable)?;
        file.sync_all().map_err(|_| Failure::Unavailable)
    }
}
#[async_trait]
impl Integration for MatrixIntegration {
    fn rejects_locked_tokens(&self) -> bool {
        false
    }
    async fn find_user(&self, name: &str) -> Result<Option<ServiceUser>, Failure> {
        match self.lookup(name).await {
            Ok(v) if v["attributes"]["username"] == name => Ok(Some(self.user(name))),
            Ok(_) => Err(Failure::Conflict),
            Err(Failure::Missing) => Ok(None),
            Err(e) => Err(e),
        }
    }
    async fn create_user(&self, name: &str) -> Result<ServiceUser, Failure> {
        if let Some(user) = self.find_user(name).await? {
            return Ok(user);
        }
        match self
            .mas(
                Method::POST,
                &["users"],
                &[],
                Some(json!({"username":name})),
            )
            .await
        {
            Ok(_) => Ok(self.user(name)),
            Err(Failure::Conflict) => self.find_user(name).await?.ok_or(Failure::Conflict),
            Err(e) => Err(e),
        }
    }
    async fn user_state(&self, user: &ServiceUser) -> Result<AccountState, Failure> {
        let data = self.lookup(self.name(user)?).await?;
        let attr = &data["attributes"];
        if !attr.is_object() {
            return Err(Failure::Unavailable);
        }
        Ok(if !attr["deactivated_at"].is_null() {
            AccountState::Deactivated
        } else if !attr["locked_at"].is_null() {
            AccountState::Locked
        } else {
            AccountState::Active
        })
    }
    async fn set_state(&self, user: &ServiceUser, state: AccountState) -> Result<(), Failure> {
        let current = self.user_state(user).await?;
        if current == state {
            return Ok(());
        }
        if current == AccountState::Deactivated {
            return Err(Failure::Conflict);
        }
        let action = match state {
            AccountState::Active => "unlock",
            AccountState::Locked => "lock",
            AccountState::Deactivated => "deactivate",
        };
        self.mas(
            Method::POST,
            &["users", &self.actor(user).await?, action],
            &[],
            Some(json!({})),
        )
        .await?;
        Ok(())
    }
    async fn find_session(
        &self,
        user: &ServiceUser,
        device: &DeviceId,
    ) -> Result<Option<SessionId>, Failure> {
        let actor = self.actor(user).await?;
        let scope = format!("urn:matrix:client:device:{}", device.0);
        let data = self
            .mas(
                Method::GET,
                &["personal-sessions"],
                &[
                    ("filter[actor_user]", &actor),
                    ("filter[scope]", &scope),
                    ("filter[status]", "active"),
                    ("page[first]", "2"),
                ],
                None,
            )
            .await?;
        match data.as_array().map(Vec::as_slice) {
            Some([]) => Ok(None),
            Some([s])
                if segment(&s["attributes"], "scope")?
                    .split_ascii_whitespace()
                    .any(|v| v == scope) =>
            {
                Ok(Some(SessionId(segment(s, "id")?.into())))
            }
            _ => Err(Failure::Conflict),
        }
    }
    async fn create_session(
        &self,
        user: &ServiceUser,
        device: &DeviceId,
        ttl: u32,
    ) -> Result<Credential, Failure> {
        if device.0.is_empty() || device.0.chars().any(char::is_whitespace) || ttl == 0 {
            return Err(Failure::Unsupported);
        }
        if let Some(existing) = self.find_session(user, device).await? {
            return self.regenerate(&existing, ttl).await;
        }
        let data=self.mas(Method::POST,&["personal-sessions"],&[],Some(json!({"actor_user_id":self.actor(user).await?,"scope":format!("urn:matrix:client:api:* urn:matrix:client:device:{}",device.0),"expires_in":ttl,"human_name":"did-chat device"}))).await?;
        let session = Self::credential(&data, ttl)?;
        if session.device != *device {
            return Err(Failure::Conflict);
        }
        Ok(session)
    }
    async fn regenerate(&self, session: &SessionId, ttl: u32) -> Result<Credential, Failure> {
        let data = self
            .mas(
                Method::POST,
                &["personal-sessions", &session.0, "regenerate"],
                &[],
                Some(json!({"expires_in":ttl})),
            )
            .await?;
        let cred = Self::credential(&data, ttl)?;
        if cred.session != *session {
            return Err(Failure::Conflict);
        }
        Ok(cred)
    }
    async fn revoke(&self, session: &SessionId) -> Result<(), Failure> {
        let path = ["personal-sessions", &session.0, "revoke"];
        match self.mas(Method::POST, &path, &[], Some(json!({}))).await {
            Ok(_) | Err(Failure::Missing) => Ok(()),
            Err(Failure::Conflict) => {
                let s = self.mas(Method::GET, &path[..2], &[], None).await?;
                if !s["attributes"]["revoked_at"].is_null() {
                    Ok(())
                } else {
                    Err(Failure::Conflict)
                }
            }
            Err(e) => Err(e),
        }
    }
    async fn remove_device(&self, user: &ServiceUser, device: &DeviceId) -> Result<(), Failure> {
        match self
            .synapse(
                Method::DELETE,
                &["v2", "users", &user.0, "devices", &device.0],
                Some(json!({})),
            )
            .await
        {
            Ok(_) | Err(Failure::Missing) => Ok(()),
            Err(e) => Err(e),
        }
    }
    fn extension_routes(&self) -> &[ExtensionRoute] {
        &[RESET]
    }
    fn discovery(&self, base_url: &str) -> Option<Value> {
        Some(
            json!({format!("{}.did_login",self.config.discovery_namespace):{"base_url":base_url,"mode":"personal_sessions"}}),
        )
    }
    async fn invoke(
        &self,
        route: &ExtensionRoute,
        user: &ServiceUser,
        _device: &DeviceId,
        _body: &Value,
    ) -> Result<Value, Failure> {
        if route.path != RESET.path || route.request_type != RESET.request_type {
            return Err(Failure::Unsupported);
        }
        let response = self
            .synapse(
                Method::POST,
                &[
                    "v1",
                    "users",
                    &user.0,
                    "_allow_cross_signing_replacement_without_uia",
                ],
                Some(json!({})),
            )
            .await?;
        let v: Value = response.json().await.map_err(|_| Failure::Unavailable)?;
        let expiry = v["updatable_without_uia_before_ms"]
            .as_i64()
            .ok_or(Failure::Unavailable)?;
        Ok(json!({"updatable_without_uia_before_ms":expiry}))
    }
}

#[cfg(feature = "conformance")]
mod observe;
