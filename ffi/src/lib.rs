//! Native bindings for the shared Rust client. The host owns each signing key.
use async_trait::async_trait;
use did_chat_core::{
    Chat, Login, SignInFailure, SignInFailureKind, TrustSettings, VerificationAction,
};
use did_login_client::{PlatformSignature, Signer, SignerError, Transport};
use serde_json::Value;
use std::{path::PathBuf, sync::Arc};
use tokio::sync::{Mutex, broadcast};

uniffi::setup_scaffolding!();

#[derive(Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SignInKind {
    TemporarilyUnavailable,
    RefusedForNow,
    Refused,
    Misconfigured,
    LocalStorage,
    SignerUnavailable,
    SignerCancelled,
    SignerFailed,
    RandomUnavailable,
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum ChatError {
    #[error("unexpected sign-in page")]
    UnexpectedPage,
    #[error("cross-signing reset unavailable")]
    ResetUnavailable,
    #[error("invalid native argument")]
    InvalidArgument,
    #[error("account identity changed")]
    ChangedIdentity,
    #[error("sign-in failed: {reason}")]
    SignIn {
        kind: SignInKind,
        http_status: Option<u16>,
        retry_after_seconds: Option<u64>,
        code: Option<String>,
        reason: String,
    },
    #[error("Matrix operation failed: {reason}")]
    Matrix { reason: String },
    #[error("message subscription lost events")]
    MissedMessages,
    #[error("Room creation outcome unknown; reconcile rooms from sync")]
    RoomCreationUncertain {
        http_status: Option<u16>,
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
fn retry_delay_seconds(delay: Option<std::time::Duration>) -> Option<u64> {
    delay.map(|d| d.as_secs().saturating_add(u64::from(d.subsec_nanos() > 0)))
}

impl ChatError {
    fn from_login(error: did_chat_core::Error) -> Self {
        if matches!(error, did_chat_core::Error::Invalid) {
            return Self::sign_in(
                SignInFailure::local(SignInFailureKind::Misconfigured),
                error.to_string(),
            );
        }
        Self::from(error)
    }
    fn sign_in(failure: SignInFailure, reason: String) -> Self {
        let kind = match failure.kind {
            SignInFailureKind::TemporarilyUnavailable => SignInKind::TemporarilyUnavailable,
            SignInFailureKind::RefusedForNow => SignInKind::RefusedForNow,
            SignInFailureKind::Refused => SignInKind::Refused,
            SignInFailureKind::Misconfigured => SignInKind::Misconfigured,
            SignInFailureKind::LocalStorage => SignInKind::LocalStorage,
            SignInFailureKind::SignerUnavailable => SignInKind::SignerUnavailable,
            SignInFailureKind::SignerCancelled => SignInKind::SignerCancelled,
            SignInFailureKind::SignerFailed => SignInKind::SignerFailed,
            SignInFailureKind::RandomUnavailable => SignInKind::RandomUnavailable,
        };
        Self::SignIn {
            kind,
            http_status: failure.http_status,
            retry_after_seconds: retry_delay_seconds(failure.retry_after),
            code: failure.code,
            reason,
        }
    }
}

impl From<did_chat_core::Error> for ChatError {
    fn from(value: did_chat_core::Error) -> Self {
        use did_chat_core::Error;
        match value {
            Error::RoomCreationUncertain {
                http_status,
                matrix_code,
                ..
            } => Self::RoomCreationUncertain {
                http_status,
                matrix_code,
            },
            Error::RoomLeaveUncertain {
                http_status,
                matrix_code,
            } => Self::RoomLeaveUncertain {
                http_status,
                matrix_code,
            },
            Error::RoomEncryptionRequired => Self::RoomEncryptionRequired,
            Error::ResetUnavailable => Self::ResetUnavailable,
            Error::UnexpectedPage => Self::UnexpectedPage,
            Error::VerifiedUserChangedIdentity | Error::DeviceKeysChanged => Self::ChangedIdentity,
            Error::Invalid => Self::Matrix {
                reason: value.to_string(),
            },
            error if let Some(failure) = error.sign_in_failure() => {
                Self::sign_in(failure, error.to_string())
            }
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
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum DeviceSignerError {
    #[error("signer temporarily unavailable")]
    Unavailable,
    #[error("user cancelled signing")]
    Cancelled,
    #[error("invalid signing key or signer configuration")]
    Misconfigured,
    #[error("device signer failed")]
    Failed,
}
impl From<uniffi::UnexpectedUniFFICallbackError> for DeviceSignerError {
    fn from(_: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed
    }
}
impl From<DeviceSignerError> for SignerError {
    fn from(value: DeviceSignerError) -> Self {
        match value {
            DeviceSignerError::Unavailable => Self::Unavailable,
            DeviceSignerError::Cancelled => Self::Cancelled,
            DeviceSignerError::Misconfigured => Self::Misconfigured,
            DeviceSignerError::Failed => Self::Failed,
        }
    }
}
#[uniffi::export(foreign)]
#[async_trait]
pub trait DeviceSigner: Send + Sync {
    fn public_jwk(&self) -> Result<String, DeviceSignerError>;
    async fn sign(&self, canonical_message: Vec<u8>) -> Result<Signature, DeviceSignerError>;
}
struct Platform(Arc<dyn DeviceSigner>);
#[async_trait]
impl Signer for Platform {
    fn public_jwk(&self) -> Result<Value, SignerError> {
        serde_json::from_str(&self.0.public_jwk()?).map_err(|_| SignerError::Misconfigured)
    }
    async fn sign(&self, message: &[u8]) -> Result<PlatformSignature, SignerError> {
        match self.0.sign(message.to_vec()).await? {
            Signature::Raw { bytes } => Ok(PlatformSignature::Raw(
                bytes.try_into().map_err(|_| SignerError::Misconfigured)?,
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
        transport.add_ca(&ca).map_err(did_chat_core::Error::from)?;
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
    .await
    .map_err(ChatError::from_login)?;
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
                .await
                .map_err(ChatError::from_login)?,
        ))
    }
    pub async fn resume(&self, account: String) -> Result<Arc<Messenger>, ChatError> {
        Ok(Messenger::new(
            self.take()
                .await?
                .resume(account)
                .await
                .map_err(ChatError::from_login)?,
        ))
    }
    pub async fn enroll(&self, account: String, code: String) -> Result<Arc<Messenger>, ChatError> {
        Ok(Messenger::new(
            self.take()
                .await?
                .enroll(account, &code)
                .await
                .map_err(ChatError::from_login)?,
        ))
    }
}
#[derive(uniffi::Record)]
pub struct HistoryEntry {
    pub event_id: String,
    pub sender: String,
    pub body: Option<String>,
    pub timestamp_ms: u64,
    pub decryption_issue: Option<String>,
}
#[derive(uniffi::Record)]
pub struct HistoryPage {
    pub entries: Vec<HistoryEntry>,
    pub next: Option<String>,
}
#[derive(uniffi::Record)]
pub struct Message {
    pub room_id: String,
    pub sender: String,
    pub event_id: String,
    pub body: String,
}
#[derive(uniffi::Enum)]
pub enum RoomEncryption {
    Unknown,
    Unencrypted,
    Encrypted,
}
impl From<did_chat_core::RoomEncryption> for RoomEncryption {
    fn from(value: did_chat_core::RoomEncryption) -> Self {
        match value {
            did_chat_core::RoomEncryption::Unknown => Self::Unknown,
            did_chat_core::RoomEncryption::Unencrypted => Self::Unencrypted,
            did_chat_core::RoomEncryption::Encrypted => Self::Encrypted,
        }
    }
}
#[derive(uniffi::Enum)]
pub enum RoomMembership {
    Joined,
    Invited,
    Left,
    Banned,
    Unknown,
}
impl From<did_chat_core::RoomMembership> for RoomMembership {
    fn from(value: did_chat_core::RoomMembership) -> Self {
        match value {
            did_chat_core::RoomMembership::Joined => Self::Joined,
            did_chat_core::RoomMembership::Invited => Self::Invited,
            did_chat_core::RoomMembership::Left => Self::Left,
            did_chat_core::RoomMembership::Banned => Self::Banned,
            did_chat_core::RoomMembership::Unknown => Self::Unknown,
        }
    }
}
#[derive(uniffi::Record)]
pub struct RoomSummary {
    pub room_id: String,
    pub membership: RoomMembership,
    pub display_name: String,
    pub encryption: RoomEncryption,
}
#[derive(uniffi::Record)]
pub struct RoomMember {
    pub user_id: String,
    pub membership: RoomMembership,
    pub display_name: Option<String>,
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
#[derive(uniffi::Record)]
pub struct AccountKey {
    pub did: String,
    pub master: String,
    pub code: String,
}
impl From<did_chat_core::onboarding::AccountKey> for AccountKey {
    fn from(k: did_chat_core::onboarding::AccountKey) -> Self {
        Self {
            did: k.did,
            master: k.master,
            code: k.code,
        }
    }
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
    pub async fn room_history(
        &self,
        room_id: String,
        from: Option<String>,
        limit: u32,
    ) -> Result<HistoryPage, ChatError> {
        let page = self.chat.room_history(&room_id, from, limit).await?;
        Ok(HistoryPage {
            next: page.next,
            entries: page
                .entries
                .into_iter()
                .map(|e| HistoryEntry {
                    event_id: e.event_id,
                    sender: e.sender,
                    body: e.body,
                    timestamp_ms: e.timestamp_ms,
                    decryption_issue: e.decryption_issue,
                })
                .collect(),
        })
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
    pub async fn invitation_sender(&self, room_id: String) -> Result<String, ChatError> {
        Ok(self.chat.invitation_sender(&room_id).await?)
    }
    pub async fn master_public_key(&self, user: String) -> Result<String, ChatError> {
        Ok(self.chat.master_public_key(&user).await?)
    }
    pub async fn check_account_key(
        &self,
        user: String,
        did: String,
    ) -> Result<Option<String>, ChatError> {
        Ok(self.chat.check_account_key(&user, &did).await?)
    }
    /// Explicit repair with a result. Resume and bootstrap schedule their own
    /// repair. Use account_id and short_code for the local code, even offline.
    pub async fn publish_account_key(&self) -> Result<AccountKey, ChatError> {
        Ok(self.chat.publish_account_key().await?.into())
    }
    /// Display a peer code only from a checked result. Preserve the full
    /// snapshot for accept_account_key. Treat a changed master separately from an outage.
    pub async fn account_key(&self, user: String) -> Result<Option<AccountKey>, ChatError> {
        Ok(self.chat.account_key(&user).await?.map(Into::into))
    }
    /// Only after user acceptance. Recheck the complete displayed snapshot.
    pub async fn accept_account_key(
        &self,
        user: String,
        did: String,
        expected: String,
    ) -> Result<(), ChatError> {
        Ok(self.chat.accept_account_key(&user, &did, &expected).await?)
    }
    pub async fn bootstrap_cross_signing(&self) -> Result<(), ChatError> {
        Ok(self.chat.bootstrap_cross_signing().await?)
    }
    pub async fn reset_cross_signing(&self) -> Result<(), ChatError> {
        Ok(self.chat.reset_cross_signing().await?)
    }
    pub async fn room_summaries(&self) -> Result<Vec<RoomSummary>, ChatError> {
        Ok(self
            .chat
            .room_summaries()
            .await?
            .into_iter()
            .map(|r| RoomSummary {
                room_id: r.room_id,
                membership: r.membership.into(),
                display_name: r.display_name,
                encryption: r.encryption.into(),
            })
            .collect())
    }
    pub async fn room_members(&self, room_id: String) -> Result<Vec<RoomMember>, ChatError> {
        Ok(self
            .chat
            .room_members(&room_id)
            .await?
            .into_iter()
            .map(|m| RoomMember {
                user_id: m.user_id,
                membership: m.membership.into(),
                display_name: m.display_name,
            })
            .collect())
    }
    pub async fn room_encryption(&self, room_id: String) -> Result<RoomEncryption, ChatError> {
        Ok(self.chat.room_encryption(&room_id).await?.into())
    }
    pub async fn create_dm_once(
        &self,
        user: String,
        operation_id: String,
    ) -> Result<String, ChatError> {
        Ok(self.chat.create_dm_once(&user, &operation_id).await?)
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
    pub async fn leave(&self, room: String) -> Result<(), ChatError> {
        Ok(self.chat.leave(&room).await?)
    }
    pub async fn room_membership(&self, room_id: String) -> Result<RoomMembership, ChatError> {
        Ok(self.chat.room_membership(&room_id).await?.into())
    }
    pub async fn send_text_with_mentions(
        &self,
        room: String,
        body: String,
        user_ids: Vec<String>,
    ) -> Result<String, ChatError> {
        let users = user_ids
            .into_iter()
            .map(|id| id.parse().map_err(|_| did_chat_core::Error::Invalid))
            .collect::<did_chat_core::Result<Vec<_>>>()?;
        let mentions = did_chat_core::Mentions::with_user_ids(users);
        Ok(self
            .chat
            .send_text_with_mentions(&room, &body, mentions)
            .await?)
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

#[cfg(test)]
mod tests {
    use super::*;
    use did_login_client::Error as SignError;
    use std::time::Duration;

    #[test]
    fn leave_error_preserves_structured_facts() {
        let error = ChatError::from(did_chat_core::Error::RoomLeaveUncertain {
            http_status: Some(503),
            matrix_code: Some("M_UNAVAILABLE".into()),
        });
        assert!(
            matches!(error, ChatError::RoomLeaveUncertain { http_status: Some(503), matrix_code: Some(code) } if code == "M_UNAVAILABLE")
        );
        assert!(matches!(
            RoomMembership::from(did_chat_core::RoomMembership::Left),
            RoomMembership::Left
        ));
        assert!(matches!(
            RoomMembership::from(did_chat_core::RoomMembership::Unknown),
            RoomMembership::Unknown
        ));
    }
    #[test]
    fn h1_06_sign_in_errors_keep_kind_and_facts() {
        for (error, expected, status, seconds, code) in [
            (
                SignError::SignupClosed { retry_after: None },
                SignInKind::RefusedForNow,
                Some(403),
                None,
                Some("signup_closed"),
            ),
            (
                SignError::OperationInProgress {
                    retry_after: Some(Duration::from_millis(1100)),
                },
                SignInKind::RefusedForNow,
                Some(409),
                Some(2),
                Some("operation_in_progress"),
            ),
            (
                SignError::UpstreamUnavailable {
                    retry_after: Some(Duration::ZERO),
                },
                SignInKind::RefusedForNow,
                Some(503),
                Some(0),
                Some("upstream_unavailable"),
            ),
            (
                SignError::Http(SignInFailure {
                    kind: SignInFailureKind::TemporarilyUnavailable,
                    http_status: Some(503),
                    retry_after: Some(Duration::from_secs(9)),
                    code: None,
                }),
                SignInKind::TemporarilyUnavailable,
                Some(503),
                Some(9),
                None,
            ),
            (
                SignError::Http(SignInFailure {
                    kind: SignInFailureKind::Refused,
                    http_status: Some(409),
                    retry_after: None,
                    code: Some("account_id_reserved".into()),
                }),
                SignInKind::Refused,
                Some(409),
                None,
                Some("account_id_reserved"),
            ),
            (
                SignError::Network,
                SignInKind::TemporarilyUnavailable,
                None,
                None,
                None,
            ),
            (
                SignError::UntrustedDestination,
                SignInKind::Misconfigured,
                None,
                None,
                None,
            ),
            (
                SignError::Signer(SignerError::Unavailable),
                SignInKind::SignerUnavailable,
                None,
                None,
                None,
            ),
            (
                SignError::Signer(SignerError::Cancelled),
                SignInKind::SignerCancelled,
                None,
                None,
                None,
            ),
            (
                SignError::Signer(SignerError::Failed),
                SignInKind::SignerFailed,
                None,
                None,
                None,
            ),
            (
                SignError::Signer(SignerError::Misconfigured),
                SignInKind::Misconfigured,
                None,
                None,
                None,
            ),
            (
                SignError::RandomUnavailable,
                SignInKind::RandomUnavailable,
                None,
                None,
                None,
            ),
            (
                SignError::Database,
                SignInKind::LocalStorage,
                None,
                None,
                None,
            ),
        ] {
            let ChatError::SignIn {
                kind,
                http_status,
                retry_after_seconds,
                code: actual,
                ..
            } = ChatError::from(did_chat_core::Error::from(error))
            else {
                panic!("sign-in error lost")
            };
            assert_eq!(
                (kind, http_status, retry_after_seconds, actual.as_deref()),
                (expected, status, seconds, code)
            );
        }
    }
}

#[uniffi::export]
pub fn short_code(did: String) -> String {
    did_chat_core::onboarding::short_code(&did)
}

#[cfg(test)]
mod reauthorization;
