//! Native bindings for the shared Rust client. The host owns each signing key.
use async_trait::async_trait;
use did_chat_core::{Chat, Login, TrustSettings, VerificationAction};
use did_login_client::{Error as SignError, PlatformSignature, Signer, Transport};
use serde_json::Value;
use std::{path::PathBuf, sync::Arc};
use tokio::sync::{Mutex, broadcast};

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum ChatError {
    #[error("unexpected sign-in page")]
    UnexpectedPage,
    #[error("cross-signing reset unavailable")]
    ResetUnavailable,
    #[error("invalid native argument")]
    InvalidArgument,
    #[error("platform signer failed")]
    Signer,
    #[error("account identity changed")]
    ChangedIdentity,
    #[error("sign-in failed: {reason}")]
    SignIn { reason: String },
    #[error("Matrix operation failed: {reason}")]
    Matrix { reason: String },
    #[error("message subscription lost events")]
    MissedMessages,
}
impl From<did_chat_core::Error> for ChatError {
    fn from(value: did_chat_core::Error) -> Self {
        use did_chat_core::Error;
        match value {
            Error::ResetUnavailable => Self::ResetUnavailable,
            Error::UnexpectedPage => Self::UnexpectedPage,
            Error::VerifiedUserChangedIdentity => Self::ChangedIdentity,
            Error::SignIn(reason) => Self::SignIn {
                reason: reason.to_string(),
            },
            other => Self::Matrix {
                reason: other.to_string(),
            },
        }
    }
}

#[derive(uniffi::Enum)]
pub enum Signature {
    Raw { bytes: Vec<u8> },
    P256Der { bytes: Vec<u8> },
}
#[uniffi::export(foreign)]
#[async_trait]
pub trait DeviceSigner: Send + Sync {
    fn public_jwk(&self) -> Result<String, ChatError>;
    async fn sign(&self, canonical_message: Vec<u8>) -> Result<Signature, ChatError>;
}
struct Platform(Arc<dyn DeviceSigner>);
#[async_trait]
impl Signer for Platform {
    fn public_jwk(&self) -> Result<Value, SignError> {
        serde_json::from_str(&self.0.public_jwk().map_err(|_| SignError::Signature)?)
            .map_err(|_| SignError::Signature)
    }
    async fn sign(&self, message: &[u8]) -> Result<PlatformSignature, SignError> {
        match self
            .0
            .sign(message.to_vec())
            .await
            .map_err(|_| SignError::Signature)?
        {
            Signature::Raw { bytes } => Ok(PlatformSignature::Raw(
                bytes.try_into().map_err(|_| SignError::Signature)?,
            )),
            Signature::P256Der { bytes } => Ok(PlatformSignature::P256Der(bytes)),
        }
    }
}
#[derive(uniffi::Record)]
pub struct ConnectionSettings {
    pub trusted_homeserver: String,
    pub discovery_namespace: String,
    pub store_directory: String,
    pub trusted_ca_pem: Option<Vec<u8>>,
    pub cross_signed_senders: Option<bool>,
    pub cross_signed_recipients: Option<bool>,
}
#[derive(uniffi::Object)]
pub struct DeviceLogin {
    login: Mutex<Option<Login>>,
    did: String,
}
#[uniffi::export(async_runtime = "tokio")]
pub async fn discover(
    settings: ConnectionSettings,
    signer: Arc<dyn DeviceSigner>,
) -> Result<Arc<DeviceLogin>, ChatError> {
    let mut transport = Transport::default();
    if let Some(ca) = settings.trusted_ca_pem {
        transport
            .add_ca(&ca)
            .map_err(|_| ChatError::InvalidArgument)?;
    }
    let login = Login::discover(
        &settings.trusted_homeserver,
        &settings.discovery_namespace,
        PathBuf::from(settings.store_directory),
        Arc::new(Platform(signer)),
        transport,
        TrustSettings {
            cross_signed_senders: settings.cross_signed_senders.unwrap_or(true),
            cross_signed_recipients: settings.cross_signed_recipients.unwrap_or(true),
        },
    )
    .await?;
    Ok(Arc::new(DeviceLogin {
        did: login.did().to_owned(),
        login: Mutex::new(Some(login)),
    }))
}
impl DeviceLogin {
    async fn take(&self) -> Result<Login, ChatError> {
        self.login
            .lock()
            .await
            .take()
            .ok_or(ChatError::InvalidArgument)
    }
}
#[uniffi::export(async_runtime = "tokio")]
impl DeviceLogin {
    pub fn did(&self) -> String {
        self.did.clone()
    }
    pub async fn sign_up(
        &self,
        username: Option<String>,
        label: Option<String>,
        issuer_token: Option<String>,
    ) -> Result<Arc<Messenger>, ChatError> {
        let admission =
            issuer_token.map(|token| serde_json::json!({"type":"issuer","token":token}));
        Ok(Messenger::new(
            self.take()
                .await?
                .sign_up(username.as_deref(), label.as_deref(), admission)
                .await?,
        ))
    }
    pub async fn resume(&self, account: String) -> Result<Arc<Messenger>, ChatError> {
        Ok(Messenger::new(self.take().await?.resume(account).await?))
    }
    pub async fn enroll(&self, account: String, code: String) -> Result<Arc<Messenger>, ChatError> {
        Ok(Messenger::new(
            self.take().await?.enroll(account, &code).await?,
        ))
    }
}
#[derive(uniffi::Record)]
pub struct Message {
    pub room_id: String,
    pub sender: String,
    pub event_id: String,
    pub body: String,
}
#[derive(uniffi::Record)]
pub struct Trust {
    pub cross_signed_device: bool,
    pub verified_account: bool,
    pub identity_changed: bool,
}
#[derive(uniffi::Record)]
pub struct Verification {
    pub ready: bool,
    pub done: bool,
    pub cancelled: bool,
    pub scanned: bool,
    pub emojis: Vec<String>,
    pub qr: Option<Vec<u8>>,
}
#[derive(uniffi::Enum)]
pub enum VerificationStep {
    Accept,
    StartEmoji,
    AcceptEmoji,
    CreateQr,
    ConfirmScannedBytes { bytes: Vec<u8> },
    ConfirmDisplayedQr,
    ConfirmMatchingEmoji,
    Cancel,
}
#[derive(uniffi::Object)]
pub struct Messenger {
    chat: Chat,
    events: Mutex<broadcast::Receiver<did_chat_core::Message>>,
}
impl Messenger {
    fn new(chat: Chat) -> Arc<Self> {
        let events = Mutex::new(chat.subscribe());
        Arc::new(Self { chat, events })
    }
}
#[uniffi::export(async_runtime = "tokio")]
impl Messenger {
    pub fn user_id(&self) -> String {
        self.chat.user_id().to_owned()
    }
    pub fn device_id(&self) -> String {
        self.chat.device_id().to_owned()
    }
    pub fn account_id(&self) -> String {
        self.chat.account_id().to_owned()
    }
    pub async fn sync_once(&self, timeout_ms: u32) -> Result<String, ChatError> {
        Ok(self.chat.sync_once(timeout_ms).await?)
    }
    pub async fn next_message(&self) -> Result<Message, ChatError> {
        let e = self
            .events
            .lock()
            .await
            .recv()
            .await
            .map_err(|_| ChatError::MissedMessages)?;
        Ok(Message {
            room_id: e.room_id,
            sender: e.sender,
            event_id: e.event_id,
            body: e.body,
        })
    }
    pub async fn authorize_key(
        &self,
        did: String,
        label: Option<String>,
    ) -> Result<String, ChatError> {
        Ok(self.chat.authorize_key(&did, label.as_deref()).await?)
    }
    pub async fn remove_key(&self, did: String) -> Result<(), ChatError> {
        Ok(self.chat.remove_key(&did).await?)
    }
    pub async fn bootstrap_cross_signing(&self) -> Result<(), ChatError> {
        Ok(self.chat.bootstrap_cross_signing().await?)
    }
    pub async fn reset_cross_signing(&self) -> Result<(), ChatError> {
        Ok(self.chat.reset_cross_signing().await?)
    }
    pub async fn create_dm(&self, user: String) -> Result<String, ChatError> {
        Ok(self.chat.create_dm(&user).await?)
    }
    pub async fn create_room(&self, invite: Vec<String>) -> Result<String, ChatError> {
        Ok(self.chat.create_room(invite).await?)
    }
    pub async fn invites(&self) -> Result<Vec<String>, ChatError> {
        Ok(self.chat.invites().await?)
    }
    pub async fn join(&self, room: String) -> Result<(), ChatError> {
        Ok(self.chat.join(&room).await?)
    }
    pub async fn send_text(&self, room: String, body: String) -> Result<String, ChatError> {
        Ok(self.chat.send_text(&room, &body).await?)
    }
    pub async fn trust(&self, user: String, device: String) -> Result<Trust, ChatError> {
        let v = self.chat.trust(&user, &device).await?;
        Ok(Trust {
            cross_signed_device: v.cross_signed_device,
            verified_account: v.verified_account,
            identity_changed: v.identity_changed,
        })
    }
    pub async fn request_verification(
        &self,
        user: String,
        device: Option<String>,
    ) -> Result<String, ChatError> {
        Ok(self
            .chat
            .request_verification(&user, device.as_deref())
            .await?)
    }
    pub async fn verification_status(
        &self,
        user: String,
        flow: String,
    ) -> Result<Verification, ChatError> {
        let s = self.chat.verification_status(&user, &flow).await?;
        Ok(Verification {
            ready: s.ready,
            done: s.done,
            cancelled: s.cancelled,
            scanned: s.scanned,
            emojis: s.emojis,
            qr: s.qr,
        })
    }
    pub async fn verify(
        &self,
        user: String,
        flow: String,
        step: VerificationStep,
    ) -> Result<(), ChatError> {
        use VerificationAction as V;
        let action = match step {
            VerificationStep::Accept => V::Accept,
            VerificationStep::StartEmoji => V::StartSas,
            VerificationStep::AcceptEmoji => V::AcceptSas,
            VerificationStep::CreateQr => V::CreateQr,
            VerificationStep::ConfirmScannedBytes { bytes } => V::ConfirmScannedBytes(bytes),
            VerificationStep::ConfirmDisplayedQr => V::ConfirmDisplayedQr,
            VerificationStep::ConfirmMatchingEmoji => V::ConfirmMatchingEmoji,
            VerificationStep::Cancel => V::Cancel,
        };
        Ok(self.chat.verify(&user, &flow, action).await?)
    }
    pub async fn withdraw_verification(&self, user: String) -> Result<(), ChatError> {
        Ok(self.chat.withdraw_account_verification(&user).await?)
    }
}
