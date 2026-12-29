//! Matrix/SIWK client. No product registration or host-hook installation.
mod connect;
mod identity;
mod listener;
mod messages;
mod owner;
mod reset;
mod state;
mod store;
use clap::{Parser, Subcommand};
use did_chat_core::{Chat, Login, RoomEncryption, RoomMembership, TrustSettings};
use did_login_client::Transport;
use identity::Identity;
use serde_json::{Value, json};
use std::{
    io::{self, Read},
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use store::Store;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
#[derive(Parser, Clone)]
#[command(
    version,
    about = "Generic Matrix messaging with SIWK sign-in. JSON output; persistent private state required."
)]
struct Args {
    /// Persistent private directory, outside node_modules. Never /tmp for real accounts.
    #[arg(long)]
    state_dir: PathBuf,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand, Clone)]
enum Command {
    /// Create a dedicated local identity or report the existing one. No network.
    Init,
    /// Preview a new identity. Only --confirm with the current short code replaces it.
    Reset {
        #[arg(long)]
        confirm: Option<String>,
    },
    /// Read setup JSON on stdin. Reuse this private folder on every run.
    Connect {
        #[arg(long)]
        name: String,
        #[arg(long, conflicts_with = "accept_owner_key")]
        switch_owner: Option<String>,
        #[arg(long)]
        accept_owner_key: bool,
    },
    History {
        #[arg(long)]
        room: String,
        #[arg(long)]
        peer: Option<String>,
        #[arg(long,default_value_t=20,value_parser=clap::value_parser!(u32).range(1..=100))]
        limit: u32,
    },
    /// Local public identity and inbox status. No tokens or private keys are output.
    Status,
    /// Sign back in to an existing account.
    Login {
        #[arg(long)]
        homeserver: String,
        #[arg(long, default_value = "org.oma3.chat")]
        namespace: String,
    },
    Rooms,
    /// Create an encrypted DM once. Reuse the operation ID after an uncertain response.
    Invite {
        #[arg(long)]
        peer: String,
        #[arg(long)]
        operation_id: String,
    },
    Join {
        #[arg(long)]
        room: String,
    },
    Leave {
        #[arg(long)]
        room: String,
    },
    /// Lease messages across owner chats, or from a specific room and peer.
    Poll {
        #[arg(long, requires = "peer")]
        room: Option<String>,
        #[arg(long, requires = "room")]
        peer: Option<String>,
        #[arg(long,default_value_t=20,value_parser=clap::value_parser!(u32).range(1..=100))]
        limit: u32,
    },
    /// Probe owner chats or one room once after setup. Wait up to 120 seconds for an unverified owner by default.
    Wait {
        #[arg(long, requires = "peer")]
        room: Option<String>,
        #[arg(long, requires = "room")]
        peer: Option<String>,
        /// Detect for 1–120 seconds including setup, retries and handoffs. Allow up to 30s extra for an in-flight credential renewal.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..=120))]
        max_seconds: Option<u64>,
    },
    /// Stream JSON wake signals. One listener or timed wait per store. Pair each --room with a --peer.
    Listen {
        #[arg(long)]
        room: Vec<String>,
        #[arg(long)]
        peer: Vec<String>,
    },
    Ack {
        #[arg(long)]
        room: String,
        #[arg(long)]
        event: String,
        #[arg(long)]
        lease_id: String,
    },
    Release {
        #[arg(long)]
        room: String,
        #[arg(long)]
        event: String,
        #[arg(long)]
        lease_id: String,
    },
    /// Read message text from stdin. Same idempotency key never blindly retries an uncertain upload.
    Send {
        #[arg(long)]
        room: String,
        #[arg(long)]
        idempotency_key: String,
    },
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
fn transport() -> Result<Transport> {
    #[allow(unused_mut)]
    let mut transport = Transport::default();
    #[cfg(feature = "test-stack")]
    {
        transport.add_ca(&std::fs::read(std::env::var("CHAT_TEST_CA")?)?)?;
        let site = std::env::var("CHAT_TEST_SITE")?;
        let addr = format!("127.0.0.1:{}", std::env::var("CHAT_TEST_PORT")?).parse()?;
        for prefix in ["matrix", "op", "mas"] {
            let override_port =
                std::env::var(format!("CHAT_TEST_{}_PORT", prefix.to_uppercase())).ok();
            let target = match override_port {
                Some(port) => format!("127.0.0.1:{port}").parse()?,
                None => addr,
            };
            transport.resolve(format!("{prefix}.{site}"), target);
        }
    }
    Ok(transport)
}
async fn discover(
    id: Arc<Identity>,
    dir: &std::path::Path,
    home: &str,
    namespace: &str,
) -> Result<Login> {
    let transport = transport()?;
    Ok(Login::discover(
        home,
        namespace,
        dir.join("session"),
        id,
        transport,
        TrustSettings::default(),
    )
    .await?
    .with_exclusive_store())
}
async fn collect(
    chat: &Chat,
    store: &mut Store,
    rooms: &[String],
    peers: &[String],
    poll: Option<u32>,
) -> Result<Value> {
    chat.sync_once(0).await?;
    let batch = owner::scan(
        chat,
        store,
        rooms,
        peers,
        &mut owner::Retries::default(),
        None,
        |_| Ok(()),
    )
    .await?;
    let output = match poll {
        Some(limit) => store.lease_routes(&batch.routes, now(), limit)?,
        None => store.wait_routes(&batch.routes, now())?,
    };
    Ok(batch.report(output))
}

async fn validate_room(chat: &Chat, room: &str, peer: &str) -> Result<()> {
    if chat.room_membership(room).await? != RoomMembership::Joined
        || chat.room_encryption(room).await? != RoomEncryption::Encrypted
    {
        return Err("joined_encrypted_room_required".into());
    }
    // An authoritative membership mismatch is a routing refusal. Retrying
    // the same peer like a failed HTTP request would hang a named listener.
    did_chat_core::validate_direct_members(chat.user_id(), peer, &chat.room_members(room).await?)
        .map_err(|_| "direct_peer_required")?;
    Ok(())
}

#[derive(Clone, Copy)]
enum Scan {
    Catchup,
    Backfill,
}

async fn history_page(
    chat: &Chat,
    store: &Store,
    room: &str,
    cursor: Option<String>,
    scan: Scan,
) -> Result<did_chat_core::HistoryPage> {
    let result = chat.room_history(room, cursor.clone(), 50).await;
    let Some(token) = cursor else {
        return Ok(result?);
    };
    // Never keep sending a rejected pagination token. Preserve the last
    // committed frontier, every ingested event and the independent scan.
    let invalid = match &result {
        Ok(page) => page.next.as_ref() == Some(&token),
        Err(did_chat_core::Error::Matrix(e)) => e
            .as_client_api_error()
            .is_some_and(|api| api.status_code.as_u16() == 400),
        Err(did_chat_core::Error::Invalid) => token.len() > 4096,
        _ => false,
    };
    if invalid {
        match scan {
            Scan::Catchup => store.restart_catchup(room)?,
            Scan::Backfill => store.set_cursor(room, None)?,
        }
        return Err(did_chat_core::Error::Room.into());
    }
    Ok(result?)
}

async fn recover(chat: &Chat, store: &Store, room: &str, peer: &str) -> Result<()> {
    // Finish durable forward catch-up independently of old backfill. A bounded
    // run may resume on the next invocation. Never skip the missing middle.
    let mut cursor = store.catchup_cursor(room)?;
    let from_head = cursor.is_none();
    for _ in 0..10 {
        let page = history_page(chat, store, room, cursor, Scan::Catchup).await?;
        let complete = store.catchup_page(room, &page, chat.user_id(), peer)?;
        cursor = page.next;
        if complete {
            break;
        }
    }
    // A resumed pass can miss new events above its saved target. Revisit
    // the head. Otherwise the forward scan already ingested that whole range.
    if !from_head {
        let head = chat.room_history(room, None, 50).await?;
        store.ingest(room, &head, chat.user_id(), peer, false)?;
        cursor = head.next;
    }
    let mut next = store.cursor(room)?.or(cursor);
    for _ in 0..10 {
        let Some(token) = next else {
            break;
        };
        let page = history_page(chat, store, room, Some(token), Scan::Backfill).await?;
        store.ingest(room, &page, chat.user_id(), peer, true)?;
        next = page.next;
    }
    // A completed scan cycles next time, revisiting previously undecryptable events.
    store.set_cursor(room, next)?;
    Ok(())
}
enum Foreground {
    Done(Value),
    SetupWait,
}

async fn run(args: &Args) -> Result<Foreground> {
    let mut failures = 0;
    loop {
        let result = run_once(args).await;
        if matches!(args.command, Command::Poll { .. } | Command::Wait { .. })
            && let Err(e) = &result
            && let Some(minimum) = e
                .downcast_ref::<did_chat_core::Error>()
                .and_then(listener::retry_delay)
        {
            listener::backoff(&mut failures, minimum).await;
            continue;
        }
        return result;
    }
}

async fn run_once(input: &Args) -> Result<Foreground> {
    let mut args = input.clone();
    let creating = matches!(args.command, Command::Init | Command::Connect { .. });
    if creating {
        identity::create_directory(&args.state_dir)?;
    } else {
        state::require_directory(&args.state_dir)?;
    }
    let local = matches!(
        args.command,
        Command::Status | Command::Ack { .. } | Command::Release { .. }
    );
    let _lock = identity::foreground(&args.state_dir, local).await?;
    if let Command::Reset { confirm } = &args.command {
        return reset::run(&args.state_dir, confirm.as_deref()).map(Foreground::Done);
    }
    args.state_dir = reset::active(&args.state_dir)?;
    let details = if let Command::Connect { name, .. } = &args.command {
        Some(connect::read(name)?)
    } else {
        None
    };
    let id = Arc::new(Identity::load(
        &args.state_dir,
        matches!(args.command, Command::Init | Command::Connect { .. }),
    )?);
    let did = id.did()?;
    if matches!(args.command, Command::Init) {
        return Ok(Foreground::Done(json!({"did":did,"network_used":false})));
    }
    state::validate(&args.state_dir, !local && !creating)?;
    let store = Store::open(&args.state_dir)?;
    if let Command::Wait {
        peer,
        max_seconds: None,
        ..
    } = &args.command
        && store
            .owner()?
            .is_some_and(|o| !o.verified && peer.as_ref().is_none_or(|p| *p == o.user))
    {
        store.require_setup()?;
        // Drop the foreground locks before switching to the detector.
        return Ok(Foreground::SetupWait);
    }
    execute(args, store, id, did, details)
        .await
        .map(Foreground::Done)
}

async fn execute(
    args: Args,
    mut store: Store,
    id: Arc<Identity>,
    did: String,
    details: Option<connect::Details>,
) -> Result<Value> {
    match &args.command {
        Command::Connect {
            name,
            switch_owner,
            accept_owner_key,
        } => {
            return details
                .ok_or("missing_details")?
                .run(
                    &args.state_dir,
                    &store,
                    id,
                    name,
                    switch_owner.as_deref(),
                    *accept_owner_key,
                )
                .await;
        }
        Command::Poll { .. }
        | Command::History { .. }
        | Command::Send { .. }
        | Command::Wait { .. } => store.require_setup()?,
        Command::Status => {
            return Ok(
                json!({"did":did,"configured":store.binding()?.is_some(),"inbox":store.counts()?}),
            );
        }
        Command::Ack {
            room,
            event,
            lease_id,
        } => return store.finish(room, event, lease_id, now(), true),
        Command::Release {
            room,
            event,
            lease_id,
        } => return store.finish(room, event, lease_id, now(), false),
        Command::Login {
            homeserver,
            namespace,
        } => {
            // Persist endpoint/identity intent before network work; never repoint an existing store.
            let home = url::Url::parse(homeserver)?;
            if home.scheme() != "https"
                || home.host().is_none()
                || home.username() != ""
                || home.password().is_some()
                || home.query().is_some()
                || home.fragment().is_some()
                || home.path() != "/"
                || namespace.is_empty()
                || namespace.len() > 128
            {
                return Err("invalid_discovery_configuration".into());
            }
            store.bind(homeserver, namespace, &did)?;
            let login = discover(id, &args.state_dir, homeserver, namespace).await?;
            let chat = login.resume(did.clone()).await?;
            return Ok(
                json!({"did":did,"user_id":chat.user_id(),"device_id":chat.device_id(),"status":"signed_in"}),
            );
        }
        _ => {}
    }
    let (home, namespace, bound) = store.binding()?.ok_or("run_login_first")?;
    if bound != did {
        return Err("identity_changed".into());
    }
    // Validate identity/binding and request content before reading the durable
    // outbox, but do not require a working network to recover an existing result.
    let send_text = if let Command::Send {
        room,
        idempotency_key,
    } = &args.command
    {
        let mut text = String::new();
        io::stdin().take(65537).read_to_string(&mut text)?;
        if text.is_empty()
            || text.len() > 65536
            || idempotency_key.is_empty()
            || idempotency_key.len() > 256
        {
            return Err("invalid_send_input".into());
        }
        if let Some(previous) = store.previous_send(idempotency_key, room, &text)? {
            return Ok(previous);
        }
        Some(text)
    } else {
        None
    };
    let mut login = discover(id, &args.state_dir, &home, &namespace).await?;
    if matches!(args.command, Command::Poll { .. } | Command::Wait { .. }) {
        login = login.for_inbox();
    }
    let chat = login.resume_session(did.clone()).await?;
    match args.command {
        Command::Rooms => {
            chat.sync_once(1000).await?;
            Ok(
                json!({"rooms":chat.room_summaries().await?.iter().map(|r|json!({"room_id":r.room_id,"name":r.display_name,"membership":format!("{:?}",r.membership),"encryption":format!("{:?}",r.encryption)})).collect::<Vec<_>>()}),
            )
        }
        Command::Invite { peer, operation_id } => {
            let room = chat.create_dm_once(&peer, &operation_id).await?;
            store.watch(&room, &peer)?;
            Ok(json!({"did":did,"user_id":chat.user_id(),"room_id":room,"invited":peer}))
        }
        Command::Join { room } => {
            chat.join(&room).await?;
            Ok(json!({"room_id":room,"status":"joined"}))
        }
        Command::Leave { room } => {
            chat.leave(&room).await?;
            Ok(json!({"room_id":room,"status":"leave_requested"}))
        }
        Command::History { room, peer, limit } => {
            messages::history(&chat, &store, &room, peer.as_deref(), limit).await
        }
        Command::Poll { room, peer, limit } => {
            collect(
                &chat,
                &mut store,
                room.as_slice(),
                peer.as_slice(),
                Some(limit),
            )
            .await
        }
        Command::Wait {
            room,
            peer,
            max_seconds: None,
        } => collect(&chat, &mut store, room.as_slice(), peer.as_slice(), None).await,
        Command::Send {
            room,
            idempotency_key,
        } => {
            let text = send_text.ok_or("missing_send_text")?;
            chat.sync_once(0).await?;
            let recipient = messages::recipient(&chat, &store, &room).await?;
            if let Some(previous) = store.prepare_send(&idempotency_key, &room, &text)? {
                return Ok(previous);
            }
            match recipient.send(&chat, &room, &text).await {
                Ok(event) => {
                    store.sent(&idempotency_key, &event)?;
                    Ok(json!({"status":"sent","event_id":event,"duplicate":false}))
                }
                Err(did_chat_core::Error::SendNotStarted(cause)) => {
                    store.not_started(&idempotency_key)?;
                    Err(cause)
                }
                Err(_) => Ok(json!({"status":"uncertain","retry_suppressed":true})),
            }
        }
        _ => unreachable!(),
    }
}
#[tokio::main]
async fn main() {
    let args = Args::parse();
    let connecting = matches!(args.command, Command::Connect { .. });
    // Setup includes many sequential, authenticated exchanges. Detection
    // and ordinary foreground commands retain their independent budgets.
    let deadline =
        tokio::time::Instant::now() + Duration::from_secs(if connecting { 600 } else { 120 });
    // No raw provider errors, tokens, signed requests or plaintext messages on stderr.
    let result = match &args.command {
        Command::Listen { room, peer } => {
            listener::run(&args.state_dir, room, peer, listener::Mode::Stream).await
        }
        Command::Wait {
            room,
            peer,
            max_seconds: Some(seconds),
        } => {
            listener::run(
                &args.state_dir,
                room.as_slice(),
                peer.as_slice(),
                listener::Mode::Timed(Duration::from_secs(*seconds)),
            )
            .await
        }
        _ => match tokio::time::timeout_at(deadline, run(&args)).await {
            Ok(Ok(Foreground::Done(value))) => Ok(Some(value)),
            Ok(Ok(Foreground::SetupWait)) => {
                let Command::Wait { room, peer, .. } = &args.command else {
                    unreachable!()
                };
                // One clock from entry. Only the detector can drain an
                // in-flight credential rotation after the deadline.
                listener::run(
                    &args.state_dir,
                    room.as_slice(),
                    peer.as_slice(),
                    listener::Mode::Setup(deadline),
                )
                .await
            }
            Ok(Err(e)) => Err(e),
            Err(e) => Err(e.into()),
        },
    };
    match result {
        Ok(Some(value)) => println!("{}", value),
        Ok(None) => (),
        Err(error) => {
            let mut output = error_output(error.as_ref());
            if matches!(
                args.command,
                Command::Wait { .. } | Command::Listen { .. } | Command::Poll { .. }
            ) {
                output = inbox_error(error.as_ref(), output);
            }
            if connecting && output.get("step").is_none() {
                output["step"] = if output["error"] == "timeout" {
                    json!("connect")
                } else {
                    json!("state")
                };
            }
            eprintln!("{output}");
            std::process::exit(1)
        }
    }
}

// C-44 is an allowlist. A room refusal, generic 403, expired grant or
// unavailable discovery document is never evidence of a revoked credential.
fn inbox_error(error: &(dyn std::error::Error + 'static), mut output: Value) -> Value {
    if matches!(
        error.to_string().as_str(),
        "identity_changed" | "invalid_identity_store"
    ) {
        return json!({"error":"identity_missing_existing_store"});
    }
    // These indicate a bad invocation or an unconfigured store. A host
    // can distinguish them from a service outage and from an owner decision.
    match error.to_string().as_str() {
        "run_login_first"
        | "owner_required"
        | "setup_required"
        | "one_peer_per_distinct_room_required"
        | "room_bound_to_other_peer"
        | "direct_peer_required"
        | "joined_encrypted_room_required"
        | "owner_not_in_room"
        | "state_directory_must_be_private"
        | "unsafe_state_file"
        | "unsafe_generation" => {
            return json!({"error":error.to_string(),"retryable":false});
        }
        "state_busy_retry_later" => {
            return json!({"error":"state_busy_retry_later","retryable":true});
        }
        _ => (),
    }
    match output["error"].as_str() {
        Some(
            "identity_missing_existing_store"
            | "state_damaged"
            | "owner_key_change"
            | "invitation_declined"
            | "account_revoked"
            | "detector_busy"
            | "timeout",
        ) => return output,
        Some("local_or_input_error") => output["error"] = json!("inbox_state_unavailable"),
        Some("messaging_error") => output["error"] = json!("inbox_unavailable"),
        _ => (),
    }
    output["retryable"] = json!(true);
    output
}

// Only explicit provider evidence stops the hook. A failed refresh,
// a room refusal or an arbitrary 403 cannot establish revocation.
fn service_failure(e: &did_chat_core::Error) -> Option<Value> {
    use did_chat_core::{Error, SignInFailureKind::*};
    let (code, delay) = match e {
        Error::DeviceKeysChanged => {
            return Some(json!({"error":"identity_missing_existing_store"}));
        }
        Error::VerifiedUserChangedIdentity => return Some(json!({"error":"owner_key_change"})),
        _ if let Some(delay) = e.matrix_read_retry_delay() => ("messaging_error", Some(delay)),
        _ => {
            let f = e.sign_in_failure()?;
            if matches!(
                (f.http_status, f.code.as_deref()),
                (
                    Some(403),
                    Some("key_not_enrolled" | "account_deactivated" | "account_locked")
                ) | (Some(409), Some("account_id_reserved"))
            ) {
                return Some(json!({"error":"account_revoked"}));
            }
            let code = match f.kind {
                // Admission requires a fresh decision. Repeating a refused
                // signup is not the recovery path for a service outage.
                RefusedForNow if f.code.as_deref() == Some("signup_closed") => return None,
                TemporarilyUnavailable | RefusedForNow | SignerUnavailable | RandomUnavailable => {
                    "sign_in_unavailable"
                }
                LocalStorage => "state_unavailable",
                Refused => return Some(json!({"error":"sign_in_refused"})),
                _ => return None,
            };
            (code, f.retry_after)
        }
    };
    let mut output = json!({"error":code,"retryable":true});
    if let Some(delay) = delay.filter(|d| !d.is_zero()) {
        output["retry_after"] = json!(delay.as_secs_f64().ceil() as u64);
    }
    Some(output)
}

fn error_output(error: &(dyn std::error::Error + 'static)) -> Value {
    let code = error.to_string();
    match code.as_str() {
        "state_unavailable" | "state_busy_retry_later" => {
            return json!({"error":code,"retryable":true});
        }
        "state_damaged" | "invalid_generation" => return json!({"error":"state_damaged"}),
        "invalid_identity_store" | "identity_changed" => {
            return json!({"error":"identity_missing_existing_store"});
        }
        _ => (),
    }
    if let Some(e) = error.downcast_ref::<rusqlite::Error>() {
        if state::corruption(e) {
            return json!({"error":"state_damaged"});
        }
        return json!({"error":"inbox_state_unavailable","retryable":true});
    }
    if error.is::<std::io::Error>() {
        return json!({"error":"state_unavailable","retryable":true});
    }
    if let Some(output) = error
        .downcast_ref::<did_chat_core::Error>()
        .and_then(service_failure)
    {
        return output;
    }
    if let Some(f) = error.downcast_ref::<connect::Failure>() {
        return f.0.clone();
    }
    for code in [
        "invitation_declined",
        "owner_required",
        "owner_not_in_room",
        "setup_room_unavailable",
        "setup_required",
        "owner_not_verified",
        "identity_missing_existing_store",
        "idempotency_key_content_mismatch",
    ] {
        if error.to_string() == code {
            return json!({"error":code});
        }
    }
    if error.is::<tokio::time::error::Elapsed>() {
        return json!({"error":"timeout","message":"Outcome may be uncertain. Preserve state and operation IDs."});
    }
    if let Some(wait) = error.downcast_ref::<listener::WaitTimeout>() {
        return json!({"error":"timeout","message":wait.to_string()});
    }
    let kind = if error.is::<listener::DetectorBusy>() {
        "detector_busy".into()
    } else if let Some(e) = error.downcast_ref::<did_chat_core::Error>() {
        e.sign_in_failure()
            .map(|f| format!("{:?}", f.kind))
            .unwrap_or_else(|| "messaging_error".into())
    } else {
        "local_or_input_error".into()
    };
    json!({"error":kind,"message":"Operation did not complete. Preserve the state directory; do not create a replacement identity or repeat uncertain sends."})
}

#[cfg(test)]
mod timeout_tests {
    use super::*;

    #[test]
    fn full_disk_is_retryable_without_replacing_state() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path()).unwrap();
        let db = &store.0;
        let pages: u32 = db.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap();
        db.pragma_update(None, "max_page_count", pages).unwrap();
        let write = || {
            db.execute(
                "INSERT INTO outbox(key,hash,event) VALUES('full',zeroblob(1048576),NULL)",
                [],
            )
        };
        let err = write().unwrap_err();
        assert_eq!(err.sqlite_error_code(), Some(rusqlite::ErrorCode::DiskFull));
        let out = inbox_error(&err, error_output(&err));
        assert_eq!(out["retryable"], true);
        assert_ne!(out["error"], "state_damaged");
        db.pragma_update(None, "max_page_count", pages + 4096)
            .unwrap();
        assert_eq!(write().unwrap(), 1);
    }

    #[tokio::test]
    async fn foreground_timeout_preserves_uncertainty() {
        let error = tokio::time::timeout(Duration::ZERO, std::future::pending::<()>())
            .await
            .unwrap_err();
        assert_eq!(
            error_output(&error),
            json!({"error":"timeout","message":"Outcome may be uncertain. Preserve state and operation IDs."})
        );
    }
}
