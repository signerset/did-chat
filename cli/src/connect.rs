use crate::{
    Chat, Identity, Result, RoomEncryption, RoomMembership, Store, discover, owner, transport,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use did_chat_core::onboarding::{short_code, valid_master, valid_user};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{Value, json};

use std::{io::Read, path::Path, sync::Arc};
use url::Url;

#[derive(Debug)]
pub struct Failure(pub Value);
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "setup failed")
    }
}
impl std::error::Error for Failure {}
fn failure(step: &str, code: &str) -> Failure {
    let mut out = json!({"step":step,"error":code});
    if code == "registration_unavailable" {
        out["retryable"] = json!(true);
    }
    Failure(out)
}

fn at_step(step: &str, code: &str, err: &(dyn std::error::Error + 'static)) -> Failure {
    let Some(mut out) = err
        .downcast_ref::<did_chat_core::Error>()
        .and_then(crate::service_failure)
    else {
        return failure(step, code);
    };
    out["step"] = json!(step);
    // Only the explicit comparison with the saved owner can request
    // owner-key confirmation. Publication checks our own master key.
    if !matches!(
        out["error"].as_str(),
        Some("account_revoked" | "identity_missing_existing_store")
    ) {
        out["error"] = json!(code);
    }
    Failure(out)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Details {
    setup_token: String,
    registration_url: String,
    homeserver: String,
    owner_matrix_user_id: String,
    owner_matrix_master_public_key: String,
}

fn https(s: &str) -> Option<Url> {
    let url = Url::parse(s).ok()?;
    (url.scheme() == "https"
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && !s
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\'))
    .then_some(url)
}

pub fn read(name: &str) -> Result<Details> {
    let bad = || failure("input", "invalid_setup");
    let mut data = Vec::new();
    std::io::stdin().take(8193).read_to_end(&mut data)?;
    if data.len() > 8192 {
        return Err(bad().into());
    }
    let d: Details = serde_json::from_slice(&data).map_err(|_| bad())?;
    if name.trim().is_empty()
        || name.chars().count() > 64
        || name
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        || https(&d.homeserver).is_none_or(|u| u.path() != "/")
        || https(&d.registration_url).is_none()
        || [
            &d.registration_url,
            &d.homeserver,
            &d.owner_matrix_user_id,
            &d.owner_matrix_master_public_key,
        ]
        .into_iter()
        .any(|field| field.contains(&d.setup_token))
        || name.contains(&d.setup_token)
        || !URL_SAFE_NO_PAD
            .decode(&d.setup_token)
            .is_ok_and(|b| b.len() == 32)
        || !valid_user(&d.owner_matrix_user_id)
        || !valid_master(&d.owner_matrix_master_public_key)
    {
        return Err(bad().into());
    }
    Ok(d)
}

impl Details {
    fn check(&self, store: &Store, did: &str, switch: Option<&str>, accept: bool) -> Result<()> {
        if let Some((home, ns, saved)) = store.binding()?
            && (home != self.homeserver || ns != "org.oma3.chat" || saved != did)
        {
            return Err(failure("input", "different_homeserver").into());
        }
        let user = self.owner_matrix_user_id.as_str();
        if let Some(o) = store.owner()?.filter(|o| o.locked) {
            if o.user != user && (switch != Some(user) || accept) {
                return Err(Failure(json!({"step":"input","error":"different_owner","current_owner":o.user,"new_owner":user})).into());
            }
            if o.user == user && o.master != self.owner_matrix_master_public_key && !accept {
                return Err(failure("input", "owner_key_change").into());
            }
        }
        if switch.is_some_and(|id| id != user) {
            return Err(failure("input", "invalid_switch").into());
        }
        Ok(())
    }

    async fn register(&self, did: &str) -> Result<()> {
        let unavailable = || failure("registration", "registration_unavailable");
        let response = transport()?
            .https_client()?
            .post(&self.registration_url)
            .json(&json!({"token":self.setup_token,"subject":{"type":"did","id":did}}))
            .send()
            .await
            .map_err(|_| unavailable())?;
        let status = response.status().as_u16();
        if status == 429 {
            let retry = response
                .headers()
                .get("retry-after")
                .and_then(|h| h.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(60);
            return Err(Failure(
                json!({"step":"registration","error":"rate_limited","retry_after":retry,"retryable":true}),
            )
            .into());
        }
        if (300..400).contains(&status) {
            return Err(failure("registration", "redirect_refused").into());
        }
        let body = response.json::<Value>().await.map_err(|_| unavailable())?;
        if status == 200 && body == json!({"status":"registered"}) {
            return Ok(());
        }
        // Only fixed protocol codes may leave this process.
        let allowed = [
            "setup_token_expired",
            "setup_token_invalid",
            "setup_token_used",
            "registration_withdrawn",
            "registration_not_allowed",
            "invalid_request",
        ];
        let code = allowed
            .into_iter()
            .find(|&code| body["error"]["code"] == code)
            .unwrap_or("registration_unavailable");
        Err(failure("registration", code).into())
    }

    pub async fn run(
        self,
        dir: &Path,
        store: &Store,
        id: Arc<Identity>,
        name: &str,
        switch: Option<&str>,
        accept: bool,
    ) -> Result<Value> {
        let did = id.did()?;
        self.check(store, &did, switch, accept)?;
        crate::state::validate(dir, true)?;
        let user = &self.owner_matrix_user_id;
        let master = &self.owner_matrix_master_public_key;
        let login = discover(id.clone(), dir, &self.homeserver, "org.oma3.chat")
            .await
            .map_err(|e| at_step("discovery", "discovery_failed", e.as_ref()))?;
        let previous: Option<String> = store
            .0
            .query_row("SELECT issuer FROM provider WHERE id=1", [], |r| r.get(0))
            .optional()?;
        if previous.is_some_and(|issuer| issuer != login.provider()) {
            return Err(failure("discovery", "issuer_changed").into());
        }
        store.bind(&self.homeserver, "org.oma3.chat", &did)?;
        store.0.execute(
            "INSERT OR IGNORE INTO provider VALUES(1,?1)",
            [login.provider()],
        )?;
        self.register(&did).await?;
        // did-login reconciles a lost register response by the same signing key.
        let chat = if login.has_account()? {
            login
                .resume_session(did.clone())
                .await
                .map_err(|e| at_step("login", "sign_in_failed", &e))?
        } else {
            login
                .sign_up(None, Some("Key Chat CLI"), None)
                .await
                .map_err(|e| {
                    let code = if e
                        .sign_in_failure()
                        .is_some_and(|f| f.http_status == Some(403))
                    {
                        "signup_refused"
                    } else {
                        "signup_failed"
                    };
                    at_step("signup", code, &e)
                })?
        };
        chat.ensure_cross_signing()
            .await
            .map_err(|e| at_step("keys", "cross_signing_failed", &e))?;
        chat.publish_account_key()
            .await
            .map_err(|e| at_step("profile", "profile_failed", &e))?;
        chat.set_display_name(name)
            .await
            .map_err(|e| at_step("profile", "profile_failed", &e))?;
        if chat.user_id() == user
            || chat.user_id().split_once(':').map(|(_, s)| s)
                != user.split_once(':').map(|(_, s)| s)
            || chat
                .master_public_key(user)
                .await
                .map_err(|e| at_step("owner", "owner_key_unavailable", &e))?
                != *master
        {
            return Err(failure("owner", "owner_key_mismatch").into());
        }
        // A slow sign-up may have used most of the first grant. Renew
        // before the invitation, outside the subsequent detector's budget.
        chat.prepare_inbox()
            .await
            .map_err(|e| at_step("login", "sign_in_failed", &e))?;
        let approval = owner::timestamp();
        let (room, status) = room_for(&chat, store, user).await.map_err(|e| {
            let mut failure = at_step("invitation", "check_room_and_retry", e.as_ref());
            let (status, retry) = match e.downcast_ref::<did_chat_core::Error>() {
                Some(did_chat_core::Error::RoomCreationRefused {
                    http_status,
                    retry_after,
                }) => {
                    failure.0["error"] = json!("room_creation_refused");
                    (Some(*http_status), *retry_after)
                }
                Some(did_chat_core::Error::RoomCreationUncertain {
                    http_status,
                    retry_after,
                    ..
                }) => (*http_status, *retry_after),
                _ => (None, None),
            };
            if let Some(code) = status {
                failure.0["http_status"] = json!(code);
            }
            if let Some(delay) = retry {
                failure.0["retry_after"] = json!(delay.as_secs_f64().ceil() as u64);
            }
            failure
        })?;
        store.save_owner(user, master, &room, approval)?;
        store.track_owner(&room, user)?;
        Ok(
            json!({"status":status,"name":name,"short_code":short_code(&did),"did":did,"user_id":chat.user_id(),"room_id":room}),
        )
    }
}

async fn room_for(chat: &Chat, store: &Store, peer: &str) -> Result<(String, &'static str)> {
    // A fresh sync is mandatory even after a failed or uncertain create. Do
    // not retry a POST in place. Reuse any suitable observed room first.
    chat.sync_once(0).await?;
    let mut rooms = Vec::new();
    for room in chat.joined_room_ids().await? {
        if store.pending_join(&room)?
            || chat.room_encryption(&room).await? != RoomEncryption::Encrypted
        {
            continue;
        }
        let members = chat.room_members(&room).await?;
        if members.len() != 2 {
            continue;
        }
        let Some(other) = members.iter().find(|m| m.user_id == peer) else {
            continue;
        };
        match other.membership {
            RoomMembership::Joined => rooms.push((room, "connected")),
            RoomMembership::Invited => rooms.push((room, "invited")),
            _ => {}
        }
    }
    if rooms.len() == 1 {
        return Ok(rooms.pop().unwrap());
    }
    let mut latest = None;
    for (room, status) in rooms {
        let stamp = chat.latest_message_time(&room).await?;
        let candidate = (stamp, status == "connected", room, status);
        if latest.as_ref().is_none_or(|prior| candidate > *prior) {
            latest = Some(candidate);
        }
    }
    if let Some((_, _, room, status)) = latest {
        return Ok((room, status));
    }
    // Each new attempt follows reconciliation. A stale operation from a
    // declined invitation or lost response must never pin the next attempt.
    let operation = format!("setup-{:032x}", rand::random::<u128>());
    Ok((chat.create_dm_once(peer, &operation).await?, "invited"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_profile_conflict_never_authorizes_an_owner_switch() {
        let conflict = did_chat_core::Error::VerifiedUserChangedIdentity;
        let err = at_step("profile", "profile_failed", &conflict);
        assert_eq!(err.0, json!({"error":"profile_failed","step":"profile"}));
    }

    #[test]
    fn service_errors_keep_retry_hints_without_inferring_revocation() {
        use did_chat_core::{Error, SignInFailure, SignInFailureKind};
        let refused = Error::SignIn(did_login_client::Error::Http(SignInFailure {
            http_status: Some(403),
            code: Some("access_denied".into()),
            kind: SignInFailureKind::Refused,
            retry_after: None,
        }));
        assert_eq!(crate::error_output(&refused)["error"], "sign_in_refused");
        let unavailable = Error::MatrixUnavailable(std::time::Duration::from_millis(1700));
        assert_eq!(
            at_step("profile", "profile_failed", &unavailable).0,
            json!({"step":"profile","error":"profile_failed","retryable":true,"retry_after":2})
        );
    }
}
