use super::*;
use matrix_sdk::ruma::events::key::verification::VerificationMethod;
fn supported() -> Vec<VerificationMethod> {
    vec![
        VerificationMethod::SasV1,
        VerificationMethod::QrCodeShowV1,
        VerificationMethod::QrCodeScanV1,
        VerificationMethod::ReciprocateV1,
    ]
}
use matrix_sdk::encryption::verification::{QrVerificationData, Verification};

#[derive(Clone, Debug)]
pub struct TrustState {
    pub cross_signed_device: bool,
    pub verified_account: bool,
    pub identity_changed: bool,
}
#[derive(Clone, Debug, Default)]
pub struct VerificationStatus {
    pub ready: bool,
    pub done: bool,
    pub cancelled: bool,
    pub scanned: bool,
    pub emojis: Vec<String>,
    pub qr: Option<Vec<u8>>,
}
/// The host calls confirmation actions only after a person's explicit approval.
pub enum VerificationAction {
    Accept,
    StartSas,
    AcceptSas,
    CreateQr,
    ConfirmScannedBytes(Vec<u8>),
    ConfirmDisplayedQr,
    ConfirmMatchingEmoji,
    Cancel,
}
impl Chat {
    pub async fn trust(&self, user: &str, device: &str) -> Result<TrustState> {
        let user = UserId::parse(user).map_err(|_| Error::Invalid)?;
        self.with_client(async |c| {
            let encryption = c.encryption();
            let identity = encryption
                .request_user_identity(&user)
                .await
                .map_err(|_| Error::Verification)?;
            let key = encryption
                .get_device(&user, device.into())
                .await
                .map_err(|_| Error::Verification)?;
            Ok(TrustState {
                cross_signed_device: key.is_some_and(|k| k.is_cross_signed_by_owner()),
                verified_account: identity.as_ref().is_some_and(|v| v.is_verified()),
                identity_changed: identity.is_some_and(|v| v.has_verification_violation()),
            })
        })
        .await
    }
    pub async fn request_verification(&self, user: &str, device: Option<&str>) -> Result<String> {
        let user = UserId::parse(user).map_err(|_| Error::Invalid)?;
        self.with_client(async |c| {
            let e = c.encryption();
            let id = e
                .request_user_identity(&user)
                .await
                .map_err(|_| Error::Verification)?
                .ok_or(Error::Verification)?;
            let request = match device {
                Some(dev) => {
                    e.get_device(&user, dev.into())
                        .await
                        .map_err(|_| Error::Verification)?
                        .ok_or(Error::Verification)?
                        .request_verification_with_methods(supported())
                        .await?
                }
                None => id.request_verification_with_methods(supported()).await?,
            };
            Ok(request.flow_id().to_owned())
        })
        .await
    }
    pub async fn verification_status(&self, user: &str, flow: &str) -> Result<VerificationStatus> {
        let user = UserId::parse(user).map_err(|_| Error::Invalid)?;
        self.with_client(async |c| {
            let enc = c.encryption();
            let request = enc
                .get_verification_request(&user, flow)
                .await
                .ok_or(Error::Verification)?;
            let mut state = VerificationStatus {
                ready: request.is_ready(),
                done: request.is_done(),
                cancelled: request.is_cancelled(),
                ..Default::default()
            };
            match enc.get_verification(&user, flow).await {
                Some(Verification::SasV1(sas)) => {
                    state.emojis = sas
                        .emoji()
                        .map(|v| v.iter().map(|e| e.symbol.to_owned()).collect())
                        .unwrap_or_default();
                    state.done |= sas.is_done();
                }
                Some(Verification::QrV1(qr)) => {
                    state.scanned = qr.has_been_scanned();
                    state.done |= qr.is_done();
                    state.qr = qr.to_bytes().ok();
                }
                _ => {}
            }
            Ok(state)
        })
        .await
    }
    pub async fn verify(&self, user: &str, flow: &str, action: VerificationAction) -> Result<()> {
        let user = UserId::parse(user).map_err(|_| Error::Invalid)?;
        self.with_client(async move |c| {
            let enc = c.encryption();
            let req = enc
                .get_verification_request(&user, flow)
                .await
                .ok_or(Error::Verification)?;
            match action {
                VerificationAction::Accept => req.accept_with_methods(supported()).await?,
                VerificationAction::Cancel => req.cancel().await?,
                VerificationAction::StartSas => {
                    req.start_sas().await?.ok_or(Error::Verification)?;
                }
                VerificationAction::CreateQr => {
                    req.generate_qr_code().await?.ok_or(Error::Verification)?;
                }
                VerificationAction::ConfirmScannedBytes(bytes) => {
                    let data =
                        QrVerificationData::try_from(bytes).map_err(|_| Error::Verification)?;
                    req.scan_qr_code(data).await?.ok_or(Error::Verification)?;
                }
                VerificationAction::ConfirmDisplayedQr => {
                    let qr = enc
                        .get_verification(&user, flow)
                        .await
                        .and_then(Verification::qr)
                        .ok_or(Error::Verification)?;
                    if !qr.has_been_scanned() {
                        return Err(Error::Verification);
                    }
                    qr.confirm().await?;
                }
                VerificationAction::AcceptSas => {
                    enc.get_verification(&user, flow)
                        .await
                        .and_then(Verification::sas)
                        .ok_or(Error::Verification)?
                        .accept()
                        .await?
                }
                VerificationAction::ConfirmMatchingEmoji => {
                    let sas = enc
                        .get_verification(&user, flow)
                        .await
                        .and_then(Verification::sas)
                        .ok_or(Error::Verification)?;
                    if sas.emoji().is_none() {
                        return Err(Error::Verification);
                    }
                    sas.confirm().await?;
                }
            }
            Ok(())
        })
        .await
    }
    pub async fn withdraw_account_verification(&self, user: &str) -> Result<()> {
        let user = UserId::parse(user).map_err(|_| Error::Invalid)?;
        self.with_client(async |c| {
            let identity = c
                .encryption()
                .request_user_identity(&user)
                .await
                .map_err(|_| Error::Verification)?
                .ok_or(Error::Verification)?;
            identity
                .withdraw_verification()
                .await
                .map_err(|_| Error::Verification)?;
            Ok(())
        })
        .await
    }
}
