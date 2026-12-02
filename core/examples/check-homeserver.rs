//! Operator acceptance client. Read two single-use invitations from stdin.
#[path = "../tests/support/signer.rs"]
mod signer;
use did_chat_core::{Login, TrustSettings};
use did_login_client::Transport;
use serde_json::{Value, json};
use std::{
    env,
    io::{self, Read},
    time::Duration,
};
use tokio::time::Instant;
use url::Url;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

async fn refresh(client: &reqwest::Client, endpoint: &Url, token: &mut String) -> Result<bool> {
    let response = client
        .post(endpoint.clone())
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", "01J00000000000000000000003"),
            ("refresh_token", token.as_str()),
        ])
        .send()
        .await?;
    let status = response.status();
    let body: Value = response.json().await?;
    if status.as_u16() == 400 && body["error"] == "invalid_grant" {
        return Ok(false);
    }
    if !status.is_success() {
        return Err(format!("MAS refresh returned HTTP {status}").into());
    }
    *token = body["refresh_token"]
        .as_str()
        .ok_or("missing rotated refresh token")?
        .into();
    Ok(true)
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let transport = Transport::default();
    let [site] = args.as_slice() else {
        return Err("usage: check-homeserver SERVER_NAME (two invite tokens on stdin)".into());
    };
    let home = Url::parse(&format!("https://matrix.{site}/"))?;
    if home.host_str() != Some(format!("matrix.{site}").as_str())
        || home.path() != "/"
        || home.query().is_some()
        || home.fragment().is_some()
    {
        return Err("expected the bare homeserver DNS name".into());
    }
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    let tokens: Vec<_> = input.split_whitespace().collect();
    let [first, second] = tokens.as_slice() else {
        return Err("expected two invite tokens".into());
    };
    if first == second {
        return Err("use two distinct invitations".into());
    }
    let state = tempfile::tempdir()?;
    let login = async |name: &str| -> Result<Login> {
        let dir = state.path().join(name);
        let key = signer::private(&dir, false)?;
        Login::discover(
            home.as_str(),
            "org.oma3.chat",
            dir,
            key,
            transport.clone(),
            TrustSettings::default(),
        )
        .await
        .map_err(|error| {
            use std::error::Error;
            let mut message = format!("Discovering {home}: {error}");
            let mut source = error.source();
            while let Some(cause) = source {
                message.push_str(&format!(": {cause}"));
                source = cause.source();
            }
            message.into()
        })
    };
    let signup = async |name: &str, jwt: &str| -> Result<_> {
        Ok(login(name)
            .await?
            .sign_up(None, None, Some(json!({"type":"issuer","token":jwt})))
            .await?)
    };
    let alice = signup("sender", first).await?;
    let bob = signup("recipient", second).await?;
    for chat in [&alice, &bob] {
        chat.sync_once(100).await?;
        chat.bootstrap_cross_signing().await?;
    }
    let sync = async || -> Result<()> {
        for _ in 0..3 {
            alice.sync_once(100).await?;
            bob.sync_once(100).await?;
        }
        Ok(())
    };
    sync().await?;
    let room = alice.create_dm(bob.user_id()).await?;
    bob.join(&room).await?;
    sync().await?;
    let mut events = bob.subscribe();
    let body = format!("did-chat acceptance {:016x}", rand::random::<u64>());
    let sent = alice.send_text(&room, &body).await?;
    let deadline = Instant::now() + Duration::from_secs(60);
    'delivery: loop {
        bob.sync_once(500).await?;
        while let Ok(event) = events.try_recv() {
            if event.event_id == sent
                && event.room_id == room
                && event.sender == alice.user_id()
                && event.body == body
            {
                break 'delivery;
            }
        }
        if Instant::now() >= deadline {
            return Err("encrypted message delivery timed out".into());
        }
    }
    let client = transport.https_client()?;
    let mut event_url = home.join("/_matrix/client/v3/rooms/")?;
    event_url
        .path_segments_mut()
        .map_err(|_| "invalid homeserver URL")?
        .pop_if_empty()
        .extend([room.as_str(), "event", sent.as_str()]);
    let sender_store = rusqlite::Connection::open(state.path().join("sender/core.sqlite"))?;
    let access: String =
        sender_store.query_row("SELECT access FROM oauth_session", [], |r| r.get(0))?;
    let wire: Value = client
        .get(event_url)
        .bearer_auth(access)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    if wire["type"] != "m.room.encrypted" || wire["event_id"] != sent {
        return Err("homeserver did not return an encrypted event for the received message".into());
    }
    println!("Two accounts signed in and the recipient decrypted the sender's message.");

    let replacement = login("replacement").await?;
    let code = bob.authorize_key(replacement.did(), None).await?;
    let replacement = replacement
        .enroll(bob.account_id().to_owned(), &code)
        .await?;
    let db = rusqlite::Connection::open(state.path().join("recipient/core.sqlite"))?;
    let (issuer, mut token): (String, String) =
        db.query_row("SELECT issuer, refresh FROM oauth_session", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let issuer = Url::parse(&issuer)?;
    let metadata: Value = client
        .get(home.join("/_matrix/client/v1/auth_metadata")?)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let endpoint = Url::parse(
        metadata["token_endpoint"]
            .as_str()
            .ok_or("missing token endpoint")?,
    )?;
    if endpoint.origin() != issuer.origin()
        || url::Url::parse(metadata["issuer"].as_str().ok_or("missing issuer")?)? != issuer
    {
        return Err("MAS token endpoint or issuer changed".into());
    }
    if !refresh(&client, &endpoint, &mut token).await? {
        return Err("session was already invalid before removal".into());
    }
    replacement.remove_key(bob.account_id()).await?;
    let deadline = Instant::now() + Duration::from_secs(60);
    while refresh(&client, &endpoint, &mut token).await? {
        if Instant::now() >= deadline {
            return Err("removed device still refreshed after 60 seconds".into());
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    println!("After key removal, MAS rejected the retained refresh token with invalid_grant.");
    Ok(())
}
