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
    db.execute(
        "INSERT INTO outbox(key,hash,event) VALUES('sent',?1,'$original')",
        [&hash],
    )
    .unwrap();
    db.execute(
        "INSERT INTO outbox(key,hash,event) VALUES('uncertain',?1,NULL)",
        [&hash],
    )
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
        // A missing volume is retryable even for a named timed wait.
        assert_eq!(out.status.code(), Some(1));
        assert_eq!(
            serde_json::from_slice::<Value>(&out.stderr).unwrap()["error"],
            "state_unavailable"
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
        "run_login_first"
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

fn setup(dir: &std::path::Path, options: &[&str], data: &Value) -> Value {
    use std::{io::Write, process::Stdio};
    let mut child = Command::new(env!("CARGO_BIN_EXE_key-chat"))
        .arg("--state-dir")
        .arg(dir)
        .arg("connect")
        .args(options)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(data.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(!out.status.success() && out.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&out.stderr).contains(data["setup_token"].as_str().unwrap()));
    let v: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert!(v.get("short_code").is_none());
    v
}

#[test]
fn owner_and_input_errors_precede_registration_and_preserve_identity() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("state");
    let mut data = serde_json::json!({"registration_url":"https://example.invalid/register","homeserver":"https://example.invalid",
        "setup_token":"A".repeat(43),"owner_matrix_user_id":"@new:example.invalid","owner_matrix_master_public_key":"B".repeat(42)+"A"});
    for name in ["", "  ", "line\nbreak", "a\u{1}b", &"x".repeat(65)] {
        assert_eq!(
            setup(&dir, &["--name", name], &data)["error"],
            "invalid_setup"
        )
    }
    let args = ["--name", "À 🤖"];
    for url in [
        "http://example.invalid",
        "https://user@example.invalid/",
        "https://example.invalid/?value=x",
    ] {
        let mut invalid = data.clone();
        invalid["registration_url"] = url.into();
        assert_eq!(setup(&dir, &args, &invalid)["error"], "invalid_setup");
    }
    assert!(!dir.join("identity.seed").exists());
    assert!(cli(&dir, "init").status.success());
    let seed = fs::read(dir.join("identity.seed")).unwrap();
    assert!(cli(&dir, "status").status.success());
    let db = rusqlite::Connection::open(dir.join("client.sqlite")).unwrap();
    db.execute(
        "INSERT INTO owner VALUES(1,'@old:example.invalid','key','room',1,1,17)",
        [],
    )
    .unwrap();
    for options in [
        args.to_vec(),
        vec!["--name", "x", "--accept-owner-key"],
        vec!["--name", "x", "--switch-owner", "@other:example.invalid"],
    ] {
        let refused = setup(&dir, &options, &data);
        assert_eq!(refused["error"], "different_owner");
        assert_eq!(refused["current_owner"], "@old:example.invalid");
        assert_eq!(refused["new_owner"], data["owner_matrix_user_id"]);
    }
    data["owner_matrix_user_id"] = "@old:example.invalid".into();
    assert_eq!(setup(&dir, &args, &data)["error"], "owner_key_change");
    assert_eq!(fs::read(dir.join("identity.seed")).unwrap(), seed);
    assert!(!dir.join("session").exists());
}

#[test]
fn retired_controls_and_missing_owner_are_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("state");
    assert!(cli(&dir, "init").status.success());
    for command in ["pause", "resume", "poll", "wait", "listen"] {
        assert!(!cli(&dir, command).status.success());
    }
}

#[test]
fn reset_needs_the_matching_code_and_exclusive_detector_ownership() {
    use std::fs::File;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("state");
    let start: Value = serde_json::from_slice(&cli(&dir, "init").stdout).unwrap();
    let code = did_chat_core::onboarding::short_code(start["did"].as_str().unwrap());
    assert_eq!(
        serde_json::from_slice::<Value>(&cli(&dir, "reset").stdout).unwrap()["short_code"],
        code
    );
    let reset = |value: &str| {
        Command::new(env!("CARGO_BIN_EXE_key-chat"))
            .arg("--state-dir")
            .arg(&dir)
            .args(["reset", "--confirm", value])
            .output()
            .unwrap()
    };
    assert!(!reset("WRONG").status.success());
    let lock = File::open(dir.join("listener.lock")).unwrap();
    lock.try_lock().unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&reset(&code).stderr).unwrap()["error"],
        "detector_busy"
    );
    drop(lock);
    assert_eq!(
        serde_json::from_slice::<Value>(&cli(&dir, "init").stdout).unwrap(),
        start
    );
    let first: Value = serde_json::from_slice(&reset(&code).stdout).unwrap();
    assert_ne!(first["did"], start["did"]);
    let retry: Value = serde_json::from_slice(&reset(&code).stdout).unwrap();
    assert_eq!(retry, first);
    let current = did_chat_core::onboarding::short_code(first["did"].as_str().unwrap());
    let again: Value = serde_json::from_slice(&reset(&current).stdout).unwrap();
    assert_ne!(again["did"], first["did"]);
    assert_eq!(
        serde_json::from_slice::<Value>(&cli(&dir, "init").stdout).unwrap()["did"],
        again["did"]
    );
}

#[test]
fn old_setup_and_interactive_verification_are_not_commands() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("unused");
    for args in [
        &["bootstrap"][..],
        &[
            "login",
            "--homeserver",
            "https://example.invalid",
            "--signup",
        ],
        &["verify", "--peer", "@p:example.invalid"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_key-chat"))
            .arg("--state-dir")
            .arg(&dir)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(!dir.exists());
    }
}

#[test]
fn missing_and_empty_store_are_temporary_and_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("state");
    for empty in [false, true] {
        if empty {
            fs::create_dir(&path).unwrap();
        }
        for args in [
            &["wait"][..],
            &["wait", "--max-seconds", "1"],
            &["listen"],
            &["poll"],
            &["send", "--room", "!r:test", "--idempotency-key", "op"],
        ] {
            let out = Command::new(env!("CARGO_BIN_EXE_key-chat"))
                .arg("--state-dir")
                .arg(&path)
                .args(args)
                .output()
                .unwrap();
            assert!(!out.status.success());
            assert_eq!(
                serde_json::from_slice::<Value>(&out.stderr).unwrap(),
                serde_json::json!({"error":"state_unavailable","retryable":true}),
                "{args:?}"
            );
            assert_eq!(path.exists(), empty);
            if empty {
                assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
            }
        }
    }
}
