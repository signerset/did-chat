//! A foreground, host-supervised Matrix sync loop. No network listener,
//! shell callbacks or credential-bearing IPC. One SDK owner per store.
use crate::{Identity, Result, Store, discover, identity, now, recover, validate_room};
use did_chat_core::{Error, RefreshDeadline, SignInFailureKind};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::File,
    io::{self, Write},
    path::Path,
    sync::Arc,
    time::Duration,
};
use tokio::time::{Instant, sleep};

// Keep the server timeout below the shared HTTPS client's 15s deadline.
// The server returns immediately when an event arrives.
const LONG_POLL_MS: u32 = 10_000;
const HANDOFF: Duration = Duration::from_millis(50);

fn foreground_pending(request: &File) -> Result<bool> {
    if !identity::try_exclusive(request)? {
        return Ok(true);
    }
    request.unlock()?;
    Ok(false)
}

async fn requested(request: &File) {
    loop {
        if !matches!(foreground_pending(request), Ok(false)) {
            return;
        }
        sleep(HANDOFF).await;
    }
}

fn emit(value: Value) -> Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{value}")?;
    out.flush()?;
    Ok(())
}

#[derive(Debug)]
pub struct DetectorBusy;

impl std::fmt::Display for DetectorBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("detector_busy")
    }
}

impl std::error::Error for DetectorBusy {}

#[derive(Debug)]
pub enum WaitTimeout {
    Unconfirmed,
    Renewal,
}

impl std::fmt::Display for WaitTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unconfirmed => {
                "Wait expired without a confirmed quiet probe. Preserve state and retry."
            }
            Self::Renewal => {
                "Credential renewal timed out. Preserve state and resume on the same device."
            }
        })
    }
}

impl std::error::Error for WaitTimeout {}

fn retry_delay(error: &Error) -> Option<Duration> {
    if let Some(f) = error.sign_in_failure()
        && f.kind == SignInFailureKind::TemporarilyUnavailable
    {
        return Some(f.retry_after.unwrap_or_default());
    }
    error.matrix_read_retry_delay()
}

#[derive(Default)]
struct Connection<'a> {
    announced: bool,
    failures: u32,
    deadline: Option<&'a RefreshDeadline>,
    last_quiet: Option<Value>,
}

impl Connection<'_> {
    fn poll_ms(&self) -> u32 {
        self.deadline.map_or(LONG_POLL_MS, |end| {
            end.end()
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(LONG_POLL_MS.into()))
                .as_millis() as u32
        })
    }

    fn finish_wait(&mut self) -> Result<Option<Value>> {
        self.last_quiet
            .take()
            .map(Some)
            .ok_or_else(|| WaitTimeout::Unconfirmed.into())
    }

    fn notify(
        &self,
        store: &mut Store,
        room: &str,
        quiet: &mut Option<Value>,
    ) -> Result<Option<Value>> {
        if self.deadline.is_some() {
            let result = store.wait_result(room, now())?;
            if result["wake"] == true {
                return Ok(Some(result));
            }
            *quiet = Some(result);
        } else {
            let count = store.wake(room, now())?;
            if count > 0 {
                emit(json!({"wake":true,"room_id":room,"count":count}))?;
            }
        }
        Ok(None)
    }

    // Returning drops the SDK client and SQLite handle before the process
    // lock is released. A new owner always reloads the durable session.
    async fn listen(
        &mut self,
        dir: &Path,
        rooms: &[String],
        peers: &[String],
        request: &File,
    ) -> Result<Option<Value>> {
        let id = Arc::new(Identity::load(dir, false)?);
        let did = id.did()?;
        let mut store = Store::open(dir)?;
        let (home, namespace, bound) = store.binding()?.ok_or("run_login_first")?;
        if did != bound {
            return Err("identity_changed".into());
        }
        let login = tokio::select! {
            result = discover(id, dir, &home, &namespace) => result?,
            _ = requested(request) => return Ok(None),
        };
        // Resume may rotate the MAS session. A foreground request waits until
        // the successor has been persisted before it can take the store.
        let login = match self.deadline {
            Some(rotation) => login.with_refresh_deadline(rotation.clone()),
            None => login,
        };
        let chat = login.resume(did).await?;
        let mut last_scan = None;
        loop {
            if foreground_pending(request)? {
                return Ok(None);
            }
            let started = Instant::now();
            let timeout = if last_scan.is_none() {
                0
            } else {
                self.poll_ms()
            };
            let Some(inbox) = chat.sync_inbox(timeout, rooms, requested(request)).await? else {
                return Ok(None);
            };
            let mut quiet = None;
            // Validate every requested binding before exposing any work. Reuse
            // the history ingestion filter without moving either history cursor.
            for (room, peer) in rooms.iter().zip(peers) {
                if foreground_pending(request)? {
                    return Ok(None);
                }
                validate_room(&chat, room, peer).await?;
                store.watch(room, peer)?;
                if let Some(page) = inbox.rooms.get(room) {
                    store.ingest(room, page, chat.user_id(), peer, false)?;
                }
            }
            if self.deadline.is_none() && !self.announced {
                emit(json!({"status":"listening"}))?;
                self.announced = true;
            }
            for room in rooms {
                if let Some(wake) = self.notify(&mut store, room, &mut quiet)? {
                    return Ok(Some(wake));
                }
            }
            // Reconcile even when /sync has already advanced (restart,
            // foreground sync, limited timeline or late room key). Live events
            // above reach the host without waiting for the history scan.
            if inbox.reconcile
                || last_scan.is_none_or(|t: Instant| t.elapsed() >= Duration::from_secs(30))
            {
                for (room, peer) in rooms.iter().zip(peers) {
                    if foreground_pending(request)? {
                        return Ok(None);
                    }
                    // An idle, caught-up room needs only /sync. A handoff or
                    // timeline gap still requires a fresh history frontier.
                    if last_scan.is_some() && !inbox.reconcile && !store.recovery_pending(room)? {
                        continue;
                    }
                    recover(&chat, &mut store, room, peer, || {
                        foreground_pending(request)
                    })
                    .await?;
                    if foreground_pending(request)? {
                        return Ok(None);
                    }
                    if let Some(wake) = self.notify(&mut store, room, &mut quiet)? {
                        return Ok(Some(wake));
                    }
                }
                last_scan = Some(Instant::now());
            }
            // This observation is complete. An idle poll or a foreground
            // handoff may outlast the budget before the next observation.
            self.last_quiet = quiet;
            self.failures = 0;
            // Protect against a server that repeatedly returns empty batches
            // immediately. This floor does not delay delivery of this batch.
            tokio::time::sleep_until(started + HANDOFF).await;
        }
    }
}

pub async fn run(
    dir: &Path,
    rooms: &[String],
    peers: &[String],
    max_wait: Option<Duration>,
) -> Result<Option<Value>> {
    let deadline = max_wait.map(|duration| RefreshDeadline::new(Instant::now() + duration));
    if rooms.is_empty()
        || rooms.len() != peers.len()
        || rooms.iter().collect::<HashSet<_>>().len() != rooms.len()
    {
        return Err("one_peer_per_distinct_room_required".into());
    }
    let mut listener = identity::lock_file(dir, "listener.lock")?;
    if !identity::try_exclusive(&listener)? {
        return Err(DetectorBusy.into());
    }
    // Diagnostic only. A stale PID never confers ownership.
    listener.set_len(0)?;
    writeln!(listener, "{}", std::process::id())?;
    let mut connection = Connection {
        deadline: deadline.as_ref(),
        ..Default::default()
    };
    let Some(deadline) = &deadline else {
        return detect(&mut connection, dir, rooms, peers).await;
    };
    {
        let detecting = detect(&mut connection, dir, rooms, peers);
        tokio::pin!(detecting);
        tokio::select! {
            biased;
            _ = tokio::time::sleep_until(deadline.end()) => (),
            result = &mut detecting => return result,
        }
        if deadline.in_flight() {
            // The token POST and whoami each have a 15-second transport
            // timeout. current() stops after saving the successor or on error.
            return detecting.await.map_err(|error| {
                if matches!(error.downcast_ref::<Error>(), Some(Error::Transport(e)) if e.is_timeout()) {
                    WaitTimeout::Renewal.into()
                } else {
                    error
                }
            });
        }
    }
    connection.finish_wait()
}

async fn detect(
    connection: &mut Connection<'_>,
    dir: &Path,
    rooms: &[String],
    peers: &[String],
) -> Result<Option<Value>> {
    let request = identity::lock_file(dir, "foreground.lock")?;

    loop {
        let state = identity::lock_file(dir, "process.lock")?;
        if foreground_pending(&request)? || !identity::try_exclusive(&state)? {
            sleep(HANDOFF).await;
            continue;
        }
        let result = connection.listen(dir, rooms, peers, &request).await;
        drop(state);
        match result {
            Ok(Some(wake)) => return Ok(Some(wake)),
            Ok(None) => continue,
            Err(error) => {
                if matches!(error.downcast_ref::<Error>(), Some(Error::DeadlineReached)) {
                    return connection.finish_wait();
                }
                connection.last_quiet = None;
                if connection
                    .deadline
                    .is_some_and(|end| Instant::now() >= end.end())
                {
                    return Err(error);
                }
                let Some(minimum) = error.downcast_ref::<Error>().and_then(retry_delay) else {
                    return Err(error);
                };
                let delay =
                    Duration::from_secs((1_u64 << connection.failures.min(5)).min(30)).max(minimum);
                connection.announced = false;
                connection.failures = connection.failures.saturating_add(1);
                eprintln!(
                    "{}",
                    json!({"status":"reconnecting","retry_ms":delay.as_millis()})
                );
                sleep(delay).await;
            }
        }
    }
}
