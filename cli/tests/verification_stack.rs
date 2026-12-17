#![cfg(feature = "test-stack")]
//! Exercises the real CLI process, not an in-process replacement for it.
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use did_chat_core::{Login, TrustSettings, VerificationAction};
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
    let tmp = tempfile::tempdir()?;
    let site = env::var("CHAT_TEST_SITE")?;
    let home = format!("https://matrix.{site}");
    let mut transport = Transport::default();
    transport.add_ca(&fs::read(env::var("CHAT_TEST_CA")?)?)?;
    let addr = format!("127.0.0.1:{}", env::var("CHAT_TEST_PORT")?).parse()?;
    for p in ["matrix", "op", "mas"] {
        transport.resolve(format!("{p}.{site}"), addr);
    }
    let mut chats = Vec::new();
    for name in ["cli", "peer"] {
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
            transport.clone(),
            TrustSettings::default(),
        )
        .await?;
        let chat = login.sign_up(None, Some(name), None).await?;
        chat.bootstrap_cross_signing().await?;
        // Initialize local CLI schema without doing a second network login.
        assert!(
            Command::new(env!("CARGO_BIN_EXE_key-chat"))
                .args(["--state-dir", dir.to_str().unwrap(), "status"])
                .status()?
                .success()
        );
        let db = rusqlite::Connection::open(dir.join("client.sqlite"))?;
        db.execute(
            "INSERT INTO binding VALUES(1,?1,'org.oma3.chat',?2)",
            rusqlite::params![home, did["did"].as_str().unwrap()],
        )?;
        chats.push(chat);
    }
    let peer = chats.pop().unwrap();
    let origin = chats.pop().unwrap();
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
