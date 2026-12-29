//! P1-31. Use the native login and messaging calls with a loopback transport.
use super::*;
use serde_json::json;
use std::{env, fs, time::Duration};
#[path = "../../core/tests/support/signer.rs"]
mod signer;
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn transport() -> TestResult<Transport> {
    let site = env::var("CHAT_TEST_SITE")?;
    let mut t = Transport::default();
    t.add_ca(&fs::read(env::var("CHAT_TEST_CA")?)?)?;
    for host in ["matrix", "op", "mas"] {
        t.resolve(
            format!("{host}.{site}"),
            format!("127.0.0.1:{}", env::var("CHAT_TEST_PORT")?).parse()?,
        );
    }
    Ok(t)
}

fn directory(name: &str) -> TestResult<PathBuf> {
    Ok(PathBuf::from(env::var("CHAT_TEST_STORE")?).join(name))
}
async fn login(name: &str) -> TestResult<DeviceLogin> {
    let dir = directory(name)?;
    let login = Login::discover(
        &format!("https://matrix.{}", env::var("CHAT_TEST_SITE")?),
        "org.oma3.chat",
        dir.clone(),
        signer::private(&dir, name == "b")?,
        transport()?,
        TrustSettings::default(),
    )
    .await?;
    Ok(DeviceLogin {
        did: login.did().into(),
        login: Mutex::new(Some(login)),
    })
}

fn tokens(name: &str) -> TestResult<(String, String)> {
    let db = rusqlite::Connection::open(directory(name)?.join("core.sqlite"))?;
    Ok(
        db.query_row("SELECT access,refresh FROM oauth_session", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?,
    )
}

async fn device(token: &str, user: &str, id: &str) -> TestResult<Value> {
    let response: Value = transport()?
        .https_client()?
        .post(format!(
            "https://matrix.{}/_matrix/client/v3/keys/query",
            env::var("CHAT_TEST_SITE")?
        ))
        .bearer_auth(token)
        .json(&json!({"device_keys":{(user):[id]}}))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let d = &response["device_keys"][user][id];
    if !d.is_null() {
        let key = response["self_signing_keys"][user]["keys"]
            .as_object()
            .unwrap()
            .keys()
            .next()
            .unwrap();
        assert!(
            d["signatures"][user][key].is_string(),
            "missing account signature"
        );
    }
    Ok(d["keys"].clone())
}

async fn room(a: &Messenger, b: &Messenger) -> TestResult<String> {
    let id = a.create_room(vec![b.user_id()]).await?;
    b.sync_once(0).await?;
    b.join(id.clone()).await?;
    a.sync_once(0).await?;
    b.sync_once(0).await?;
    Ok(id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires disposable P1 OIDC stack"]
async fn session_ends() -> TestResult {
    let mut a = login("a").await?.sign_up(None, None, None).await?;
    let mut b = login("b").await?.sign_up(None, None, None).await?;
    a.bootstrap_cross_signing().await?;
    b.bootstrap_cross_signing().await?;
    for reverse in [false, true] {
        let (sender, receiver, name, other) = if reverse {
            (&mut b, &mut a, "a", "b")
        } else {
            (&mut a, &mut b, "b", "a")
        };
        for received in [true, false] {
            let old = room(sender, receiver).await?;
            sender.send_text(old.clone(), "before".into()).await?;
            if received {
                receiver.sync_once(0).await?;
                assert_eq!(
                    receiver
                        .room_history(old.clone(), None, 20)
                        .await?
                        .entries
                        .last()
                        .unwrap()
                        .body
                        .as_deref(),
                    Some("before")
                );
            }
            // Queue a decryptable event before revocation. A hidden recovery sync
            // must not advance the cursor behind the live native subscription.
            let queued = if received {
                Some(sender.send_text(old.clone(), "queued".into()).await?)
            } else {
                None
            };
            let uid = receiver.user_id();
            let id = receiver.device_id();
            let observer = tokens(other)?.0;
            let keys = device(&observer, &uid, &id).await?;
            assert!(keys.is_object());
            let issuer = format!("https://mas.{}", env::var("CHAT_TEST_SITE")?);
            let http = transport()?.https_client()?;
            let doc: Value = http
                .get(format!("{issuer}/.well-known/openid-configuration"))
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            let url = doc["revocation_endpoint"].as_str().unwrap();
            assert!(url.starts_with(&format!("{issuer}/")));
            let refresh = tokens(name)?.1;
            http.post(url)
                .form(&[
                    ("client_id", "01J00000000000000000000003"),
                    ("token", refresh.as_str()),
                    ("token_type_hint", "refresh_token"),
                ])
                .send()
                .await?
                .error_for_status()?;
            for _ in 0..50 {
                if device(&observer, &uid, &id).await?.is_null() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            assert!(device(&observer, &uid, &id).await?.is_null());
            let account = receiver.account_id();
            // Exercise both a running core and a new native session.
            if let Some(id) = queued {
                if reverse {
                    // Force recovery during open, before the native handle
                    // can subscribe to the first client's event channel.
                    rusqlite::Connection::open(directory(name)?.join("core.sqlite"))?
                        .execute("UPDATE oauth_session SET expires=0", [])?;
                    *receiver = login(name).await?.resume(account.clone()).await?;
                    assert!(tokens(name)?.1 != refresh, "expected renewal during resume");
                }
                receiver.sync_once(0).await?;
                let page = receiver.room_history(old.clone(), None, 20).await?;
                assert!(
                    page.entries
                        .iter()
                        .any(|e| e.event_id == id && e.body.as_deref() == Some("queued"))
                );
                tokio::time::timeout(Duration::from_secs(2), async {
                    loop {
                        let event = receiver.next_message().await?;
                        if event.event_id == id {
                            assert_eq!(event.body, "queued");
                            return Ok::<_, ChatError>(());
                        }
                    }
                })
                .await
                .expect("decryptable event in history missing from nextMessage")?;
            } else {
                let login = login(name).await?;
                *receiver = login.resume(account.clone()).await?;
                receiver.sync_once(0).await?;
            }
            assert_eq!(
                (
                    receiver.user_id(),
                    receiver.device_id(),
                    receiver.account_id()
                ),
                (uid.clone(), id.clone(), account)
            );
            assert_eq!(device(&observer, &uid, &id).await?, keys);
            let count: Value = http
                .post(format!(
                    "https://matrix.{}/_matrix/client/v3/keys/upload",
                    env::var("CHAT_TEST_SITE")?
                ))
                .bearer_auth(tokens(name)?.0)
                .json(&json!({}))
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            assert!(
                count["one_time_key_counts"]["signed_curve25519"]
                    .as_u64()
                    .unwrap_or(0)
                    > 0
            );
            sender.sync_once(0).await?;
            for r in [old, room(sender, receiver).await?] {
                let event = sender.send_text(r.clone(), "after".into()).await?;
                receiver.sync_once(0).await?;
                let page = receiver.room_history(r, None, 20).await?;
                let msg = page.entries.iter().find(|m| m.event_id == event).unwrap();
                assert_eq!(
                    msg.body.as_deref(),
                    Some("after"),
                    "{name} prior key={received} {:?}",
                    msg.decryption_issue
                );
            }
        }
    }
    Ok(())
}
