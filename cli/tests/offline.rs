use serde_json::Value;
use std::{fs, process::Command};
fn cli(dir: &std::path::Path, command: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_did-chat"))
        .args(["--state-dir", dir.to_str().unwrap(), command])
        .output()
        .unwrap()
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
    let result = Command::new(env!("CARGO_BIN_EXE_did-chat"))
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
