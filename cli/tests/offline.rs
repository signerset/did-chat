use serde_json::Value;
use std::{fs, process::Command};

#[test]
fn cargo_command_and_npm_package_share_one_release() {
    let name = env!("CARGO_PKG_NAME");
    let version = env!("CARGO_PKG_VERSION");
    let manifest: Value = serde_json::from_str(include_str!("../npm/package.json")).unwrap();
    assert_eq!(manifest["name"], format!("@oma3/{name}"));
    assert_eq!(manifest["version"], version);
    assert_eq!(manifest["bin"], serde_json::json!({ (name): "run.cjs" }));
    let output = Command::new(env!("CARGO_BIN_EXE_key-chat"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, format!("{name} {version}\n").as_bytes());
}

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

#[path = "support/detector.rs"]
mod detector;

#[test]
fn wait_limits_are_usage_errors_before_accessing_state() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("state");
    for limit in ["0", "121", "-1", "1.5", "60s"] {
        let out = Command::new(env!("CARGO_BIN_EXE_key-chat"))
            .arg("--state-dir")
            .arg(&dir)
            .args([
                "wait",
                "--room",
                "!room",
                "--peer",
                "@peer",
                "--max-seconds",
                limit,
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
    }
    assert!(!dir.exists());
    for limit in ["1", "60", "120"] {
        let out = Command::new(env!("CARGO_BIN_EXE_key-chat"))
            .arg("--state-dir")
            .arg(&dir)
            .args([
                "wait",
                "--room",
                "!room",
                "--peer",
                "@peer",
                "--max-seconds",
                limit,
            ])
            .output()
            .unwrap();
        // Valid limit, missing identity: a runtime failure, not a usage error.
        assert_eq!(out.status.code(), Some(1));
        assert_eq!(
            serde_json::from_slice::<Value>(&out.stderr).unwrap()["error"],
            "local_or_input_error"
        );
    }
}

#[test]
fn detector_ownership_spans_handoff_and_dies_with_the_process() {
    use std::{fs::File, process::Stdio};
    let tmp = tempfile::tempdir().unwrap();
    let dirs = [tmp.path().join("first"), tmp.path().join("second")];
    let mut requests = Vec::new();
    for dir in &dirs {
        assert!(cli(dir, "init").status.success());
        assert!(cli(dir, "status").status.success());
        let request = File::open(dir.join("foreground.lock")).unwrap();
        request.lock().unwrap();
        requests.push(request);
    }
    // Real detector processes own listener.lock while the foreground holds the store.
    for mode in ["wait", "listen"] {
        let mut owners = Vec::new();
        for dir in &dirs {
            let child = detector::command(dir, mode, "!one", "@one")
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            detector::await_owner(dir, child.id());
            owners.push(detector::Child(child));
        }
        for dir in &dirs {
            for competitor in ["listen", "wait"] {
                detector::assert_busy(dir, competitor, "!two", "@two");
            }
            let db = rusqlite::Connection::open(dir.join("client.sqlite")).unwrap();
            for table in ["notified", "watches"] {
                assert_eq!(
                    db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                        .get::<_, i64>(0))
                        .unwrap(),
                    0
                );
            }
        }
        for mut owner in owners {
            assert!(owner.0.try_wait().unwrap().is_none());
            if mode == "wait" {
                assert!(
                    Command::new("kill")
                        .arg("-TERM")
                        .arg(owner.0.id().to_string())
                        .status()
                        .unwrap()
                        .success()
                );
            } else {
                owner.0.kill().unwrap();
            }
            let out = owner.finish(std::time::Duration::from_secs(2)).unwrap();
            assert!(out.stdout.is_empty());
        }
    }
    // Time spent yielding counts even before the first sync. No quiet result
    // is possible if the detector never got to validate the conversation.
    let out = Command::new(env!("CARGO_BIN_EXE_key-chat"))
        .arg("--state-dir")
        .arg(&dirs[0])
        .args([
            "wait",
            "--room",
            "!one",
            "--peer",
            "@one",
            "--max-seconds",
            "1",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stderr).unwrap(),
        serde_json::json!({"error":"timeout","message":"Wait expired without a confirmed quiet probe. Preserve state and retry."})
    );
    drop(requests);
    let file = File::open(dirs[0].join("listener.lock")).unwrap();
    file.try_lock().unwrap();
    let probe = Command::new(env!("CARGO_BIN_EXE_key-chat"))
        .arg("--state-dir")
        .arg(&dirs[0])
        .args(["wait", "--room", "!one", "--peer", "@one"])
        .output()
        .unwrap();
    assert!(!probe.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&probe.stderr).unwrap()["error"],
        "local_or_input_error"
    );
}

#[test]
fn waiting_foreground_command_leaves_the_detector_slot_available() {
    use std::{
        fs::File,
        process::Stdio,
        thread,
        time::{Duration, Instant},
    };
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("state");
    assert!(cli(&dir, "init").status.success());
    let state = File::open(dir.join("process.lock")).unwrap();
    state.lock().unwrap();
    let foreground = detector::Child(
        Command::new(env!("CARGO_BIN_EXE_key-chat"))
            .arg("--state-dir")
            .arg(&dir)
            .arg("status")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let request = File::open(dir.join("foreground.lock")).unwrap();
    let start = Instant::now();
    loop {
        match request.try_lock() {
            Ok(()) => request.unlock().unwrap(),
            Err(std::fs::TryLockError::WouldBlock) => break,
            Err(error) => panic!("{error}"),
        }
        assert!(start.elapsed() < Duration::from_secs(2));
        thread::sleep(Duration::from_millis(20));
    }
    let owner = detector::Child(
        detector::command(&dir, "wait", "!room", "@peer")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    detector::await_owner(&dir, owner.0.id());
    detector::assert_busy(&dir, "listen", "!room", "@peer");
    drop(state);
    assert!(
        foreground
            .finish(Duration::from_secs(2))
            .unwrap()
            .status
            .success()
    );
}
