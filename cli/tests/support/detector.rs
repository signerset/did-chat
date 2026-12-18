//! Process-level assertions shared by the offline and disposable-stack races.
use serde_json::Value;
use std::{
    io::{self, Read},
    path::Path,
    process::{Command, Output, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

pub struct Child(pub std::process::Child);

impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Child {
    // Control commands have bounded, small JSON output. Give hanging
    // regressions a test-side deadline independent of the CLI timer.
    pub fn finish(mut self, limit: Duration) -> io::Result<Output> {
        let started = Instant::now();
        let status = loop {
            if let Some(status) = self.0.try_wait()? {
                break status;
            }
            if started.elapsed() >= limit {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "CLI did not exit before the test deadline",
                ));
            }
            sleep(Duration::from_millis(10));
        };
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        if let Some(mut pipe) = self.0.stdout.take() {
            pipe.read_to_end(&mut stdout)?;
        }
        if let Some(mut pipe) = self.0.stderr.take() {
            pipe.read_to_end(&mut stderr)?;
        }
        Ok(Output {
            status,
            stdout,
            stderr,
        })
    }
}

pub fn command(dir: &Path, mode: &str, room: &str, peer: &str) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_key-chat"));
    cmd.arg("--state-dir")
        .arg(dir)
        .args([mode, "--room", room, "--peer", peer]);
    if mode == "wait" {
        cmd.args(["--max-seconds", "60"]);
    }
    cmd
}

pub fn await_owner(dir: &Path, pid: u32) {
    let started = Instant::now();
    loop {
        if std::fs::read_to_string(dir.join("listener.lock"))
            .is_ok_and(|owner| owner.trim() == pid.to_string())
        {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "detector never owned store"
        );
        sleep(Duration::from_millis(10));
    }
}

pub fn assert_busy(dir: &Path, mode: &str, room: &str, peer: &str) {
    let started = Instant::now();
    let out = Child(
        command(dir, mode, room, peer)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    )
    .finish(Duration::from_secs(2))
    .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "competing detector queued"
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stderr).unwrap()["error"],
        "detector_busy"
    );
}
