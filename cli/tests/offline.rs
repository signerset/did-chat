use serde_json::Value;
use std::{fs, process::Command};
fn cli(dir: &std::path::Path, command: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_key-chat"))
        .args(["--state-dir", dir.to_str().unwrap(), command])
        .output()
        .unwrap()
}
#[test]
fn listener_requires_existing_identity_and_unambiguous_room_pairs() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("state");
    let listen = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_key-chat"))
            .arg("--state-dir")
            .arg(&dir)
            .arg("listen")
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    };
    listen(&[]);
    listen(&["--room", "!one", "--room", "!two", "--peer", "@a"]);
    listen(&[
        "--room", "!one", "--peer", "@a", "--room", "!one", "--peer", "@b",
    ]);
    assert!(!dir.exists());
    listen(&["--room", "!one", "--peer", "@a"]);
    assert!(!dir.join("identity.seed").exists());
    assert!(!dir.join("session").exists());
}
#[test]
fn installed_binary_reuses_identity_and_fails_closed_after_key_loss() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state");
    let a = cli(&path, "init");
    assert!(a.status.success());
    let v: Value = serde_json::from_slice(&a.stdout).unwrap();
    assert!(v["did"].as_str().unwrap().starts_with("did:jwk:"));
    assert_eq!(v["network_used"], false);
    let b = cli(&path, "init");
    assert!(b.status.success());
    assert_eq!(a.stdout, b.stdout);
    let status = cli(&path, "status");
    assert!(status.status.success());
    let seed = fs::read(path.join("identity.seed")).unwrap();
    assert_eq!(seed.len(), 32);
    fs::remove_file(path.join("identity.seed")).unwrap();
    let failure = cli(&path, "init");
    assert!(!failure.status.success());
    assert!(failure.stdout.is_empty());
    assert!(!path.join("identity.seed").exists());
}
#[test]
fn uninitialized_login_never_creates_identity() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state");
    let result = Command::new(env!("CARGO_BIN_EXE_key-chat"))
        .args([
            "--state-dir",
            path.to_str().unwrap(),
            "login",
            "--homeserver",
            "https://example.invalid",
        ])
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(!path.join("identity.seed").exists());
}

#[test]
fn persisted_send_results_recover_offline_and_reject_changed_request() {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    use std::process::Stdio;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state");
    let init: Value = serde_json::from_slice(&cli(&path, "init").stdout).unwrap();
    assert!(cli(&path, "status").status.success());
    let db = rusqlite::Connection::open(path.join("client.sqlite")).unwrap();
    db.execute(
        "INSERT INTO binding VALUES(1,?1,?2,?3)",
        rusqlite::params![
            "https://unreachable.invalid",
            "org.oma3.chat",
            init["did"].as_str().unwrap()
        ],
    )
    .unwrap();
    let hash = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&("!room", "hello")).unwrap())
    );
    db.execute("INSERT INTO outbox VALUES('sent',?1,'$original')", [&hash])
        .unwrap();
    db.execute("INSERT INTO outbox VALUES('uncertain',?1,NULL)", [&hash])
        .unwrap();
    let send = |key: &str, room: &str, text: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_key-chat"))
            .args([
                "--state-dir",
                path.to_str().unwrap(),
                "send",
                "--room",
                room,
                "--idempotency-key",
                key,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    for key in ["sent", "uncertain"] {
        let out = send(key, "!room", "hello");
        assert!(out.status.success(), "{:?}", out);
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        if key == "sent" {
            assert_eq!(v["event_id"], "$original");
            assert_eq!(v["duplicate"], true);
        } else {
            assert_eq!(v["status"], "uncertain");
            assert_eq!(v["retry_suppressed"], true);
        }
        assert!(!send(key, "!other", "hello").status.success());
        assert!(!send(key, "!room", "changed").status.success());
    }
    // Recovering local results still requires matching the original identity.
    db.execute("UPDATE binding SET did='did:wrong'", [])
        .unwrap();
    assert!(!send("sent", "!room", "hello").status.success());
}
