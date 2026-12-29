use did_chat_core::{Chat, Error, Login, TrustSettings, VerificationAction, VerificationStatus};
use did_login_client::{PlatformSignature, Signer, Transport};
#[path = "support/signer.rs"]
mod signer;
use signer::private;

use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
async fn login(name: &str, ec: bool) -> TestResult<Login> {
    login_with_settings(name, ec, TrustSettings::default()).await
}
async fn login_with_settings(name: &str, ec: bool, settings: TrustSettings) -> TestResult<Login> {
    let dir = PathBuf::from(env::var("CHAT_TEST_STORE")?).join(name);
    let signer = private(&dir, ec)?;
    discover(dir, signer, settings).await
}
async fn discover(
    dir: PathBuf,
    signer: Arc<dyn Signer>,
    settings: TrustSettings,
) -> TestResult<Login> {
    discover_at(dir, signer, settings, None).await
}

async fn discover_at(
    dir: PathBuf,
    signer: Arc<dyn Signer>,
    settings: TrustSettings,
    proxy: Option<u16>,
) -> TestResult<Login> {
    let site = env::var("CHAT_TEST_SITE")?;
    let addr = format!("127.0.0.1:{}", env::var("CHAT_TEST_PORT")?).parse()?;
    let mut transport = Transport::default();
    transport.add_ca(&fs::read(env::var("CHAT_TEST_CA")?)?)?;
    for prefix in ["matrix", "op", "mas"] {
        let target = match (prefix, proxy) {
            ("matrix", Some(port)) => format!("127.0.0.1:{port}").parse()?,
            _ => addr,
        };
        transport.resolve(format!("{prefix}.{site}"), target);
    }
    Ok(Login::discover(
        &format!("https://matrix.{site}"),
        &env::var("CHAT_TEST_NAMESPACE").unwrap_or_else(|_| "org.oma3.chat".into()),
        dir,
        signer,
        transport,
        settings,
    )
    .await?)
}

// Record each freshly signed request across explicit attempts.
struct SetupSigner {
    key: Arc<dyn Signer>,
    nonces: std::sync::Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl Signer for SetupSigner {
    fn public_jwk(&self) -> Result<Value, did_login_client::SignerError> {
        self.key.public_jwk()
    }

    async fn sign(
        &self,
        message: &[u8],
    ) -> Result<PlatformSignature, did_login_client::SignerError> {
        let input = std::str::from_utf8(message).unwrap();
        if input
            .lines()
            .any(|line| line == r#""@path": /did-root-auth/v1/register"#)
        {
            let nonce = input
                .split_once(";nonce=\"")
                .unwrap()
                .1
                .split('"')
                .next()
                .unwrap();
            self.nonces.lock().unwrap().push(nonce.to_owned());
        }
        self.key.sign(message).await
    }
}

async fn wait_for_signal(path: &Path) -> TestResult {
    tokio::time::timeout(Duration::from_secs(20), async {
        while !path.try_exists()? {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Ok::<_, std::io::Error>(())
    })
    .await??;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "H1 real signed signup, decision fixture and Matrix sign-in"]
async fn signup_requires_an_explicit_fresh_attempt() -> TestResult {
    let root = PathBuf::from(env::var("CHAT_TEST_STORE")?);
    let signals = root.parent().unwrap().join("signals");
    let dir = root.join("setup-agent");
    let signer = Arc::new(SetupSigner {
        key: private(&dir, false)?,
        nonces: Default::default(),
    });
    let attempt = async || -> TestResult<did_chat_core::Result<Chat>> {
        let login = discover(dir.clone(), signer.clone(), TrustSettings::default()).await?;
        Ok(tokio::time::timeout(Duration::from_secs(10), login.sign_up(None, None, None)).await?)
    };
    fs::write(signals.join("deny"), [])?;
    assert!(matches!(
        attempt().await?,
        Err(Error::SignIn(did_login_client::Error::SignupClosed { .. }))
    ));
    assert!(signals.join("denied").exists());
    assert_eq!(signer.nonces.lock().unwrap().len(), 1);
    fs::remove_file(signals.join("deny"))?;
    fs::write(signals.join("offline"), [])?;
    assert!(matches!(
        attempt().await?,
        Err(Error::SignIn(
            did_login_client::Error::UpstreamUnavailable { .. }
        ))
    ));
    assert!(signals.join("unavailable").exists());
    assert_eq!(signer.nonces.lock().unwrap().len(), 2);
    fs::remove_file(signals.join("offline"))?;
    let admitted = attempt().await??;
    let account = admitted.account_id().to_owned();
    let user = admitted.user_id().to_owned();
    drop(admitted);
    {
        let nonces = signer.nonces.lock().unwrap();
        assert_eq!(nonces.len(), 3);
        assert_eq!(
            nonces
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len(),
            nonces.len()
        );
    }
    // Admission already succeeded. Resume with the original key while new signup is unavailable.
    fs::remove_file(signals.join("unavailable"))?;
    fs::write(signals.join("offline"), [])?;
    let returning = login("setup-agent", false).await?;
    assert_eq!(returning.did(), account);
    let chat = returning.resume(account.clone()).await?;
    chat.sync_once(1).await?;
    assert_eq!(chat.account_id(), account);
    assert_eq!(chat.user_id(), user);
    assert!(
        !signals.join("unavailable").exists(),
        "resume consulted the evaluator"
    );
    let next = login("setup-replacement", true).await?;
    let code = chat.authorize_key(next.did(), None).await?;
    let replacement = next.enroll(account.clone(), &code).await?;
    replacement.remove_key(&account).await?;
    assert!(matches!(
        login("setup-agent", false).await?.sign_up(None, None, None).await,
        Err(Error::SignIn(did_login_client::Error::Http(failure))) if failure.kind == did_login_client::FailureKind::Refused && failure.http_status == Some(409) && failure.code.as_deref() == Some("account_id_reserved")
    ));
    assert_eq!(replacement.user_id(), chat.user_id());
    replacement.sync_once(1).await?;
    fs::remove_file(signals.join("offline"))?;
    Ok(())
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
        Err(Error::SignIn(did_login_client::Error::Http(failure))) if failure.code.as_deref() == Some("enrollment_code_invalid")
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
        Some(Error::DiscoveryDocument { url, reason })
            if url.path() == "/.well-known/matrix/client" && reason.contains("org.oma3.chat.did_login")
    ));
    Ok(())
}

#[tokio::test]
#[ignore = "disposable rendered deployment"]
async fn issuer_account_after_evaluation_switch() -> TestResult {
    let root = PathBuf::from(env::var("CHAT_TEST_STORE")?);
    let invitation = fs::read_to_string(root.join("outstanding-invitation"))?;
    let admission = serde_json::json!({"type": "issuer", "token": invitation.trim()});
    let signup = login("unused-invitation", true)
        .await?
        .sign_up(None, None, Some(admission))
        .await;
    assert!(
        matches!(signup, Err(Error::SignIn(did_login_client::Error::Http(failure)))
        if failure.http_status == Some(403) && failure.code.as_deref() == Some("admission_invalid"))
    );
    let ids: (String, String, String) = rusqlite::Connection::open(root.join("probe/core.sqlite"))?
        .query_row(
            "SELECT account,user_id,device_id FROM oauth_session",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
    let chat = login("probe", false)
        .await?
        .sign_up(None, None, None)
        .await?;
    assert_eq!(
        (chat.account_id(), chat.user_id(), chat.device_id()),
        (ids.0.as_str(), ids.1.as_str(), ids.2.as_str())
    );
    chat.sync_once(5).await?;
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
#[ignore = "H1 shared database and delayed signup evaluator"]
async fn returning_users_during_admission() -> TestResult {
    let root = PathBuf::from(env::var("CHAT_TEST_STORE")?);
    let signals = root.parent().unwrap().join("signals");
    let sender = login("sender", false)
        .await?
        .sign_up(None, None, None)
        .await?;
    let peer = login("peer", true).await?.sign_up(None, None, None).await?;
    sender.bootstrap_cross_signing().await?;
    peer.bootstrap_cross_signing().await?;
    ready_for_sync(&[&sender, &peer]).await?;
    let room = sender.create_dm(peer.user_id()).await?;
    peer.join(&room).await?;
    ready_for_sync(&[&sender, &peer]).await?;
    let returning = login("returning", false)
        .await?
        .sign_up(None, None, None)
        .await?;
    let returning_account = returning.account_id().to_owned();
    let returning_user = returning.user_id().to_owned();
    let returning_device = returning.device_id().to_owned();
    drop(returning);
    // Remove only this fixture's OAuth session. Its device key and crypto store
    // survive, so resume must perform a fresh key sign-in for the same device.
    let db = rusqlite::Connection::open(root.join("sender/core.sqlite"))?;
    let refresh = || {
        db.query_row("SELECT refresh FROM oauth_session", [], |r| {
            r.get::<_, String>(0)
        })
    };
    let returning_traffic = async |message: &str| -> TestResult {
        rusqlite::Connection::open(root.join("returning/core.sqlite"))?
            .execute("DELETE FROM oauth_session", [])?;
        let fresh = login("returning", false).await?;
        let before = refresh()?;
        db.execute("UPDATE oauth_session SET expires=0", [])?;
        let mut events = peer.subscribe();
        let (new_session, sent) = tokio::try_join!(
            fresh.resume(returning_account.clone()),
            sender.send_text(&room, message)
        )?;
        assert_eq!(new_session.user_id(), returning_user);
        assert_eq!(new_session.device_id(), returning_device);
        assert!(
            refresh()? != before,
            "MAS must rotate the sender refresh token"
        );
        assert!(received(&peer, &mut events, &sent).await?);
        Ok(())
    };
    let mut pending = Vec::new();
    for index in 0..4 {
        pending.push(login(&format!("waiting-{index}"), false).await?);
    }
    let duplicate = login("waiting-0", false).await?;
    let overflow = login("overflow", false).await?;
    fs::write(signals.join("hold"), [])?;
    let pending: Vec<_> = pending
        .into_iter()
        .map(|applicant| {
            let did = applicant.did().to_owned();
            (did, tokio::spawn(applicant.sign_up(None, None, None)))
        })
        .collect();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if fs::read_dir(&signals)?
                .flatten()
                .filter(|f| f.file_name().to_string_lossy().starts_with("pending-"))
                .count()
                == 4
            {
                return Ok::<_, std::io::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await??;
    assert!(matches!(
        duplicate.sign_up(None, None, None).await,
        Err(Error::SignIn(
            did_login_client::Error::OperationInProgress { .. }
        ))
    ));
    assert!(matches!(
        overflow.sign_up(None, None, None).await,
        Err(Error::SignIn(
            did_login_client::Error::UpstreamUnavailable { .. }
        ))
    ));
    returning_traffic("while signup is waiting").await?;
    fs::write(signals.join("sample-slots"), [])?;
    wait_for_signal(&signals.join("expired")).await?;
    let expired = fs::read_to_string(signals.join("expired"))?;
    assert!(pending.iter().any(|(did, _)| *did == expired));
    returning_traffic("while a signup ticket is expired").await?;
    // A timeout must not turn into a false pass if the Matrix calls were slow.
    assert!(pending.iter().all(|(_, request)| !request.is_finished()));
    fs::remove_file(signals.join("hold"))?;
    for (did, request) in pending {
        let outcome = request.await?;
        if did == expired {
            assert!(matches!(
                outcome,
                Err(Error::SignIn(
                    did_login_client::Error::UpstreamUnavailable { .. }
                ))
            ));
        } else {
            assert!(matches!(
                outcome,
                Err(Error::SignIn(did_login_client::Error::SignupClosed { .. }))
            ));
        }
    }
    fs::write(signals.join("offline"), [])?;
    assert!(matches!(
        login("overflow", false)
            .await?
            .sign_up(None, None, None)
            .await,
        Err(Error::SignIn(
            did_login_client::Error::UpstreamUnavailable { .. }
        ))
    ));
    wait_for_signal(&signals.join("unavailable")).await?;
    fs::remove_file(signals.join("unavailable"))?;
    returning_traffic("while the evaluator is unavailable").await?;
    assert!(
        !signals.join("unavailable").exists(),
        "existing accounts requested a signup decision"
    );
    fs::remove_file(signals.join("offline"))?;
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
            Err(Error::SignIn(did_login_client::Error::Http(failure)))
                if failure.code.as_deref() == Some("key_not_enrolled") =>
            {
                break;
            }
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
            Err(Error::SignIn(did_login_client::Error::Http(ref failure))) if failure.code.as_deref() == Some("account_pending"))),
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
                        Err(Error::SignIn(did_login_client::Error::Http(failure)))
                            if failure.code.as_deref() == Some("account_locked") =>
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
    let b = login(name, false)
        .await?
        .resume_session(peer.clone())
        .await?;
    b.ensure_cross_signing().await?;
    ready_for_sync(&[&a, &b]).await?;
    if stage == "restored" {
        // This enrollment made a new master but cannot sign for the
        // original account. Simulate the signup signer coming back online.
        assert!(b.publish_account_key().await.is_err());
        assert!(a.account_key(b.user_id()).await?.is_none());
        let master = b.master_public_key(b.user_id()).await?;
        let seed: [u8; 32] = fs::read(root.join("peer/software-signer"))?
            .try_into()
            .unwrap();
        let binding = fixture_statement(
            &ed25519_dalek::SigningKey::from_bytes(&seed),
            &peer,
            b.user_id(),
            &master,
        );
        let (http, url, access) = profile_access(name, b.user_id())?;
        // A different enrollment has neither the signup key nor its cached
        // statement yet. Even a valid statement made by that enrollment
        // cannot change the account identity.
        let other_seed: [u8; 32] = fs::read(root.join(name).join("software-signer"))?
            .try_into()
            .unwrap();
        let other_signer = ed25519_dalek::SigningKey::from_bytes(&other_seed);
        let other_did = did_sig::PublicKey::Ed25519(other_signer.verifying_key()).canonical_did();
        assert_ne!(peer, other_did);
        let foreign = fixture_statement(&other_signer, &other_did, b.user_id(), &master);
        let replace_profile = |value: &str| {
            http.put(&url)
                .bearer_auth(&access)
                .json(&serde_json::json!({"org.oma3.chat.account_key":value}))
        };
        replace_profile(&foreign).send().await?.error_for_status()?;
        assert!(b.account_key(b.user_id()).await?.is_none());
        assert!(b.publish_account_key().await.is_err());
        assert_eq!(b.account_id(), peer);
        assert_eq!(
            did_chat_core::onboarding::short_code(b.account_id()),
            did_chat_core::onboarding::short_code(&peer)
        );
        replace_profile(&binding).send().await?.error_for_status()?;
        assert_eq!(b.publish_account_key().await?.did, peer);
        replace_profile(&foreign).send().await?.error_for_status()?;
        assert!(b.account_key(b.user_id()).await?.is_none());
        assert_eq!(b.publish_account_key().await?.did, peer);
        assert_eq!(a.account_key(b.user_id()).await?.unwrap().did, peer);
        http.delete(&url)
            .bearer_auth(&access)
            .send()
            .await?
            .error_for_status()?;
        assert_eq!(b.publish_account_key().await?.did, peer);
    } else {
        b.publish_account_key().await?;
    }
    let shown = a.account_key(b.user_id()).await?.unwrap();
    let original = root.join("checked-account.json");
    if stage == "verify" {
        fs::write(&original, serde_json::to_vec(&(&shown.did, &shown.master))?)?;
        assert_eq!(shown.did, b.account_id());
    }
    if stage == "restored" {
        let (did, master): (String, String) = serde_json::from_slice(&fs::read(original)?)?;
        assert_ne!(shown.master, master);
        assert_eq!(shown.did, did);
        assert!(
            a.accept_account_key(b.user_id(), &did, &master)
                .await
                .is_err()
        );
        let changed = a.trust(b.user_id(), b.device_id()).await?;
        assert!(changed.identity_changed && !changed.verified_account);
        assert!(matches!(
            a.send_text(&room, "withheld").await,
            Err(Error::VerifiedUserChangedIdentity)
        ));
    }
    a.accept_account_key(b.user_id(), &shown.did, &shown.master)
        .await?;
    ready_for_sync(&[&a, &b]).await?;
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

// Exact phone repro: never sync the inviter after acceptance before its first
// send. Verify that very event, not a subsequent message, decrypts on the peer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real local MAS/Synapse stack"]
async fn inviter_first_after_acceptance() -> TestResult {
    let a = login("race-inviter", true)
        .await?
        .sign_up(None, None, None)
        .await?;
    let b = login("race-invitee", true)
        .await?
        .sign_up(None, None, None)
        .await?;
    cycle(&[&a, &b]).await?;
    a.bootstrap_cross_signing().await?;
    b.bootstrap_cross_signing().await?;
    ready_for_sync(&[&a, &b]).await?;
    for before_acceptance in [false, true] {
        let op = if before_acceptance {
            "before-acceptance"
        } else {
            "after-acceptance"
        };
        let room = a.create_dm_once(b.user_id(), op).await?;
        ready_for_sync(&[&a, &b]).await?;
        // Ensure the SDK has a complete cached list while B is still invited.
        a.room_members(&room).await?;
        let mut incoming = b.subscribe();
        let before = if before_acceptance {
            Some(a.send_text(&room, "first before acceptance").await?)
        } else {
            None
        };
        b.join(&room).await?;
        // Only B syncs here; a.send_text must process the new membership itself.
        ready_for_sync(&[&b]).await?;
        let first = a.send_text(&room, "first after acceptance").await?;
        assert!(
            received(&b, &mut incoming, &first).await?,
            "first post-join event missing"
        );
        let second = a.send_text(&room, "second after acceptance").await?;
        assert!(received(&b, &mut incoming, &second).await?);
        let history = b.room_history(&room, None, 50).await?;
        for id in [&first, &second].into_iter().chain(before.iter()) {
            assert!(
                history
                    .entries
                    .iter()
                    .any(|e| &e.event_id == id && e.body.is_some() && e.decryption_issue.is_none())
            );
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real local MAS/Synapse stack"]
async fn two_phone_room() -> TestResult {
    let a = login("room-creator", true)
        .await?
        .sign_up(None, None, None)
        .await?;
    let b = login("room-invitee", true)
        .await?
        .sign_up(None, None, None)
        .await?;
    cycle(&[&a, &b]).await?;
    a.bootstrap_cross_signing().await?;
    b.bootstrap_cross_signing().await?;
    ready_for_sync(&[&a, &b]).await?;
    use did_chat_core::{RoomEncryption, RoomMembership};
    let site = env::var("CHAT_TEST_SITE")?;
    let mut transport = Transport::default();
    transport.add_ca(&fs::read(env::var("CHAT_TEST_CA")?)?)?;
    transport.resolve(
        format!("matrix.{site}"),
        format!("127.0.0.1:{}", env::var("CHAT_TEST_PORT")?).parse()?,
    );
    let http = transport.https_client()?;
    let api = format!("https://matrix.{site}/_matrix/client/v3");
    let db_path = PathBuf::from(env::var("CHAT_TEST_STORE")?).join("room-creator/core.sqlite");
    let access: String = rusqlite::Connection::open(&db_path)?.query_row(
        "SELECT access FROM oauth_session",
        [],
        |r| r.get(0),
    )?;
    http.put(format!("{api}/profile/{}/displayname", a.user_id()))
        .bearer_auth(&access)
        .json(&serde_json::json!({"displayname":"Trial sender"}))
        .send()
        .await?
        .error_for_status()?;
    let room = a.create_dm_once(b.user_id(), "trial-conversation").await?;
    assert_eq!(
        a.create_dm_once(b.user_id(), "trial-conversation").await?,
        room
    );
    assert!(matches!(
        a.create_dm_once(a.user_id(), "trial-conversation").await,
        Err(Error::Invalid)
    ));
    ready_for_sync(&[&a, &b]).await?;
    assert_eq!(b.invites().await?, std::slice::from_ref(&room));
    assert!(
        b.room_summaries()
            .await?
            .iter()
            .any(|r| r.room_id == room && r.membership == RoomMembership::Invited)
    );
    assert!(matches!(
        b.send_text(&room, "must not send while invited").await,
        Err(Error::RoomEncryptionRequired)
    ));
    b.join(&room).await?;
    ready_for_sync(&[&a, &b]).await?;
    b.join(&room).await?;
    let rooms = b.room_summaries().await?;
    assert!(rooms.iter().any(|r| r.room_id == room
        && r.membership == RoomMembership::Joined
        && r.encryption == RoomEncryption::Encrypted
        && r.display_name.contains("Trial sender")));
    let members = b.room_members(&room).await?;
    assert!(members.iter().any(|m| m.user_id == a.user_id()
        && m.membership == RoomMembership::Joined
        && m.display_name.as_deref() == Some("Trial sender")));
    assert!(
        members
            .iter()
            .any(|m| m.user_id == b.user_id() && m.membership == RoomMembership::Joined)
    );
    assert_eq!(b.room_encryption(&room).await?, RoomEncryption::Encrypted);
    let mut incoming = a.subscribe();
    let first = b.send_text(&room, "invitee sends first").await?;
    assert!(received(&a, &mut incoming, &first).await?);
    let mut incoming = b.subscribe();
    let reply = a.send_text(&room, "creator replies").await?;
    assert!(received(&b, &mut incoming, &reply).await?);
    let history = b.room_history(&room, None, 50).await?;
    assert!(history.entries.iter().any(|e| e.event_id == reply
        && e.body.as_deref() == Some("creator replies")
        && e.decryption_issue.is_none()));
    for event in [&first, &reply] {
        let wire: Value = http
            .get(format!("{api}/rooms/{room}/event/{event}"))
            .bearer_auth(&access)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        assert_eq!(wire["type"], "m.room.encrypted");
        assert_eq!(wire["event_id"], event.as_str());
    }
    // Lose the local acknowledgement after Synapse has actually created the room.
    // The original room, pending journal entry and recipient's new invite all survive.
    rusqlite::Connection::open(&db_path)?.execute_batch(
        "CREATE TRIGGER lose_ack BEFORE UPDATE OF room_id ON dm_creates
         WHEN NEW.operation_id='lost-ack' BEGIN SELECT RAISE(ABORT,'test write failure'); END;",
    )?;
    assert!(matches!(
        a.create_dm_once(b.user_id(), "lost-ack").await,
        Err(Error::RoomCreationUncertain { .. })
    ));
    rusqlite::Connection::open(&db_path)?.execute_batch("DROP TRIGGER lose_ack")?;
    let creator_account = a.account_id().to_owned();
    drop(a);
    let a = login("room-creator", true)
        .await?
        .resume(creator_account)
        .await?;
    assert!(matches!(
        a.create_dm_once(b.user_id(), "lost-ack").await,
        Err(Error::RoomCreationUncertain { .. })
    ));
    ready_for_sync(&[&a, &b]).await?;
    assert_eq!(a.room_summaries().await?.len(), 2);
    let candidates = b.invites().await?;
    assert_eq!(candidates.len(), 1);
    assert_ne!(candidates[0], room);
    let account = b.account_id().to_owned();
    let device = b.device_id().to_owned();
    drop(b);
    let b = login("room-invitee", true).await?.resume(account).await?;
    assert_eq!(b.device_id(), device);
    ready_for_sync(&[&a, &b]).await?;
    assert!(
        b.room_summaries()
            .await?
            .iter()
            .any(|r| r.room_id == room && r.encryption == RoomEncryption::Encrypted)
    );
    let mut incoming = b.subscribe();
    let next = a.send_text(&room, "after relaunch").await?;
    assert!(received(&b, &mut incoming, &next).await?);
    // Independent creations by two peers can both succeed. Expose both room IDs.
    let second = b
        .create_dm_once(a.user_id(), "another-phone-intent")
        .await?;
    assert_ne!(room, second);
    ready_for_sync(&[&a, &b]).await?;
    assert!(a.invites().await?.contains(&second));
    assert!(b.room_summaries().await?.iter().any(|r| r.room_id == room));
    // A joined plaintext room must never be usable for outbound chat.
    let plain: Value = http
        .post(format!("{api}/createRoom"))
        .bearer_auth(&access)
        .json(&serde_json::json!({}))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let plain = plain["room_id"].as_str().ok_or("missing room")?;
    ready_for_sync(&[&a, &b]).await?;
    assert_eq!(a.room_encryption(plain).await?, RoomEncryption::Unencrypted);
    assert!(matches!(
        a.send_text(plain, "local guard").await,
        Err(Error::RoomEncryptionRequired)
    ));
    // Exact-room leave: confirmed membership, no send, other trial rooms untouched,
    // and a repeated request after synced departure is harmless.
    b.leave(&room).await?;
    ready_for_sync(&[&a, &b]).await?;
    assert_eq!(b.room_membership(&room).await?, RoomMembership::Left);
    assert!(
        b.room_summaries()
            .await?
            .iter()
            .any(|r| r.room_id == room && r.membership == RoomMembership::Left)
    );
    assert_eq!(b.room_membership(&second).await?, RoomMembership::Joined);
    assert!(matches!(
        b.send_text(&room, "must not send").await,
        Err(Error::RoomEncryptionRequired)
    ));
    b.leave(&room).await?;
    Ok(())
}

// P5-54. The invitee has not even synced the invitation at send time.
// No post-join traffic from the inviter can repair a missing session.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real local MAS/Synapse stack"]
async fn invited_peer_reads_offline_greeting() -> TestResult {
    let sender = login("early-sender", false)
        .await?
        .sign_up(None, None, None)
        .await?;
    let peer = login("early-peer", true)
        .await?
        .sign_up(None, None, None)
        .await?;
    cycle(&[&sender, &peer]).await?;
    sender.bootstrap_cross_signing().await?;
    peer.bootstrap_cross_signing().await?;
    ready_for_sync(&[&sender, &peer]).await?;
    let room = sender.create_dm_once(peer.user_id(), "early").await?;
    sender.sync_once(0).await?;
    assert!(
        sender
            .room_members(&room)
            .await?
            .iter()
            .any(|m| m.user_id == peer.user_id()
                && m.membership == did_chat_core::RoomMembership::Invited)
    );
    let event = sender.send_text(&room, "early greeting").await?;
    drop(sender);
    ready_for_sync(&[&peer]).await?;
    peer.join(&room).await?;
    for _ in 0..10 {
        peer.sync_once(250).await?;
        let page = peer.room_history(&room, None, 50).await?;
        if page.entries.iter().any(|e| {
            e.event_id == event
                && e.body.as_deref() == Some("early greeting")
                && e.decryption_issue.is_none()
        }) {
            return Ok(());
        }
    }
    Err("invited peer could not decrypt the offline greeting".into())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real local MAS/Synapse stack"]
async fn der_statement_roundtrip() -> TestResult {
    let observer = login("observer-der", false)
        .await?
        .sign_up(None, None, None)
        .await?;
    observer.bootstrap_cross_signing().await?;
    for (name, ec) in [("der", true), ("ed", false)] {
        let chat = login(name, ec).await?.sign_up(None, None, None).await?;
        chat.ensure_cross_signing().await?;
        let key = chat.publish_account_key().await?;
        assert_eq!(key.did, chat.account_id());
        assert_eq!(chat.account_key(chat.user_id()).await?, Some(key.clone()));
        let db_path = PathBuf::from(env::var("CHAT_TEST_STORE")?)
            .join(name)
            .join("core.sqlite");
        let db = rusqlite::Connection::open(db_path)?;
        let saved = || {
            db.query_row("SELECT jws FROM account_statement", [], |r| {
                r.get::<_, String>(0)
            })
        };
        let original = saved()?;
        let (http, url, access) = profile_access(name, chat.user_id())?;
        let field = "org.oma3.chat.account_key";
        // P1-21. A valid signature over this exact user and master is not
        // evidence that the issuer is our own signup identity.
        let other = ed25519_dalek::SigningKey::from_bytes(&[37; 32]);
        let issuer = did_sig::PublicKey::Ed25519(other.verifying_key()).canonical_did();
        let unrelated = fixture_statement(&other, &issuer, chat.user_id(), &key.master);
        assert!(did_chat_core::onboarding::check_statement(
            &issuer,
            chat.user_id(),
            &key.master,
            &unrelated
        ));
        http.put(&url)
            .bearer_auth(&access)
            .json(&serde_json::json!({(field):unrelated}))
            .send()
            .await?
            .error_for_status()?;
        assert!(chat.account_key(chat.user_id()).await?.is_none());
        assert_eq!(chat.publish_account_key().await?, key);
        assert_eq!(saved()?, original);
        assert_eq!(
            observer.account_key(chat.user_id()).await?,
            Some(key.clone())
        );
        // A previously poisoned local row must also fail validation.
        db.execute("UPDATE account_statement SET jws=?1", [&unrelated])?;
        http.delete(&url)
            .bearer_auth(&access)
            .send()
            .await?
            .error_for_status()?;
        assert!(chat.account_key(chat.user_id()).await?.is_none());
        assert!(
            observer
                .accept_account_key(chat.user_id(), &key.did, &key.master)
                .await
                .is_err()
        );
        assert!(
            !observer
                .trust(chat.user_id(), chat.device_id())
                .await?
                .verified_account
        );
        // Both stores now claim the wrong issuer across a restart.
        http.put(&url)
            .bearer_auth(&access)
            .json(&serde_json::json!({(field):unrelated}))
            .send()
            .await?
            .error_for_status()?;
        drop(chat);
        let restored = login(name, ec).await?.resume(key.did.clone()).await?;
        assert_eq!(restored.account_id(), key.did);
        wait_for_publication(&observer, restored.user_id(), &key).await?;
        assert_eq!(
            restored.account_key(restored.user_id()).await?.unwrap(),
            key
        );
        let profile: Value = http
            .get(&url)
            .bearer_auth(access)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        assert_eq!(profile[field], original);
        let read = observer.account_key(restored.user_id()).await?.unwrap();
        assert_eq!(read, key);
        observer
            .accept_account_key(restored.user_id(), &read.did, &read.master)
            .await?;
        assert!(
            observer
                .trust(restored.user_id(), restored.device_id())
                .await?
                .verified_account
        );
        assert_eq!(saved()?, original);
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "real local MAS/Synapse stack"]
async fn resume_ignores_profile_outage() -> TestResult {
    use std::{
        io::{BufRead, BufReader},
        process::{Command, Stdio},
    };
    use tokio::time::{sleep, timeout};
    struct Proxy(std::process::Child);
    impl Drop for Proxy {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let tmp = tempfile::tempdir()?;
    let mut proxy = Proxy(
        Command::new("python3")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../cli/tests/support/setup_replies.py"
            ))
            .arg(tmp.path())
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let mut port = String::new();
    BufReader::new(proxy.0.stdout.take().unwrap()).read_line(&mut port)?;
    let port = port.trim().parse()?;
    let name = "profile-outage";
    let dir = PathBuf::from(env::var("CHAT_TEST_STORE")?).join(name);
    let chat = login(name, false).await?.sign_up(None, None, None).await?;
    chat.bootstrap_cross_signing().await?;
    let key = chat.publish_account_key().await?;
    let observer = login("profile-reader", false)
        .await?
        .sign_up(None, None, None)
        .await?;
    observer.bootstrap_cross_signing().await?;
    let room = chat.create_room(vec![observer.user_id().into()]).await?;
    observer.sync_once(0).await?;
    observer.join(&room).await?;
    ready_for_sync(&[&chat, &observer]).await?;
    let (http, url, token) = profile_access(name, chat.user_id())?;
    drop(chat);
    let blocked = tmp.path().join("blocked");
    let mode = tmp.path().join("mode");
    for fault in [
        "503-/org.oma3.chat.account_key",
        "403-/org.oma3.chat.account_key",
        "503-/keys/query",
        "403-/keys/query",
        "stall-/org.oma3.chat.account_key",
        "stall-/keys/query",
    ] {
        http.delete(&url)
            .bearer_auth(&token)
            .send()
            .await?
            .error_for_status()?;
        fs::write(&mode, format!("block-{fault}"))?;
        let resume = discover_at(
            dir.clone(),
            private(&dir, false)?,
            TrustSettings::default(),
            Some(port),
        )
        .await?;
        let chat = timeout(Duration::from_secs(3), resume.resume(key.did.clone())).await??;
        timeout(Duration::from_secs(3), async {
            while !blocked.exists() {
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await?;
        // Both this session and a separate CLI process must be able to
        // acquire the SDK store while a profile repair is stalled.
        timeout(Duration::from_secs(3), async {
            chat.sync_once(0).await?;
            let _ = chat.identity_keys().await?;
            TestResult::Ok(())
        })
        .await??;
        if fault.starts_with("stall") {
            let status = timeout(
                Duration::from_secs(4),
                tokio::task::spawn_blocking(|| {
                    Command::new(env::current_exe()?)
                        .args(["--ignored", "--exact", "profile_store_reader"])
                        .status()
                }),
            )
            .await???;
            assert!(status.success());
        }
        timeout(Duration::from_secs(5), async {
            let mut messages = observer.subscribe();
            let id = chat.send_text(&room, "during repair").await?;
            assert!(received(&observer, &mut messages, &id).await?);
            let mut replies = chat.subscribe();
            let id = observer.send_text(&room, "reply during repair").await?;
            assert!(received(&chat, &mut replies, &id).await?);
            TestResult::Ok(())
        })
        .await??;
        fs::write(&mode, "pass")?;
        wait_for_publication(&observer, chat.user_id(), &key).await?;
        fs::remove_file(&blocked)?;
    }
    Ok(())
}

#[tokio::test]
#[ignore = "child of resume_ignores_profile_outage"]
async fn profile_store_reader() -> TestResult {
    let login = login("profile-outage", false).await?;
    let did = login.did().to_owned();
    login.resume_session(did).await?.identity_keys().await?;
    Ok(())
}

fn fixture_statement(
    signer: &ed25519_dalek::SigningKey,
    did: &str,
    user: &str,
    master: &str,
) -> String {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
    use ed25519_dalek::Signer as _;
    let input = format!(
        "{}.{}",
        B64.encode(serde_json::json!({"alg":"EdDSA","typ":"matrix-account-key+jwt"}).to_string()),
        B64.encode(
            serde_json::json!({"iss":did,"sub":user,"matrix_master_public_key":master}).to_string()
        )
    );
    format!(
        "{input}.{}",
        B64.encode(signer.sign(input.as_bytes()).to_bytes())
    )
}

fn profile_access(name: &str, user: &str) -> TestResult<(reqwest::Client, String, String)> {
    let dir = PathBuf::from(env::var("CHAT_TEST_STORE")?).join(name);
    let token = rusqlite::Connection::open(dir.join("core.sqlite"))?.query_row(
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
    Ok((
        transport.https_client()?,
        format!("https://matrix.{site}/_matrix/client/v3/profile/{user}/org.oma3.chat.account_key"),
        token,
    ))
}
async fn wait_for_publication(
    observer: &Chat,
    user: &str,
    key: &did_chat_core::onboarding::AccountKey,
) -> TestResult {
    tokio::time::timeout(Duration::from_secs(8), async {
        while observer.account_key(user).await?.as_ref() != Some(key) {
            tokio::time::sleep(Duration::from_millis(75)).await;
        }
        TestResult::Ok(())
    })
    .await?
}
