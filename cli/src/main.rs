//! Generic one-shot Matrix/SIWK client. No product registration or host-hook installation.
mod identity;
mod store;
use clap::{Parser, Subcommand};
use did_chat_core::{
    Chat, Login, RoomEncryption, RoomMembership, TrustSettings, VerificationAction,
};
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
    name = "did-chat",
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
    /// Bounded hook probe. Never leases or acknowledges messages; does not install a hook.
    Wait {
        #[arg(long)]
        room: String,
        #[arg(long)]
        peer: String,
    },
    Ack {
        #[arg(long)]
        room: String,
        #[arg(long)]
        event: String,
    },
    Release {
        #[arg(long)]
        room: String,
        #[arg(long)]
        event: String,
    },
    /// Read message text from stdin. Same idempotency key never blindly retries an uncertain upload.
    Send {
        #[arg(long)]
        room: String,
        #[arg(long)]
        idempotency_key: String,
    },
    VerifyRequest {
        #[arg(long)]
        peer: String,
        #[arg(long)]
        device: Option<String>,
    },
    VerifyStatus {
        #[arg(long)]
        peer: String,
        #[arg(long)]
        flow: String,
    },
    /// accept/start-sas/accept-sas/confirm-matching-emoji/cancel. Confirm only after human comparison.
    Verify {
        #[arg(long)]
        peer: String,
        #[arg(long)]
        flow: String,
        #[arg(long,value_parser=["accept","start-sas","accept-sas","confirm-matching-emoji","cancel"])]
        action: String,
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
    Ok(Login::discover(
        home,
        namespace,
        dir.join("session"),
        id,
        Transport::default(),
        TrustSettings::default(),
    )
    .await?)
}
async fn collect(chat: &Chat, store: &mut Store, room: &str, peer: &str) -> Result<()> {
    chat.sync_once(1000).await?;
    if chat.room_membership(room).await? != RoomMembership::Joined
        || chat.room_encryption(room).await? != RoomEncryption::Encrypted
    {
        return Err("joined_encrypted_room_required".into());
    }
    did_chat_core::validate_direct_members(chat.user_id(), peer, &chat.room_members(room).await?)?;
    store.watch(room, peer)?;
    // Finish durable forward catch-up independently of old backfill. A bounded
    // run may resume on the next invocation; never jump past the missing middle.
    for _ in 0..10 {
        let cursor = store.catchup_cursor(room)?;
        let page = chat.room_history(room, cursor.clone(), 50).await?;
        if cursor.is_some() && page.next == cursor {
            return Err("history_cursor_did_not_advance".into());
        }
        if store.catchup_page(room, &page, chat.user_id(), peer)? {
            break;
        }
    }
    let head = chat.room_history(room, None, 50).await?;
    let cursor = store.cursor(room)?;
    store.ingest(room, &head, chat.user_id(), peer, false)?;
    let mut next = cursor.or(head.next);
    for _ in 0..10 {
        let Some(token) = next else { break };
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
    let _lock = identity::lock(&args.state_dir)?;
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
        Command::Ack { room, event } => return store.finish(room, event, true),
        Command::Release { room, event } => return store.finish(room, event, false),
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
                login.sign_up(None, Some("did-chat CLI"), None).await?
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
        Command::Wait { room, peer } => {
            collect(&chat, &mut store, &room, &peer).await?;
            let count = store.wake(&room, now())?;
            Ok(
                json!({"wake":count>0,"count":count,"catchup_pending":store.catchup_cursor(&room)?.is_some(),"backfill_pending":store.cursor(&room)?.is_some()}),
            )
        }
        Command::Send {
            room,
            idempotency_key,
        } => {
            let mut text = String::new();
            io::stdin().take(65537).read_to_string(&mut text)?;
            if text.is_empty()
                || text.len() > 65536
                || idempotency_key.is_empty()
                || idempotency_key.len() > 256
            {
                return Err("invalid_send_input".into());
            }
            let peer = store.peer(&room)?;
            chat.sync_once(1000).await?;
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
        Command::VerifyRequest { peer, device } => {
            Ok(json!({"flow_id":chat.request_verification(&peer,device.as_deref()).await?}))
        }
        Command::VerifyStatus { peer, flow } => {
            chat.sync_once(1000).await?;
            let s = chat.verification_status(&peer, &flow).await?;
            Ok(json!({"ready":s.ready,"done":s.done,"cancelled":s.cancelled,"emojis":s.emojis}))
        }
        Command::Verify { peer, flow, action } => {
            let a = match action.as_str() {
                "accept" => VerificationAction::Accept,
                "start-sas" => VerificationAction::StartSas,
                "accept-sas" => VerificationAction::AcceptSas,
                "confirm-matching-emoji" => VerificationAction::ConfirmMatchingEmoji,
                _ => VerificationAction::Cancel,
            };
            chat.sync_once(1000).await?;
            chat.verify(&peer, &flow, a).await?;
            Ok(json!({"status":"verification_action_submitted"}))
        }
        _ => unreachable!(),
    }
}
#[tokio::main]
async fn main() {
    let args = Args::parse();
    // No raw provider errors, tokens, signed requests or plaintext messages on stderr.
    match tokio::time::timeout(Duration::from_secs(120), run(args)).await {
        Ok(Ok(value)) => println!("{}", value),
        Ok(Err(error)) => {
            let kind = if let Some(e) = error.downcast_ref::<did_chat_core::Error>() {
                e.sign_in_failure()
                    .map(|f| format!("{:?}", f.kind))
                    .unwrap_or_else(|| "messaging_error".into())
            } else {
                "local_or_input_error".into()
            };
            eprintln!(
                "{}",
                json!({"error":kind,"message":"Operation did not complete. Preserve the state directory; do not create a replacement identity or repeat uncertain sends."})
            );
            std::process::exit(1)
        }
        Err(_) => {
            eprintln!(
                "{}",
                json!({"error":"timeout","message":"Outcome may be uncertain. Preserve state and operation IDs."})
            );
            std::process::exit(1)
        }
    }
}
