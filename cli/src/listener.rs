//! A foreground, host-supervised Matrix sync loop. No network listener,
//! shell callbacks or credential-bearing IPC. One SDK owner per store.
use crate::{Identity, Result, Store, discover, identity, now};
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
    if !identity::try_shared(request)? {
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

pub(crate) async fn backoff(failures: &mut u32, minimum: Duration) {
    let delay = Duration::from_secs((1_u64 << (*failures).min(5)).min(30)).max(minimum);
    *failures = failures.saturating_add(1);
    eprintln!(
        "{}",
        json!({"status":"reconnecting","retry_ms":delay.as_millis()})
    );
    sleep(delay).await;
}

pub(crate) fn retry_delay(error: &Error) -> Option<Duration> {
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
    retries: crate::owner::Retries,
    until_verified: bool,
    failures: u32,
    deadline: Option<&'a RefreshDeadline>,
    last_quiet: Option<Value>,
    observed: Option<Value>,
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
        self.observed
            .take()
            .or_else(|| self.last_quiet.take())
            .map(Some)
            .ok_or_else(|| WaitTimeout::Unconfirmed.into())
    }

    // Returning drops the SDK client and SQLite handle before the process
    // lock is released. A new owner always reloads the durable session.
    async fn listen(
        &mut self,
        dir: &Path,
        rooms: &[String],
        peers: &[String],
        request: &File,
        rotation: &RefreshDeadline,
    ) -> Result<Option<Value>> {
        let id = Arc::new(Identity::load(dir, false)?);
        let did = id.did()?;
        crate::state::validate(dir, true)?;
        let store = Store::open(dir)?;
        store.require_setup()?;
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
        let login = login.with_refresh_deadline(rotation.clone());
        let chat = login.for_inbox().resume_session(did).await?;
        let mut last_scan = None;
        let mut previous = HashSet::new();
        let mut last_wall = now();
        loop {
            if foreground_pending(request)? {
                return Ok(None);
            }
            let started = Instant::now();
            let timeout = if last_scan.is_none() {
                0
            } else {
                self.retries.timeout(self.poll_ms())
            };
            let Some(inbox) = chat.sync_inbox(timeout, rooms, requested(request)).await? else {
                return Ok(None);
            };
            // A listener may outlive a backwards clock correction without
            // reopening the store.
            let wall = now();
            if wall < last_wall {
                store.bound_timers(wall)?;
            }
            last_wall = wall;
            let periodic =
                last_scan.is_none_or(|t: Instant| t.elapsed() >= Duration::from_secs(30));
            let streaming = self.deadline.is_none();
            // The scheduled hook can be the first command to see the
            // invitation accepted. Give it the same bounded probe as a
            // plain setup wait, without shortening its requested deadline.
            let verifying = !streaming
                && store
                    .owner()?
                    .is_some_and(|o| !o.verified && (peers.is_empty() || peers.contains(&o.user)));
            let updates = crate::owner::Updates {
                inbox: &inbox,
                previous: &previous,
                periodic,
                setup: verifying,
            };
            let mut total = 0;
            let batch = crate::owner::scan(
                &chat,
                &store,
                rooms,
                peers,
                &mut self.retries,
                Some(updates),
                |progress| {
                    let crate::owner::Progress::Checked(route, partial) = progress else {
                        if streaming && !self.announced {
                            emit(json!({"status":"listening"}))?;
                            self.announced = true;
                        }
                        return Ok(());
                    };
                    if let Some(route) = route {
                        if streaming {
                            let count = store.wake(&route.room, now())?;
                            if count > 0 {
                                emit(json!({"wake":true,"room_id":route.room,"count":count}))?;
                            }
                        } else {
                            let mut signal =
                                store.wait_routes(std::slice::from_ref(route), now())?;
                            if signal["wake"] == true {
                                total += signal["count"].as_i64().unwrap_or_default();
                                signal["count"] = json!(total);
                                self.observed = Some(signal);
                            }
                        }
                    }
                    if let Some(signal) = self.observed.take() {
                        self.observed = Some(partial.report(signal));
                    }
                    Ok(())
                },
            )
            .await?;
            if periodic || inbox.reconcile {
                last_scan = Some(Instant::now());
            }
            if !streaming {
                let result =
                    store.with_progress(&batch.routes, json!({"wake":total>0,"count":total}))?;
                if total > 0 {
                    return Ok(Some(batch.report(result)));
                }
                self.last_quiet = Some(batch.report(result));
            }
            if verifying {
                // The head probe never advanced a durable cursor. Reconcile
                // every route if this timed invocation keeps listening.
                previous.clear();
            } else {
                previous = batch.routes.into_iter().map(|r| r.room).collect();
            }
            // A plain setup wait can finish quietly once verification is
            // complete. Explicitly timed waits continue until work or expiry.
            if self.until_verified && store.owner()?.is_some_and(|o| o.verified) {
                return self.finish_wait();
            }
            self.failures = 0;
            // Protect against a server that repeatedly returns empty batches
            // immediately. This floor does not delay delivery of this batch.
            tokio::time::sleep_until(started + HANDOFF).await;
        }
    }
}

pub enum Mode {
    Stream,
    Setup(Instant),
    Timed(Duration),
}

pub async fn run(
    dir: &Path,
    rooms: &[String],
    peers: &[String],
    mode: Mode,
) -> Result<Option<Value>> {
    let deadline = match mode {
        Mode::Stream => None,
        Mode::Setup(end) => Some(RefreshDeadline::new(end)),
        Mode::Timed(duration) => Some(RefreshDeadline::new(Instant::now() + duration)),
    };
    if rooms.len() != peers.len() || rooms.iter().collect::<HashSet<_>>().len() != rooms.len() {
        return Err("one_peer_per_distinct_room_required".into());
    }
    crate::state::require_directory(dir)?;
    let mut listener = identity::lock_file(dir, "listener.lock")?;
    if !identity::try_exclusive(&listener)? {
        return Err(DetectorBusy.into());
    }
    // Diagnostic only. A stale PID never confers ownership.
    listener.set_len(0)?;
    writeln!(listener, "{}", std::process::id())?;
    let mut connection = Connection {
        deadline: deadline.as_ref(),
        until_verified: matches!(mode, Mode::Setup(_)),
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
        // Declare before state so cancellation also drops process.lock first.
        let mut renewing = None;
        let state = identity::lock_file(dir, "process.lock")?;
        if foreground_pending(&request)? || !identity::try_exclusive(&state)? {
            sleep(HANDOFF).await;
            continue;
        }
        let active = crate::reset::active(dir)?;
        // Stream mode also tracks in-flight grants, even without a wait
        // deadline. Cancellation drops all room futures before the file lock.
        let rotation = connection.deadline.cloned().unwrap_or_else(|| {
            RefreshDeadline::new(Instant::now() + Duration::from_secs(u32::MAX.into()))
        });
        let result = {
            let listening = connection.listen(&active, rooms, peers, &request, &rotation);
            tokio::pin!(listening);
            loop {
                tokio::select! {
                    result=&mut listening=>break result,
                    _=sleep(HANDOFF)=>{
                        if identity::try_exclusive(&request)? {
                            request.unlock()?;
                            continue;
                        }
                        if rotation.in_flight(){
                            // Keep the handoff budget through client teardown.
                            let renewal=identity::lock_file(dir,"renewal.lock")?;
                            renewal.lock()?;
                            renewing = Some(renewal);
                            tokio::select!{
                                result=&mut listening=>break result,
                                _=async{while rotation.in_flight(){sleep(HANDOFF).await;}}=>()
                            }
                        }
                        if !identity::try_shared(&request)? {
                            break Ok(None);
                        }
                        // Pause this future at an await boundary. A shared
                        // request can only touch client.sqlite. Keep the SDK
                        // session and the progress of discovery, sync and key
                        // checks. Our shared lock excludes a full handoff.
                        let local=identity::lock_file(dir,"local.lock")?;
                        state.unlock()?;
                        drop(renewing.take());
                        while !identity::try_exclusive(&local)? {sleep(HANDOFF).await;}
                        state.lock()?;
                        request.unlock()?;
                    }
                }
            }
        };
        drop(state);
        drop(renewing);
        match result {
            Ok(Some(wake)) => return Ok(Some(wake)),
            Ok(None) if connection.observed.is_some() => return connection.finish_wait(),
            Ok(None) => continue,
            Err(error) => {
                if matches!(error.downcast_ref::<Error>(), Some(Error::DeadlineReached)) {
                    return connection.finish_wait();
                }
                connection.observed = None;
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
                connection.announced = false;
                backoff(&mut connection.failures, minimum).await;
            }
        }
    }
}
