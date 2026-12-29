//! Matrix client with SIWK sign-in and a per-account, per-device SDK store.
use did_login_client::{DeviceClient, Signer, Transport, service_document};
pub use did_login_client::{Failure as SignInFailure, FailureKind as SignInFailureKind};
use matrix_sdk::{
    Client, SessionMeta, SessionTokens,
    authentication::oauth::{ClientId, OAuthSession, UserSession},
    config::SyncSettings,
    encryption::EncryptionSettings,
    ruma::{
        OwnedUserId, RoomId, UserId,
        api::client::room::create_room,
        events::{
            InitialStateEvent,
            room::{
                encryption::RoomEncryptionEventContent,
                message::{RoomMessageEventContent, SyncRoomMessageEvent},
            },
        },
    },
};
use matrix_sdk_crypto::{CollectStrategy, DecryptionSettings, TrustRequirement};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::os::unix::fs::DirBuilderExt;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::{Mutex, RwLock, broadcast};
use url::Url;

mod consent;
mod history;
mod oauth;
pub mod onboarding;
pub use history::{HistoryEntry, HistoryPage};
pub use matrix_sdk::ruma::events::Mentions;
pub use oauth::RefreshDeadline;
mod rooms;
pub use rooms::{RoomEncryption, RoomMember, RoomMembership, RoomSummary, validate_direct_members};
mod verification;
pub use verification::{TrustState, VerificationAction, VerificationStatus};
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("unexpected service consent page")]
    UnexpectedPage,
    #[error("cross-signing reset unavailable")]
    ResetUnavailable,
    #[error("MAS token request failed")]
    Token,
    #[error("service transport failed")]
    Transport(#[from] reqwest::Error),
    #[error("sign-in failed: {0}")]
    SignIn(#[from] did_login_client::Error),
    #[error("invalid or changed trusted discovery")]
    Discovery,
    #[error("discovery at {url}: {reason}")]
    DiscoveryDocument { url: Url, reason: String },
    #[error("discovery at {url}: {source}")]
    DiscoveryHttp {
        url: Box<Url>,
        source: did_login_client::Error,
    },
    /// A pinned send failed before submitting the message to the SDK.
    #[error("send not started: {0}")]
    SendNotStarted(#[source] Box<Error>),
    #[error("Matrix rejected this session")]
    UnknownToken,
    #[error("Matrix temporarily unavailable")]
    MatrixUnavailable(Duration),
    #[error("unsupported Matrix sign-in profile")]
    Profile,
    #[error("invalid session or identifier")]
    Invalid,
    #[error("operation deadline reached")]
    DeadlineReached,
    #[error("local store unavailable")]
    Storage,
    #[error("Matrix SDK operation failed: {0}")]
    Matrix(#[from] matrix_sdk::Error),
    #[error("Matrix verification is not ready for that action")]
    Verification,
    #[error(transparent)]
    VerificationRequest(#[from] matrix_sdk::encryption::identities::RequestVerificationError),
    #[error("Matrix device keys differ from this installation")]
    DeviceKeysChanged,
    #[error("Matrix account identity changed")]
    VerifiedUserChangedIdentity,
    #[error("Matrix room unavailable")]
    Room,
    #[error("room creation refused")]
    RoomCreationRefused {
        http_status: u16,
        retry_after: Option<Duration>,
    },
    #[error("Room creation outcome unknown; sync before choosing a room")]
    RoomCreationUncertain {
        http_status: Option<u16>,
        retry_after: Option<Duration>,
        matrix_code: Option<String>,
    },
    #[error("Room leave outcome unknown; sync and read exact room membership")]
    RoomLeaveUncertain {
        http_status: Option<u16>,
        matrix_code: Option<String>,
    },
    #[error("Joined room with confirmed encryption required")]
    RoomEncryptionRequired,
}
impl Error {
    fn unknown_token(&self) -> bool {
        use matrix_sdk::ruma::api::error::ErrorKind;
        matches!(self, Self::UnknownToken)
            || matches!(self, Self::Matrix(e) if matches!(e.client_api_error_kind(), Some(ErrorKind::UnknownToken { .. })))
    }

    /// Only an explicit Matrix token failure affects all rooms. Proxies
    /// sometimes return redirects, invalid JSON or HTML with status 401.
    pub fn is_room_http_failure(&self) -> bool {
        use matrix_sdk::ruma::api::error::ErrorKind;
        matches!(self,Self::Matrix(e @ matrix_sdk::Error::Http(_)) if !matches!(e.client_api_error_kind(),Some(ErrorKind::UnknownToken{..}|ErrorKind::MissingToken)))
    }

    /// Retry hint for read-only Matrix operations after SDK retries.
    /// Never use this to repeat a mutation with an uncertain outcome.
    pub fn matrix_read_retry_delay(&self) -> Option<Duration> {
        use matrix_sdk::ruma::api::error::{ErrorKind, RetryAfter};
        if self.unknown_token() {
            return Some(Duration::ZERO);
        }
        if let Self::MatrixUnavailable(delay) = self {
            return Some(*delay);
        }
        let Self::Matrix(matrix_sdk::Error::Http(error)) = self else {
            return None;
        };
        if matches!(error.as_ref(), matrix_sdk::HttpError::Reqwest(_)) {
            return Some(Duration::ZERO);
        }
        let api = error.as_client_api_error()?;
        if let Some(ErrorKind::LimitExceeded(limit)) = api.error_kind()
            && let Some(retry) = limit.retry_after.as_ref()
        {
            return Some(match retry {
                RetryAfter::Delay(delay) => *delay,
                RetryAfter::DateTime(when) => when
                    .duration_since(std::time::SystemTime::now())
                    .unwrap_or_default(),
            });
        }
        (api.status_code.is_server_error() || api.status_code.as_u16() == 429)
            .then_some(Duration::ZERO)
    }

    /// Machine-readable facts for authentication failures, including automatic session renewal.
    pub fn sign_in_failure(&self) -> Option<SignInFailure> {
        use SignInFailureKind::*;
        let kind = match self {
            Self::SendNotStarted(source) => return source.sign_in_failure(),
            Self::SignIn(source) | Self::DiscoveryHttp { source, .. } => {
                return Some(source.failure());
            }
            Self::Transport(error) => {
                return Some(did_login_client::Error::from_transport(error).failure());
            }
            Self::Token
            | Self::Discovery
            | Self::DiscoveryDocument { .. }
            | Self::Profile
            | Self::Invalid
            | Self::UnexpectedPage => Misconfigured,
            Self::Storage => LocalStorage,
            Self::ResetUnavailable
            | Self::DeadlineReached
            | Self::UnknownToken
            | Self::MatrixUnavailable(_)
            | Self::Matrix(_)
            | Self::Verification
            | Self::VerificationRequest(_)
            | Self::DeviceKeysChanged
            | Self::VerifiedUserChangedIdentity
            | Self::Room
            | Self::RoomCreationRefused { .. }
            | Self::RoomCreationUncertain { .. }
            | Self::RoomLeaveUncertain { .. }
            | Self::RoomEncryptionRequired => return None,
        };
        Some(SignInFailure::local(kind))
    }
}
pub type Result<T> = std::result::Result<T, Error>;
fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    use rand::{RngCore, rngs::OsRng};
    let mut bytes = [0; N];
    OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(did_login_client::Error::from)?;
    Ok(bytes)
}

#[derive(Clone, Copy, Debug)]
pub struct TrustSettings {
    pub cross_signed_recipients: bool,
    pub cross_signed_senders: bool,
}
impl Default for TrustSettings {
    fn default() -> Self {
        Self {
            cross_signed_recipients: true,
            cross_signed_senders: true,
        }
    }
}
/// A caller owns this directory and its credentials. Each account/device uses a distinct directory.
pub struct Login {
    signer: Arc<dyn Signer>,
    device: DeviceClient,
    homeserver: Url,
    http: reqwest::Client,
    directory: PathBuf,
    mas: oauth::Mas,
    refresh_deadline: Option<RefreshDeadline>,
    inbox_reader: bool,
    exclusive_store: bool,
    upstream: String,
    settings: TrustSettings,
}
fn secure(raw: &str) -> Result<Url> {
    let u = Url::parse(raw).map_err(|_| Error::Discovery)?;
    if u.scheme() != "https"
        || u.host().is_none()
        || u.password().is_some()
        || !u.username().is_empty()
        || u.query().is_some()
        || u.fragment().is_some()
    {
        return Err(Error::Discovery);
    }
    Ok(u)
}
struct DiscoveryDocument {
    url: Url,
    value: Value,
}
impl DiscoveryDocument {
    async fn fetch(http: &reqwest::Client, url: Url) -> Result<Self> {
        let response = http.get(url.clone()).send().await?;
        let value = service_document(response)
            .await
            .map_err(|source| Error::DiscoveryHttp {
                url: Box::new(url.clone()),
                source,
            })?;
        Ok(Self { url, value })
    }

    fn invalid(&self, reason: String) -> Error {
        Error::DiscoveryDocument {
            url: self.url.clone(),
            reason,
        }
    }

    fn https_field(&self, label: &str, value: &Value) -> Result<Url> {
        let raw = value
            .as_str()
            .ok_or_else(|| self.invalid(format!("missing or invalid {label}")))?;
        secure(raw).map_err(|_| self.invalid(format!("invalid HTTPS URL in {label}")))
    }
}
fn account_store(dir: &Path) -> Result<Connection> {
    let db = Connection::open(dir.join("core.sqlite")).map_err(|_| Error::Storage)?;
    db.busy_timeout(Duration::from_secs(5))
        .map_err(|_| Error::Storage)?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS trusted_account(singleton INTEGER PRIMARY KEY CHECK(singleton=1),home TEXT NOT NULL,base TEXT NOT NULL,did TEXT NOT NULL,account TEXT)").map_err(|_|Error::Storage)?;
    Ok(db)
}
impl Login {
    pub async fn discover(
        trusted_home: &str,
        namespace: &str,
        directory: PathBuf,
        signer: Arc<dyn Signer>,
        transport: Transport,
        settings: TrustSettings,
    ) -> Result<Self> {
        let selected = secure(trusted_home)?;
        let http = transport.https_client()?;
        let doc = DiscoveryDocument::fetch(
            &http,
            selected
                .join("/.well-known/matrix/client")
                .map_err(|_| Error::Discovery)?,
        )
        .await?;
        let homeserver = doc.https_field(
            "m.homeserver.base_url",
            &doc.value["m.homeserver"]["base_url"],
        )?;
        let key = format!("{namespace}.did_login");
        let extension = doc
            .value
            .get(&key)
            .ok_or_else(|| doc.invalid(format!("missing {key}")))?;
        if extension["mode"] != "oidc" {
            return Err(doc.invalid(format!("{key}.mode must be oidc")));
        }
        let upstream = extension["client_id"]
            .as_str()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| doc.invalid(format!("missing or empty {key}.client_id")))?
            .to_owned();
        let base = doc.https_field(&format!("{key}.base_url"), &extension["base_url"])?;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&directory)
            .map_err(|_| Error::Storage)?;
        // The retired prototype associated a different server session with these Matrix keys.
        if directory
            .join("sign-in.sqlite")
            .try_exists()
            .map_err(|_| Error::Storage)?
        {
            return Err(Error::Profile);
        }
        let db = account_store(&directory)?;
        let previous: Option<(String, String, String)> =
            rusqlite::OptionalExtension::optional(db.query_row(
                "SELECT home,base,did FROM trusted_account WHERE singleton=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            ))
            .map_err(|_| Error::Storage)?;
        let device = DeviceClient::discover(base.as_str(), signer.clone(), transport).await?;
        if previous.is_some_and(|(home, provider, did)| {
            home != homeserver.as_str() || provider != base.as_str() || did != device.did()
        }) {
            return Err(Error::Discovery);
        }
        let mas = oauth::Mas::discover(&http, &homeserver).await?;
        Ok(Self {
            device,
            signer,
            homeserver,
            http,
            directory,
            upstream,
            mas,
            refresh_deadline: None,
            inbox_reader: false,
            exclusive_store: false,
            settings,
        })
    }
    pub fn did(&self) -> &str {
        self.device.did()
    }
    fn check_account(&self, account: &str) -> Result<()> {
        let previous: Option<(String, String, String, Option<String>)> =
            account_store(&self.directory)?
                .query_row(
                    "SELECT home, base, did, account FROM trusted_account WHERE singleton=1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .optional()
                .map_err(|_| Error::Storage)?;
        if previous.is_some_and(|(home, base, did, bound)| {
            home != self.homeserver.as_str()
                || base != self.device.base_url().as_str()
                || did != self.did()
                || bound.as_deref().is_some_and(|old| old != account)
        }) {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    fn bind(&self, account: &str) -> Result<()> {
        let changed = account_store(&self.directory)?
            .execute(
                "INSERT INTO trusted_account(singleton, home, base, did, account)
             VALUES(1, ?1, ?2, ?3, ?4) ON CONFLICT(singleton) DO UPDATE SET account=excluded.account
             WHERE home=excluded.home AND base=excluded.base AND did=excluded.did
               AND (account IS NULL OR account=excluded.account)",
                params![
                    self.homeserver.as_str(),
                    self.device.base_url().as_str(),
                    self.did(),
                    account
                ],
            )
            .map_err(|_| Error::Storage)?;
        if changed != 1 {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    pub async fn sign_up(
        self,
        name: Option<&str>,
        label: Option<&str>,
        admission: Option<Value>,
    ) -> Result<Chat> {
        let account = self.did().to_owned();
        self.check_account(&account)?;
        let value = self.device.register(name, label, admission).await?;
        self.restore_result(account, value).await
    }
    pub async fn enroll(self, account: String, code: &str) -> Result<Chat> {
        self.check_account(&account)?;
        let value = self.device.enroll(&account, code).await?;
        self.restore_result(account, value).await
    }
    async fn restore_result(self, account: String, value: Value) -> Result<Chat> {
        if value["account_id"] != account {
            return Err(Error::Invalid);
        }
        self.bind(&account)?;
        Chat::open(self, account, None).await
    }
    /// The caller holds the same exclusive OS lock across every operation
    /// on this installation. Do not use for shared native app stores.
    pub fn with_exclusive_store(mut self) -> Self {
        self.exclusive_store = true;
        self
    }
    /// Let an inbox reader schedule retries independently for each room.
    pub fn for_inbox(mut self) -> Self {
        self.inbox_reader = true;
        self
    }

    /// Bound new renewals when a caller has a deadline. The caller may drain
    /// an in-flight rotation while continuing to hold its device/store lock.
    pub fn with_refresh_deadline(mut self, deadline: RefreshDeadline) -> Self {
        self.refresh_deadline = Some(deadline);
        self
    }
    pub async fn resume(self, account: String) -> Result<Chat> {
        let chat = self.resume_session(account).await?;
        chat.repair_account_key().await;
        Ok(chat)
    }
    /// Reopen the store for an existing CLI session without publishing on each probe.
    pub async fn resume_session(self, account: String) -> Result<Chat> {
        Chat::open(self, account, None).await
    }
}
struct Running {
    client: Client,
    generation: i64,
    reconcile: bool,
}
#[derive(Clone, Debug)]
pub struct Message {
    pub room_id: String,
    pub sender: String,
    pub event_id: String,
    pub body: String,
}
/// Incremental inbox entries and a hint to reconcile history when a
/// timeline has gaps or new device keys may unlock earlier messages.
#[derive(Default)]
pub struct InboxSync {
    pub rooms: BTreeMap<String, HistoryPage>,
    pub reconcile: bool,
}
pub struct Chat {
    login: Arc<Login>,
    account: String,
    user_id: String,
    device_id: String,
    holder: String,
    runtime: Arc<RwLock<Option<Running>>>,
    repair: Mutex<Option<tokio_util::task::AbortOnDropHandle<()>>>,
    messages: broadcast::Sender<Message>,
    // Native resume constructs its first subscriber just after opening.
    opening_events: std::sync::Mutex<Option<broadcast::Receiver<Message>>>,
}
impl Chat {
    async fn open(login: Login, account: String, rejected: Option<i64>) -> Result<Self> {
        // Leave room for a slow initial sync and owner verification. Apply
        // this margin only on open, never on every request of a short grant.
        let margin = if login.inbox_reader { 120 } else { 15 };
        let value = login.current(&account, rejected, margin).await?;
        let (messages, opening) = broadcast::channel(256);
        let mut chat = Self {
            user_id: value.user_id.clone(),
            device_id: value.device_id.clone(),
            login: Arc::new(login),
            account,
            holder: format!(
                "{}-{:016x}",
                std::process::id(),
                u64::from_ne_bytes(random_bytes()?)
            ),
            runtime: Arc::new(RwLock::new(None)),
            repair: Mutex::new(None),
            messages,
            opening_events: std::sync::Mutex::new(None),
        };
        *chat.runtime.write().await = Some(chat.build(value).await?);
        if !opening.is_empty() {
            chat.opening_events = std::sync::Mutex::new(Some(opening));
        }
        Ok(chat)
    }
    async fn build(&self, value: oauth::Session) -> Result<Running> {
        let session = value;
        if session.user_id != self.user_id || session.device_id != self.device_id {
            return Err(Error::Invalid);
        }
        let settings = self.login.settings;
        let db = account_store(&self.login.directory)?;
        let pending: Option<i64> = db
            .query_row(
                "SELECT generation FROM device_publication WHERE id=1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| Error::Storage)?;
        let existing_store = self
            .login
            .directory
            .join("matrix/matrix-sdk-crypto.sqlite3")
            .try_exists()
            .map_err(|_| Error::Storage)?;
        drop(db);
        if !existing_store {
            self.login
                .require_unused_device(&session.access_token, &self.user_id, &self.device_id)
                .await?;
        }
        let mut builder = Client::builder();
        if self.login.inbox_reader || self.login.refresh_deadline.is_some() {
            // Timed readers own their retry/backoff. Surface a lost connection
            // so an earlier healthy probe cannot mask it at the deadline.
            builder = builder.request_config(
                matrix_sdk::config::RequestConfig::new()
                    .timeout(Duration::from_secs(15))
                    .disable_retry(),
            );
        }
        let client = builder
            .homeserver_url(self.login.homeserver.as_str())
            .http_client(self.login.http.clone())
            .sqlite_store(self.login.directory.join("matrix"), None)
            .with_encryption_settings(EncryptionSettings {
                auto_enable_cross_signing: false,
                auto_enable_backups: false,
                ..Default::default()
            })
            .with_room_key_recipient_strategy(if settings.cross_signed_recipients {
                CollectStrategy::IdentityBasedStrategy
            } else {
                CollectStrategy::AllDevices
            })
            .with_decryption_settings(DecryptionSettings {
                sender_device_trust_requirement: if settings.cross_signed_senders {
                    TrustRequirement::CrossSigned
                } else {
                    TrustRequirement::Untrusted
                },
            })
            .build()
            .await
            .map_err(|error| match error {
                matrix_sdk::ClientBuildError::SqliteStore(_) => Error::Storage,
                matrix_sdk::ClientBuildError::Http(matrix_sdk::HttpError::Reqwest(error)) => {
                    Error::Transport(error)
                }
                _ => Error::Discovery,
            })?;
        client
            .restore_session(OAuthSession {
                client_id: ClientId::new(oauth::NATIVE.to_owned()),
                user: UserSession {
                    meta: SessionMeta {
                        user_id: UserId::parse(&self.user_id).map_err(|_| Error::Invalid)?,
                        device_id: self.device_id.as_str().into(),
                    },
                    tokens: SessionTokens {
                        access_token: session.access_token,
                        refresh_token: Some(session.refresh_token),
                    },
                },
            })
            .await
            .map_err(|_| Error::Storage)?;
        // A second, wall-clock based SDK lease can strand the CLI after a
        // clock correction or kill. The CLI already owns the directory through
        // a kernel lock. Native clients still use the SDK's multi-process lock.
        if !self.login.exclusive_store {
            client
                .encryption()
                .enable_cross_process_store_lock(self.holder.clone())
                .await
                .map_err(|_| Error::Storage)?;
        }
        // Restoring device publication can consume the next sync response.
        // Install the same native event handler before that first read.
        let messages = self.messages.clone();
        client.add_event_handler(
            move |event: SyncRoomMessageEvent,
                  room: matrix_sdk::Room,
                  info: Option<matrix_sdk::deserialized_responses::EncryptionInfo>| {
                let messages = messages.clone();
                async move {
                    if info.is_none() {
                        return;
                    }
                    if let Some(original) = event.as_original() {
                        let _ = messages.send(Message {
                            room_id: room.room_id().to_string(),
                            sender: original.sender.to_string(),
                            event_id: original.event_id.to_string(),
                            body: original.content.body().to_owned(),
                        });
                    }
                }
            },
        );
        let mut reconcile = false;
        if let Some(generation) = pending.filter(|g| *g <= session.generation) {
            if existing_store {
                let _guard = client.encryption().spin_lock_store(Some(30000)).await?;
                self.republish_device(&client).await?;
                reconcile = true;
            }
            account_store(&self.login.directory)?
                .execute(
                    "DELETE FROM device_publication WHERE generation=?1",
                    [generation],
                )
                .map_err(|_| Error::Storage)?;
        }
        Ok(Running {
            client,
            generation: session.generation,
            reconcile,
        })
    }
    pub fn user_id(&self) -> &str {
        &self.user_id
    }
    pub fn device_id(&self) -> &str {
        &self.device_id
    }
    pub fn account_id(&self) -> &str {
        &self.account
    }
    pub fn subscribe(&self) -> broadcast::Receiver<Message> {
        self.opening_events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .unwrap_or_else(|| self.messages.subscribe())
    }
    /// Reserve the next inbox check's credential budget before inviting
    /// a contact. No exchange when the existing access token has time left.
    pub async fn prepare_inbox(&self) -> Result<()> {
        let mut slot = self.runtime.write().await;
        self.refresh_with_margin(None, &mut slot, 180).await
    }

    async fn refresh(&self, rejected: Option<i64>, slot: &mut Option<Running>) -> Result<()> {
        self.refresh_with_margin(rejected, slot, 15).await
    }

    async fn refresh_with_margin(
        &self,
        rejected: Option<i64>,
        slot: &mut Option<Running>,
        margin: i64,
    ) -> Result<()> {
        let v = self.login.current(&self.account, rejected, margin).await?;
        if slot.as_ref().is_some_and(|s| s.generation == v.generation) {
            return Ok(());
        }
        if let Some(old) = slot.take() {
            old.client.send_queue().set_enabled(false).await;
            drop(old);
        }
        let new = self.build(v).await?;
        new.client.send_queue().set_enabled(true).await;
        *slot = Some(new);
        Ok(())
    }
    /// Operations and sync take the exclusive runtime lock. A rebuild finishes active work, restores the
    /// same store and reinstalls the listening channel before the next operation starts.
    async fn with_client<T>(&self, op: impl AsyncFnOnce(&Client) -> Result<T>) -> Result<T> {
        self.client_attempt(op, true).await
    }
    async fn client_attempt<T>(
        &self,
        op: impl AsyncFnOnce(&Client) -> Result<T>,
        renew_on_rejection: bool,
    ) -> Result<T> {
        let mut slot = self.runtime.write().await;
        self.refresh(None, &mut slot).await?;
        let client = &slot.as_ref().ok_or(Error::Invalid)?.client;
        let _guard = client.encryption().spin_lock_store(Some(30000)).await?;
        let generation = slot.as_ref().ok_or(Error::Invalid)?.generation;
        let result = op(client).await;
        drop(_guard);
        if renew_on_rejection && result.as_ref().is_err_and(|e| e.unknown_token()) {
            self.refresh(Some(generation), &mut slot).await?;
            if self.login.inbox_reader {
                return Err(Error::MatrixUnavailable(Duration::ZERO));
            }
        }
        result
    }
    // A rejected read may be issued once more with the replacement session.
    // Never pass a send, signature upload or membership mutation here.
    async fn read_identity<T>(
        &self,
        read: impl AsyncFnOnce(&Client) -> Result<T> + Copy,
    ) -> Result<T> {
        let result = self.with_client(read).await;
        if result.as_ref().is_err_and(|e| e.unknown_token()) {
            self.client_attempt(read, false).await
        } else {
            result
        }
    }
    // Inbox operations run after sync has refreshed the session. Keep that
    // generation alive across parallel room requests. Sync and rotation still
    // have exclusive access. Each HTTP request has its own transport timeout.
    async fn with_room_client<T>(&self, op: impl AsyncFnOnce(&Client) -> Result<T>) -> Result<T> {
        if !self.login.inbox_reader {
            return self.with_client(op).await;
        }
        let (result, generation) = {
            let slot = self.runtime.read().await;
            let running = slot.as_ref().ok_or(Error::Invalid)?;
            let client = &running.client;
            let _guard = client.encryption().spin_lock_store(Some(30000)).await?;
            (op(client).await, running.generation)
        };
        if result.as_ref().is_err_and(|e| e.unknown_token()) {
            let mut slot = self.runtime.write().await;
            self.refresh(Some(generation), &mut slot).await?;
            // Never replay a mutation. Reconcile membership on the next sync.
            return Err(Error::MatrixUnavailable(Duration::ZERO));
        }
        result
    }

    pub async fn sync_once(&self, timeout_ms: u32) -> Result<String> {
        let batch = self.sync_batch(timeout_ms, std::future::pending()).await?;
        Ok(batch.ok_or(Error::Invalid)?.0.next_batch)
    }

    /// Incremental updates for an inbox. Use the same decryption and event
    /// filters as history. A sync batch never advances a history frontier.
    /// None means the owner requested a handoff during the long poll.
    pub async fn sync_inbox(
        &self,
        timeout_ms: u32,
        rooms: &[String],
        interrupt: impl Future<Output = ()>,
    ) -> Result<Option<InboxSync>> {
        let Some((batch, recovered)) = self.sync_batch(timeout_ms, interrupt).await? else {
            return Ok(None);
        };
        let mut inbox = InboxSync {
            reconcile: recovered || !batch.to_device.is_empty(),
            ..Default::default()
        };
        // With no filter a detector discovers rooms dynamically after each
        // sync. Authorization is checked before any batch enters its inbox.
        for (id, update) in batch.rooms.joined {
            let room = id.to_string();
            if rooms.is_empty() || rooms.contains(&room) {
                inbox.reconcile |= update.timeline.limited;
                let entries = update
                    .timeline
                    .events
                    .into_iter()
                    .filter_map(|e| history::entry(e, self.user_id()))
                    .collect();
                inbox.rooms.insert(
                    room.clone(),
                    HistoryPage {
                        access_ms: None,
                        entries,
                        next: None,
                    },
                );
            }
        }
        Ok(Some(inbox))
    }

    async fn sync_batch(
        &self,
        timeout_ms: u32,
        interrupt: impl Future<Output = ()>,
    ) -> Result<Option<(matrix_sdk::sync::SyncResponse, bool)>> {
        let mut slot = self.runtime.write().await;
        self.refresh(None, &mut slot).await?;
        tokio::pin!(interrupt);
        let mut renewed = false;
        loop {
            let current = slot.as_mut().ok_or(Error::Invalid)?;
            let client = &current.client;
            // The publication sync may have advanced the SDK cursor. Do not
            // long-poll past messages which now exist only in room history.
            let timeout_ms = if current.reconcile { 0 } else { timeout_ms };
            let settings =
                SyncSettings::default().timeout(Duration::from_millis(timeout_ms.into()));
            // A foreground command may interrupt SDK sync, never an OAuth
            // refresh between rotating the token and persisting its successor.
            let response = {
                let _guard = client.encryption().spin_lock_store(Some(30000)).await?;
                tokio::select! {
                    result = client.sync_once(settings) => result,
                    _ = &mut interrupt => return Ok(None),
                }
            };
            match response {
                Err(e)
                    if !renewed
                        && matches!(
                            e.client_api_error_kind(),
                            Some(matrix_sdk::ruma::api::error::ErrorKind::UnknownToken { .. })
                        ) =>
                {
                    let generation = current.generation;
                    self.refresh(Some(generation), &mut slot).await?;
                    renewed = true;
                }
                result => return Ok(Some((result?, std::mem::take(&mut current.reconcile)))),
            }
        }
    }
    pub async fn authorize_key(&self, did: &str, label: Option<&str>) -> Result<String> {
        let v = self
            .login
            .device
            .authorize_key(&self.account, Some(did), label)
            .await?;
        v["enrollment_code"]
            .as_str()
            .map(str::to_owned)
            .ok_or(Error::Invalid)
    }
    pub async fn remove_key(&self, did: &str) -> Result<()> {
        Ok(self.login.device.remove_key(&self.account, did).await?)
    }
    /// Native callers can use chat as soon as signing is ready.
    pub async fn bootstrap_cross_signing(&self) -> Result<()> {
        self.ensure_cross_signing().await?;
        self.repair_account_key().await;
        Ok(())
    }
    /// Short-lived setup commands publish explicitly before they exit.
    pub async fn ensure_cross_signing(&self) -> Result<()> {
        self.with_client(async |c| self.complete_signing(c).await)
            .await
    }
    pub async fn reset_cross_signing(&self) -> Result<()> {
        Err(Error::ResetUnavailable)
    }
    pub async fn invites(&self) -> Result<Vec<String>> {
        self.with_client(async |c| {
            Ok(c.invited_rooms()
                .iter()
                .map(|r| r.room_id().to_string())
                .collect())
        })
        .await
    }
    pub async fn create_dm(&self, other: &str) -> Result<String> {
        let user = UserId::parse(other).map_err(|_| Error::Invalid)?;
        self.with_client(async |c| Ok(c.create_dm(&user).await?.room_id().to_string()))
            .await
    }
    pub async fn identity_keys(&self) -> Result<(String, String)> {
        self.with_client(async |c| {
            let device = c
                .encryption()
                .get_own_device()
                .await
                .map_err(|_| Error::Verification)?
                .ok_or(Error::Verification)?;
            Ok((
                device.ed25519_key().ok_or(Error::Verification)?.to_base64(),
                device
                    .curve25519_key()
                    .ok_or(Error::Verification)?
                    .to_base64(),
            ))
        })
        .await
    }
    pub async fn create_room(&self, invite: Vec<String>) -> Result<String> {
        let users: Vec<OwnedUserId> = invite
            .iter()
            .map(UserId::parse)
            .collect::<std::result::Result<_, _>>()
            .map_err(|_| Error::Invalid)?;
        self.with_client(async move |c| {
            let mut request = create_room::v3::Request::new();
            request.invite = users;
            request.initial_state.push(
                InitialStateEvent::with_empty_state_key(
                    RoomEncryptionEventContent::with_recommended_defaults(),
                )
                .to_raw_any(),
            );
            Ok(c.create_room(request).await?.room_id().to_string())
        })
        .await
    }
    pub async fn join(&self, room: &str) -> Result<()> {
        let id = RoomId::parse(room).map_err(|_| Error::Invalid)?;
        self.with_room_client(async |c| {
            if !c
                .get_room(&id)
                .is_some_and(|room| room.state() == matrix_sdk::RoomState::Joined)
            {
                c.join_room_by_id(&id).await?;
            }
            Ok(())
        })
        .await
    }
    pub async fn send_text(&self, room: &str, body: &str) -> Result<String> {
        self.send_text_checked(room, body, None, None, None).await
    }

    /// Put explicit Matrix mentions inside the encrypted event.
    pub async fn send_text_with_mentions(
        &self,
        room: &str,
        body: &str,
        mentions: Mentions,
    ) -> Result<String> {
        self.send_text_checked(room, body, None, None, Some(mentions))
            .await
    }

    /// Send only to the pinned direct peer; validate after the last sync inside
    /// the serialized client operation, before selecting encryption recipients.
    pub async fn send_text_to_peer(&self, room: &str, body: &str, peer: &str) -> Result<String> {
        self.send_text_checked(room, body, Some(peer), None, None)
            .await
    }

    pub async fn send_text_to_account(
        &self,
        room: &str,
        body: &str,
        peer: &str,
        master: &str,
        pending_invitation: bool,
    ) -> Result<String> {
        self.send_text_checked(
            room,
            body,
            Some(peer),
            Some((master, pending_invitation)),
            None,
        )
        .await
    }
    // Reauthorization reuses the same device ID and public keys. The SDK
    // can therefore consider a deleted to-device room key already shared.
    // Track the /sync position for each outbound room. A recipient device
    // change requires a fresh outbound key even if the public keys match.
    async fn refresh_recipients(
        &self,
        c: &Client,
        room: &matrix_sdk::Room,
        to: String,
    ) -> Result<()> {
        use matrix_sdk::ruma::api::client::keys::get_key_changes::v3::Request;
        let id = room.room_id().as_str();
        let db = account_store(&self.login.directory)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS recipient_checks(room TEXT PRIMARY KEY, token TEXT NOT NULL)").map_err(|_|Error::Storage)?;
        let previous: Option<String> = db
            .query_row(
                "SELECT token FROM recipient_checks WHERE room=?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| Error::Storage)?;
        let rotate = match previous {
            None => true,
            Some(from) if from == to => false,
            Some(from) => match c
                .send(Request::new(from, to.clone()))
                .with_request_config(
                    matrix_sdk::config::RequestConfig::new()
                        .timeout(Duration::from_secs(15))
                        .disable_retry(),
                )
                .await
            {
                Ok(changes) => {
                    let mut affected = false;
                    for user in changes.changed {
                        if user != self.user_id() && room.get_member_no_sync(&user).await?.is_some()
                        {
                            affected = true;
                            break;
                        }
                    }
                    affected
                }
                // The server cannot describe changes since this cursor.
                // The SDK will still enforce its normal recipient trust policy.
                Err(_) => true,
            },
        };
        if rotate {
            room.discard_room_key().await?;
        }
        db.execute(
            "INSERT OR REPLACE INTO recipient_checks VALUES(?1,?2)",
            params![id, to],
        )
        .map_err(|_| Error::Storage)?;
        Ok(())
    }

    async fn send_text_checked(
        &self,
        room: &str,
        body: &str,
        peer: Option<&str>,
        master: Option<(&str, bool)>,
        mentions: Option<Mentions>,
    ) -> Result<String> {
        let mut submitted = false;
        let outcome = self
            .with_client(async |c| {
                let id = RoomId::parse(room).map_err(|_| Error::Invalid)?;
                let room = c.get_room(&id).ok_or(Error::Room)?;
                if room.state() != matrix_sdk::RoomState::Joined
                    || !room.latest_encryption_state().await?.is_encrypted()
                {
                    return Err(Error::RoomEncryptionRequired);
                }
                // A cached complete member list does not imply that the latest join has
                // been processed. Serialize a fresh, non-long-poll sync with this send
                // before the SDK selects encryption recipients. In particular, do not
                // rely on a concurrently scheduled UI sync after invite acceptance.
                let sync = c
                    .sync_once(SyncSettings::default().timeout(Duration::ZERO))
                    .await?;
                if room.state() != matrix_sdk::RoomState::Joined
                    || !room.latest_encryption_state().await?.is_encrypted()
                {
                    return Err(Error::RoomEncryptionRequired);
                }
                if let Some(peer) = peer {
                    let members = room
                        .members(
                            matrix_sdk::RoomMemberships::JOIN | matrix_sdk::RoomMemberships::INVITE,
                        )
                        .await?;
                    let members: Vec<RoomMember> = members
                        .iter()
                        .map(|m| RoomMember {
                            user_id: m.user_id().to_string(),
                            display_name: None,
                            membership: if m.membership()
                                == &matrix_sdk::ruma::events::room::member::MembershipState::Join
                            {
                                RoomMembership::Joined
                            } else {
                                RoomMembership::Invited
                            },
                        })
                        .collect();
                    if let Some((key, pending)) = master {
                        let membership = members
                            .iter()
                            .find(|m| m.user_id == peer)
                            .map(|m| m.membership);
                        if pending {
                            // Only the original, two-person setup invitation can
                            // receive a greeting before account verification.
                            if members.len() != 2
                                || !matches!(
                                    membership,
                                    Some(RoomMembership::Invited | RoomMembership::Joined)
                                )
                            {
                                return Err(Error::Room);
                            }
                            self.check_master(c, peer, key).await?;
                        } else {
                            if membership != Some(RoomMembership::Joined) {
                                return Err(Error::Room);
                            }
                            self.pinned(c, peer, key, false).await?;
                        }
                    } else {
                        validate_direct_members(self.user_id(), peer, &members)?;
                    }
                }
                self.refresh_recipients(c, &room, sync.next_batch).await?;
                // SDK send awaits dirty-user device-key queries and room-key sharing
                // before encrypting/uploading. Preserve its trust policy and errors.
                let mut content = RoomMessageEventContent::text_plain(body);
                if let Some(mentions) = mentions {
                    content = content.add_mentions(mentions);
                }
                // From this boundary on, cancellation or a transport error
                // cannot prove the server did not receive the encrypted event.
                submitted = true;
                let result = room.send(content).await.map_err(|error| {
                    use matrix_sdk_crypto::{OlmError, SessionRecipientCollectionError};
                    if let matrix_sdk::Error::OlmError(e) = &error
                        && matches!(
                            &**e,
                            OlmError::SessionRecipientCollectionError(
                                SessionRecipientCollectionError::VerifiedUserChangedIdentity(_)
                            )
                        )
                    {
                        // The SDK stopped while selecting recipients, before encryption.
                        submitted = false;
                        Error::VerifiedUserChangedIdentity
                    } else {
                        Error::Matrix(error)
                    }
                })?;
                Ok(result.response.event_id.to_string())
            })
            .await;
        if peer.is_some() && !submitted {
            outcome.map_err(|e| Error::SendNotStarted(Box::new(e)))
        } else {
            outcome
        }
    }
}
