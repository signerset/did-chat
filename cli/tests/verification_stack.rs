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
struct Child(std::process::Child);
impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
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
    let site = env::var("CHAT_TEST_SITE")?;
    let home = format!("https://matrix.{site}");
    let mut transport = Transport::default();
    transport.add_ca(&fs::read(env::var("CHAT_TEST_CA")?)?)?;
    let addr = format!("127.0.0.1:{}", env::var("CHAT_TEST_PORT")?).parse()?;
    for p in ["matrix", "op", "mas"] {
        transport.resolve(format!("{p}.{site}"), addr);
    }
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
    assert!(
        !cli(&dir)
            .args(["listen", "--room", &room, "--peer", user])
            .output()?
            .status
            .success()
    );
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
    let proxy = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let upstream = env::var("CHAT_TEST_PORT")?.parse::<u16>()?;
    let mut cmd = cli(&dir);
    cmd.env("CHAT_TEST_PORT", proxy.local_addr()?.port().to_string())
        .stderr(Stdio::piped());
    let forward = tokio::spawn(async move {
        drop(proxy.accept().await.unwrap());
        while let Ok((mut inbound, _)) = proxy.accept().await {
            tokio::spawn(async move {
                let mut outbound = tokio::net::TcpStream::connect(("127.0.0.1", upstream))
                    .await
                    .unwrap();
                let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
            });
        }
    });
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
