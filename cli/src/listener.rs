//! A foreground, host-supervised Matrix sync loop. No network listener,
//! shell callbacks or credential-bearing IPC. One SDK owner per store.
use crate::{Identity, Result, Store, discover, identity, now, recover, validate_room};
use did_chat_core::{Error, SignInFailureKind};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::File,
    io::{self, Write},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::sleep;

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

fn notify(store: &mut Store, room: &str) -> Result<()> {
    let count = store.wake(room, now())?;
    if count > 0 {
        emit(json!({"wake":true,"room_id":room,"count":count}))?;
    }
    Ok(())
}

fn retry_delay(error: &Error) -> Option<Duration> {
    if let Some(f) = error.sign_in_failure()
        && f.kind == SignInFailureKind::TemporarilyUnavailable
    {
        return Some(f.retry_after.unwrap_or_default());
    }
    error.matrix_read_retry_delay()
}

#[derive(Default)]
struct Connection {
    announced: bool,
    failures: u32,
}

impl Connection {
    // Returning drops the SDK client and SQLite handle before the process
    // lock is released. A new owner always reloads the durable session.
    async fn listen(
        &mut self,
        dir: &Path,
        rooms: &[String],
        peers: &[String],
        request: &File,
    ) -> Result<()> {
        let id = Arc::new(Identity::load(dir, false)?);
        let did = id.did()?;
        let mut store = Store::open(dir)?;
        let (home, namespace, bound) = store.binding()?.ok_or("run_login_first")?;
        if did != bound {
            return Err("identity_changed".into());
        }
        let chat = discover(id, dir, &home, &namespace)
            .await?
            .resume(did)
            .await?;
        let mut last_scan = None;
        loop {
            if foreground_pending(request)? {
                return Ok(());
            }
            let started = Instant::now();
            let timeout = if last_scan.is_none() { 0 } else { LONG_POLL_MS };
            let Some(inbox) = chat.sync_inbox(timeout, rooms, requested(request)).await? else {
                return Ok(());
            };
            // Validate every requested binding before exposing any work. Reuse
            // the history ingestion filter without moving either history cursor.
            for (room, peer) in rooms.iter().zip(peers) {
                if foreground_pending(request)? {
                    return Ok(());
                }
                validate_room(&chat, room, peer).await?;
                store.watch(room, peer)?;
                if let Some(page) = inbox.rooms.get(room) {
                    store.ingest(room, page, chat.user_id(), peer, false)?;
                }
            }
            if !self.announced {
                emit(json!({"status":"listening"}))?;
                self.announced = true;
            }
            for room in rooms {
                notify(&mut store, room)?;
            }
            // Reconcile even when /sync has already advanced (restart,
            // foreground sync, limited timeline or late room key). Live events
            // above reach the host without waiting for the history scan.
            if inbox.reconcile
                || last_scan.is_none_or(|t: Instant| t.elapsed() >= Duration::from_secs(30))
            {
                for (room, peer) in rooms.iter().zip(peers) {
                    if foreground_pending(request)? {
                        return Ok(());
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
                    notify(&mut store, room)?;
                }
                last_scan = Some(Instant::now());
            }
            self.failures = 0;
            // Protect against a server that repeatedly returns empty batches
            // immediately. This floor does not delay delivery of this batch.
            if started.elapsed() < HANDOFF {
                sleep(HANDOFF).await;
            }
        }
    }
}

pub async fn run(dir: &Path, rooms: &[String], peers: &[String]) -> Result<()> {
    if rooms.is_empty()
        || rooms.len() != peers.len()
        || rooms.iter().collect::<HashSet<_>>().len() != rooms.len()
    {
        return Err("one_peer_per_distinct_room_required".into());
    }
    let listener = identity::lock_file(dir, "listener.lock")?;
    if !identity::try_exclusive(&listener)? {
        return Err("listener_already_running".into());
    }
    let request = identity::lock_file(dir, "foreground.lock")?;
    let mut connection = Connection::default();
    loop {
        let state = identity::lock_file(dir, "process.lock")?;
        if foreground_pending(&request)? || !identity::try_exclusive(&state)? {
            sleep(HANDOFF).await;
            continue;
        }
        let result = connection.listen(dir, rooms, peers, &request).await;
        drop(state);
        if let Err(error) = result {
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
