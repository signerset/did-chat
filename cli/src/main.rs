//! Matrix/SIWK client. No product registration or host-hook installation.
mod identity;
mod listener;
mod store;
mod verification;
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
#[derive(Parser)]
#[command(
    name = "key-chat",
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
#[derive(Subcommand)]
enum Command {
    /// Create a dedicated local identity or report the existing one. No network.
    Init,
    /// Local public identity and inbox status. No tokens or private keys are output.
    Status,
    /// Bind trusted discovery and sign in. Signup is explicit and operator admission still applies.
    Login {
        #[arg(long)]
        homeserver: String,
        #[arg(long, default_value = "org.oma3.chat")]
        namespace: String,
        #[arg(long)]
        signup: bool,
    },
    /// Initialize cross-signing, never reset existing cross-signing.
    Bootstrap,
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
    /// Download encrypted history and lease messages from this exact peer. Reading is not acknowledgement.
    Poll {
        #[arg(long)]
        room: String,
        #[arg(long)]
        peer: String,
        #[arg(long,default_value_t=20,value_parser=clap::value_parser!(u32).range(1..=100))]
        limit: u32,
    },
    /// Probe once, or wait for eligible work in an independent worker. Never leases or acknowledges.
    Wait {
        #[arg(long)]
        room: String,
        #[arg(long)]
        peer: String,
        /// Detect for 1–120 seconds including setup, retries and handoffs. Allow up to 30s extra for an in-flight credential renewal.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..=120))]
        max_seconds: Option<u64>,
    },
    /// Stream JSON wake signals. One listener or timed wait per store. Pair each --room with a --peer.
    Listen {
        #[arg(long, required = true)]
        room: Vec<String>,
        #[arg(long, required = true)]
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
    /// Keep this process open throughout SAS verification. JSON-lines output;
    /// explicit action lines on stdin, never automatic human confirmation.
    Verify {
        #[arg(long)]
        peer: String,
        #[arg(long)]
        device: Option<String>,
    },
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
async fn discover(
    id: Arc<Identity>,
    dir: &std::path::Path,
    home: &str,
    namespace: &str,
) -> Result<Login> {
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
    Ok(Login::discover(
        home,
        namespace,
        dir.join("session"),
        id,
        transport,
        TrustSettings::default(),
    )
    .await?)
}
async fn collect(chat: &Chat, store: &mut Store, room: &str, peer: &str) -> Result<()> {
    chat.sync_once(0).await?;
    validate_room(chat, room, peer).await?;
    store.watch(room, peer)?;
    recover(chat, store, room, peer, || Ok(false)).await
}

async fn validate_room(chat: &Chat, room: &str, peer: &str) -> Result<()> {
    if chat.room_membership(room).await? != RoomMembership::Joined
        || chat.room_encryption(room).await? != RoomEncryption::Encrypted
    {
        return Err("joined_encrypted_room_required".into());
    }
    did_chat_core::validate_direct_members(chat.user_id(), peer, &chat.room_members(room).await?)?;
    Ok(())
}

async fn recover(
    chat: &Chat,
    store: &mut Store,
    room: &str,
    peer: &str,
    handoff: impl Fn() -> Result<bool>,
) -> Result<()> {
    // Finish durable forward catch-up independently of old backfill. A bounded
    // run may resume on the next invocation; never jump past the missing middle.
    for _ in 0..10 {
        if handoff()? {
            return Ok(());
        }
        let cursor = store.catchup_cursor(room)?;
        let page = chat.room_history(room, cursor.clone(), 50).await?;
        if cursor.is_some() && page.next == cursor {
            return Err("history_cursor_did_not_advance".into());
        }
        if store.catchup_page(room, &page, chat.user_id(), peer)? {
            break;
        }
    }
    if handoff()? {
        return Ok(());
    }
    let head = chat.room_history(room, None, 50).await?;
    let cursor = store.cursor(room)?;
    store.ingest(room, &head, chat.user_id(), peer, false)?;
    let mut next = cursor.or(head.next);
    for _ in 0..10 {
        let Some(token) = next else { break };
        if handoff()? {
            return Ok(());
        }
        let page = chat.room_history(room, Some(token.clone()), 50).await?;
        if page.next.as_deref() == Some(&token) {
            return Err("history_cursor_did_not_advance".into());
        }
        next = page.next.clone();
        store.ingest(room, &page, chat.user_id(), peer, true)?;
    }
    // A completed scan cycles next time, revisiting previously undecryptable events.
    store.set_cursor(room, next)?;
    Ok(())
}
async fn run(args: Args) -> Result<Value> {
    let _lock = identity::foreground(&args.state_dir).await?;
    let id = Arc::new(Identity::load(
        &args.state_dir,
        matches!(args.command, Command::Init),
    )?);
    let did = id.did()?;
    if matches!(args.command, Command::Init) {
        return Ok(json!({"did":did,"network_used":false}));
    }
    let mut store = Store::open(&args.state_dir)?;
    match &args.command {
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
            signup,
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
            let chat = if *signup {
                login.sign_up(None, Some("Key Chat CLI"), None).await?
            } else {
                login.resume(did.clone()).await?
            };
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
    let chat = discover(id, &args.state_dir, &home, &namespace)
        .await?
        .resume(did.clone())
        .await?;
    match args.command {
        Command::Bootstrap => {
            chat.bootstrap_cross_signing().await?;
            Ok(json!({"status":"cross_signing_initialized"}))
        }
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
        Command::Poll { room, peer, limit } => {
            collect(&chat, &mut store, &room, &peer).await?;
            let mut v = store.lease(&room, now(), limit)?;
            v["catchup_pending"] = json!(store.catchup_cursor(&room)?.is_some());
            v["backfill_pending"] = json!(store.cursor(&room)?.is_some());
            Ok(v)
        }
        Command::Wait {
            room,
            peer,
            max_seconds: None,
        } => {
            collect(&chat, &mut store, &room, &peer).await?;
            store.wait_result(&room, now())
        }
        Command::Send {
            room,
            idempotency_key,
        } => {
            let text = send_text.ok_or("missing_send_text")?;
            let peer = store.peer(&room)?;
            chat.sync_once(0).await?;
            did_chat_core::validate_direct_members(
                chat.user_id(),
                &peer,
                &chat.room_members(&room).await?,
            )?;
            if let Some(previous) = store.prepare_send(&idempotency_key, &room, &text)? {
                return Ok(previous);
            }
            match chat.send_text_to_peer(&room, &text, &peer).await {
                Ok(event) => {
                    store.sent(&idempotency_key, &event)?;
                    Ok(json!({"status":"sent","event_id":event,"duplicate":false}))
                }
                Err(_) => Ok(json!({"status":"uncertain","retry_suppressed":true})),
            }
        }
        Command::Verify { peer, device } => {
            verification::interactive(&chat, &peer, device.as_deref()).await
        }
        _ => unreachable!(),
    }
}
#[tokio::main]
async fn main() {
    let args = Args::parse();
    let timeout = if matches!(args.command, Command::Verify { .. }) {
        600
    } else {
        120
    };
    // No raw provider errors, tokens, signed requests or plaintext messages on stderr.
    let result = match &args.command {
        Command::Listen { room, peer } => listener::run(&args.state_dir, room, peer, None).await,
        Command::Wait {
            room,
            peer,
            max_seconds: Some(seconds),
        } => {
            listener::run(
                &args.state_dir,
                std::slice::from_ref(room),
                std::slice::from_ref(peer),
                Some(Duration::from_secs(*seconds)),
            )
            .await
        }
        _ => tokio::time::timeout(Duration::from_secs(timeout), run(args))
            .await
            .map_err(Into::into)
            .and_then(|r| r.map(Some)),
    };
    match result {
        Ok(Some(value)) => println!("{}", value),
        Ok(None) => (),
        Err(error) => {
            eprintln!("{}", error_output(error.as_ref()));
            std::process::exit(1)
        }
    }
}

fn error_output(error: &(dyn std::error::Error + 'static)) -> Value {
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
