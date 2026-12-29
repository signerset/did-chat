#![cfg(feature = "test-stack")]
//! Exercises the real CLI process, not an in-process replacement for it.
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use did_chat_core::{Chat, Login, Mentions, TrustSettings};
use did_login_client::{PlatformSignature, Signer, SignerError, Transport};
use ed25519_dalek::{Signer as _, SigningKey};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    sync::{Arc, mpsc},
    time::Duration,
};
#[path = "support/detector.rs"]
mod detector;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
struct Key(SigningKey);
#[async_trait]
impl Signer for Key {
    fn public_jwk(&self) -> std::result::Result<Value, SignerError> {
        Ok(
            json!({"kty":"OKP","crv":"Ed25519","x":URL_SAFE_NO_PAD.encode(self.0.verifying_key().as_bytes())}),
        )
    }
    async fn sign(&self, b: &[u8]) -> std::result::Result<PlatformSignature, SignerError> {
        Ok(PlatformSignature::Raw(self.0.sign(b).to_bytes()))
    }
}
use detector::Child;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires scripts/check-cli-stack"]
async fn login_never_creates_an_account() -> Result {
    let tmp = tempfile::tempdir()?;
    let (_proxy, port) = setup_proxy(&tmp)?;
    fs::write(tmp.path().join("mode"), "pass")?;
    let (home, _) = fixture_transport()?;
    let dir = tmp.path().join("agent");
    one(&dir, &["init"], None)?;
    let login = || {
        cli(&dir)
            .env("CHAT_TEST_OP_PORT", &port)
            .args(["login", "--homeserver", &home])
            .output()
    };
    assert!(!login()?.status.success());
    assert!(!tmp.path().join("signup").exists());
    let owner = account(&tmp, "owner").await?;
    let setup = setup_for(&dir, &owner).await?;
    let out = login()?;
    assert!(out.status.success());
    let result: Value = serde_json::from_slice(&out.stdout)?;
    assert_eq!(result["user_id"], setup["user_id"]);
    assert!(!tmp.path().join("signup").exists());
    Ok(())
}

async fn pair() -> Result<(tempfile::TempDir, Chat, Chat)> {
    let tmp = tempfile::tempdir()?;
    let origin = account(&tmp, "cli").await?;
    let peer = account(&tmp, "peer").await?;
    Ok((tmp, origin, peer))
}

async fn account(tmp: &tempfile::TempDir, name: &str) -> Result<Chat> {
    let (home, transport) = fixture_transport()?;
    let dir = tmp.path().join(name);
    let init = Command::new(env!("CARGO_BIN_EXE_key-chat"))
        .args(["--state-dir", dir.to_str().unwrap(), "init"])
        .output()?;
    assert!(init.status.success());
    let did: Value = serde_json::from_slice(&init.stdout)?;
    let seed: [u8; 32] = fs::read(dir.join("identity.seed"))?
        .try_into()
        .map_err(|_| "seed")?;
    // Initialize local CLI schema without doing a second network login.
    assert!(
        Command::new(env!("CARGO_BIN_EXE_key-chat"))
            .args(["--state-dir", dir.to_str().unwrap(), "status"])
            .output()?
            .status
            .success()
    );
    let login = Login::discover(
        &home,
        "org.oma3.chat",
        dir.join("session"),
        Arc::new(Key(SigningKey::from_bytes(&seed))),
        transport,
        TrustSettings::default(),
    )
    .await?;
    let chat = login.sign_up(None, Some(name), None).await?;
    chat.bootstrap_cross_signing().await?;
    let db = rusqlite::Connection::open(dir.join("client.sqlite"))?;
    db.execute(
        "INSERT INTO binding VALUES(1,?1,'org.oma3.chat',?2)",
        rusqlite::params![home, did["did"].as_str().unwrap()],
    )?;
    Ok(chat)
}

fn fixture_transport() -> Result<(String, Transport)> {
    let site = env::var("CHAT_TEST_SITE")?;
    let mut transport = Transport::default();
    transport.add_ca(&fs::read(env::var("CHAT_TEST_CA")?)?)?;
    let addr = format!("127.0.0.1:{}", env::var("CHAT_TEST_PORT")?).parse()?;
    for prefix in ["matrix", "op", "mas"] {
        transport.resolve(format!("{prefix}.{site}"), addr);
    }
    Ok((format!("https://matrix.{site}"), transport))
}

fn cli(dir: &std::path::Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_key-chat"));
    cmd.arg("--state-dir").arg(dir);
    cmd
}

fn listen(mut cmd: Command, rooms: &[(&str, &str)]) -> Result<(Child, mpsc::Receiver<Value>)> {
    cmd.arg("listen");
    for &(room, peer) in rooms {
        cmd.args(["--room", room, "--peer", peer]);
    }
    let mut child = Child(cmd.stdin(Stdio::null()).stdout(Stdio::piped()).spawn()?);
    let out = child.0.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines() {
            if tx
                .send(serde_json::from_str(&line.unwrap()).unwrap())
                .is_err()
            {
                break;
            }
        }
    });
    Ok((child, rx))
}

fn one(dir: &std::path::Path, args: &[&str], input: Option<&str>) -> Result<Value> {
    let mut cmd = Child(
        cli(dir)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?,
    );
    let mut stdin = cmd.0.stdin.take().unwrap();
    if let Some(text) = input {
        stdin.write_all(text.as_bytes())?;
    }
    drop(stdin);
    let out = cmd.0.stdout.take().unwrap();
    let value = serde_json::from_reader(out)?;
    assert!(cmd.0.wait()?.success());
    Ok(value)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires disposable MAS/Synapse stack; scripts/check-cli-stack"]
async fn listener_wakes_yields_and_recovers() -> Result {
    let (tmp, origin, peer) = pair().await?;
    let other = account(&tmp, "other").await?;
    let room = origin.create_dm_once(peer.user_id(), "listen-test").await?;
    let second = origin.create_dm_once(other.user_id(), "other-room").await?;
    for _ in 0..3 {
        origin.sync_once(10).await?;
        peer.sync_once(10).await?;
        other.sync_once(10).await?;
    }
    peer.join(&room).await?;
    other.join(&second).await?;
    for _ in 0..3 {
        origin.sync_once(10).await?;
        peer.sync_once(10).await?;
        other.sync_once(10).await?;
    }
    let user = peer.user_id();
    let dir = tmp.path().join("cli");
    drop(origin);
    let (mut listener, rx) = listen(cli(&dir), &[(&room, user)])?;
    let deadline = Duration::from_secs(20);
    assert_eq!(
        rx.recv_timeout(deadline)?,
        serde_json::json!({"status":"listening"})
    );
    detector::assert_busy(&dir, "listen", &second, other.user_id());
    detector::assert_busy(&dir, "wait", &second, other.user_id());
    // Give the initial history scan time to finish and hand off from an idle long poll.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let status_started = std::time::Instant::now();
    assert_eq!(one(&dir, &["status"], None)?["configured"], true);
    assert!(status_started.elapsed() < Duration::from_secs(3));
    let wake = serde_json::json!({"wake":true,"room_id":room,"count":1});
    let consume = |event: &str, expected: &str| -> Result {
        let poll = one(&dir, &["poll", "--room", &room, "--peer", user], None)?;
        let messages = poll["messages"].as_array().ok_or("missing messages")?;
        assert_eq!(messages.len(), 1);
        let m = &messages[0];
        assert_eq!(m["message_id"], event);
        assert_eq!(m["text"], expected);
        assert_eq!(m["delivery_count"], 1);
        let ack = one(
            &dir,
            &[
                "ack",
                "--room",
                &room,
                "--event",
                event,
                "--lease-id",
                m["lease_id"].as_str().unwrap(),
            ],
            None,
        )?;
        assert_eq!(ack["status"], "acked");
        Ok(())
    };
    for text in ["first encrypted arrival", "second encrypted arrival"] {
        tokio::time::sleep(Duration::from_millis(600)).await;
        let id = peer.send_text(&room, text).await?;
        let sent = std::time::Instant::now();
        // Regress if delivery waits for the ten-second idle poll to expire.
        assert_eq!(rx.recv_timeout(Duration::from_secs(5))?, wake);
        eprintln!(
            "Listener: send acknowledgement to wake read {:?}",
            sent.elapsed()
        );
        consume(&id, text)?;
    }
    let mut messages = peer.subscribe();
    let result = one(
        &dir,
        &[
            "send",
            "--room",
            &room,
            "--idempotency-key",
            "listener-reply",
        ],
        Some("encrypted reply"),
    )?;
    assert_eq!(result["status"], "sent");
    let mut received = false;
    for _ in 0..20 {
        peer.sync_once(100).await?;
        while let Ok(message) = messages.try_recv() {
            if message.event_id == result["event_id"] && message.body == "encrypted reply" {
                received = true;
            }
        }
        if received {
            break;
        }
    }
    assert!(received);
    assert!(listener.0.try_wait()?.is_none());
    // Traffic outside the selected room must never wake this listener.
    let other_id = other.send_text(&second, "other conversation").await?;
    assert!(matches!(
        rx.recv_timeout(Duration::from_millis(600)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    drop(listener);
    let id = peer.send_text(&room, "while stopped").await?;
    // A different command can consume the SDK sync token before the restart.
    one(&dir, &["rooms"], None)?;
    // Drop the first discovery connection on restart, then pass TLS through
    // unmodified. Only the listener goes through this loopback test port.
    let (port, forward) = drop_first_connection().await?;
    let mut cmd = cli(&dir);
    cmd.env("CHAT_TEST_PORT", port.to_string())
        .stderr(Stdio::piped());
    let (mut restarted, rx) = listen(cmd, &[(&room, user), (&second, other.user_id())])?;
    assert_eq!(rx.recv_timeout(deadline)?["status"], "listening");
    let signals = [rx.recv_timeout(deadline)?, rx.recv_timeout(deadline)?];
    assert!(signals.contains(&wake));
    assert!(signals.contains(&json!({"wake":true,"room_id":second,"count":1})));
    consume(&id, "while stopped")?;
    let second_poll = one(
        &dir,
        &["poll", "--room", &second, "--peer", other.user_id()],
        None,
    )?;
    assert_eq!(second_poll["messages"][0]["message_id"], other_id);
    assert_eq!(second_poll["messages"][0]["sender"], other.user_id());
    let errors = restarted.0.stderr.take().unwrap();
    drop(restarted);
    forward.abort();
    let line = BufReader::new(errors)
        .lines()
        .next()
        .ok_or("missing reconnect")??;
    assert_eq!(
        serde_json::from_str::<Value>(&line)?,
        json!({"status":"reconnecting","retry_ms":1000})
    );
    // A persisted peer binding cannot be replaced by a different process.
    let refused = Child(
        cli(&dir)
            .args([
                "listen",
                "--room",
                &room,
                "--peer",
                "@other:invalid.example",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?,
    )
    .finish(Duration::from_secs(10))?;
    assert!(!refused.status.success());
    assert!(refused.stdout.is_empty());
    Ok(())
}

async fn drop_first_connection() -> Result<(u16, tokio::task::JoinHandle<()>)> {
    let proxy = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let upstream = env::var("CHAT_TEST_PORT")?.parse::<u16>()?;
    let port = proxy.local_addr()?.port();
    let forward = tokio::spawn(async move {
        drop(proxy.accept().await.unwrap());
        // Aborting this fixture must also close established TLS streams.
        let mut connections = tokio::task::JoinSet::new();
        while let Ok((mut inbound, _)) = proxy.accept().await {
            while connections.try_join_next().is_some() {}
            connections.spawn(async move {
                let mut outbound = tokio::net::TcpStream::connect(("127.0.0.1", upstream))
                    .await
                    .unwrap();
                let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
            });
        }
    });
    Ok((port, forward))
}

fn timed(dir: &std::path::Path, room: &str, peer: &str, seconds: &str) -> Result<Child> {
    Ok(Child(timed_command(dir, room, peer, seconds).spawn()?))
}

fn timed_command(dir: &std::path::Path, room: &str, peer: &str, seconds: &str) -> Command {
    let mut cmd = cli(dir);
    cmd.args([
        "wait",
        "--room",
        room,
        "--peer",
        peer,
        "--max-seconds",
        seconds,
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    cmd
}

fn wait_value(child: Child, limit: Duration) -> Result<Value> {
    let out = child.finish(limit)?;
    assert!(
        out.status.success(),
        "wait failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let value: Value = serde_json::from_slice(&out.stdout)?;
    assert_eq!(value.as_object().unwrap().len(), 5);
    assert!(value["unreadable_rooms"].is_array());
    assert!(value["catchup_pending"].is_boolean() && value["backfill_pending"].is_boolean());
    assert_eq!(value["wake"], value["count"].as_i64().unwrap() > 0);
    Ok(value)
}

fn fixture_token(dir: &std::path::Path) -> Result<String> {
    let db = rusqlite::Connection::open(dir.join("session/core.sqlite"))?;
    Ok(db.query_row("SELECT access FROM oauth_session", [], |r| r.get(0))?)
}

// Consume the disposable receiver's to-device batch without handing it to the
// SDK. The sender later redelivers its original encrypted payload via Matrix.
async fn withhold_key(dir: &std::path::Path, sender: &str) -> Result<Vec<Value>> {
    let (home, transport) = fixture_transport()?;
    let http = transport.https_client()?;
    let token = fixture_token(dir)?;
    let sync = || {
        http.get(format!("{home}/_matrix/client/v3/sync"))
            .bearer_auth(&token)
    };
    let batch: Value = sync().send().await?.error_for_status()?.json().await?;
    let events = batch["to_device"]["events"]
        .as_array()
        .ok_or("missing device batch")?;
    let keys: Vec<_> = events
        .iter()
        .filter(|e| e["sender"] == sender && e["type"] == "m.room.encrypted")
        .map(|e| e["content"].clone())
        .collect();
    assert!(!keys.is_empty(), "sender did not share a room key");
    let mut receipt = url::Url::parse(&format!("{home}/_matrix/client/v3/sync"))?;
    receipt
        .query_pairs_mut()
        .append_pair("since", batch["next_batch"].as_str().unwrap())
        .append_pair("timeout", "0");
    http.get(receipt)
        .bearer_auth(&token)
        .send()
        .await?
        .error_for_status()?;
    Ok(keys)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires disposable MAS/Synapse stack; scripts/check-cli-stack"]
async fn timed_wait_handles_late_keys_foreground_and_membership() -> Result {
    use std::time::Instant;
    let (tmp, origin, peer) = pair().await?;
    let other = account(&tmp, "traffic").await?;
    let room = origin.create_dm_once(peer.user_id(), "timed").await?;
    let unrelated = origin.create_dm_once(other.user_id(), "traffic").await?;
    peer.sync_once(0).await?;
    other.sync_once(0).await?;
    peer.join(&room).await?;
    other.join(&unrelated).await?;
    origin.sync_once(0).await?;
    let owner_user = origin.user_id().to_owned();
    let owner_device = origin.device_id().to_owned();
    drop(origin);
    let dir = tmp.path().join("cli");
    let user = peer.user_id();
    let probe = ["wait", "--room", &room, "--peer", user];
    let poll = ["poll", "--room", &room, "--peer", user];
    assert_eq!(one(&dir, &probe, None)?["wake"], false);

    let first = peer.send_text(&room, "late key").await?;
    let keys = withhold_key(&dir, user).await?;
    let wait = timed(&dir, &room, user, "60")?;
    detector::await_owner(&dir, wait.0.id());
    detector::assert_busy(&dir, "listen", &unrelated, other.user_id());
    detector::assert_busy(&dir, "wait", &unrelated, other.user_id());
    let started = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(300));
        if one(&dir, &["status"], None)?["inbox"]["undecryptable"] == 1 {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(12),
            "missing undecryptable event"
        );
    }
    assert_eq!(one(&dir, &probe, None)?["wake"], false);
    let (home, transport) = fixture_transport()?;
    let http = transport.https_client()?;
    let token = fixture_token(&tmp.path().join("peer"))?;
    for (idx, key) in keys.into_iter().enumerate() {
        http.put(format!(
            "{home}/_matrix/client/v3/sendToDevice/m.room.encrypted/delayed-{idx}"
        ))
        .bearer_auth(&token)
        .json(&json!({"messages": {&owner_user: {&owner_device: key}}}))
        .send()
        .await?
        .error_for_status()?;
    }
    let released = Instant::now();
    assert_eq!(wait_value(wait, Duration::from_secs(8))?["count"], 1);
    assert!(released.elapsed() < Duration::from_secs(8));
    assert_eq!(one(&dir, &probe, None)?["count"], 0);

    // A restart within the reminder cooldown must leave the first item pending.
    let wait = timed(&dir, &room, user, "60")?;
    detector::await_owner(&dir, wait.0.id());
    let start = Instant::now();
    let leased = one(&dir, &poll, None)?;
    assert!(start.elapsed() < Duration::from_secs(5), "poll handoff");
    assert_eq!(leased["messages"].as_array().unwrap().len(), 1);
    let m = &leased["messages"][0];
    assert_eq!(m["message_id"], first);
    assert_eq!(m["sender"], user);
    assert_eq!(m["text"], "late key");
    assert_eq!(m["delivery_count"], 1);
    assert_eq!(m["from_owner"], false);

    // Hold a real foreground send at stdin after it claims the store. Race
    // both detector types and another foreground command during the handoff.
    let send = ["send", "--room", &room, "--idempotency-key", "timed-reply"];
    let mut sender = Child(
        cli(&dir)
            .args(send)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let mut input = sender.0.stdin.take().unwrap();
    let request = fs::File::open(dir.join("foreground.lock"))?;
    let started = Instant::now();
    loop {
        match request.try_lock() {
            Ok(()) => request.unlock()?,
            Err(std::fs::TryLockError::WouldBlock) => break,
            Err(e) => return Err(e.into()),
        }
        assert!(started.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
    let inbox = rusqlite::Connection::open(dir.join("client.sqlite"))?;
    let wake_records = || {
        inbox.query_row(
            "SELECT wake, (SELECT count(*) FROM notified) FROM watches WHERE room=?1",
            [&room],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
    };
    let recorded = wake_records()?;
    detector::assert_busy(&dir, "listen", &room, user);
    detector::assert_busy(&dir, "wait", &unrelated, other.user_id());
    assert_eq!(wake_records()?, recorded);
    assert!(!cli(&dir).arg("status").output()?.status.success());
    let session = rusqlite::Connection::open(dir.join("session/core.sqlite"))?;
    let generation = || {
        session.query_row("SELECT generation FROM oauth_session", [], |r| {
            r.get::<_, i64>(0)
        })
    };
    let before = generation()?;
    session.execute("UPDATE oauth_session SET expires=0", [])?;
    writeln!(input, "approved reply")?;
    drop(input);
    let sent: Value = serde_json::from_reader(sender.0.stdout.take().unwrap())?;
    assert!(sender.0.wait()?.success());
    assert_eq!(sent["status"], "sent");
    let duplicate = one(&dir, &send, Some("approved reply\n"))?;
    assert_eq!(duplicate["duplicate"], true);
    assert_eq!(duplicate["event_id"], sent["event_id"]);
    assert_eq!(generation()?, before + 1);
    assert_eq!(one(&dir, &probe, None)?["wake"], false);
    let ack = one(
        &dir,
        &[
            "ack",
            "--room",
            &room,
            "--event",
            &first,
            "--lease-id",
            m["lease_id"].as_str().unwrap(),
        ],
        None,
    )?;
    assert_eq!(ack["status"], "acked");
    peer.sync_once(0).await?;
    assert_eq!(
        peer.room_history(&room, None, 50)
            .await?
            .entries
            .iter()
            .filter(|e| e.sender == owner_user && e.body.as_deref() == Some("approved reply\n"))
            .count(),
        1
    );

    let sent_at = Instant::now();
    let fresh = peer.send_text(&room, "encrypted follow-up").await?;
    assert_eq!(wait_value(wait, Duration::from_secs(8))?["count"], 1);
    assert!(
        sent_at.elapsed() < Duration::from_secs(8),
        "wait missed live follow-up"
    );
    assert_eq!(one(&dir, &probe, None)?["wake"], false);
    assert_eq!(one(&dir, &poll, None)?["messages"][0]["message_id"], fresh);

    // Both readers compete for the same new arrival. Exactly one reports it.
    let race = timed(&dir, &room, user, "4")?;
    detector::await_owner(&dir, race.0.id());
    peer.send_text(&room, "race the probe").await?;
    let observed = one(&dir, &probe, None)?["wake"].as_bool().unwrap();
    assert_ne!(
        observed,
        wait_value(race, Duration::from_secs(6))?["wake"]
            .as_bool()
            .unwrap()
    );

    // Keep /sync returning unrelated room traffic throughout quiet expiry.
    let quiet_start = Instant::now();
    let quiet = timed(&dir, &room, user, "4")?;
    detector::await_owner(&dir, quiet.0.id());
    let traffic = tokio::spawn(async move {
        let mut count = 0;
        while quiet_start.elapsed() < Duration::from_secs(4) {
            other.send_text(&unrelated, "unrelated").await?;
            count += 1;
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        Ok::<_, did_chat_core::Error>(count)
    });
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(one(&dir, &["status"], None)?["configured"], true);
    assert_eq!(wait_value(quiet, Duration::from_secs(5))?["wake"], false);
    assert!(quiet_start.elapsed() >= Duration::from_secs(4));
    assert!(
        quiet_start.elapsed() < Duration::from_secs(5),
        "handoff restarted deadline"
    );
    assert!(traffic.await?? > 3);

    let changed = timed(&dir, &room, user, "60")?;
    detector::await_owner(&dir, changed.0.id());
    peer.leave(&room).await?;
    let refused = changed.finish(Duration::from_secs(8))?;
    assert_eq!(refused.status.code(), Some(1));
    assert!(
        refused.stdout.is_empty(),
        "changed membership produced a signal"
    );
    assert_ne!(
        serde_json::from_slice::<Value>(&refused.stderr)?["error"],
        "timeout"
    );
    Ok(())
}

// P4-01/03/04: use a real minute at idle. Each store has its own detector.
// One expires quietly, the other reminds only for the unleased item.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires disposable MAS/Synapse stack; scripts/check-cli-stack"]
async fn independent_waits_recover_and_share_real_reminder_interval() -> Result {
    use std::time::Instant;
    let (tmp, origin, peer) = pair().await?;
    let room = origin.create_dm_once(peer.user_id(), "reminder").await?;
    peer.sync_once(0).await?;
    peer.join(&room).await?;
    origin.sync_once(0).await?;
    let dir = tmp.path().join("cli");
    let peer_dir = tmp.path().join("peer");
    let owner = origin.user_id().to_owned();
    let user = peer.user_id().to_owned();
    drop(origin);
    peer.send_text(&room, "lease one").await?;
    peer.send_text(&room, "remind for the other").await?;
    drop(peer);

    let (port, forward) = drop_first_connection().await?;
    let mut recover = detector::command(&dir, "wait", &room, &user);
    let out = recover.env("CHAT_TEST_PORT", port.to_string()).output()?;
    forward.abort();
    assert!(out.status.success());
    assert_eq!(serde_json::from_slice::<Value>(&out.stdout)?["count"], 2);
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stderr)?["status"],
        "reconnecting"
    );
    let first_wake = Instant::now();
    let poll = one(
        &dir,
        &["poll", "--room", &room, "--peer", &user, "--limit", "1"],
        None,
    )?;
    assert_eq!(poll["messages"].as_array().unwrap().len(), 1);
    // A successful initial sync followed by a lost connection must not be
    // reported as quiet expiry. Observe the committed history frontier on
    // this fresh store before cutting the test-only TCP path.
    let (port, proxy) = drop_first_connection().await?;
    let started = Instant::now();
    let interrupted = Child(
        cli(&peer_dir)
            .args([
                "wait",
                "--max-seconds",
                "5",
                "--room",
                &room,
                "--peer",
                &owner,
            ])
            .env("CHAT_TEST_PORT", port.to_string())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?,
    );
    let db = rusqlite::Connection::open(peer_dir.join("client.sqlite"))?;
    loop {
        let scanned = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM catchup WHERE room=?1)",
            [&room],
            |r| r.get::<_, bool>(0),
        )?;
        if scanned {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "no successful probe before outage"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    proxy.abort();
    let out = interrupted.finish(Duration::from_secs(6))?;
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    let statuses = String::from_utf8(out.stderr)?
        .lines()
        .map(serde_json::from_str::<Value>)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    assert!(statuses.iter().any(|s| s["status"] == "reconnecting"));
    assert_eq!(statuses.last().unwrap()["error"], "timeout");
    assert!(started.elapsed() < Duration::from_secs(6));

    let reminder = timed(&dir, &room, &user, "75")?;
    detector::await_owner(&dir, reminder.0.id());
    let quiet_start = Instant::now();
    let quiet = timed(&peer_dir, &room, &owner, "60")?;
    detector::await_owner(&peer_dir, quiet.0.id());
    let quiet_result = tokio::task::spawn_blocking(move || -> Result<_> {
        Ok((
            wait_value(quiet, Duration::from_secs(62))?,
            quiet_start.elapsed(),
        ))
    });
    let probe = ["wait", "--room", &room, "--peer", &user];
    assert_eq!(one(&dir, &probe, None)?["wake"], false);

    assert_eq!(wait_value(reminder, Duration::from_secs(76))?["count"], 1);
    let elapsed = first_wake.elapsed();
    // Store time uses whole Unix seconds. A reminder is checked on the
    // first successful sync after cooldown (up to a long poll later).
    assert!(elapsed >= Duration::from_secs(58) && elapsed < Duration::from_secs(75));
    let (quiet, quiet_elapsed) = quiet_result.await??;
    assert_eq!(quiet["wake"], false);
    assert!((Duration::from_secs(60)..Duration::from_secs(62)).contains(&quiet_elapsed));
    assert_eq!(one(&dir, &probe, None)?["wake"], false);
    eprintln!(
        "P4: unleased reminder after {elapsed:?}; independent 60-second wait completed quietly"
    );

    Ok(())
}

// Add latency to the downstream encrypted TCP stream. TLS still terminates
// at the disposable homeserver and the CLI. Leave initial discovery fast.
async fn slow_link(
    delay: Duration,
    armed: Arc<std::sync::atomic::AtomicBool>,
    delayed: Arc<std::sync::atomic::AtomicUsize>,
) -> Result<(u16, tokio::task::JoinHandle<()>)> {
    use std::sync::atomic::Ordering;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let upstream = env::var("CHAT_TEST_PORT")?.parse::<u16>()?;
    let port = listener.local_addr()?.port();
    Ok((
        port,
        tokio::spawn(async move {
            let mut streams = tokio::task::JoinSet::new();
            while let Ok((client, _)) = listener.accept().await {
                let armed = armed.clone();
                let delayed = delayed.clone();
                while streams.try_join_next().is_some() {}
                streams.spawn(async move {
                    let server = tokio::net::TcpStream::connect(("127.0.0.1", upstream)).await?;
                    let (mut requests, mut downstream) = client.into_split();
                    let (mut replies, mut upstream) = server.into_split();
                    tokio::select! {
                        result = tokio::io::copy(&mut requests,&mut upstream) => result.map(|_| ()),
                        result = async {
                            let mut buffer = [0; 16_384];
                            loop {
                                let n = replies.read(&mut buffer).await?;
                                if n == 0 { return Ok::<(), std::io::Error>(()); }
                                if armed.load(Ordering::SeqCst) {
                                    delayed.fetch_add(1, Ordering::SeqCst);
                                    tokio::time::sleep(delay).await;
                                }
                                downstream.write_all(&buffer[..n]).await?;
                            }
                        } => result,
                    }
                });
            }
        }),
    ))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires disposable MAS/Synapse stack; scripts/check-cli-stack"]
async fn quiet_wait_survives_latency_and_a_late_foreground_command() -> Result {
    use std::{
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
        time::Instant,
    };
    let (tmp, origin, peer) = pair().await?;
    let room = origin.create_dm_once(peer.user_id(), "slow-wait").await?;
    peer.sync_once(0).await?;
    peer.join(&room).await?;
    origin.sync_once(0).await?;
    drop(origin);
    let dir = tmp.path().join("cli");
    let user = peer.user_id();
    let delay = Duration::from_millis(900);
    let armed = Arc::new(AtomicBool::new(false));
    let delayed = Arc::new(AtomicUsize::new(0));
    let (port, link) = slow_link(delay, armed.clone(), delayed.clone()).await?;
    let start = Instant::now();
    let wait = Child(
        timed_command(&dir, &room, user, "5")
            .env("CHAT_TEST_MATRIX_PORT", port.to_string())
            .spawn()?,
    );
    let db = rusqlite::Connection::open(dir.join("client.sqlite"))?;
    while !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM scans WHERE room=?1)",
        [&room],
        |r| r.get::<_, bool>(0),
    )? {
        assert!(start.elapsed() < Duration::from_secs(4), "initial scan");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    armed.store(true, Ordering::SeqCst);
    // A typing update ends /sync early without adding an inbox delivery.
    let (home, transport) = fixture_transport()?;
    let mut url = url::Url::parse(&home)?;
    url.path_segments_mut()
        .unwrap()
        .extend(["_matrix", "client", "v3", "rooms", &room, "typing", user]);
    tokio::time::sleep_until((start + Duration::from_millis(4400)).into()).await;
    transport
        .https_client()?
        .put(url)
        .bearer_auth(fixture_token(&tmp.path().join("peer"))?)
        .json(&json!({"typing":true,"timeout":3000}))
        .send()
        .await?
        .error_for_status()?;
    assert_eq!(wait_value(wait, Duration::from_secs(2))?["wake"], false);
    let slow = start.elapsed();
    assert!((Duration::from_secs(5)..Duration::from_secs(6)).contains(&slow));
    assert!(
        delayed.load(Ordering::SeqCst) > 0,
        "link did not delay a reply"
    );
    // A Matrix foreground command requires a full handoff, unlike local
    // status, ack and release. Delay the returning detector's connection.
    armed.store(false, Ordering::SeqCst);
    let start = Instant::now();
    let wait = Child(
        timed_command(&dir, &room, user, "4")
            .env("CHAT_TEST_MATRIX_PORT", port.to_string())
            .spawn()?,
    );
    tokio::time::sleep_until((start + Duration::from_millis(3400)).into()).await;
    let baseline = delayed.load(Ordering::SeqCst);
    armed.store(true, Ordering::SeqCst);
    assert!(one(&dir, &["history", "--room", &room, "--peer", user], None)?["messages"].is_array());
    let status_done = start.elapsed();
    assert!(status_done < Duration::from_secs(4));
    assert_eq!(wait_value(wait, Duration::from_secs(2))?["wake"], false);
    let resuming = start.elapsed();
    assert!((Duration::from_secs(4)..Duration::from_secs(5)).contains(&resuming));
    assert!(
        delayed.load(Ordering::SeqCst) > baseline,
        "no delayed reply during resumption"
    );
    link.abort();

    let start = Instant::now();
    let wait = timed(&dir, &room, user, "4")?;
    tokio::time::sleep_until((start + Duration::from_millis(3400)).into()).await;
    let mut sender = Child(
        cli(&dir)
            .args(["send", "--room", &room, "--idempotency-key", "late-handoff"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?,
    );
    // Only this sender can hold the foreground request across expiry.
    tokio::time::sleep(Duration::from_millis(150)).await;
    let request = fs::File::open(dir.join("foreground.lock"))?;
    assert!(matches!(
        request.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    assert!(start.elapsed() < Duration::from_secs(4));
    assert_eq!(wait_value(wait, Duration::from_secs(2))?["wake"], false);
    let handoff = start.elapsed();
    assert!((Duration::from_secs(4)..Duration::from_secs(5)).contains(&handoff));
    let state = fs::File::open(dir.join("process.lock"))?;
    assert!(matches!(
        state.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    drop(sender.0.stdin.take());
    assert!(!sender.finish(Duration::from_secs(2))?.status.success());
    eprintln!(
        "P4: 900 ms downstream delay, 5 s quiet wait {slow:?}; history finished at {status_done:?}, quiet at {resuming:?} during rediscovery; send held store from 3.4 s, quiet at {handoff:?}"
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires disposable MAS/Synapse stack; scripts/check-cli-stack"]
async fn wait_deadline_during_a_real_rotation() -> Result {
    use std::time::Instant;
    let (tmp, origin, peer) = pair().await?;
    let room = origin
        .create_dm_once(peer.user_id(), "deadline-renewal")
        .await?;
    peer.sync_once(0).await?;
    peer.join(&room).await?;
    origin.sync_once(0).await?;
    let device = origin.device_id().to_owned();
    drop(origin);
    let dir = tmp.path().join("cli");
    let controls = tmp.path().join("replies");
    fs::create_dir(&controls)?;
    let issued = controls.join("issued");
    let release = controls.join("release");
    let mut fixture = Child(
        Command::new("python3")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/support/refresh_reply.py"
            ))
            .arg(controls)
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let mut port = String::new();
    BufReader::new(fixture.0.stdout.take().unwrap()).read_line(&mut port)?;
    let port = port.trim().parse::<u16>()?.to_string();
    let session = rusqlite::Connection::open(dir.join("session/core.sqlite"))?;
    let stored = || {
        session.query_row("SELECT generation,device_id FROM oauth_session", [], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })
    };
    let before = stored()?.0;
    let start = Instant::now();
    let mut wait = Child(
        timed_command(&dir, &room, peer.user_id(), "4")
            .env("CHAT_TEST_MAS_PORT", &port)
            .spawn()?,
    );
    let db = rusqlite::Connection::open(dir.join("client.sqlite"))?;
    while !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM scans WHERE room=?1)",
        [&room],
        |r| r.get::<_, bool>(0),
    )? {
        assert!(start.elapsed() < Duration::from_secs(3), "initial scan");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    // Quiesce the detector before changing only this fixture's expiry.
    {
        let request = fs::File::open(dir.join("foreground.lock"))?;
        request.lock()?;
        let state = fs::File::open(dir.join("process.lock"))?;
        state.lock()?;
        session.execute("UPDATE oauth_session SET expires=0", [])?;
    }
    while !issued.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(4),
            "MAS did not issue a successor"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep_until((start + Duration::from_secs(10)).into()).await;
    assert!(wait.0.try_wait()?.is_none());
    assert_eq!(stored()?.0, before);
    detector::assert_busy(&dir, "listen", &room, peer.user_id());
    fs::write(&release, [])?;
    assert_eq!(wait_value(wait, Duration::from_secs(2))?["wake"], false);
    let elapsed = start.elapsed();
    assert_eq!(stored()?, (before + 1, device.clone()));

    // This endpoint only allows refresh_token grants. Redeeming the stored
    // successor proves that an ordinary re-sign-in did not hide a lost token.
    fs::remove_file(&issued)?;
    session.execute("UPDATE oauth_session SET expires=0", [])?;
    let out = cli(&dir)
        .args(["wait", "--room", &room, "--peer", peer.user_id()])
        .env("CHAT_TEST_MAS_PORT", &port)
        .output()?;
    assert!(out.status.success() && issued.exists());
    assert_eq!(stored()?, (before + 2, device.clone()));
    let remaining: i64 =
        session.query_row("SELECT expires - unixepoch() FROM oauth_session", [], |r| {
            r.get(0)
        })?;
    eprintln!(
        "P4: disposable service access token had {remaining} seconds remaining immediately after ordinary renewal"
    );

    // Renewal alone cannot confirm a quiet room. Allow it to commit, then
    // require a timeout when the first probe never got to run.
    fs::remove_file(&issued)?;
    fs::remove_file(&release)?;
    session.execute("UPDATE oauth_session SET expires=0", [])?;
    let start = Instant::now();
    let initial = Child(
        timed_command(&dir, &room, peer.user_id(), "2")
            .env("CHAT_TEST_MAS_PORT", &port)
            .spawn()?,
    );
    while !issued.exists() {
        assert!(start.elapsed() < Duration::from_secs(2));
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep_until((start + Duration::from_millis(2300)).into()).await;
    fs::write(&release, [])?;
    let out = initial.finish(Duration::from_secs(3))?;
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stderr)?,
        json!({"error":"timeout","message":"Wait expired without a confirmed quiet probe. Preserve state and retry."})
    );
    assert_eq!(stored()?, (before + 3, device.clone()));

    fs::remove_file(&issued)?;
    fs::remove_file(&release)?;
    session.execute("UPDATE oauth_session SET expires=0", [])?;
    let start = Instant::now();
    let stalled = Child(
        timed_command(&dir, &room, peer.user_id(), "2")
            .env("CHAT_TEST_MAS_PORT", &port)
            .spawn()?,
    );
    let out = stalled.finish(Duration::from_secs(18))?;
    let capped = start.elapsed();
    assert!(issued.exists());
    assert!((Duration::from_secs(15)..Duration::from_secs(18)).contains(&capped));
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stderr)?,
        json!({"error":"timeout","message":"Credential renewal timed out. Preserve state and resume on the same device."})
    );
    assert_eq!(stored()?.0, before + 3);
    assert_eq!(
        one(
            &dir,
            &["wait", "--room", &room, "--peer", peer.user_id()],
            None
        )?["wake"],
        false
    );
    assert_eq!(stored()?, (before + 4, device));
    eprintln!(
        "P4: held real refresh beyond 4 s, successor saved at {elapsed:?} and redeemed on the next run; 2 s wait with stalled renewal exited at {capped:?}"
    );
    Ok(())
}

// Registration is an HTTPS fixture. All subsequent operations use the real
// provider, MAS, Synapse, SDK stores and a fresh CLI process per command.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn agent_onboarding() -> Result {
    let tmp = tempfile::tempdir()?;
    let peer = account(&tmp, "owner").await?;
    let (home, _) = fixture_transport()?;
    let user = peer.user_id();
    let dir = tmp.path().join("agent");
    let details = json!({"registration_url":format!("{home}/fixture/register"),"setup_token":URL_SAFE_NO_PAD.encode([3;32]),
        "homeserver":home,"owner_matrix_user_id":user,"owner_matrix_master_public_key":peer.master_public_key(user).await?});
    let connect = |name: &str| {
        one(
            &dir,
            &["connect", "--name", name],
            Some(&details.to_string()),
        )
    };
    let refused = |data: &Value, options: &[&str]| -> Result<Value> {
        let mut child = cli(&dir)
            .args(["connect", "--name", "Test"])
            .args(options)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(data.to_string().as_bytes())?;
        let out = child.wait_with_output()?;
        assert!(!out.status.success() && out.stdout.is_empty());
        assert!(
            !String::from_utf8_lossy(&out.stderr).contains(data["setup_token"].as_str().unwrap())
        );
        Ok(serde_json::from_slice(&out.stderr)?)
    };
    let mut wrong = details.clone();
    wrong["registration_url"] = format!("{home}/fixture/redirect").into();
    assert_eq!(refused(&wrong, &[])?["error"], "redirect_refused");
    let seed = fs::read(dir.join("identity.seed"))?;
    wrong = details.clone();
    wrong["owner_matrix_master_public_key"] = base64::engine::general_purpose::STANDARD_NO_PAD
        .encode([17; 32])
        .into();
    assert_eq!(refused(&wrong, &[])?["error"], "owner_key_mismatch");
    peer.sync_once(0).await?;
    assert!(peer.invites().await?.is_empty());
    let result = connect("Chat 🤖")?;
    assert_eq!(result["status"], "invited");
    let room = result["room_id"].as_str().unwrap();
    let did = result["did"].as_str().unwrap();
    let agent = result["user_id"].as_str().unwrap();
    assert_eq!(connect("Chat 🤖")?, result);
    peer.sync_once(0).await?;
    assert_eq!(peer.invitation_sender(room).await?, agent);
    let key = peer
        .check_account_key(agent, did)
        .await?
        .ok_or("no statement")?;
    assert!(
        peer.check_account_key(agent, peer.account_id())
            .await?
            .is_none()
    );
    assert_eq!(
        result["short_code"],
        did_chat_core::onboarding::short_code(did)
    );
    let read = |op: &str| one(&dir, &[op, "--room", room, "--peer", user], None);
    let send = |body: &str| {
        one(
            &dir,
            &["send", "--room", room, "--idempotency-key", body],
            Some(body),
        )
    };
    let greeting = send("hello")?;
    assert_eq!(greeting["status"], "sent");
    assert_eq!(send("hello")?["event_id"], greeting["event_id"]);
    let mut waiting = timed(&dir, room, user, "5")?;
    tokio::time::sleep(Duration::from_millis(700)).await;
    peer.join(room).await?;
    peer.sync_once(0).await?;
    assert!(
        peer.verify_account_key(
            agent,
            wrong["owner_matrix_master_public_key"].as_str().unwrap()
        )
        .await
        .is_err()
    );
    let checked = peer.account_key(agent).await?.unwrap();
    assert_eq!(checked.did, did);
    assert_eq!(checked.code, result["short_code"]);
    assert!(
        peer.accept_account_key(agent, peer.account_id(), &key)
            .await
            .is_err()
    );
    peer.accept_account_key(agent, did, &key).await?;
    let page = peer.room_history(room, None, 50).await?;
    let greetings: Vec<_> = page
        .entries
        .iter()
        .filter(|e| e.body.as_deref() == Some("hello"))
        .collect();
    assert_eq!(greetings.len(), 1);
    assert_eq!(greetings[0].event_id, greeting["event_id"]);
    let wake: Value = serde_json::from_reader(waiting.0.stdout.take().unwrap())?;
    assert!(waiting.0.wait()?.success());
    assert_eq!(wake["wake"], false);
    assert!(wake.get("connected").is_none() && wake.get("approved_at_ms").is_none());
    assert_eq!(one(&dir, &["wait"], None)?["wake"], false);
    peer.send_text_to_peer(room, "request", agent).await?;
    assert_eq!(one(&dir, &["wait"], None)?["wake"], true);
    let incoming = read("poll")?;
    assert_eq!(incoming["messages"][0]["from_owner"], true);
    assert_eq!(incoming["messages"][0]["before_approval"], false);
    let history = read("history")?;
    assert_eq!(history["messages"][0]["from_self"], true);
    assert_eq!(history["messages"][1]["text"], "request");
    assert_eq!(read("poll")?["messages"], json!([]));
    let next = connect("New name")?;
    assert_eq!(next["room_id"], room);
    assert_eq!(next["status"], "connected");
    peer.send_text_to_peer(room, "while the hook was stopped", agent)
        .await?;
    let after = one(&dir, &["poll"], None)?;
    assert!(after.get("connected").is_none());
    assert_eq!(after["messages"][0]["before_approval"], false);
    assert_eq!(refused(&wrong, &[])?["error"], "owner_key_change");
    assert_eq!(
        refused(&wrong, &["--accept-owner-key"])?["error"],
        "owner_key_mismatch"
    );
    let replacement = account(&tmp, "other").await?;
    let mut changed = details.clone();
    let new = replacement.user_id();
    changed["owner_matrix_user_id"] = new.into();
    changed["owner_matrix_master_public_key"] = replacement.master_public_key(new).await?.into();
    assert_eq!(refused(&changed, &[])?["error"], "different_owner");
    let switch = |target: &str, data: &Value| {
        one(
            &dir,
            &["connect", "--name", "Second", "--switch-owner", target],
            Some(&data.to_string()),
        )
    };
    let mut invalid = changed.clone();
    invalid["owner_matrix_master_public_key"] = wrong["owner_matrix_master_public_key"].clone();
    assert_eq!(
        refused(&invalid, &["--switch-owner", new])?["error"],
        "owner_key_mismatch"
    );
    assert_eq!(connect("New name")?["room_id"], room);
    peer.send_text_to_peer(room, "waiting before switch", agent)
        .await?;
    let switched = switch(new, &changed)?;
    assert_eq!(switched["did"], did);
    assert_eq!(switched["user_id"], agent);
    assert_ne!(switched["room_id"], room);
    assert_eq!(refused(&details, &[])?["error"], "different_owner");
    peer.send_text_to_peer(room, "old account", agent).await?;
    assert_eq!(read("poll")?["messages"][0]["from_owner"], false);
    replacement.sync_once(0).await?;
    let next = switched["room_id"].as_str().unwrap();
    replacement.join(next).await?;
    replacement.sync_once(0).await?;
    replacement.send_text(next, "new account").await?;
    assert_eq!(one(&dir, &["wait"], None)?["wake"], true);
    let batch = one(&dir, &["poll"], None)?;
    assert_eq!(batch["messages"].as_array().unwrap().len(), 1);
    assert_eq!(batch["messages"][0]["sender"], new);
    assert_eq!(switch(user, &details)?["room_id"], room);
    assert_eq!(read("wait")?["wake"], false);
    assert_eq!(fs::read(dir.join("identity.seed"))?, seed);
    peer.leave(room).await?;
    peer.sync_once(0).await?;
    // The account just changed profile and membership in several rooms.
    // Respect Synapse's per-sender event budget before another invitation.
    tokio::time::sleep(Duration::from_secs(6)).await;
    let reinvite = connect("Second")?;
    assert_ne!(reinvite["room_id"], room);
    assert_eq!(reinvite["status"], "invited");
    assert_eq!(refused(&changed, &[])?["error"], "different_owner");
    let preview = one(&dir, &["reset"], None)?;
    assert_eq!(preview["short_code"], result["short_code"]);
    let replaced = one(
        &dir,
        &[
            "reset",
            "--confirm",
            preview["short_code"].as_str().unwrap(),
        ],
        None,
    )?;
    assert_ne!(replaced["did"], did);
    for args in [
        &["wait"][..],
        &["poll"],
        &["send", "--room", room, "--idempotency-key", "after-reset"],
    ] {
        let blocked = cli(&dir).args(args).output()?;
        assert!(!blocked.status.success());
        assert_eq!(
            serde_json::from_slice::<Value>(&blocked.stderr)?["error"],
            "setup_required"
        );
    }
    assert_eq!(refused(&changed, &[])?["error"], "different_owner");
    let again = connect("After reset")?;
    assert_eq!(again["did"], replaced["did"]);
    assert_ne!(again["room_id"], room);
    assert_ne!(again["user_id"], agent);
    assert_ne!(again["short_code"], result["short_code"]);
    peer.sync_once(0).await?;
    let fresh = again["room_id"].as_str().unwrap();
    peer.join(fresh).await?;
    peer.sync_once(0).await?;
    peer.send_text(fresh, "after reset").await?;
    let batch = one(&dir, &["poll"], None)?;
    assert_eq!(batch["messages"][0]["text"], "after reset");
    assert_eq!(batch["messages"][0]["from_owner"], true);
    assert_eq!(
        fs::read(
            std::path::Path::new(replaced["previous"].as_str().unwrap()).join("identity.seed")
        )?,
        seed
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn interrupted_agent_setup() -> Result {
    let tmp = tempfile::tempdir()?;
    let peer = account(&tmp, "owner").await?;
    let (home, _) = fixture_transport()?;
    let (_proxy, port) = setup_proxy(&tmp)?;
    let dir = tmp.path().join("agent");
    let details = json!({"registration_url":format!("{home}/fixture/register"),"setup_token":URL_SAFE_NO_PAD.encode([21;32]),
        "homeserver":home,"owner_matrix_user_id":peer.user_id(),"owner_matrix_master_public_key":peer.master_public_key(peer.user_id()).await?});
    let run = |mode: &str, args: &[&str], success: bool| -> Result<Value> {
        fs::write(tmp.path().join("mode"), mode)?;
        let mut child = cli(&dir)
            .args(args)
            .env("CHAT_TEST_MATRIX_PORT", &port)
            .env("CHAT_TEST_OP_PORT", &port)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        if args[0] == "connect" {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(details.to_string().as_bytes())?;
        }
        if args[0] == "send" {
            child.stdin.take().unwrap().write_all(mode.as_bytes())?;
        }
        let out = child.wait_with_output()?;
        assert_eq!(
            out.status.success(),
            success,
            "fixture {mode} {}",
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(serde_json::from_slice(if success {
            &out.stdout
        } else {
            &out.stderr
        })?)
    };
    let setup = ["connect", "--name", "Agent"];
    assert_eq!(
        run("expired", &setup, false)?["error"],
        "setup_token_expired"
    );
    let seed = fs::read(dir.join("identity.seed"))?;
    for (mode, code) in [
        ("issuer", "discovery_failed"),
        ("used", "setup_token_used"),
        ("busy", "rate_limited"),
        ("outage", "registration_unavailable"),
        ("denied", "signup_refused"),
    ] {
        let error = run(mode, &setup, false)?;
        assert_eq!(error["error"], code, "{mode}: {error}");
        assert!(error.get("short_code").is_none());
        if mode == "busy" {
            assert_eq!(error["retry_after"], 7);
        }
        assert_eq!(fs::read(dir.join("identity.seed"))?, seed);
    }
    assert_eq!(run("signup", &setup, false)?["step"], "signup");
    assert_eq!(run("refuse", &setup, false)?["step"], "keys");
    assert!(tmp.path().join("refused").is_file());
    assert_eq!(run("room", &setup, false)?["step"], "invitation");
    let out = run("pass", &setup, true)?;
    let room = out["room_id"].as_str().unwrap();
    let user = out["user_id"].as_str().unwrap();
    peer.sync_once(0).await?;
    assert_eq!(peer.invites().await?, vec![room.to_string()]);
    let key = peer
        .check_account_key(user, out["did"].as_str().unwrap())
        .await?
        .unwrap();
    let hello = ["send", "--room", room, "--idempotency-key", "greeting"];
    assert_eq!(run("changed", &hello, false)?["error"], "owner_key_change");
    assert_eq!(run("before-send", &hello, true)?["status"], "uncertain");
    peer.join(room).await?;
    peer.sync_once(0).await?;
    let wait = ["wait", "--room", room, "--peer", peer.user_id()];
    assert!(run("refuse", &wait, false)?.get("connected").is_none());
    assert_eq!(run("pass", &wait, true)?["wake"], false);
    peer.verify_account_key(user, &key).await?;
    let retried = run("pass", &setup, true)?;
    assert_eq!(retried["user_id"], user);
    assert_eq!(retried["room_id"], room);
    assert_eq!(
        peer.check_account_key(user, out["did"].as_str().unwrap())
            .await?
            .as_deref(),
        Some(key.as_str())
    );
    // P5-44. One uncertain upload never arrived, the other did. Reconcile
    // via read-only history without treating either result as permission to retry.
    let history = ["history", "--room", room, "--peer", peer.user_id()];
    for mode in ["before-send", "after-send"] {
        let send = ["send", "--room", room, "--idempotency-key", mode];
        assert_eq!(run(mode, &send, true)?["status"], "uncertain");
    }
    let replies = run("pass", &history, true)?;
    let entries = replies["messages"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["from_self"], true);
    assert_eq!(entries[0]["text"], "after-send");
    assert_eq!(run("pass", &history, true)?, replies);
    let pending = peer.create_room(vec![user.into()]).await?;
    assert_eq!(
        run("changed", &["wait", "--max-seconds", "6"], false)?["error"],
        "owner_key_change"
    );
    let rooms = one(&dir, &["rooms"], None)?;
    assert!(
        rooms["rooms"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["room_id"] == pending && r["membership"] == "Invited")
    );
    let poll = ["poll", "--room", room, "--peer", peer.user_id()];
    assert_eq!(run("changed", &poll, false)?["error"], "owner_key_change");
    assert_eq!(fs::read(dir.join("identity.seed"))?, seed);
    assert_eq!(fs::read_to_string(tmp.path().join("room"))?, "1");
    assert_eq!(fs::read_to_string(tmp.path().join("signup"))?, "11");
    Ok(())
}

fn setup_proxy(tmp: &tempfile::TempDir) -> Result<(Child, String)> {
    let mut proxy = Child(
        Command::new("python3")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/support/setup_replies.py"
            ))
            .arg(tmp.path())
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let mut port = String::new();
    BufReader::new(proxy.0.stdout.take().unwrap()).read_line(&mut port)?;
    let port = port.trim().parse::<u16>()?.to_string();
    Ok((proxy, port))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn regression_owner_join_refusal_is_local() -> Result {
    setup_case("join").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn regression_signature_upload_outage_recovers() -> Result {
    // Each mode needs a fresh account whose first signature has not been uploaded.
    for case in ["signature-wait", "signature-listen", "signature-poll"] {
        setup_case(case).await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn regression_plaintext_leave_retried_after_restart() -> Result {
    setup_case("leave").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn regression_publication_required_only_for_connect() -> Result {
    setup_case("publication").await
}

async fn plaintext_invite(tmp: &tempfile::TempDir, agent: &str) -> Result<String> {
    let access: String = rusqlite::Connection::open(tmp.path().join("owner/session/core.sqlite"))?
        .query_row("SELECT access FROM oauth_session", [], |r| r.get(0))?;
    let (home, transport) = fixture_transport()?;
    let plain: Value = transport
        .https_client()?
        .post(format!("{home}/_matrix/client/v3/createRoom"))
        .bearer_auth(access)
        .json(&json!({"invite":[agent]}))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(plain["room_id"].as_str().unwrap().to_owned())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn isolation_join_503() -> Result {
    setup_case("join-503").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn isolation_join_429() -> Result {
    setup_case("join-429").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn isolation_join_stall() -> Result {
    setup_case("join-stall").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn isolation_read_503() -> Result {
    setup_case("read-503").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn isolation_read_429() -> Result {
    setup_case("read-429").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn isolation_read_stall() -> Result {
    setup_case("read-stall").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn isolation_leave_503() -> Result {
    setup_case("leave-503").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn isolation_leave_429() -> Result {
    setup_case("leave-429").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn isolation_leave_stall() -> Result {
    setup_case("leave-stall").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn isolation_read_403() -> Result {
    setup_case("read-403").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn isolation_quiet_403() -> Result {
    setup_case("quiet-403").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn isolation_named_503() -> Result {
    setup_case("named-503").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn isolation_named_429() -> Result {
    setup_case("named-429").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn isolation_retry_leave() -> Result {
    setup_case("retry-leave").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn recovery_multi_403() -> Result {
    setup_case("multi-403").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn recovery_multi_503() -> Result {
    setup_case("multi-503").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn recovery_multi_stall() -> Result {
    setup_case("multi-stall").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn recovery_sole_403() -> Result {
    setup_case("sole-403").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn recovery_sole_503() -> Result {
    setup_case("sole-503").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn recovery_sole_stall() -> Result {
    setup_case("sole-stall").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn recovery_slow_3() -> Result {
    setup_case("slow-3").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn recovery_slow_10() -> Result {
    setup_case("slow-10").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn recovery_identity() -> Result {
    setup_case("identity").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn recovery_listener403() -> Result {
    setup_case("listener403").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn recovery_revoked() -> Result {
    setup_case("revoked").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn recovery_crash() -> Result {
    setup_case("crash").await
}

// Run alone at the end. Only the ephemeral containers created for this run
// can be stopped. The runner destroys this stack even if an assertion fails.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires exclusive scripts/check-cli-stack instance"]
async fn recovery_service_outage() -> Result {
    let instance = env::var("DID_CHAT_STACK_INSTANCE")?;
    let suffix = instance
        .strip_prefix("cli-")
        .ok_or("expected a disposable CLI stack")?;
    assert!(suffix.len() == 10 && suffix.bytes().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(env::var("CHAT_TEST_SITE")?, format!("{instance}.siwk.test"));
    assert_eq!(env::var("CHAT_TEST_EXCLUSIVE")?, instance);
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("agent");
    let owner = account(&tmp, "owner").await?;
    let setup = setup_for(&dir, &owner).await?;
    let room = setup["room_id"].as_str().unwrap();
    owner.sync_once(0).await?;
    owner.join(room).await?;
    owner.sync_once(0).await?;
    one(&dir, &["wait"], None)?;
    // Run once with the key on disk and once while the first key is still queued.
    if env::var_os("CHAT_TEST_FIRST_KEY_LOGOUT").is_none() {
        owner
            .send_text(room, "establish the encrypted session")
            .await?;
        let initial = one(&dir, &["poll"], None)?;
        let initial = &initial["messages"][0];
        assert_eq!(initial["text"], "establish the encrypted session");
        let ack = [
            "ack",
            "--room",
            room,
            "--event",
            initial["message_id"].as_str().unwrap(),
            "--lease-id",
            initial["lease_id"].as_str().unwrap(),
        ];
        assert_eq!(one(&dir, &ack, None)?["status"], "acked");
    }
    let event = owner.send_text(room, "before shutdown").await?;
    let refresh = end_fixture_session(&dir).await?;
    let http = fixture_transport()?.1.https_client()?;
    let issuer = format!("https://mas.{instance}.siwk.test");
    let client = "01J00000000000000000000003";
    let docker = |action: &str, services: &[&str]| -> Result {
        assert!(
            Command::new("docker")
                .arg(action)
                .args(
                    services
                        .iter()
                        .map(|s| format!("didchat-oidc-{instance}-{s}-1"))
                )
                .status()?
                .success()
        );
        Ok(())
    };
    docker("stop", &["synapse", "op"])?;
    let denied: Value = http
        .post(format!("{issuer}/oauth2/token"))
        .form(&[
            ("client_id", client),
            ("grant_type", "refresh_token"),
            ("refresh_token", &refresh),
        ])
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(denied["error"], "invalid_grant");
    let down = cli(&dir).args(["wait", "--max-seconds", "4"]).output()?;
    assert!(!down.status.success() && down.stdout.is_empty());
    let error: Value = serde_json::from_slice(
        down.stderr
            .trim_ascii()
            .rsplit(|b| *b == b'\n')
            .next()
            .unwrap(),
    )?;
    assert_eq!(error["error"], "timeout", "{error}");
    docker("start", &["synapse", "op"])?;
    docker("restart", &["tls"])?;
    let first_key = env::var_os("CHAT_TEST_FIRST_KEY_LOGOUT").is_some();
    let wake = one(
        &dir,
        &["wait", "--max-seconds", if first_key { "15" } else { "90" }],
        None,
    )?;
    if first_key {
        assert_eq!(wake["wake"], false);
        assert_eq!(one(&dir, &["status"], None)?["inbox"]["undecryptable"], 1);
        advance(&dir, 301)?;
        assert_eq!(one(&dir, &["wait"], None)?["wake"], true);
    } else {
        assert_eq!(wake["wake"], true);
    }
    let batch = one(&dir, &["poll"], None)?;
    let m = &batch["messages"][0];
    assert_eq!(m["message_id"], event);
    if first_key {
        assert_unreadable(m);
    }
    let done = one(&dir, &["poll"], None)?;
    assert_eq!(done["messages"], json!([]));
    assert_eq!(done["catchup_pending"], false);
    let args = ["send", "--room", room, "--idempotency-key", "reply-outage"];
    let reply = if first_key {
        "I could not read that message. Please send it again."
    } else {
        "after restart"
    };
    let sent = one(&dir, &args, Some(reply))?;
    assert_eq!(sent["status"], "sent");
    assert_eq!(one(&dir, &args, Some(reply))?["event_id"], sent["event_id"]);
    assert_eq!(
        one(
            &dir,
            &[
                "ack",
                "--room",
                room,
                "--event",
                &event,
                "--lease-id",
                m["lease_id"].as_str().unwrap()
            ],
            None
        )?["status"],
        "acked"
    );
    owner.sync_once(0).await?;
    assert_eq!(
        owner
            .room_history(room, None, 50)
            .await?
            .entries
            .iter()
            .filter(|e| e.body.as_deref() == Some(reply))
            .count(),
        1
    );
    // Both directions must work after deletion, including a fresh room.
    let agent = setup["user_id"].as_str().unwrap();
    owner.sync_once(0).await?;
    let new_room = owner.create_room(vec![agent.into()]).await?;
    one(&dir, &["poll"], None)?;
    owner.sync_once(0).await?;
    for (i, id) in [room, new_room.as_str()].into_iter().enumerate() {
        let msg = owner.send_text(id, "after new grant").await?;
        let b = one(&dir, &["poll"], None)?;
        assert_eq!(b["messages"][0]["message_id"], msg, "{b}");
        let m = &b["messages"][0];
        assert_eq!(m["text"], "after new grant");
        let key = format!("post-reply-{i}");
        let send = ["send", "--room", id, "--idempotency-key", &key];
        assert_eq!(one(&dir, &send, Some("heard"))?["status"], "sent");
        acknowledge(&dir, m)?;
        owner.sync_once(0).await?;
        assert_eq!(
            owner
                .room_history(id, None, 50)
                .await?
                .entries
                .iter()
                .filter(|e| e.body.as_deref() == Some("heard"))
                .count(),
            1
        );
    }
    assert_eq!(one(&dir, &["poll"], None)?["messages"], json!([]));
    Ok(())
}

fn acknowledge(dir: &std::path::Path, m: &Value) -> Result {
    assert_eq!(
        one(
            dir,
            &[
                "ack",
                "--room",
                m["room_id"].as_str().unwrap(),
                "--event",
                m["message_id"].as_str().unwrap(),
                "--lease-id",
                m["lease_id"].as_str().unwrap()
            ],
            None
        )?["status"],
        "acked"
    );
    Ok(())
}

fn advance(dir: &std::path::Path, seconds: i64) -> Result {
    let db = rusqlite::Connection::open(dir.join("client.sqlite"))?;
    if db
        .prepare("SELECT * FROM inbox")?
        .column_names()
        .contains(&"first_seen")
    {
        db.execute("UPDATE inbox SET first_seen=first_seen-?1,lease=max(0,lease-?1),retry_at=max(0,retry_at-?1)",[seconds])?;
    }
    Ok(())
}

fn assert_unreadable(m: &Value) {
    assert_eq!(m["unreadable"], true, "{m}");
    assert_eq!(m.get("text"), Some(&Value::Null));
    assert_eq!(m["from_owner"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn recovery_multiple_stalled_rooms() -> Result {
    setup_case("stalls").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn recovery_rejected_cursor() -> Result {
    setup_case("cursor").await
}

async fn setup_case(case: &str) -> Result {
    use std::time::Instant;
    // MAS provisions a new Synapse user asynchronously. Avoid racing multiple
    // fresh grants in this fixture, while still running room faults in parallel.
    static PROVISION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let provisioning = PROVISION.lock().await;
    let tmp = tempfile::tempdir()?;
    let peer = account(&tmp, "owner").await?;
    let (home, _) = fixture_transport()?;
    let dir = tmp.path().join("agent");
    let (_fixture, port) = setup_proxy(&tmp)?;
    let details = json!({"registration_url":format!("{home}/fixture/register"),"setup_token":URL_SAFE_NO_PAD.encode([31;32]),
        "homeserver":home,"owner_matrix_user_id":peer.user_id(),"owner_matrix_master_public_key":peer.master_public_key(peer.user_id()).await?});
    let run = |mode: &str, args: &[&str], success: bool| -> Result<Value> {
        fs::write(tmp.path().join("mode"), mode)?;
        let mut child = cli(&dir)
            .args(args)
            .env("CHAT_TEST_MATRIX_PORT", &port)
            .env("CHAT_TEST_OP_PORT", &port)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        if args[0] == "connect" {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(details.to_string().as_bytes())?;
        }
        if args[0] == "send" {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(b"reply during outage")?;
        }
        let output = child.wait_with_output()?;
        assert_eq!(
            output.status.success(),
            success,
            "{mode}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let bytes = if success {
            output.stdout
        } else {
            output.stderr
        };
        Ok(serde_json::from_slice(
            bytes.trim_ascii().rsplit(|b| *b == b'\n').next().unwrap(),
        )?)
    };
    let setup = ["connect", "--name", "Regression"];
    if case == "refused" {
        for code in [429, 403, 500, 0] {
            let error = run(&format!("create-{code}"), &setup, false)?;
            assert_eq!(error["step"], "invitation");
            if code != 0 {
                assert_eq!(error["http_status"], code);
                assert_eq!(error["retry_after"], 2);
            }
        }
    }
    if case == "publication" {
        for mode in ["publish-denied", "publish-stall"] {
            let result = run(mode, &setup, false)?;
            assert!(tmp.path().join(mode).exists());
            assert!(result.get("short_code").is_none());
            assert_eq!(fs::read_to_string(tmp.path().join("signup"))?, "1");
            assert!(!tmp.path().join("room").exists());
        }
    }
    let setup_delay = case.strip_prefix("startup_").map(|s| format!("slow-{s}"));
    let result = run(setup_delay.as_deref().unwrap_or("pass"), &setup, true)?;
    drop(provisioning);
    let room = result["room_id"].as_str().unwrap();
    let agent = result["user_id"].as_str().unwrap();
    let wait = ["wait", "--room", room, "--peer", peer.user_id()];
    peer.sync_once(0).await?;
    if case == "declined" {
        peer.leave(room).await?;
        for cmd in ["wait", "listen"] {
            let e = run(
                "pass",
                &[cmd, "--room", room, "--peer", peer.user_id()],
                false,
            )?;
            assert_eq!(e["error"], "invitation_declined");
        }
        let retry = run("pass", &setup, true)?;
        assert_ne!(retry["room_id"], room);
        assert_eq!(retry["user_id"], agent);
        return Ok(());
    }
    peer.join(room).await?;
    peer.sync_once(0).await?;
    if case == "first_hook" {
        // The scheduled command can start before a plain setup wait ever ran.
        peer.send_text(room, "first hook").await?;
        let start = Instant::now();
        let wake = run("slow-10", &["wait", "--max-seconds", "120"], true)?;
        assert_eq!(wake["wake"], true);
        eprintln!("initial timed verification {:?}", start.elapsed());
        assert_eq!(
            one(&dir, &["poll"], None)?["messages"][0]["text"],
            "first hook"
        );
        return Ok(());
    }
    if let Some(mode) = setup_delay {
        peer.send_text(room, "verify and wake").await?;
        let start = Instant::now();
        let signal = run(&mode, &["wait"], true)?;
        assert_eq!(signal["wake"], true);
        eprintln!("{mode} verification {:?}", start.elapsed());
        assert_eq!(
            one(&dir, &["poll"], None)?["messages"][0]["from_owner"],
            true
        );
        return Ok(());
    }
    if let Some(detector) = case.strip_prefix("signature-") {
        let mode = "brief-/keys/signatures/upload";
        peer.send_text(room, "during signature outage").await?;
        let batch = match detector {
            "wait" => {
                let wake = run(mode, &["wait", "--max-seconds", "15"], true)?;
                assert_eq!(wake["wake"], true);
                run("pass", &["poll"], true)?
            }
            "listen" => {
                fs::write(tmp.path().join("mode"), mode)?;
                let mut command = cli(&dir);
                command.env("CHAT_TEST_MATRIX_PORT", &port);
                let (process, rx) = listen(command, &[])?;
                let deadline = Duration::from_secs(22);
                assert_eq!(rx.recv_timeout(deadline)?["status"], "listening");
                assert_eq!(rx.recv_timeout(deadline)?["wake"], true);
                drop(process);
                run("pass", &["poll"], true)?
            }
            "poll" => run(mode, &["poll"], true)?,
            _ => unreachable!(),
        };
        assert!(tmp.path().join("interruption").exists());
        assert_eq!(batch["messages"][0]["text"], "during signature outage");
        return Ok(());
    }
    let first = run("pass", &wait, true)?;
    let proxy = |mode: &str| -> Result<Command> {
        fs::write(tmp.path().join("mode"), mode)?;
        let mut command = cli(&dir);
        command
            .env("CHAT_TEST_MATRIX_PORT", &port)
            .env("CHAT_TEST_OP_PORT", &port);
        Ok(command)
    };
    if let Some(mode) = case.strip_prefix("late_") {
        let event = peer.send_text(room, "waiting for a key").await?;
        let keys = withhold_key(&dir, peer.user_id()).await?;
        let db = rusqlite::Connection::open(dir.join("session/core.sqlite"))?;
        let device: String =
            db.query_row("SELECT device_id FROM oauth_session", [], |r| r.get(0))?;
        assert_eq!(one(&dir, &["wait"], None)?["wake"], false);
        let history = one(&dir, &["history", "--room", room], None)?;
        let entry = history["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["message_id"] == event)
            .ok_or("missing unreadable history entry")?;
        assert_unreadable(entry);
        advance(&dir, 120)?;
        assert_eq!(one(&dir, &["poll"], None)?["messages"], json!([]));
        if mode != "early" {
            advance(&dir, 181)?;
            assert_eq!(one(&dir, &["wait"], None)?["wake"], true);
            let b = one(&dir, &["poll"], None)?;
            let m = &b["messages"][0];
            assert_unreadable(m);
            if mode == "acked" {
                acknowledge(&dir, m)?;
            }
        }
        let http = fixture_transport()?.1.https_client()?;
        for (i, k) in keys.into_iter().enumerate() {
            http.put(format!(
                "{home}/_matrix/client/v3/sendToDevice/m.room.encrypted/recover-{i}"
            ))
            .bearer_auth(fixture_token(&tmp.path().join("owner"))?)
            .json(&json!({"messages":{(agent):{(&device): k}}}))
            .send()
            .await?
            .error_for_status()?;
        }
        advance(&dir, 601)?;
        let b = one(&dir, &["poll"], None)?;
        let h = one(&dir, &["history", "--room", room], None)?;
        assert_eq!(h["messages"][0]["text"], "waiting for a key");
        if mode == "acked" {
            assert_eq!(b["messages"], json!([]));
        } else {
            let m = &b["messages"][0];
            assert_eq!(m["text"], "waiting for a key");
            assert_eq!(m["from_owner"], true);
            assert_eq!(m["unreadable"], false);
            acknowledge(&dir, m)?;
        }
        return Ok(());
    }
    if case == "volume" {
        let off = tmp.path().join("unmounted");
        fs::rename(&dir, &off)?;
        for empty in [false, true] {
            if empty {
                fs::create_dir(&dir)?;
            }
            let seconds = env::var("CHAT_TEST_MISSING_SECONDS")
                .ok()
                .map(|s| s.parse::<u64>())
                .transpose()?
                .unwrap_or(0);
            for probe in 0..=1 {
                if !empty && probe == 1 {
                    std::thread::sleep(Duration::from_secs(seconds));
                }
                for cmd in [
                    &["wait"][..],
                    &["listen"],
                    &["poll"],
                    &["send", "--room", room, "--idempotency-key", "test-volume"],
                ] {
                    assert_eq!(
                        run("pass", cmd, false)?,
                        json!({"error":"state_unavailable","retryable":true})
                    );
                }
            }
            if empty {
                fs::remove_dir(&dir)?;
            } else {
                assert!(!dir.exists());
            }
        }
        fs::rename(off, &dir)?;
        let file = dir.join("client.sqlite");
        let saved = fs::metadata(&file)?.permissions();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o000))?;
        let denied = run("pass", &["poll"], false)?;
        fs::set_permissions(&file, saved)?;
        assert_eq!(denied["retryable"], true);
        let db = rusqlite::Connection::open(&file)?;
        db.execute_batch("BEGIN EXCLUSIVE")?;
        assert_eq!(run("pass", &["poll"], false)?["retryable"], true);
        db.execute_batch("ROLLBACK")?;
        peer.send_text(room, "back online").await?;
        assert_eq!(run("pass", &["wait"], true)?["wake"], true);
        assert_eq!(
            run("pass", &["poll"], true)?["messages"][0]["text"],
            "back online"
        );
        return Ok(());
    }
    if case == "unlock" {
        let instance = env::var("DID_CHAT_STACK_INSTANCE")?;
        assert!(
            instance
                .strip_prefix("cli-")
                .is_some_and(|id| id.len() == 10 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        );
        assert_eq!(env::var("CHAT_TEST_SITE")?, format!("{instance}.siwk.test"));
        let path = std::path::PathBuf::from(env::var("CHAT_TEST_CA")?);
        let state = path.ancestors().nth(2).unwrap();
        assert_eq!(
            state.file_name().unwrap().to_str(),
            Some(format!("oidc-{instance}").as_str())
        );
        let auth = fs::read_to_string(state.join("provider/operator-credential"))?;
        let operate = |value: &str| -> Result {
            let mut request=Command::new("docker").args(["exec","-i",&format!("didchat-oidc-{instance}-synapse-1"),"python3","-c",
                r#"import sys,json,urllib.request
op=json.load(sys.stdin)
auth=op.pop('credential')
request=urllib.request.Request('http://op:8091/admin/v1/operations', data=json.dumps(op).encode(), headers={'Authorization':'Bearer '+auth,'Content-Type':'application/json'})
urllib.request.urlopen(request,timeout=15).close()"#]).stdin(Stdio::piped()).spawn()?;
            request.stdin.take().unwrap().write_all(&serde_json::to_vec(&json!({"operation":"set_state","account_id":result["did"],"state":value,"credential":auth.trim()}))?)?;
            assert!(request.wait()?.success());
            Ok(())
        };
        peer.send_text(room, "before lock").await?;
        acknowledge(&dir, &one(&dir, &["poll"], None)?["messages"][0])?;
        operate("locked")?;
        tokio::time::sleep(Duration::from_secs(6)).await;
        for args in [&["poll"][..], &["wait", "--max-seconds", "12"], &["listen"]] {
            let o = Child(
                proxy("pass")?
                    .args(args)
                    .stderr(Stdio::piped())
                    .stdout(Stdio::piped())
                    .spawn()?,
            )
            .finish(Duration::from_secs(22))?;
            assert!(!o.status.success());
            let err: Value = serde_json::from_slice(
                o.stderr
                    .trim_ascii()
                    .rsplit(|b| *b == b'\n')
                    .next()
                    .unwrap(),
            )?;
            assert_eq!(err["error"], "account_revoked", "{err}");
        }
        operate("active")?;
        one(&dir, &["wait"], None)?;
        peer.send_text(room, "after unlock").await?;
        assert_eq!(
            one(&dir, &["poll"], None)?["messages"][0]["text"],
            "after unlock"
        );
        return Ok(());
    }
    if case == "other_device" {
        fs::write(tmp.path().join("agent-id"), agent)?;
        let db = rusqlite::Connection::open(dir.join("session/core.sqlite"))?;
        db.execute(
            "UPDATE oauth_session SET expires=0,refresh='mar_unavailable'",
            [],
        )?;
        let out = proxy("other-device")?.arg("poll").output()?;
        assert!(!out.status.success(), "accepted a mismatched device");
        assert!(tmp.path().join("substituted").exists());
        let error: Value = serde_json::from_slice(&out.stderr)?;
        assert_eq!(error["error"], "identity_missing_existing_store");
        assert_eq!(run("pass", &["poll"], true)?["messages"], json!([]));
        // A store upgraded after an earlier build silently lost its device
        // keys also needs the check, even with a still-valid access token.
        db.execute("DROP TABLE device_publication", [])?;
        let result = run("other-device", &["poll"], false)?;
        assert_eq!(result["error"], "identity_missing_existing_store");
        assert_eq!(run("pass", &["poll"], true)?["messages"], json!([]));
        return Ok(());
    }
    if case == "damaged" {
        use std::io::{Seek, SeekFrom};
        let files = [
            "client.sqlite",
            "session/matrix/matrix-sdk-crypto.sqlite3",
            "session/core.sqlite",
            "session/matrix/matrix-sdk-state.sqlite3",
            "session/matrix/matrix-sdk-media.sqlite3",
            "session/matrix/matrix-sdk-event-cache.sqlite3",
        ];
        let mut failures = Vec::new();
        for (index, file) in files.iter().enumerate() {
            let path = dir.join(file);
            for damage in ["half", "start", "empty"] {
                let original = fs::read(&path)?;
                let mut f = fs::OpenOptions::new().write(true).open(&path)?;
                match damage {
                    "half" => f.set_len(original.len() as u64 / 2)?,
                    "start" => {
                        f.seek(SeekFrom::Start(0))?;
                        f.write_all(b"damaged header!!")?;
                    }
                    _ => f.set_len(0)?,
                }
                drop(f);
                let output = cli(&dir).arg("poll").output()?;
                if index < 2 {
                    if output.status.success()
                        || !String::from_utf8_lossy(&output.stderr).contains("state_damaged")
                    {
                        failures.push(format!(
                            "{file} {damage} {}",
                            String::from_utf8_lossy(&output.stderr)
                        ));
                    }
                    fs::write(&path, original)?;
                } else if !output.status.success() {
                    failures.push(format!(
                        "{file} {damage} {}",
                        String::from_utf8_lossy(&output.stderr)
                    ));
                    fs::write(&path, original)?;
                }
            }
        }
        assert!(failures.is_empty(), "{failures:?}");
        peer.send_text(room, "after cache recovery").await?;
        let mut after = one(&dir, &["poll"], None)?;
        if after["messages"] == json!([]) {
            // The first sync can see the event before its to-device key.
            // This is permitted only during C-45's grace period. Require
            // evidence of the pending event and let the hook recover it.
            assert_eq!(after["unreadable_rooms"], json!([]));
            assert_eq!(one(&dir, &["status"], None)?["inbox"]["undecryptable"], 1);
            assert_eq!(
                one(&dir, &["wait", "--max-seconds", "30"], None)?["wake"],
                true
            );
            after = one(&dir, &["poll"], None)?;
        }
        let m = &after["messages"][0];
        assert_eq!(m["text"], "after cache recovery");
        assert_eq!(m["from_owner"], true);
        assert_eq!(m["delivery_count"], 1);
        acknowledge(&dir, m)?;
        assert_eq!(one(&dir, &["poll"], None)?["messages"], json!([]));
        fs::write(dir.join("client.sqlite"), b"bad")?;
        let preview = one(&dir, &["reset"], None)?;
        assert_eq!(preview["owner_unavailable"], true);
        let done = one(
            &dir,
            &[
                "reset",
                "--confirm",
                preview["short_code"].as_str().unwrap(),
            ],
            None,
        )?;
        assert_eq!(done["owner_unavailable"], true);
        assert_eq!(
            fs::read(
                std::path::Path::new(done["previous"].as_str().unwrap()).join("client.sqlite")
            )?,
            b"bad"
        );
        return Ok(());
    }
    if case == "clock" {
        for (seconds, kill) in [(3600, false), (86400, false), (3600, true), (86400, true)] {
            // Optional process-local macOS clock fixture. No system clock
            // change. Exercise old lease data on every platform as well.
            #[cfg(target_os = "macos")]
            if let Ok(shim) = env::var("CHAT_TEST_CLOCK_SHIM") {
                let mut cmd = cli(&dir);
                cmd.env("DYLD_INSERT_LIBRARIES", shim)
                    .env("RV_CLOCK", seconds.to_string());
                if kill {
                    let (child, rx) = listen(cmd, &[])?;
                    assert_eq!(
                        rx.recv_timeout(Duration::from_secs(25))?["status"],
                        "listening"
                    );
                    drop(child);
                } else {
                    assert!(cmd.arg("poll").output()?.status.success());
                }
            }
            let db =
                rusqlite::Connection::open(dir.join("session/matrix/matrix-sdk-crypto.sqlite3"))?;
            // Model the SDK lease left behind by an old process, including a
            // process killed before its asynchronous lease release finished.
            let n=db.execute("INSERT OR REPLACE INTO lease_locks(key,holder,expiration) VALUES('cross_process_lock','old-process',(strftime('%s','now')+?1)*1000)",[seconds])?;
            assert!(n > 0);
            drop(db);
            peer.send_text(room, "clock corrected").await?;
            let start = Instant::now();
            assert_eq!(
                one(&dir, &["wait", "--max-seconds", "15"], None)?["wake"],
                true
            );
            let b = one(&dir, &["poll"], None)?;
            acknowledge(&dir, &b["messages"][0])?;
            assert_eq!(
                one(
                    &dir,
                    &[
                        "send",
                        "--room",
                        room,
                        "--idempotency-key",
                        &format!("clock-{seconds}-{kill}")
                    ],
                    Some("receipt")
                )?["status"],
                "sent"
            );
            assert!(start.elapsed() < Duration::from_secs(60));
        }
        return Ok(());
    }
    if case == "busy_renew" {
        let db = rusqlite::Connection::open(dir.join("session/core.sqlite"))?;
        db.execute("UPDATE oauth_session SET expires=0", [])?;
        let mut command = proxy("slow-6")?;
        command.env("CHAT_TEST_MAS_PORT", &port);
        let (process, rx) = listen(command, &[])?;
        for _ in 0..500 {
            if tmp.path().join("renewing").exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(tmp.path().join("renewing").exists());
        let mut cmd = cli(&dir);
        let mut send = cmd
            .args([
                "send",
                "--room",
                room,
                "--idempotency-key",
                "during-rotation",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        send.stdin.take().unwrap().write_all(b"receipt")?;
        let out = send.wait_with_output()?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&out.stdout)?["status"],
            "sent"
        );
        drop((process, rx));
        return Ok(());
    }
    if let Some(delay) = case.strip_prefix("frequent_") {
        let mode = format!("slow-{delay}");
        let period = Duration::from_secs(delay.parse::<u64>()? * 5);
        for timed in [true, false] {
            peer.send_text(room, if timed { "timed" } else { "streaming" })
                .await?;
            let started = Instant::now();
            let (signal, done) = mpsc::channel();
            let target = dir.clone();
            let foreground = std::thread::spawn(move || -> Result {
                while done.recv_timeout(period).is_err() {
                    let start = Instant::now();
                    one(&target, &["status"], None)?;
                    assert!(start.elapsed() < Duration::from_secs(5));
                    if started.elapsed() > Duration::from_secs(125) {
                        break;
                    }
                }
                Ok(())
            });
            if timed {
                let b = run(&mode, &["wait", "--max-seconds", "120"], true)?;
                assert_eq!(b["wake"], true);
            } else {
                let (child, rx) = listen(proxy(&mode)?, &[])?;
                loop {
                    if rx
                        .recv_timeout(Duration::from_secs(120).saturating_sub(started.elapsed()))?["wake"]
                        == true
                    {
                        break;
                    }
                }
                drop(child);
            }
            signal.send(())?;
            foreground.join().unwrap()?;
            assert!(started.elapsed() < Duration::from_secs(120));
            let b = one(&dir, &["poll"], None)?;
            acknowledge(&dir, &b["messages"][0])?;
        }
        return Ok(());
    }
    if case == "last_pin" {
        let send = ["send", "--room", room, "--idempotency-key", "last-pin"];
        let failure = run("last-pin", &send, false)?;
        assert!(tmp.path().join("checked-pin").exists());
        assert_eq!(failure["retryable"], true, "{failure}");
        let sent = run("pass", &send, true)?;
        assert_eq!(sent["status"], "sent");
        assert_eq!(sent["duplicate"], false);
        assert_eq!(run("pass", &send, true)?["event_id"], sent["event_id"]);
        return Ok(());
    }
    if case == "non_inbox" {
        let db = rusqlite::Connection::open(dir.join("session/core.sqlite"))?;
        db.execute(
            "UPDATE oauth_session SET expires=0,refresh='expired-fixture'",
            [],
        )?;
        let send = ["send", "--room", room, "--idempotency-key", "outage"];
        for args in [
            &["history", "--room", room][..],
            &send,
            &["rooms"],
            &["login", "--homeserver", &home],
            &setup,
        ] {
            let err = run("no-login", args, false)?;
            assert_eq!(err["retryable"], true, "{args:?} {err}");
        }
        assert_eq!(run("pass", &send, true)?["status"], "sent");
        return Ok(());
    }
    if case == "revoked" {
        // Use a second disposable signer to remove the original enrollment.
        // The old session may still work until renewal, so force a fresh grant.
        let issuer = format!("https://op.{}", env::var("CHAT_TEST_SITE")?);
        let seed = fs::read(dir.join("identity.seed"))?
            .try_into()
            .map_err(|_| "seed")?;
        let original = did_login_client::DeviceClient::discover(
            &issuer,
            Arc::new(Key(SigningKey::from_bytes(&seed))),
            fixture_transport()?.1,
        )
        .await?;
        let extra = did_login_client::DeviceClient::discover(
            &issuer,
            Arc::new(Key(SigningKey::from_bytes(&rand::random()))),
            fixture_transport()?.1,
        )
        .await?;
        let user = original.did();
        let code = original
            .authorize_key(user, Some(extra.did()), None)
            .await?;
        extra
            .enroll(user, code["enrollment_code"].as_str().unwrap())
            .await?;
        extra.remove_key(user, user).await?;
        let db = rusqlite::Connection::open(dir.join("session/core.sqlite"))?;
        db.execute(
            "UPDATE oauth_session SET expires=0,refresh='expired-fixture'",
            [],
        )?;
        for args in [
            &["wait"][..],
            &["poll"],
            &["listen"],
            &["history", "--room", room],
            &["send", "--room", room, "--idempotency-key", "revoked"],
            &["rooms"],
            &["login", "--homeserver", &home],
            &setup,
        ] {
            let err = run("pass", args, false)?;
            assert_eq!(err["error"], "account_revoked", "{args:?} {err}");
        }
        return Ok(());
    }
    if case == "crash" {
        let session = rusqlite::Connection::open(dir.join("session/core.sqlite"))?;
        let db = rusqlite::Connection::open(dir.join("client.sqlite"))?;
        let device = || {
            session.query_row("SELECT device_id FROM oauth_session", [], |r| {
                r.get::<_, String>(0)
            })
        };
        let original = device()?;
        let stop = |where_: &str, args: &[&str]| -> Result {
            let marker = tmp.path().join(where_);
            let mut child = Child(
                proxy(where_)?
                    .env("CHAT_TEST_MAS_PORT", &port)
                    .args(args)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .spawn()?,
            );
            if args[0] == "send" {
                child.0.stdin.take().unwrap().write_all(b"one reply")?;
            }
            let begin = Instant::now();
            while !marker.exists() {
                assert!(
                    begin.elapsed() < Duration::from_secs(22) && child.0.try_wait()?.is_none(),
                    "{where_}"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            drop(child);
            Ok(())
        };
        let second = peer.create_room(vec![agent.into()]).await?;
        stop("kill-join", &["wait"])?;
        peer.sync_once(0).await?;
        peer.send_text(&second, "joined").await?;
        assert_eq!(run("pass", &["wait"], true)?["wake"], true);
        let plain = plaintext_invite(&tmp, agent).await?;
        stop("kill-leave", &["wait"])?;
        peer.send_text(room, "left").await?;
        run("pass", &["wait"], true)?;
        assert!(!db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pending_joins WHERE room=?1)",
            [&plain],
            |r| r.get::<_, bool>(0)
        )?);
        stop("kill-poll", &["poll"])?;
        peer.send_text(room, "polled").await?;
        run("pass", &["wait"], true)?;
        session.execute("UPDATE oauth_session SET expires=0", [])?;
        stop("kill-refresh", &["wait"])?;
        peer.send_text(room, "rotated").await?;
        run("pass", &["wait"], true)?;
        session.execute(
            "UPDATE oauth_session SET expires=0,refresh='expired-fixture'",
            [],
        )?;
        for mode in ["no-matrix", "no-login"] {
            let err = run(mode, &["wait", "--max-seconds", "3"], false)?;
            assert!(tmp.path().join(mode).exists(), "{mode}");
            assert_eq!(err["error"], "timeout", "{err}");
            peer.send_text(room, mode).await?;
        }
        assert_eq!(
            run("pass", &["wait", "--max-seconds", "20"], true)?["wake"],
            true
        );
        assert_eq!(device()?, original);
        let batch = run("pass", &["poll"], true)?;
        let items = batch["messages"].as_array().unwrap();
        assert_eq!(items.len(), 6, "{batch}");
        let done = run("pass", &["poll"], true)?;
        assert_eq!(done["messages"], json!([]));
        assert_eq!(done["catchup_pending"], false);
        for (n, m) in items.iter().enumerate() {
            let r = m["room_id"].as_str().unwrap();
            let send = |key| ["send", "--room", r, "--idempotency-key", key];
            let history = || -> Result<usize> {
                Ok(one(&dir, &["history", "--room", r], None)?["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|v| v["from_self"] == true)
                    .count())
            };
            let count = history()?;
            if n == 0 {
                stop("kill-send", &send("lost"))?;
                run("pass", &["wait"], true)?;
                assert_eq!(
                    one(&dir, &send("lost"), Some("one reply"))?["status"],
                    "uncertain"
                );
            } else {
                if n == 1 {
                    for key in ["fail1", "fail2"] {
                        assert_eq!(run("before-send", &send(key), true)?["status"], "uncertain");
                        run("pass", &["wait"], true)?;
                        assert_eq!(history()?, count);
                    }
                }
                one(&dir, &send(&format!("reply-{n}")), Some("confirmed"))?;
            }
            assert_eq!(history()?, count + 1);
            let ack = [
                "ack",
                "--room",
                r,
                "--event",
                m["message_id"].as_str().unwrap(),
                "--lease-id",
                m["lease_id"].as_str().unwrap(),
            ];
            if n == 0 {
                db.execute_batch("BEGIN IMMEDIATE")?;
                let mut child = Child(cli(&dir).args(ack).spawn()?);
                let state = fs::File::open(dir.join("process.lock"))?;
                let start = Instant::now();
                while state.try_lock().is_ok() {
                    state.unlock()?;
                    std::thread::sleep(Duration::from_millis(5));
                    assert!(start.elapsed() < Duration::from_secs(3));
                }
                assert!(child.0.try_wait()?.is_none());
                drop(child);
                db.execute_batch("ROLLBACK")?;
                run("pass", &["wait"], true)?;
                assert_eq!(history()?, count + 1);
            }
            assert_eq!(one(&dir, &ack, None)?["status"], "acked");
        }
        assert_eq!(run("pass", &["poll"], true)?["messages"], json!([]));
        return Ok(());
    }
    if case == "cursor" {
        // Setup only verifies and probes the head. Establish real durable
        // cursors through a full poll before simulating token rejection.
        assert_eq!(one(&dir, &["poll"], None)?["catchup_pending"], false);
        let db = rusqlite::Connection::open(dir.join("client.sqlite"))?;
        for (table, token) in [("catchup", "rejected"), ("scans", "stuck")] {
            peer.send_text(room, token).await?;
            assert_eq!(
                db.execute(
                    &format!("UPDATE {table} SET cursor=?1 WHERE room=?2"),
                    [token, room]
                )?,
                1
            );
            let first = run("cursor", &["poll"], true)?;
            assert!(tmp.path().join(token).exists());
            assert_eq!(first["unreadable_rooms"][0]["room_id"], room);
            let second = run("cursor", &["poll"], true)?;
            assert_eq!(
                second["messages"][0]["text"], token,
                "unrecoverable {table}: {second}"
            );
            assert_eq!(second["unreadable_rooms"], json!([]));
            let done = run("cursor", &["poll"], true)?;
            assert_eq!(done["messages"], json!([]));
            assert_eq!(done["catchup_pending"], false);
        }
        return Ok(());
    }
    if case == "identity" {
        let seed = dir.join("identity.seed");
        for bad in [vec![1; 32], vec![1; 30]] {
            fs::write(&seed, bad)?;
            assert_eq!(
                run("pass", &["poll"], false)?["error"],
                "identity_missing_existing_store"
            );
        }
        fs::remove_file(seed)?;
        for cmd in ["wait", "listen", "poll"] {
            assert_eq!(
                run("pass", &[cmd], false)?["error"],
                "identity_missing_existing_store"
            );
        }
        return Ok(());
    }
    if case == "stalls" {
        let mut ids = Vec::new();
        for _ in 0..3 {
            ids.push(peer.create_room(vec![agent.into()]).await?);
        }
        run("pass", &["poll"], true)?;
        fs::write(tmp.path().join("deny-room"), ids.join("\n"))?;
        peer.send_text(room, "all stalled").await?;
        for i in 0..2 {
            let begin = Instant::now();
            let batch = run("fault-read-stall", &["poll"], true)?;
            eprintln!("three stalls poll {i} {:?}", begin.elapsed());
            assert!(begin.elapsed() < Duration::from_secs(20));
            assert_eq!(batch["unreadable_rooms"].as_array().unwrap().len(), 3);
            if i == 0 {
                assert_eq!(batch["messages"][0]["text"], "all stalled");
            } else {
                assert_eq!(batch["messages"], json!([]));
                assert_eq!(batch["catchup_pending"], false);
            }
        }
        return Ok(());
    }
    if case == "listener403" {
        fs::write(tmp.path().join("deny-room"), room)?;
        let (mut child, rx) = listen(proxy("fault-read-403")?, &[])?;
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(8))?["status"],
            "listening"
        );
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(tmp.path().join("fault").exists());
        assert!(
            child.0.try_wait()?.is_none(),
            "listener exited on room refusal"
        );
        return Ok(());
    }
    if case.starts_with("slow-") {
        peer.send_text(room, "slow poll").await?;
        let before = Instant::now();
        let output = Child(
            proxy(case)?
                .arg("poll")
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?,
        )
        .finish(Duration::from_secs(if case == "slow-3" { 50 } else { 125 }))?;
        assert!(tmp.path().join("slow-history").exists());
        assert!(
            output.status.success(),
            "slow poll: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let batch: Value = serde_json::from_slice(&output.stdout)?;
        assert_eq!(batch["messages"][0]["text"], "slow poll");
        eprintln!("{case} poll {:?}", before.elapsed());
        let drained = run(case, &["poll"], true)?;
        assert_eq!(drained["messages"], json!([]));
        assert_eq!(drained["catchup_pending"], false);
        assert_eq!(drained["unreadable_rooms"], json!([]));
        peer.send_text(room, "slow wait").await?;
        assert_eq!(
            run(case, &["wait", "--max-seconds", "120"], true)?["wake"],
            true
        );
        peer.send_text(room, "slow listen").await?;
        let marker = tmp.path().join("slow-history");
        if marker.exists() {
            fs::remove_file(&marker)?;
        }
        let (process, rx) = listen(proxy(case)?, &[])?;
        for _ in 0..2200 {
            if marker.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(marker.exists(), "never started slow history");
        let at = Instant::now();
        one(&dir, &["status"], None)?;
        assert!(
            at.elapsed() < Duration::from_secs(5),
            "handoff {:?}",
            at.elapsed()
        );
        eprintln!("{case} handoff {:?}", at.elapsed());
        let within = Duration::from_secs(130);
        assert_eq!(rx.recv_timeout(within)?["status"], "listening");
        assert_eq!(rx.recv_timeout(within)?["room_id"], room);
        drop(process);
        let batch = run("pass", &["poll"], true)?;
        assert_eq!(batch["messages"][0]["text"], "slow wait");
        assert_eq!(batch["messages"][1]["text"], "slow listen");
        let drained = run("pass", &["poll"], true)?;
        assert_eq!(drained["messages"], json!([]));
        assert_eq!(drained["catchup_pending"], false);
        return Ok(());
    }
    if let Some((scope @ ("multi" | "sole"), status)) = case.split_once('-') {
        let mode = format!("fault-read-{status}");
        let mut good = Vec::new();
        if scope == "multi" {
            good.push(peer.create_room(vec![agent.into()]).await?);
            good.push(peer.create_room(vec![agent.into()]).await?);
            run("pass", &["poll"], true)?;
            peer.sync_once(0).await?;
        }
        fs::write(tmp.path().join("deny-room"), room)?;
        peer.send_text(room, "recover me").await?;
        for r in &good {
            peer.send_text(r, r).await?;
        }
        let begin = Instant::now();
        let max = Duration::from_secs(20);
        let poll = || -> Result<Value> {
            let output = Child(
                proxy(&mode)?
                    .arg("poll")
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()?,
            )
            .finish(max)?;
            assert!(
                output.status.success(),
                "poll failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            Ok(serde_json::from_slice(&output.stdout)?)
        };
        let batch = poll()?;
        eprintln!("{case} first poll {:?}", begin.elapsed());
        assert!(tmp.path().join("fault").exists());
        assert_eq!(batch["messages"].as_array().unwrap().len(), good.len());
        for r in &good {
            assert!(
                batch["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|m| m["text"] == *r)
            );
        }
        let done = poll()?;
        assert_eq!(done["messages"], json!([]));
        assert_eq!(done["catchup_pending"], false);
        let failed = &batch["unreadable_rooms"];
        assert_eq!(failed[0]["room_id"], room);
        assert!(failed[0]["since_ms"].as_i64().unwrap() > 0);
        assert_eq!(&done["unreadable_rooms"], failed);
        // Complete the healthy work. Otherwise a ten-minute soak legitimately
        // produces lease-expiry reminders at the instant the fault is lifted.
        let acknowledge = |m: &Value| -> Result {
            let args = [
                "ack",
                "--room",
                m["room_id"].as_str().unwrap(),
                "--event",
                m["message_id"].as_str().unwrap(),
                "--lease-id",
                m["lease_id"].as_str().unwrap(),
            ];
            assert_eq!(one(&dir, &args, None)?["status"], "acked");
            Ok(())
        };
        for m in batch["messages"].as_array().unwrap() {
            acknowledge(m)?;
        }
        let quiet = run(
            &mode,
            &[
                "wait",
                "--max-seconds",
                if status == "stall" { "19" } else { "4" },
            ],
            true,
        )?;
        assert_eq!(quiet["wake"], false);
        assert_eq!(&quiet["unreadable_rooms"], failed);
        let (mut proc, rx) = listen(proxy(&mode)?, &[])?;
        assert_eq!(rx.recv_timeout(max)?["status"], "listening");
        if let Some(r) = good.first() {
            let at = Instant::now();
            peer.send_text(r, "live").await?;
            assert_eq!(rx.recv_timeout(max)?["room_id"], *r);
            eprintln!("{case} live {:?}", at.elapsed());
            let live = poll()?;
            assert_eq!(live["messages"][0]["text"], "live");
            let drain = poll()?;
            assert_eq!(drain["messages"], json!([]));
            assert_eq!(drain["catchup_pending"], false);
            acknowledge(&live["messages"][0])?;
        }
        let soak = std::env::var("CHAT_TEST_OUTAGE_SECONDS")
            .ok()
            .map(|s| s.parse::<u64>())
            .transpose()?
            .unwrap_or(0);
        tokio::time::sleep(Duration::from_secs(soak).saturating_sub(begin.elapsed())).await;
        assert!(proc.0.try_wait()?.is_none());
        fs::write(tmp.path().join("mode"), "pass")?;
        let restored = Instant::now();
        let mut reconnects = 0;
        loop {
            let value =
                rx.recv_timeout(Duration::from_secs(54).saturating_sub(restored.elapsed()))?;
            if value["status"] == "listening" {
                reconnects += 1;
                continue;
            }
            assert_eq!(value["room_id"], room, "{value}");
            break;
        }
        eprintln!(
            "{case} recovery {:?}, {reconnects} reconnects",
            restored.elapsed()
        );
        drop(proc);
        let recovered = run("pass", &["poll"], true)?;
        assert_eq!(recovered["unreadable_rooms"], json!([]));
        assert_eq!(recovered["messages"].as_array().unwrap().len(), 1);
        assert_eq!(recovered["messages"][0]["text"], "recover me");
        assert_eq!(run("pass", &["poll"], true)?["messages"], json!([]));
        return Ok(());
    }
    if let Some((op, status)) = case.split_once('-') {
        let plain = matches!(op, "leave" | "retry");
        let bad = if plain {
            plaintext_invite(&tmp, agent).await?
        } else {
            peer.create_room(vec![agent.into()]).await?
        };
        fs::write(tmp.path().join("deny-room"), &bad)?;
        let fault = tmp.path().join("fault");
        let start = |mode: &str| -> Result<Command> {
            fs::write(tmp.path().join("mode"), mode)?;
            let mut command = cli(&dir);
            command.env("CHAT_TEST_MATRIX_PORT", &port);
            Ok(command)
        };
        let deadline = Duration::from_secs(20);
        if op == "retry" {
            peer.send_text(room, "warm up").await?;
            run("leave-denied", &["poll"], true)?;
            peer.sync_once(0).await?;
            let (process, rx) = listen(start("leave-denied")?, &[])?;
            assert_eq!(rx.recv_timeout(deadline)?["status"], "listening");
            tokio::time::sleep(Duration::from_secs(2)).await;
            fs::write(tmp.path().join("mode"), "fault-leave-delay")?;
            peer.set_display_name("Changed").await?;
            for _ in 0..300 {
                if fault.exists() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert!(fault.exists(), "no leave retry");
            peer.send_text(room, "during leave").await?;
            let wake = rx.recv_timeout(deadline);
            drop(process);
            assert_eq!(
                run("pass", &["poll"], true)?["messages"][0]["text"],
                "during leave"
            );
            assert_eq!(wake?["room_id"], room);
            return Ok(());
        }
        if op == "named" {
            let mut cmd = start(&format!("fault-join-{status}"))?;
            let child = Child(
                cmd.args([
                    "wait",
                    "--room",
                    &bad,
                    "--peer",
                    peer.user_id(),
                    "--max-seconds",
                    "12",
                ])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?,
            );
            for _ in 0..160 {
                if fault.exists() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert!(fault.exists());
            tokio::time::sleep(Duration::from_millis(1500)).await;
            fs::write(tmp.path().join("mode"), "pass")?;
            peer.sync_once(0).await?;
            peer.send_text(&bad, "named room").await?;
            assert_eq!(wait_value(child, Duration::from_secs(14))?["wake"], true);
            return Ok(());
        }
        if matches!(op, "read" | "quiet") {
            run("pass", &["poll"], true)?;
            peer.sync_once(0).await?;
            peer.send_text(&bad, "unread").await?;
            if status == "403" {
                let cmd = if op == "quiet" { "wait" } else { "poll" };
                let result = run("fault-read-403", &[cmd], true)?;
                assert!(fault.exists());
                assert_eq!(result["unreadable_rooms"][0]["room_id"], bad);
                assert_eq!(result["catchup_pending"], false);
                if op == "quiet" {
                    assert_eq!(result["wake"], false);
                } else {
                    assert_eq!(result["messages"], json!([]));
                }
                assert_eq!(
                    run("pass", &["poll"], true)?["messages"][0]["text"],
                    "unread"
                );
                return Ok(());
            }
        }
        let mode = format!("fault-{case}");
        peer.send_text(room, "healthy room").await?;
        let child = Child(
            start(&mode)?
                .arg("poll")
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?,
        );
        let output = child.finish(deadline);
        assert!(fault.exists(), "no fault for {case}");
        let out = output?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let batch: Value = serde_json::from_slice(&out.stdout)?;
        assert_eq!(batch["messages"][0]["text"], "healthy room");
        let drained = run(&mode, &["poll"], true)?;
        assert_eq!(drained["messages"], json!([]));
        assert_eq!(drained["catchup_pending"], false);
        if op == "read" {
            assert_eq!(drained["unreadable_rooms"][0]["room_id"], bad);
        } else {
            assert_eq!(drained["unreadable_rooms"], json!([]));
        }
        peer.send_text(room, "timed").await?;
        let wake = run(&mode, &["wait", "--max-seconds", "12"], true)?;
        assert_eq!(wake["wake"], true);
        // A healthy wake can beat the next retry's HTTP deadline. Preserve
        // prior failures until the room actually succeeds.
        assert_eq!(wake["unreadable_rooms"], drained["unreadable_rooms"]);
        let (process, rx) = listen(start(&mode)?, &[])?;
        assert_eq!(rx.recv_timeout(deadline)?["status"], "listening");
        peer.send_text(room, "listening").await?;
        assert_eq!(rx.recv_timeout(deadline)?["room_id"], room);
        drop(process);
        if op == "read" {
            let batch = run("pass", &["poll"], true)?;
            assert!(
                batch["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|m| m["text"] == "unread")
            );
        }
        return Ok(());
    }
    match case {
        "join" => {
            let second = peer.create_room(vec![agent.into()]).await?;
            peer.sync_once(0).await?;
            peer.send_text(room, "first chat").await?;
            assert_eq!(
                run("join-denied", &["wait", "--max-seconds", "8"], true)?["wake"],
                true
            );
            assert!(tmp.path().join("join-denied").exists());
            let batch = run("join-denied", &["poll"], true)?;
            assert_eq!(batch["messages"][0]["text"], "first chat");
            assert_eq!(batch["messages"][0]["room_id"], room);
            run("pass", &["poll"], true)?;
            let rooms = one(&dir, &["rooms"], None)?;
            assert!(
                rooms["rooms"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["room_id"] == second && r["membership"] == "Joined")
            );
            fs::write(tmp.path().join("deny-room"), &second)?;
            peer.sync_once(0).await?;
            peer.send_text(room, "other room unreadable").await?;
            let batch = run("history-denied", &["poll"], true)?;
            assert!(tmp.path().join("history-denied").exists());
            assert_eq!(batch["messages"][0]["text"], "other room unreadable");
        }
        "leave" => {
            let plain = plaintext_invite(&tmp, agent).await?;
            run("leave-denied", &["poll"], true)?;
            assert!(tmp.path().join("leave-denied").exists());
            run("leave-denied", &["history", "--room", &plain], false)?;
            peer.send_text(room, "healthy").await?;
            assert_eq!(
                run("leave-denied", &["poll"], true)?["messages"][0]["text"],
                "healthy"
            );
            assert_eq!(run("pass", &["wait"], true)?["wake"], false);
            let rooms = one(&dir, &["rooms"], None)?;
            assert!(
                rooms["rooms"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["room_id"] == plain && r["membership"] == "Left")
            );
        }
        "publication" => {
            assert_eq!(fs::read_to_string(tmp.path().join("signup"))?, "1");
            let checked = peer
                .account_key(agent)
                .await?
                .expect("no published statement");
            assert_eq!(checked.code, result["short_code"]);
            run("block-403-/org.oma3.chat.account_key", &setup, false)?;
            assert!(tmp.path().join("blocked").exists());
            fs::remove_file(tmp.path().join("blocked"))?;
            peer.send_text(room, "still available").await?;
            let mode = "block-503-/org.oma3.chat.account_key";
            assert_eq!(run(mode, &["wait"], true)?["wake"], true);
            assert_eq!(
                run(mode, &["poll"], true)?["messages"][0]["text"],
                "still available"
            );
            let send = [
                "send",
                "--room",
                room,
                "--idempotency-key",
                "profile-outage",
            ];
            assert_eq!(run(mode, &send, true)?["status"], "sent");
            assert!(!tmp.path().join("blocked").exists());
        }
        "quiet" => {
            assert_eq!(first["wake"], false);
            assert!(first.get("connected").is_none());
            assert_eq!(run("pass", &wait, true)?["wake"], false);
        }
        "left" => {
            one(&dir, &["leave", "--room", room], None)?;
            let next = run("pass", &setup, true)?;
            assert_ne!(next["room_id"], room);
            assert_eq!(run("pass", &setup, true)?["room_id"], next["room_id"]);
        }
        "outage" => {
            let marker = tmp.path().join("interruption");
            for suffix in ["/keys/query", "/sync", "/messages"] {
                // Begin quiet. A message already in /sync could wake the
                // detector before it makes the request we are testing.
                fs::write(tmp.path().join("mode"), format!("brief-{suffix}"))?;
                let mut wait = Child(
                    cli(&dir)
                        .env("CHAT_TEST_MATRIX_PORT", &port)
                        .args(["wait", "--max-seconds", "15"])
                        .stdout(Stdio::piped())
                        .spawn()?,
                );
                for _ in 0..100 {
                    if marker.exists() {
                        break;
                    }
                    assert!(wait.0.try_wait()?.is_none(), "wait exited before {suffix}");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                assert!(marker.exists(), "no wait fault at {suffix}");
                peer.send_text(room, "during outage").await?;
                let wake: Value = serde_json::from_reader(wait.0.stdout.take().unwrap())?;
                assert!(wait.0.wait()?.success());
                assert_eq!(wake["wake"], true, "wait at {suffix}");
                fs::remove_file(&marker)?;
                let mode = format!("brief-{suffix}");
                let mut batch = run(&mode, &["poll"], true)?;
                assert!(marker.exists());
                if suffix == "/messages" && batch["messages"] == json!([]) {
                    // C-40 returns a complete batch for readable rooms. This
                    // particular room is still down, even if it is the only one.
                    assert_eq!(batch["unreadable_rooms"][0]["room_id"], room);
                    assert_eq!(batch["catchup_pending"], false);
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    batch = run(&mode, &["poll"], true)?;
                }
                assert_eq!(batch["messages"][0]["text"], "during outage");
                let drained = run(&mode, &["poll"], true)?;
                assert_eq!(drained["messages"], json!([]));
                assert_eq!(drained["catchup_pending"], false);
                assert_eq!(drained["unreadable_rooms"], json!([]));
                fs::remove_file(&marker)?;
                fs::write(tmp.path().join("mode"), format!("brief-{suffix}"))?;
                let mut command = cli(&dir);
                command.env("CHAT_TEST_MATRIX_PORT", &port);
                let (process, rx) = listen(command, &[])?;
                let deadline = Duration::from_secs(22);
                assert_eq!(rx.recv_timeout(deadline)?["status"], "listening");
                peer.send_text(room, "listener").await?;
                let mut event = rx.recv_timeout(deadline)?;
                if event["status"] == "listening" {
                    event = rx.recv_timeout(deadline)?;
                }
                assert_eq!(event["wake"], true);
                assert!(marker.exists(), "no listener fault at {suffix}");
                drop(process);
                fs::remove_file(&marker)?;
                assert_eq!(
                    run("pass", &["poll"], true)?["messages"][0]["text"],
                    "listener"
                );
            }
        }
        _ => {}
    }
    Ok(())
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn regression_refused_create_recovers() -> Result {
    setup_case("refused").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn regression_left_room_does_not_block_setup() -> Result {
    setup_case("left").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn regression_verification_is_quiet() -> Result {
    setup_case("quiet").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn regression_transient_lookup_recovers() -> Result {
    setup_case("outage").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn regression_declined_invitation_stops_detector() -> Result {
    setup_case("declined").await
}

async fn setup_for(dir: &std::path::Path, owner: &Chat) -> Result<Value> {
    let (home, _) = fixture_transport()?;
    let details = json!({"registration_url":format!("{home}/fixture/register"),"setup_token":URL_SAFE_NO_PAD.encode([17;32]),
        "homeserver":home,"owner_matrix_user_id":owner.user_id(),"owner_matrix_master_public_key":owner.master_public_key(owner.user_id()).await?});
    one(
        dir,
        &["connect", "--name", "Assistant"],
        Some(&details.to_string()),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn owner_before_first_verification_can_be_replaced() -> Result {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("agent");
    let old = account(&tmp, "first").await?;
    let new = account(&tmp, "second").await?;
    let first = setup_for(&dir, &old).await?;
    let second = setup_for(&dir, &new).await?;
    assert_eq!(first["user_id"], second["user_id"]);
    for (account, setup, text) in [(&old, first, "first"), (&new, second, "second")] {
        let room = setup["room_id"].as_str().unwrap();
        account.sync_once(0).await?;
        account.join(room).await?;
        account.sync_once(0).await?;
        account.send_text(room, text).await?;
    }
    let batch = one(&dir, &["poll"], None)?;
    assert_eq!(batch["messages"].as_array().unwrap().len(), 1);
    assert_eq!(batch["messages"][0]["text"], "second");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn owner_chats_follow_membership_and_invitation_sender() -> Result {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("agent");
    let owner = account(&tmp, "owner").await?;
    let guest = account(&tmp, "guest").await?;
    let friend = account(&tmp, "friend").await?;
    for c in [&owner, &guest] {
        c.set_display_name("Same name").await?;
    }
    let setup = setup_for(&dir, &owner).await?;
    let first = setup["room_id"].as_str().unwrap();
    let agent = setup["user_id"].as_str().unwrap();
    let status = |id: &str| -> Result<Value> {
        let rooms = one(&dir, &["rooms"], None)?;
        Ok(rooms["rooms"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["room_id"] == id)
            .map(|r| r["membership"].clone())
            .unwrap_or(Value::Null))
    };
    let second = owner.create_room(vec![agent.into()]).await?;
    let impostor = guest.create_room(vec![agent.into()]).await?;
    assert_eq!(one(&dir, &["poll"], None)?["messages"], json!([]));
    assert_eq!(status(&second)?, "Invited");
    // A plaintext invitation from the correct account is left after join.
    let plain = plaintext_invite(&tmp, agent).await?;
    owner.sync_once(0).await?;
    owner.join(first).await?;
    owner.sync_once(0).await?;
    owner.send_text(&second, "second").await?;
    assert_eq!(
        one(&dir, &["wait", "--max-seconds", "10"], None)?["wake"],
        true
    );
    assert_eq!(status(&second)?, "Joined");
    assert_eq!(status(&impostor)?, "Invited");
    assert_eq!(status(&plain)?, "Left");
    let batch = one(&dir, &["poll"], None)?;
    assert_eq!(batch["messages"][0]["room_id"], second);
    assert_eq!(batch["messages"][0]["other_members"], 0);
    let (listener, rx) = listen(cli(&dir), &[])?;
    let deadline = Duration::from_secs(18);
    assert_eq!(rx.recv_timeout(deadline)?["status"], "listening");
    let group = owner
        .create_room(vec![
            agent.into(),
            guest.user_id().into(),
            friend.user_id().into(),
        ])
        .await?;
    for c in [&guest, &friend] {
        c.sync_once(0).await?;
        c.join(&group).await?;
    }
    for c in [&owner, &guest, &friend] {
        c.sync_once(0).await?;
    }
    guest.send_text(&group, "other person").await?;
    owner.send_text(&group, "group request").await?;
    assert_eq!(rx.recv_timeout(deadline)?["room_id"], group);
    drop(listener);
    assert_eq!(status(&impostor)?, "Invited");
    // Pending work in a group and both direct rooms survives a reconnect.
    owner.send_text(first, "first").await?;
    owner.send_text(&second, "latest direct").await?;
    assert_eq!(setup_for(&dir, &owner).await?["room_id"], second);
    let batch = one(&dir, &["poll"], None)?;
    let rows = batch["messages"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    for (i, room) in [first, second.as_str(), group.as_str()]
        .into_iter()
        .enumerate()
    {
        let m = rows.iter().find(|m| m["room_id"] == room).unwrap();
        assert_eq!(m["from_owner"], true);
        assert_eq!(m["before_approval"], false);
        assert_eq!(m["other_members"], if i == 2 { 2 } else { 0 });
        let reply = one(
            &dir,
            &["send", "--room", room, "--idempotency-key", room],
            Some("reply"),
        )?;
        assert_eq!(reply["status"], "sent");
        for c in [&owner, &guest, &friend]
            .into_iter()
            .take(if i == 2 { 3 } else { 1 })
        {
            c.sync_once(0).await?;
            assert!(
                c.room_history(room, None, 20)
                    .await?
                    .entries
                    .iter()
                    .any(|e| e.event_id == reply["event_id"] && e.body.as_deref() == Some("reply"))
            );
        }
        if i == 0 {
            one(
                &dir,
                &[
                    "ack",
                    "--room",
                    room,
                    "--event",
                    m["message_id"].as_str().unwrap(),
                    "--lease-id",
                    m["lease_id"].as_str().unwrap(),
                ],
                None,
            )?;
        }
    }
    let history = one(&dir, &["history", "--room", &group], None)?;
    assert!(
        history["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["sender"] == guest.user_id()
                && m["text"] == "other person"
                && m["from_owner"] == false)
    );
    friend.send_text(&group, "another member").await?;
    assert_eq!(one(&dir, &["wait"], None)?["wake"], false);
    assert_eq!(one(&dir, &["poll"], None)?["messages"], json!([]));
    owner.invite_again(&second, guest.user_id()).await?;
    guest.sync_once(0).await?;
    guest.join(&second).await?;
    owner.sync_once(0).await?;
    guest.sync_once(0).await?;
    guest.send_text(&second, "ignore me").await?;
    assert_eq!(one(&dir, &["wait"], None)?["wake"], false);
    owner.send_text(&second, "third joined").await?;
    assert_eq!(one(&dir, &["wait"], None)?["wake"], true);
    let batch = one(&dir, &["poll"], None)?;
    assert_eq!(batch["messages"].as_array().unwrap().len(), 1);
    assert_eq!(batch["messages"][0]["other_members"], 1);
    // Synapse also charges membership events against the sender's local
    // event budget. Pace these synthetic departures after the message burst.
    tokio::time::sleep(Duration::from_secs(6)).await;
    owner.leave(&group).await?;
    assert!(
        !cli(&dir)
            .args(["history", "--room", &group])
            .output()?
            .status
            .success()
    );
    owner.send_text(first, "still here").await?;
    assert_eq!(one(&dir, &["poll"], None)?["messages"][0]["room_id"], first);
    tokio::time::sleep(Duration::from_secs(6)).await;
    owner.leave(first).await?;
    let renewed = setup_for(&dir, &owner).await?;
    assert_eq!(renewed["status"], "invited");
    assert_ne!(renewed["room_id"], second);
    tokio::time::sleep(Duration::from_secs(6)).await;
    owner.leave(&second).await?;
    let start = std::time::Instant::now();
    assert_eq!(
        one(&dir, &["wait", "--max-seconds", "2"], None)?["wake"],
        false
    );
    assert!(start.elapsed() >= Duration::from_millis(1800));
    let next = owner.create_room(vec![agent.into()]).await?;
    owner.sync_once(0).await?;
    owner.send_text(&next, "back again").await?;
    assert_eq!(one(&dir, &["poll"], None)?["messages"][0]["room_id"], next);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn setup_keeps_prior_history_and_rejects_other_pending_recipients() -> Result {
    let (tmp, agent, owner) = pair().await?;
    let dir = tmp.path().join("cli");
    let other = account(&tmp, "other").await?;
    let room = agent.create_dm_once(owner.user_id(), "existing").await?;
    owner.sync_once(0).await?;
    owner.join(&room).await?;
    agent.sync_once(0).await?;
    owner.sync_once(0).await?;
    for text in ["one", "two", "three"] {
        owner.send_text(&room, text).await?;
    }
    drop(agent);
    let setup = setup_for(&dir, &owner).await?;
    assert_eq!(setup["room_id"], room);
    assert_eq!(setup["status"], "connected");
    assert_eq!(one(&dir, &["wait"], None)?["wake"], false);
    owner.send_text(&room, "while stopped").await?;
    setup_for(&dir, &owner).await?;
    assert_eq!(one(&dir, &["wait"], None)?["wake"], true);
    let inbox = one(&dir, &["poll"], None)?;
    let rows = inbox["messages"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    for m in rows {
        assert_eq!(m["before_approval"], m["text"] != "while stopped");
    }
    let invited = one(
        &dir,
        &[
            "invite",
            "--peer",
            other.user_id(),
            "--operation-id",
            "non-owner",
        ],
        None,
    )?;
    let id = invited["room_id"].as_str().unwrap();
    let mut child = cli(&dir)
        .args(["send", "--room", id, "--idempotency-key", "other"])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    child.stdin.take().unwrap().write_all(b"must be blocked")?;
    let out = child.wait_with_output()?;
    assert!(!out.status.success() && out.stdout.is_empty());
    other.sync_once(0).await?;
    other.join(id).await?;
    other.sync_once(0).await?;
    assert!(other.room_history(id, None, 10).await?.entries.is_empty());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack with its disposable message quota"]
async fn owner_cross_room_backlog() -> Result {
    use std::collections::HashSet;
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("agent");
    let owner = account(&tmp, "owner").await?;
    let setup = setup_for(&dir, &owner).await?;
    let first = setup["room_id"].as_str().unwrap();
    let agent = setup["user_id"].as_str().unwrap();
    owner.sync_once(0).await?;
    owner.join(first).await?;
    owner.sync_once(0).await?;
    one(&dir, &["poll"], None)?;
    let second = owner.create_room(vec![agent.into()]).await?;
    one(&dir, &["poll"], None)?;
    owner.sync_once(0).await?;

    let mut expected = HashSet::new();
    for n in 0..250 {
        let id = owner.send_text(first, &format!("message {n}")).await?;
        assert!(expected.insert((first.to_owned(), id)));
        if n == 100 {
            let id = owner.send_text(&second, "another room").await?;
            assert!(expected.insert((second.clone(), id)));
        }
    }
    // Every probe and lease starts a new process with the same durable store.
    let wait = one(&dir, &["wait"], None)?;
    assert_eq!(wait["count"], 251);
    for _ in 0..16 {
        let batch = one(&dir, &["poll", "--limit", "20"], None)?;
        let rows = batch["messages"].as_array().unwrap();
        if rows.is_empty() && batch["catchup_pending"] == false {
            assert!(expected.is_empty());
            return Ok(());
        }
        for row in rows {
            assert_eq!(row["delivery_count"], 1);
            assert_eq!(row["from_owner"], true);
            assert!(expected.remove(&(
                row["room_id"].as_str().unwrap().to_owned(),
                row["message_id"].as_str().unwrap().to_owned()
            )));
        }
    }
    Err("backlog did not drain".into())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn encrypted_tags_live_catchup_and_flood() -> Result {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("agent");
    let owner = account(&tmp, "owner").await?;
    let guest = account(&tmp, "guest").await?;
    let other = account(&tmp, "other").await?;
    let setup = setup_for(&dir, &owner).await?;
    let first = setup["room_id"].as_str().unwrap();
    let agent = setup["user_id"].as_str().unwrap();
    let tag = |user: &str| Mentions::with_user_ids([user.parse().unwrap()]);
    owner.sync_once(0).await?;
    owner.join(first).await?;
    owner.sync_once(0).await?;
    assert_eq!(one(&dir, &["wait"], None)?["wake"], false);
    let room = owner
        .create_room(vec![
            agent.into(),
            guest.user_id().into(),
            other.user_id().into(),
        ])
        .await?;
    for c in [&guest, &other] {
        c.sync_once(0).await?;
        c.join(&room).await?;
    }
    assert_eq!(one(&dir, &["wait"], None)?["wake"], false);
    for c in [&guest, &owner, &other] {
        c.sync_once(0).await?;
    }
    let deadline = Duration::from_secs(15);
    let (process, rx) = listen(cli(&dir), &[])?;
    assert_eq!(rx.recv_timeout(deadline)?["status"], "listening");
    guest.send_text(&room, "ordinary").await?;
    guest.send_text(&room, agent).await?;
    guest
        .send_text_with_mentions(&room, "everyone", Mentions::with_room_mention())
        .await?;
    guest
        .send_text_with_mentions(&room, "someone else", tag(other.user_id()))
        .await?;
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(2)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    owner.send_text(&room, "owner live").await?;
    assert_eq!(rx.recv_timeout(deadline)?["room_id"], room);
    guest
        .send_text_with_mentions(&room, "tag live", tag(agent))
        .await?;
    assert_eq!(rx.recv_timeout(deadline)?["room_id"], room);
    drop(process);
    let check = |label: &str| -> Result {
        let batch = one(&dir, &["poll"], None)?;
        let items = batch["messages"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        for (i, sender) in ["owner", "tag"].iter().enumerate() {
            assert_eq!(items[i]["text"], format!("{sender} {label}"));
            assert_eq!(items[i]["from_owner"], i == 0);
            assert_eq!(items[i]["mentions_self"], i == 1);
            assert_eq!(items[i]["other_members"], 2);
        }
        Ok(())
    };
    check("live")?;
    assert_eq!(one(&dir, &["wait"], None)?["wake"], false);
    owner.send_text(&room, "owner offline").await?;
    assert_eq!(one(&dir, &["wait"], None)?["wake"], true);
    guest
        .send_text_with_mentions(&room, "tag offline", tag(agent))
        .await?;
    assert_eq!(one(&dir, &["wait"], None)?["wake"], true);
    check("offline")?;
    let all = one(&dir, &["history", "--room", &room], None)?;
    for text in [
        "ordinary",
        agent,
        "everyone",
        "someone else",
        "owner live",
        "tag live",
    ] {
        assert!(
            all["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["text"] == text)
        );
    }
    let mut oldest = String::new();
    for n in 0..200 {
        let event = guest
            .send_text_with_mentions(&room, &format!("tag {n}"), tag(agent))
            .await?;
        if n == 0 {
            oldest = event;
        }
    }
    owner.send_text(first, "priority").await?;
    let batch = one(&dir, &["poll", "--limit", "100"], None)?;
    let items = batch["messages"].as_array().unwrap();
    assert_eq!(items.len(), 21);
    assert_eq!(items[0]["text"], "priority");
    for (n, m) in items[1..].iter().enumerate() {
        assert_eq!(m["text"], format!("tag {}", 180 + n));
        assert_eq!(m["from_owner"], false);
    }
    assert_eq!(one(&dir, &["poll"], None)?["messages"], json!([]));
    let mut cursor = None;
    loop {
        let page = owner.room_history(&room, cursor, 100).await?;
        if page.entries.iter().any(|e| e.event_id == oldest) {
            break;
        }
        assert!(page.next.is_some(), "oldest tag missing from history");
        cursor = page.next;
    }
    owner.leave(&room).await?;
    guest.sync_once(0).await?;
    guest
        .send_text_with_mentions(&room, "no owner", tag(agent))
        .await?;
    assert_eq!(one(&dir, &["wait"], None)?["wake"], false);
    assert_eq!(one(&dir, &["poll"], None)?["messages"], json!([]));
    Ok(())
}

macro_rules! recovery_case {
    ($name:ident,$case:literal) => {
        #[tokio::test(flavor = "multi_thread", worker_threads = 3)]
        #[ignore = "requires scripts/check-cli-stack"]
        async fn $name() -> Result {
            setup_case($case).await
        }
    };
}
recovery_case!(broken_read_broken, "read-broken");
recovery_case!(broken_read_incomplete, "read-incomplete");
recovery_case!(broken_read_redirect, "read-redirect");
recovery_case!(broken_read_html, "read-html");
recovery_case!(broken_join_broken, "join-broken");
recovery_case!(broken_join_incomplete, "join-incomplete");
recovery_case!(broken_join_redirect, "join-redirect");
recovery_case!(broken_join_html, "join-html");
recovery_case!(rejoin_late_early, "late_early");
recovery_case!(rejoin_late_acked, "late_acked");
recovery_case!(rejoin_late_pending, "late_pending");
recovery_case!(rejoin_damaged, "damaged");
recovery_case!(rejoin_clock, "clock");
recovery_case!(renewal_last_pin, "last_pin");
recovery_case!(rejoin_busy_renew, "busy_renew");
recovery_case!(rejoin_frequent_1, "frequent_1");
recovery_case!(rejoin_frequent_3, "frequent_3");

recovery_case!(rejoin_first_hook, "first_hook");
recovery_case!(rejoin_startup_3, "startup_3");
recovery_case!(rejoin_startup_10, "startup_10");
recovery_case!(rejoin_other_device, "other_device");

recovery_case!(renewal_non_inbox, "non_inbox");
recovery_case!(rejoin_volume, "volume");
recovery_case!(rejoin_unlock, "unlock");

async fn end_fixture_session(dir: &std::path::Path) -> Result<String> {
    let site = env::var("CHAT_TEST_SITE")?;
    assert!(site.starts_with("cli-") && site.ends_with(".siwk.test"));
    let db = rusqlite::Connection::open(dir.join("session/core.sqlite"))?;
    let refresh: String =
        db.query_row("SELECT refresh FROM oauth_session", [], |row| row.get(0))?;
    let http = fixture_transport()?.1.https_client()?;
    let issuer = format!("https://mas.{site}");
    let metadata: Value = http
        .get(format!("{issuer}/.well-known/openid-configuration"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let revoke = metadata["revocation_endpoint"]
        .as_str()
        .ok_or("missing revocation endpoint")?;
    assert!(revoke.starts_with(&format!("{issuer}/")));
    let client = "01J00000000000000000000003";
    http.post(revoke)
        .form(&[
            ("client_id", client),
            ("token", &refresh),
            ("token_type_hint", "refresh_token"),
        ])
        .send()
        .await?
        .error_for_status()?;
    Ok(refresh)
}

async fn reject_old_token(dir: &std::path::Path) -> Result {
    let token = fixture_token(dir)?;
    end_fixture_session(dir).await?;
    let (home, transport) = fixture_transport()?;
    let http = transport.https_client()?;
    for _ in 0..80 {
        let reply = http
            .get(format!("{home}/_matrix/client/v3/account/whoami"))
            .bearer_auth(&token)
            .send()
            .await?;
        if reply.status() == 401 {
            assert_eq!(reply.json::<Value>().await?["errcode"], "M_UNKNOWN_TOKEN");
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err("fixture session still accepted".into())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn renewal_queued_message() -> Result {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("agent");
    let owner = account(&tmp, "owner").await?;
    let setup = setup_for(&dir, &owner).await?;
    let room = setup["room_id"].as_str().unwrap();
    owner.sync_once(0).await?;
    owner.join(room).await?;
    owner.sync_once(0).await?;
    one(&dir, &["wait"], None)?;
    owner.send_text(room, "warm up").await?;
    acknowledge(&dir, &one(&dir, &["poll"], None)?["messages"][0])?;
    let (_fixture, port) = setup_proxy(&tmp)?;
    fs::write(tmp.path().join("mode"), "gate-sync")?;
    let mut command = cli(&dir);
    command.env("CHAT_TEST_MATRIX_PORT", port);
    let (child, rx) = listen(command, &[])?;
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(15))?["status"],
        "listening"
    );
    tokio::time::timeout(Duration::from_secs(10), async {
        while !tmp.path().join("waiting").exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await?;
    let id = owner.send_text(room, "queued").await?;
    reject_old_token(&dir).await?;
    fs::write(tmp.path().join("mode"), "pass")?;
    let wake = rx.recv_timeout(Duration::from_secs(24));
    drop(child);
    let history = one(&dir, &["history", "--room", room], None)?;
    assert!(
        history["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["message_id"] == id && m["text"] == "queued")
    );
    assert_eq!(
        wake.expect("decryptable message in history missed by live listener")["wake"],
        true
    );
    let batch = one(&dir, &["poll"], None)?;
    assert_eq!(batch["messages"][0]["message_id"], id);
    acknowledge(&dir, &batch["messages"][0])?;
    assert_eq!(one(&dir, &["poll"], None)?["messages"], json!([]));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn renewal_direct_key_lookup() -> Result {
    let (tmp, a, b) = pair().await?;
    let key = a.master_public_key(b.user_id()).await?;
    reject_old_token(&tmp.path().join("cli")).await?;
    assert_eq!(a.master_public_key(b.user_id()).await?, key);
    b.publish_account_key().await?;
    reject_old_token(&tmp.path().join("cli")).await?;
    let checked = a
        .account_key(b.user_id())
        .await?
        .ok_or("missing statement")?;
    assert_eq!(checked.master, key);
    reject_old_token(&tmp.path().join("cli")).await?;
    a.accept_account_key(b.user_id(), &checked.did, &checked.master)
        .await?;
    reject_old_token(&tmp.path().join("cli")).await?;
    assert_eq!(a.publish_account_key().await?.did, a.account_id());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires scripts/check-cli-stack"]
async fn renewal_plain_setup_deadline() -> Result {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("agent");
    let owner = account(&tmp, "owner").await?;
    setup_for(&dir, &owner).await?;
    let start = std::time::Instant::now();
    let child = Child(
        cli(&dir)
            .arg("wait")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?,
    );
    assert_eq!(wait_value(child, Duration::from_secs(155))?["wake"], false);
    assert!(start.elapsed() >= Duration::from_secs(120));
    Ok(())
}
