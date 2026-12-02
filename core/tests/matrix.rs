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
    verify_pair(a, b, qr, own, own).await
}

async fn verify_pair(a: &Chat, b: &Chat, qr: bool, own: bool, to_device: bool) -> TestResult {
    let flow = a
        .request_verification(b.user_id(), to_device.then_some(b.device_id()))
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
    let dir = PathBuf::from(env::var("CHAT_TEST_STORE")?).join("alice/core.sqlite");
    let access: String = rusqlite::Connection::open(dir)?.query_row(
        "SELECT access FROM oauth_session",
        [],
        |r| r.get(0),
    )?;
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
            .bearer_auth(&access)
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
            .bearer_auth(&access)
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
    // An invalid enrollment for a different account must leave this store available.
    let refused = login("second-key", false)
        .await?
        .enroll(b.account_id().to_owned(), "invalid-fixture-code")
        .await;
    assert!(matches!(
        refused,
        Err(Error::SignIn(did_login_client::Error::Provider(_)))
    ));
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
    let store = PathBuf::from(env::var("CHAT_TEST_STORE")?);
    tokio::time::timeout(Duration::from_secs(20), async {
        while !store.join("child-ready").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    let db = rusqlite::Connection::open(store.join("alice/core.sqlite"))?;
    let generation = || {
        db.query_row("SELECT generation FROM oauth_session", [], |row| {
            row.get::<_, i64>(0)
        })
    };
    let before = generation()?;
    db.execute("UPDATE oauth_session SET expires=0", [])?;
    fs::write(store.join("renew"), b"ready")?;
    a.sync_once(10).await?;
    assert!(wait.await??.success());
    assert_eq!(
        generation()?,
        before + 1,
        "only one process may rotate the session"
    );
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
    assert!(matches!(
        b.reset_cross_signing().await,
        Err(Error::ResetUnavailable)
    ));
    assert!(a.trust(b.user_id(), b.device_id()).await?.verified_account);

    let crash = std::process::Command::new(env::current_exe()?)
        .args(["--ignored", "--exact", "interrupted_refresh", "--nocapture"])
        .status()?;
    assert_eq!(crash.code(), Some(42));
    a.sync_once(1).await?;
    assert_eq!(keys, a.identity_keys().await?);
    println!("P1 recovered an interrupted MAS refresh with the same local device keys");

    // Surface the original write failure, repair the credential, and allow a caller
    // to choose whether to retry the operation.
    let db = rusqlite::Connection::open(
        PathBuf::from(env::var("CHAT_TEST_STORE")?).join("alice/core.sqlite"),
    )?;
    db.execute(
        "UPDATE oauth_session SET access='invalid-fixture-token', generation=generation+1",
        [],
    )?;
    let result = a.create_room(vec![]).await;
    assert!(
        matches!(result, Err(Error::Matrix(ref err)) if matches!(err.client_api_error_kind(),
        Some(matrix_sdk::ruma::api::error::ErrorKind::UnknownToken{..})))
    );
    assert!(a.create_room(vec![]).await.is_ok());
    Ok(())
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "launched only by the lifecycle test"]
async fn second_process() -> TestResult {
    let account = env::var("CHAT_TEST_ACCOUNT")?;
    let chat = login("alice", true).await?.resume(account).await?;
    chat.sync_once(1).await?;
    let store = PathBuf::from(env::var("CHAT_TEST_STORE")?);
    fs::write(store.join("child-ready"), b"ready")?;
    tokio::time::timeout(Duration::from_secs(20), async {
        while !store.join("renew").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    chat.sync_once(1).await?;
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

#[tokio::test]
#[ignore = "disposable rendered deployment"]
async fn issuer_login_and_refresh() -> TestResult {
    let root = PathBuf::from(env::var("CHAT_TEST_STORE")?);
    let admission = serde_json::from_slice(&fs::read(root.join("admission.json"))?)?;
    let chat = login("probe", false)
        .await?
        .sign_up(None, None, Some(admission))
        .await?;
    chat.sync_once(1).await?;
    rusqlite::Connection::open(root.join("probe/core.sqlite"))?
        .execute("UPDATE oauth_session SET expires=0", [])?;
    chat.sync_once(1).await?;

    let admission = serde_json::from_slice(&fs::read(root.join("recipient-admission.json"))?)?;
    let recipient = login("recipient", false)
        .await?
        .sign_up(None, None, Some(admission))
        .await?;
    cycle(&[&chat, &recipient]).await?;
    chat.bootstrap_cross_signing().await?;
    recipient.bootstrap_cross_signing().await?;
    ready_for_sync(&[&chat, &recipient]).await?;
    let room = chat.create_dm(recipient.user_id()).await?;
    recipient.join(&room).await?;
    ready_for_sync(&[&chat, &recipient]).await?;
    let mut events = recipient.subscribe();
    let sent = chat.send_text(&room, "single-server ingress check").await?;
    assert!(received(&recipient, &mut events, &sent).await?);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real issuer, MAS and two enrolled devices"]
async fn provider_matrix_lifecycle() -> TestResult {
    let a = login("original", true)
        .await?
        .sign_up(None, None, None)
        .await?;
    let account = a.account_id().to_string();
    let next = login("replacement", false).await?;
    let code = a.authorize_key(next.did(), None).await?;
    let b = next.enroll(account.clone(), &code).await?;
    assert_eq!(a.user_id(), b.user_id());
    assert_ne!(a.device_id(), b.device_id());
    a.sync_once(1).await?;
    b.sync_once(1).await?;
    let keys = b.identity_keys().await?;
    b.remove_key(&account).await?;
    assert!(
        login("original", true)
            .await?
            .sign_up(None, None, None)
            .await
            .is_err()
    );
    let root = PathBuf::from(env::var("CHAT_TEST_STORE")?);
    rusqlite::Connection::open(root.join("original/core.sqlite"))?
        .execute("UPDATE oauth_session SET expires=0", [])?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(150);
    loop {
        let db = rusqlite::Connection::open(root.join("original/core.sqlite"))?;
        db.execute("UPDATE oauth_session SET expires=0", [])?;
        drop(db);
        match a.sync_once(1).await {
            Err(Error::SignIn(did_login_client::Error::Provider(_))) => break,
            Err(e) => return Err(e.into()),
            Ok(_) => (),
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "removed enrollment still has Matrix access"
        );
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    b.sync_once(1).await?;
    assert_eq!(keys, b.identity_keys().await?);
    assert!(matches!(
        b.reset_cross_signing().await,
        Err(Error::ResetUnavailable)
    ));
    Ok(())
}

#[tokio::test]
#[ignore = "real provider with an operator-reapplied broker registration"]
async fn relink_after_registration() -> TestResult {
    let root = PathBuf::from(env::var("CHAT_TEST_STORE")?);
    let db = rusqlite::Connection::open(root.join("replacement/core.sqlite"))?;
    let (account, matrix_user): (String, String) =
        db.query_row("SELECT account, user_id FROM oauth_session", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
    let existing = login("replacement", false)
        .await?
        .resume(account.clone())
        .await?;
    let next = login("third", true).await?;
    let code = existing.authorize_key(next.did(), None).await?;
    let fresh = next.enroll(account, &code).await?;
    assert_eq!(fresh.user_id(), matrix_user);
    let localpart = fresh
        .user_id()
        .trim_start_matches('@')
        .split(':')
        .next()
        .unwrap();
    assert_eq!(localpart.len(), 64);
    assert!(
        localpart
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
    fresh.sync_once(1).await?;
    Ok(())
}

#[tokio::test]
#[ignore = "operator controls the disposable provider's approval mode"]
async fn approval_and_lock() -> TestResult {
    let pending = login("pending", false).await?;
    let account = pending.did().to_owned();
    let root = PathBuf::from(env::var("CHAT_TEST_STORE")?);
    fs::write(root.join("pending-account"), &account)?;
    match env::var("CHAT_TEST_STATE")?.as_str() {
        "pending" => assert!(matches!(pending.sign_up(None,None,None).await,
            Err(Error::SignIn(did_login_client::Error::Provider(ref code))) if code == "account_pending")),
        "active" => {
            pending.resume(account).await?.sync_once(1).await?;
        }
        "locked" => {
            for (name, ec) in [("pending", false), ("replacement", false), ("third", true)] {
                let db = rusqlite::Connection::open(root.join(name).join("core.sqlite"))?;
                let bound: String =
                    db.query_row("SELECT account FROM oauth_session", [], |row| row.get(0))?;
                let deadline = tokio::time::Instant::now() + Duration::from_secs(150);
                loop {
                    db.execute("UPDATE oauth_session SET expires=0", [])?;
                    match login(name, ec).await?.resume(bound.clone()).await {
                        Err(Error::SignIn(did_login_client::Error::Provider(code)))
                            if code == "account_locked" =>
                        {
                            break;
                        }
                        Ok(_) => (),
                        Err(err) => return Err(err.into()),
                    }
                    assert!(
                        tokio::time::Instant::now() < deadline,
                        "locked account retained its session"
                    );
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
        _ => panic!("unknown fixture state"),
    }
    Ok(())
}

#[tokio::test]
#[ignore = "parent terminates this process after a real, unpersisted MAS rotation"]
async fn interrupted_refresh() -> TestResult {
    let site = env::var("CHAT_TEST_SITE")?;
    let root = PathBuf::from(env::var("CHAT_TEST_STORE")?).join("alice");
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .open(root.join("oauth.lock"))?;
    lock.lock()?;
    let db = rusqlite::Connection::open(root.join("core.sqlite"))?;
    let refresh: String =
        db.query_row("SELECT refresh FROM oauth_session", [], |row| row.get(0))?;
    db.execute("UPDATE oauth_session SET expires=0", [])?;
    let mut transport = Transport::default();
    transport.add_ca(&fs::read(env::var("CHAT_TEST_CA")?)?)?;
    transport.resolve(
        format!("mas.{site}"),
        format!("127.0.0.1:{}", env::var("CHAT_TEST_PORT")?).parse()?,
    );
    let response = transport
        .https_client()?
        .post(format!("https://mas.{site}/oauth2/token"))
        .form(&[
            ("client_id", "01J00000000000000000000003"),
            ("grant_type", "refresh_token"),
            ("refresh_token", &refresh),
        ])
        .send()
        .await?
        .error_for_status()?
        .json::<Value>()
        .await?;
    assert!(
        response["refresh_token"]
            .as_str()
            .is_some_and(|rotated| rotated != refresh)
    );
    // Exit with the lock held and the replacement credential lost. The parent sees only
    // the previous row and must recover through the normal public client entry point.
    std::process::exit(42);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "P1 observes a real peer before and after restoring a disposable server backup"]
async fn peer_identity_continuity() -> TestResult {
    let root = PathBuf::from(env::var("CHAT_TEST_STORE")?);
    let setup = root.join("identity-fixture.json");
    let stage = env::var("CHAT_TEST_RESTORE_STAGE")?;
    if stage == "snapshot" {
        let a = login("observer", true)
            .await?
            .sign_up(None, None, None)
            .await?;
        let b = login("peer", false)
            .await?
            .sign_up(None, None, None)
            .await?;
        let replacement = login("restored-peer", false).await?;
        let code = b.authorize_key(replacement.did(), None).await?;
        let restored = replacement.enroll(b.account_id().to_owned(), &code).await?;
        cycle(&[&a, &b, &restored]).await?;
        a.bootstrap_cross_signing().await?;
        let room = a.create_dm(b.user_id()).await?;
        b.join(&room).await?;
        restored.sync_once(5).await?;
        ready_for_sync(&[&a, &b]).await?;
        fs::write(
            setup,
            serde_json::to_vec(&(a.account_id(), b.account_id(), room))?,
        )?;
        return Ok(());
    }

    let (observer, peer, room): (String, String, String) =
        serde_json::from_slice(&fs::read(setup)?)?;
    let a = login("observer", true).await?.resume(observer).await?;
    let name = if stage == "verify" {
        "peer"
    } else {
        "restored-peer"
    };
    let b = login(name, false).await?.resume(peer).await?;
    b.bootstrap_cross_signing().await?;
    ready_for_sync(&[&a, &b]).await?;
    if stage == "restored" {
        let changed = a.trust(b.user_id(), b.device_id()).await?;
        assert!(changed.identity_changed && !changed.verified_account);
        assert!(matches!(
            a.send_text(&room, "withheld").await,
            Err(Error::VerifiedUserChangedIdentity)
        ));
        a.withdraw_account_verification(b.user_id()).await?;
    }
    if stage == "restored" {
        // This enrolled device establishes its own Olm session after the restore.
        Box::pin(verify_pair(&a, &b, false, false, true)).await?;
        ready_for_sync(&[&a, &b]).await?;
    } else {
        Box::pin(interactive(&a, &b, false, false)).await?;
    }
    assert!(a.trust(b.user_id(), b.device_id()).await?.verified_account);
    if stage == "restored" {
        let mut events = b.subscribe();
        let sent = a.send_text(&room, "reverified peer").await?;
        assert!(received(&b, &mut events, &sent).await?);
    }
    Ok(())
}

#[tokio::test]
#[ignore = "disposable trusted discovery and authorization-response variants"]
async fn reject_wrong_broker() -> TestResult {
    let outcome = login("broker-check", true)
        .await?
        .sign_up(None, None, None)
        .await;
    assert!(matches!(
        outcome,
        Err(Error::SignIn(did_login_client::Error::UntrustedDestination))
    ));
    Ok(())
}
