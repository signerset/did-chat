#![cfg(feature = "test-stack")]
//! Exercises the real CLI process, not an in-process replacement for it.
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use did_chat_core::{Chat, Login, TrustSettings, VerificationAction};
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

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires disposable MAS/Synapse stack; scripts/check-cli-stack"]
async fn interactive_cli_keeps_sas_alive_and_requires_confirmation() -> Result {
    let (tmp, origin, peer) = pair().await?;
    let origin_user = origin.user_id().to_owned();
    // A to-device request is discarded by the SDK if its sender's device
    // keys are unknown. Unlike the native room scenarios these fresh accounts
    // have no shared room/device-list subscription. Query keys before receipt;
    // this discovers the device but must NOT mark the account verified.
    let trust = peer.trust(&origin_user, origin.device_id()).await?;
    assert!(!trust.verified_account);
    eprintln!("SAS phase: receiver discovered initiator keys (not verified)");
    drop(origin); // Only CLI owns the origin SDK state.
    let dir = tmp.path().join("cli");
    let mut child = Child(
        Command::new(env!("CARGO_BIN_EXE_key-chat"))
            .args([
                "--state-dir",
                dir.to_str().unwrap(),
                "verify",
                "--peer",
                peer.user_id(),
                "--device",
                peer.device_id(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?,
    );
    let mut input = child.0.stdin.take().unwrap();
    let output = child.0.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(output).lines() {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut flow = None;
    let mut accepted = false;
    let mut started = false;
    let mut sas_accepted = false;
    let mut cli_emojis: Option<Vec<String>> = None;
    let mut confirmed = false;
    let mut verified = false;
    for tick in 0..240 {
        peer.sync_once(100).await?;
        for line in rx.try_iter() {
            let v: Value = serde_json::from_str(&line?)?;
            eprintln!(
                "SAS CLI state: status={} ready={} done={} cancelled={} emoji_count={}",
                v["status"],
                v["ready"],
                v["done"],
                v["cancelled"],
                v["emojis"].as_array().map_or(0, Vec::len)
            );
            if v["status"] == "verification_started" {
                flow = v["flow_id"].as_str().map(str::to_owned);
            }
            if v["ready"] == true && !started {
                writeln!(input, "start-sas")?;
                input.flush()?;
                started = true;
            }
            if v["emojis"].as_array().is_some_and(|a| !a.is_empty()) {
                cli_emojis = Some(serde_json::from_value(v["emojis"].clone())?);
            }
            if v["status"] == "verified" {
                verified = true;
            }
        }
        if let Some(f) = &flow
            && let Ok(state) = peer.verification_status(&origin_user, f).await
        {
            assert!(!state.cancelled);
            if !accepted {
                peer.verify(&origin_user, f, VerificationAction::Accept)
                    .await?;
                accepted = true;
                eprintln!("SAS phase: peer accepted request");
            }
            if started
                && !sas_accepted
                && peer
                    .verify(&origin_user, f, VerificationAction::AcceptSas)
                    .await
                    .is_ok()
            {
                sas_accepted = true;
                eprintln!("SAS phase: peer accepted SAS");
            }
            if let Some(emojis) = &cli_emojis
                && !state.emojis.is_empty()
                && !confirmed
            {
                assert_eq!(emojis, &state.emojis);
                assert!(!state.done);
                // Simulate the test operator's explicit comparison, never
                // a production auto-confirm path. Hold input first to
                // prove the CLI stays running without approving itself.
                for _ in 0..4 {
                    peer.sync_once(100).await?;
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                assert!(!peer.verification_status(&origin_user, f).await?.done);
                assert!(child.0.try_wait()?.is_none());
                peer.verify(&origin_user, f, VerificationAction::ConfirmMatchingEmoji)
                    .await?;
                writeln!(input, "confirm-matching-emoji")?;
                input.flush()?;
                confirmed = true;
                eprintln!("SAS phase: both sides explicitly confirmed matching emoji");
            }
        }
        if tick % 20 == 0 {
            eprintln!(
                "SAS progress tick={tick} flow={} accepted={accepted} started={started} sas_accepted={sas_accepted} cli_emoji={} confirmed={confirmed} verified={verified}",
                flow.is_some(),
                cli_emojis.is_some()
            );
        }
        if verified {
            break;
        }
        if let Some(status) = child.0.try_wait()? {
            assert!(status.success());
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(
        confirmed && verified,
        "CLI exchange did not complete: flow={} accepted={accepted} started={started} sas_accepted={sas_accepted} cli_emoji={} confirmed={confirmed} verified={verified}",
        flow.is_some(),
        cli_emojis.is_some()
    );
    assert!(child.0.wait()?.success());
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
    // Initialize local CLI schema without doing a second network login.
    assert!(
        Command::new(env!("CARGO_BIN_EXE_key-chat"))
            .args(["--state-dir", dir.to_str().unwrap(), "status"])
            .output()?
            .status
            .success()
    );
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
    let refused = cli(&dir)
        .args([
            "listen",
            "--room",
            &room,
            "--peer",
            "@other:invalid.example",
        ])
        .output()?;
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
    assert_eq!(value.as_object().unwrap().len(), 4);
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
    assert_eq!(m["untrusted"], true);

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
    // Finish a real foreground command near expiry, then delay the returning
    // detector's connection. It has too little time to repeat discovery.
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
    assert_eq!(one(&dir, &["status"], None)?["configured"], true);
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
        "P4: 900 ms downstream delay, 5 s quiet wait {slow:?}; status finished at {status_done:?}, quiet at {resuming:?} during rediscovery; send held store from 3.4 s, quiet at {handoff:?}"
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
