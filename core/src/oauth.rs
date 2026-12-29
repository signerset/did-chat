//! One native MAS client per deployment, with a durable rotating token pair.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use did_login_client::{Callback, ResponseMode, SignInStep};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) const NATIVE: &str = "01J00000000000000000000003";
fn random() -> Result<String> {
    Ok(URL_SAFE_NO_PAD.encode(random_bytes::<32>()?))
}
fn now() -> Result<i64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| did_login_client::Error::InvalidConfiguration)?
        .as_secs() as i64)
}
/// Tracks just the exchange of a rotating credential through its durable
/// replacement. Checking the cache or waiting for oauth.lock earns no grace.
#[derive(Clone)]
pub struct RefreshDeadline {
    end: tokio::time::Instant,
    exchange: Arc<Mutex<()>>,
}
impl RefreshDeadline {
    pub fn new(end: tokio::time::Instant) -> Self {
        Self {
            end,
            exchange: Arc::default(),
        }
    }

    pub fn end(&self) -> tokio::time::Instant {
        self.end
    }

    pub fn in_flight(&self) -> bool {
        self.exchange.try_lock().is_err()
    }

    fn check(&self) -> Result<()> {
        if tokio::time::Instant::now() >= self.end {
            return Err(Error::DeadlineReached);
        }
        Ok(())
    }
}

pub(crate) struct Session {
    pub user_id: String,
    pub device_id: String,
    pub access_token: String,
    pub refresh_token: String,
    expires: i64,
    pub generation: i64,
}
pub(crate) struct Mas {
    issuer: Url,
    authorize: Url,
    token: Url,
}
impl Mas {
    pub(crate) async fn discover(http: &reqwest::Client, home: &Url) -> Result<Self> {
        let doc = DiscoveryDocument::fetch(
            http,
            home.join("/_matrix/client/v1/auth_metadata")
                .map_err(|_| Error::Discovery)?,
        )
        .await?;
        let field = |key: &str| doc.https_field(key, &doc.value[key]);
        let this = Self {
            issuer: field("issuer")?,
            authorize: field("authorization_endpoint")?,
            token: field("token_endpoint")?,
        };
        if [this.authorize.origin(), this.token.origin()]
            .iter()
            .any(|v| *v != this.issuer.origin())
        {
            return Err(doc.invalid(
                "MAS authorization or token endpoint has a different origin from its issuer".into(),
            ));
        }
        Ok(this)
    }
}

impl Login {
    async fn fresh(&self, account: &str, device: &str) -> Result<Value> {
        let state = random()?;
        let verifier = random()?;
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let scope = format!("openid urn:matrix:client:api:* urn:matrix:client:device:{device}");
        let callback_url = self
            .mas
            .issuer
            .join("/native/callback")
            .map_err(|_| Error::Discovery)?;
        let redirect_uri = callback_url.as_str();
        let mut start = self.mas.authorize.clone();
        start.query_pairs_mut().extend_pairs([
            ("response_type", "code"),
            ("response_mode", "fragment"),
            ("client_id", NATIVE),
            ("scope", &scope),
            ("state", &state),
            ("redirect_uri", redirect_uri),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ]);
        let callback = Callback::new(redirect_uri, &state, ResponseMode::Fragment)?;
        let page = match self
            .device
            .sign_in_to_page(account, start.as_str(), &self.upstream, &callback)
            .await
        {
            Ok(SignInStep::Page(page)) => page,
            Err(did_login_client::Error::BrowserRequired) | Ok(SignInStep::Complete(_)) => {
                return Err(Error::UnexpectedPage);
            }
            Err(e) => return Err(e.into()),
        };
        let csrf = super::consent::csrf(
            &self.mas.issuer,
            &page.first_redirect,
            &page.url,
            &page.html,
            redirect_uri,
            &state,
        )?;
        let done = match page.submit(&[("csrf", &csrf)]).await {
            Err(did_login_client::Error::BrowserRequired) => return Err(Error::UnexpectedPage),
            result => result?,
        };
        if done
            .parameters
            .get("iss")
            .is_some_and(|v| v != self.mas.issuer.as_str())
        {
            return Err(Error::Discovery);
        }
        if let Some(code) = done.parameters.get("error") {
            return Err(did_login_client::Error::Http(SignInFailure::oauth(code)).into());
        }
        let code = done.parameters.get("code").ok_or(Error::Invalid)?;
        let response = self
            .http
            .post(self.mas.token.clone())
            .form(&[
                ("grant_type", "authorization_code"),
                ("client_id", NATIVE),
                ("code_verifier", &verifier),
                ("redirect_uri", redirect_uri),
                ("code", code),
            ])
            .send()
            .await?;
        Ok(service_document(response).await?)
    }
    pub(crate) async fn current(
        &self,
        account: &str,
        rejected: Option<i64>,
        margin: i64,
    ) -> Result<Session> {
        // OS releases this per-store lock on process death, including between rotation and persistence.
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.directory.join("oauth.lock"))
            .map_err(|_| Error::Storage)?;
        tokio::time::timeout(Duration::from_secs(90), async {
            loop {
                match file.try_lock() {
                    Ok(()) => return Ok(()),
                    Err(std::fs::TryLockError::WouldBlock) => {
                        tokio::time::sleep(Duration::from_millis(80)).await
                    }
                    Err(_) => return Err(Error::Storage),
                }
            }
        })
        .await
        .map_err(|_| Error::Storage)??;
        self.check_account(account)?;
        let db = account_store(&self.directory)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS oauth_session(
                singleton INTEGER PRIMARY KEY CHECK(singleton=1), issuer TEXT NOT NULL,
                account TEXT NOT NULL, user_id TEXT NOT NULL, device_id TEXT NOT NULL,
                access TEXT NOT NULL, refresh TEXT NOT NULL, expires INTEGER NOT NULL,
                generation INTEGER NOT NULL)",
        )
        .map_err(|_| Error::Storage)?;
        // Upgrades can have a valid token for a device whose public keys
        // disappeared before this client learned to check them. Migrate once,
        // atomically, under oauth.lock, so even those sessions are checked.
        if !db
            .table_exists(None, "device_publication")
            .map_err(|_| Error::Storage)?
        {
            db.execute_batch("BEGIN IMMEDIATE;
                CREATE TABLE device_publication(id INTEGER PRIMARY KEY CHECK(id=1), generation INTEGER NOT NULL);
                INSERT INTO device_publication SELECT singleton,generation FROM oauth_session;
                COMMIT;").map_err(|_| Error::Storage)?;
        }
        let prev = db
            .query_row(
                "SELECT issuer, account, user_id, device_id, access, refresh, expires, generation
             FROM oauth_session WHERE singleton=1",
                [],
                |row| {
                    let session = Session {
                        user_id: row.get(2)?,
                        device_id: row.get(3)?,
                        access_token: row.get(4)?,
                        refresh_token: row.get(5)?,
                        expires: row.get(6)?,
                        generation: row.get(7)?,
                    };
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, session))
                },
            )
            .optional()
            .map_err(|_| Error::Storage)?;
        let previous = match prev {
            Some((issuer, stored, v))
                if issuer == self.mas.issuer.as_str() && stored == account =>
            {
                Some(v)
            }
            None => None,
            _ => return Err(Error::Discovery),
        };
        if let Some(v) = &previous
            && v.expires > now()? + margin
            && rejected != Some(v.generation)
        {
            return Ok(previous.unwrap());
        }
        let device =
            format!("D{:X}", Sha256::digest(self.device.did().as_bytes()))[..24].to_owned();
        if let Some(v) = &previous {
            let _exchange = if let Some(deadline) = &self.refresh_deadline {
                let guard = deadline.exchange.lock().await;
                deadline.check()?;
                Some(guard)
            } else {
                None
            };
            let res = self
                .http
                .post(self.mas.token.clone())
                .form(&[
                    ("grant_type", "refresh_token"),
                    ("client_id", NATIVE),
                    ("refresh_token", &v.refresh_token),
                ])
                .send()
                .await?;
            match service_document(res).await {
                Ok(body) => {
                    let session = self
                        .save_tokens(db, account, &device, Some(v), body)
                        .await?;
                    if let Some(deadline) = &self.refresh_deadline {
                        // Stop before rebuilding an SDK client or starting another read.
                        deadline.check()?;
                    }
                    return Ok(session);
                }
                Err(did_login_client::Error::Http(failure))
                    if failure.http_status == Some(400)
                        && failure.code.as_deref() == Some("invalid_grant") =>
                {
                    // Fresh authorization is a separate operation. A rejected
                    // renewal at expiry cannot establish a healthy quiet result.
                    if self
                        .refresh_deadline
                        .as_ref()
                        .is_some_and(|d| tokio::time::Instant::now() >= d.end)
                    {
                        return Err(did_login_client::Error::Http(failure).into());
                    }
                    // Start a fresh authorization on this device.
                }
                Err(error) => return Err(error.into()),
            }
        }
        if let Some(deadline) = &self.refresh_deadline {
            deadline.check()?;
        }
        let data = self.fresh(account, &device).await?;
        // Persist the obligation before the new session. A kill during
        // publication must not make a cached token skip the check on restart.
        db.execute(
            "INSERT OR REPLACE INTO device_publication VALUES(1,?1)",
            [previous.as_ref().map_or(1, |s| s.generation + 1)],
        )
        .map_err(|_| Error::Storage)?;
        self.save_tokens(db, account, &device, previous.as_ref(), data)
            .await
    }

    async fn save_tokens(
        &self,
        db: Connection,
        account: &str,
        device: &str,
        previous: Option<&Session>,
        data: Value,
    ) -> Result<Session> {
        let field = |key: &str| {
            data[key]
                .as_str()
                .filter(|v| !v.is_empty())
                .ok_or(Error::Token)
        };
        let device_scope = format!("urn:matrix:client:device:{device}");
        if !field("token_type")?.eq_ignore_ascii_case("bearer")
            || data.get("scope").is_some_and(|granted| {
                granted
                    .as_str()
                    .map(|s| s.split_ascii_whitespace().collect::<HashSet<_>>())
                    != Some(HashSet::from([
                        "openid",
                        "urn:matrix:client:api:*",
                        device_scope.as_str(),
                    ]))
            })
        {
            return Err(Error::Token);
        }
        let access = field("access_token")?;
        let refresh = field("refresh_token")?;
        let expires = now()?
            .checked_add(
                data["expires_in"]
                    .as_i64()
                    .filter(|v| *v > 0)
                    .ok_or(Error::Token)?,
            )
            .ok_or(Error::Token)?;
        let response = self
            .http
            .get(
                self.homeserver
                    .join("/_matrix/client/v3/account/whoami")
                    .map_err(|_| Error::Discovery)?,
            )
            .bearer_auth(access)
            .send()
            .await?;
        let me = service_document(response).await?;
        let user = me["user_id"].as_str().ok_or(Error::Invalid)?;
        if me["device_id"] != device
            || previous.is_some_and(|v| v.user_id != user || v.device_id != device)
        {
            return Err(Error::Invalid);
        }
        self.bind(account)?;
        let generation = previous.map_or(1, |v| v.generation + 1);
        db.execute(
            "INSERT OR REPLACE INTO oauth_session VALUES(1,?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                self.mas.issuer.as_str(),
                account,
                user,
                device,
                access,
                refresh,
                expires,
                generation
            ],
        )
        .map_err(|_| Error::Storage)?;
        Ok(Session {
            user_id: user.into(),
            device_id: device.into(),
            access_token: access.into(),
            refresh_token: refresh.into(),
            generation,
            expires,
        })
    }
}
