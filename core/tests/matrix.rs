use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use did_chat_core::{Chat, Error, Login, TrustSettings, VerificationAction, VerificationStatus};
use did_login_client::{Error as SignError, PlatformSignature, Signer, Transport};
use ed25519_dalek::{Signer as _, SigningKey};
use rand::RngCore;
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
struct Software {
    seed: [u8; 32],
    ec: bool,
}
#[async_trait]
impl Signer for Software {
    fn public_jwk(&self) -> Result<Value, SignError> {
        if self.ec {
            let key = p256::ecdsa::SigningKey::from_slice(&self.seed).unwrap();
            let p = key.verifying_key().to_encoded_point(false);
            let raw = p.as_bytes();
            Ok(
                json!({"kty":"EC","crv":"P-256","x":URL_SAFE_NO_PAD.encode(&raw[1..33]),"y":URL_SAFE_NO_PAD.encode(&raw[33..])}),
            )
        } else {
            Ok(
                json!({"kty":"OKP","crv":"Ed25519","x":URL_SAFE_NO_PAD.encode(SigningKey::from_bytes(&self.seed).verifying_key().as_bytes())}),
            )
        }
    }
    async fn sign(&self, msg: &[u8]) -> Result<PlatformSignature, SignError> {
        if self.ec {
            let sig: p256::ecdsa::Signature = p256::ecdsa::SigningKey::from_slice(&self.seed)
                .unwrap()
                .sign(msg);
            Ok(PlatformSignature::P256Der(sig.to_der().to_bytes().to_vec()))
        } else {
            Ok(PlatformSignature::Raw(
                SigningKey::from_bytes(&self.seed).sign(msg).to_bytes(),
            ))
        }
    }
}
fn private(dir: &Path, ec: bool) -> TestResult<Arc<dyn Signer>> {
    fs::create_dir_all(dir)?;
    let path = dir.join("software-signer");
    let mut seed = [0; 32];
    if path.exists() {
        seed.copy_from_slice(&fs::read(path)?);
    } else {
        rand::rngs::OsRng.fill_bytes(&mut seed);
        fs::write(path, seed)?;
    }
    Ok(Arc::new(Software { seed, ec }))
}
async fn login(name: &str, ec: bool) -> TestResult<Login> {
    login_with_settings(name, ec, TrustSettings::default()).await
}
async fn login_with_settings(name: &str, ec: bool, settings: TrustSettings) -> TestResult<Login> {
    let dir = PathBuf::from(env::var("CHAT_TEST_STORE")?).join(name);
    let site = env::var("CHAT_TEST_SITE")?;
    let addr = format!("127.0.0.1:{}", env::var("CHAT_TEST_PORT")?).parse()?;
    let mut transport = Transport::default();
    transport.add_ca(&fs::read(env::var("CHAT_TEST_CA")?)?)?;
    for prefix in ["matrix", "op", "mas"] {
        transport.resolve(format!("{prefix}.{site}"), addr);
    }
    let signer = private(&dir, ec)?;
    Ok(Login::discover(
        &format!("https://matrix.{site}"),
        "test.siwk",
        dir,
        signer,
        transport,
        settings,
    )
    .await?)
}
async fn cycle(clients: &[&Chat]) -> TestResult {
    for chat in clients {
        chat.sync_once(10).await?;
    }
    Ok(())
}
async fn ready_for_sync(clients: &[&Chat]) -> TestResult {
    for _ in 0..3 {
        cycle(clients).await?;
    }
    Ok(())
}
async fn wait_state(
    a: &Chat,
    b: &Chat,
    flow: &str,
    ready: impl Fn(&VerificationStatus) -> bool,
) -> TestResult<VerificationStatus> {
    for _ in 0..60 {
        cycle(&[a, b]).await?;
        if let Ok(state) = a.verification_status(b.user_id(), flow).await {
            if state.cancelled {
                return Err("verification was cancelled".into());
            }
            if ready(&state) {
                return Ok(state);
            }
        }
    }
    Err("verification progress timed out".into())
}
async fn interactive(a: &Chat, b: &Chat, qr: bool, own: bool) -> TestResult {
    let flow = a
        .request_verification(b.user_id(), own.then_some(b.device_id()))
        .await
        .map_err(|e| format!("start verification: {e}"))?;
    for invite in b.invites().await? {
        b.join(&invite).await?;
    }
    wait_state(b, a, &flow, |_| true)
        .await
        .map_err(|e| format!("incoming verification request: {e}"))?;
    b.verify(a.user_id(), &flow, VerificationAction::Accept)
        .await?;
    wait_state(a, b, &flow, |s| s.ready)
        .await
        .map_err(|e| format!("verification ready: {e}"))?;
    if qr {
        a.verify(b.user_id(), &flow, VerificationAction::CreateQr)
            .await?;
        let bytes = a
            .verification_status(b.user_id(), &flow)
            .await?
            .qr
            .ok_or("missing QR")?;
        b.verify(
            a.user_id(),
            &flow,
            VerificationAction::ConfirmScannedBytes(bytes),
        )
        .await?;
        let scan = wait_state(a, b, &flow, |s| s.scanned)
            .await
            .map_err(|e| format!("QR scanned: {e}"))?;
        assert!(!scan.done);
        a.verify(b.user_id(), &flow, VerificationAction::ConfirmDisplayedQr)
            .await?;
    } else {
        a.verify(b.user_id(), &flow, VerificationAction::StartSas)
            .await?;
        let mut accepted = false;
        for _ in 0..40 {
            cycle(&[a, b]).await?;
            if b.verify(a.user_id(), &flow, VerificationAction::AcceptSas)
                .await
                .is_ok()
            {
                accepted = true;
                break;
            }
        }
        assert!(accepted, "SAS start not received");
        let left = wait_state(a, b, &flow, |s| s.emojis.len() == 7).await?;
        let right = wait_state(b, a, &flow, |s| s.emojis.len() == 7).await?;
        assert_eq!(left.emojis, right.emojis);
        b.verify(a.user_id(), &flow, VerificationAction::ConfirmMatchingEmoji)
            .await?;
        a.verify(b.user_id(), &flow, VerificationAction::ConfirmMatchingEmoji)
            .await?;
    }
    for _ in 0..60 {
        cycle(&[a, b]).await?;
        let verified = if own {
            a.trust(b.user_id(), b.device_id())
                .await?
                .cross_signed_device
        } else {
            a.trust(b.user_id(), b.device_id()).await?.verified_account
        };
        if verified {
            return Ok(());
        }
    }
    Err("verification completed without trusted identity".into())
}
async fn received(
    chat: &Chat,
    events: &mut tokio::sync::broadcast::Receiver<did_chat_core::Message>,
    id: &str,
) -> TestResult<bool> {
    for _ in 0..8 {
        chat.sync_once(30).await?;
        while let Ok(msg) = events.try_recv() {
            if msg.event_id == id {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real local MAS/Synapse stack"]
async fn sdk_lifecycle() -> TestResult {
    let a = login("alice", true)
        .await?
        .sign_up(None, None, None)
        .await?;
    let b = login("bob", false).await?.sign_up(None, None, None).await?;
    cycle(&[&a, &b]).await?;
    a.bootstrap_cross_signing().await?;
    b.bootstrap_cross_signing().await?;
    ready_for_sync(&[&a, &b]).await?;
    let room = a.create_dm(b.user_id()).await?;
    b.join(&room).await?;
    ready_for_sync(&[&a, &b]).await?;
    let group = a.create_room(vec![]).await?;
    let dir = PathBuf::from(env::var("CHAT_TEST_STORE")?).join("alice/sign-in.sqlite");
    let payload: Vec<u8> = rusqlite::Connection::open(dir)?.query_row(
        "SELECT payload FROM did_login_sessions",
        [],
        |r| r.get(0),
    )?;
    let credential: did_login_client::IntegrationSession = serde_json::from_slice(&payload)?;
    let site = env::var("CHAT_TEST_SITE")?;
    let mut transport = Transport::default();
    transport.add_ca(&fs::read(env::var("CHAT_TEST_CA")?)?)?;
    transport.resolve(
        format!("matrix.{site}"),
        format!("127.0.0.1:{}", env::var("CHAT_TEST_PORT")?).parse()?,
    );
    let http = transport.https_client()?;
    let api = format!("https://matrix.{site}/_matrix/client/v3");
    for encrypted_room in [&group, &room] {
        let response = http
            .get(format!(
                "{api}/rooms/{encrypted_room}/state/m.room.encryption/"
            ))
            .bearer_auth(&credential.access_token)
            .send()
            .await?;
        assert_eq!(
            response.json::<Value>().await?["algorithm"],
            "m.megolm.v1.aes-sha2"
        );
    }
    for path in [
        "room_keys/version".to_owned(),
        format!(
            "user/{}/account_data/m.secret_storage.default_key",
            a.user_id()
        ),
    ] {
        let response = http
            .get(format!("{api}/{path}"))
            .bearer_auth(&credential.access_token)
            .send()
            .await?;
        assert_eq!(response.status(), 404);
    }
    let initial = b.trust(a.user_id(), a.device_id()).await?;
    assert!(initial.cross_signed_device);
    assert!(!initial.verified_account);
    let mut events = b.subscribe();
    let id = a.send_text(&room, "encrypted SDK acceptance").await?;
    assert!(received(&b, &mut events, &id).await?);
    println!("P1 secure defaults and initial encrypted message passed");
    Box::pin(interactive(&a, &b, false, false)).await?;
    println!("P1 emoji verification passed");
    let c = login("charlie", false)
        .await?
        .sign_up(None, None, None)
        .await?;
    c.sync_once(10).await?;
    c.bootstrap_cross_signing().await?;
    let qr_room = a.create_dm(c.user_id()).await?;
    c.join(&qr_room).await?;
    ready_for_sync(&[&a, &c]).await?;
    Box::pin(interactive(&a, &c, true, false))
        .await
        .map_err(|e| format!("independent cross-user QR: {e}"))?;
    println!("P1 cross-user QR verified another account's master key");
    let extra_login = login_with_settings(
        "second-key",
        false,
        TrustSettings {
            cross_signed_senders: false,
            cross_signed_recipients: false,
        },
    )
    .await?;
    let code = a.authorize_key(extra_login.did(), Some("second")).await?;
    let extra = extra_login.enroll(a.account_id().to_owned(), &code).await?;
    ready_for_sync(&[&a, &b, &extra]).await?;
    assert_eq!(extra.user_id(), a.user_id());
    assert!(
        !b.trust(extra.user_id(), extra.device_id())
            .await?
            .cross_signed_device
    );
    let unsigned = extra.send_text(&room, "unsigned sender").await?;
    assert!(!received(&b, &mut events, &unsigned).await?);
    let mut extra_events = extra.subscribe();
    let protected = b.send_text(&room, "before device verification").await?;
    assert!(!received(&extra, &mut extra_events, &protected).await?);
    Box::pin(interactive(&a, &extra, true, true)).await?;
    ready_for_sync(&[&b, &extra]).await?;
    assert!(
        b.trust(extra.user_id(), extra.device_id())
            .await?
            .cross_signed_device
    );
    let after = b.send_text(&room, "after device verification").await?;
    assert!(received(&extra, &mut extra_events, &after).await?);
    println!("P1 QR self-verification, explicit confirmation and room-key distribution passed");
    let keys = a.identity_keys().await?;
    let child = std::process::Command::new(env::current_exe()?)
        .args(["--ignored", "--exact", "second_process", "--nocapture"])
        .env("CHAT_TEST_ACCOUNT", a.account_id())
        .spawn()?;
    let wait = tokio::task::spawn_blocking(move || {
        let mut child = child;
        child.wait()
    });
    a.sync_once(10).await?;
    assert!(wait.await??.success());
    // Both futures are submitted before handover finishes. The queued send must use
    // the restored client, keep the device keys and reach the encrypted room once.
    let (synced, pending) = tokio::join!(
        a.sync_once(10),
        a.send_text(&room, "pending during handover")
    );
    synced?;
    assert!(received(&b, &mut events, &pending?).await?);
    assert_eq!(keys, a.identity_keys().await?);
    let again = b.send_text(&room, "after reload").await?;
    let mut listener = a.subscribe();
    assert!(received(&a, &mut listener, &again).await?);
    b.reset_cross_signing()
        .await
        .map_err(|e| format!("SDK cross-signing reset: {e}"))?;
    println!("P1 SDK identity reset succeeded");
    ready_for_sync(&[&a, &b]).await?;
    let changed = a.trust(b.user_id(), b.device_id()).await?;
    assert!(!changed.verified_account);
    assert!(changed.identity_changed);
    assert!(matches!(
        a.send_text(&room, "withheld").await,
        Err(Error::VerifiedUserChangedIdentity)
    ));
    a.withdraw_account_verification(b.user_id()).await?;
    if b.trust(a.user_id(), a.device_id()).await?.identity_changed {
        b.withdraw_account_verification(a.user_id()).await?;
    }
    ready_for_sync(&[&a, &b]).await?;
    println!("P1 changed identity detected and explicitly acknowledged");
    Box::pin(interactive(&a, &b, false, false))
        .await
        .map_err(|e| format!("verify replacement: {e}"))?;
    assert!(a.trust(b.user_id(), b.device_id()).await?.verified_account);
    let recovered = a.send_text(&room, "reverified replacement").await?;
    assert!(received(&b, &mut events, &recovered).await?);
    println!(
        "P1 concurrent process sync, persistent keys, identity change and cross-account QR passed"
    );
    Ok(())
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "launched only by the lifecycle test"]
async fn second_process() -> TestResult {
    let account = env::var("CHAT_TEST_ACCOUNT")?;
    let chat = login("alice", true).await?.resume(account).await?;
    chat.sync_once(1).await?;
    // Expire the cached local integration credential; the provider issues a real replacement.
    let db = rusqlite::Connection::open(
        PathBuf::from(env::var("CHAT_TEST_STORE")?).join("alice/sign-in.sqlite"),
    )?;
    db.execute("UPDATE did_login_sessions SET expires_at=0", [])?;
    chat.sync_once(1).await?;
    tokio::time::sleep(Duration::from_millis(25)).await;
    Ok(())
}

#[tokio::test]
#[ignore = "disposable homeserver discovery variants"]
async fn reject_profile() -> TestResult {
    let outcome = login("refused-discovery", true).await;
    assert!(matches!(
        outcome
            .err()
            .and_then(|e| e.downcast::<Error>().ok())
            .as_deref(),
        Some(Error::Profile)
    ));
    Ok(())
}
