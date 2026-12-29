//! Bounded, SDK-decrypted history pages. Never surface plaintext room messages or ciphertext.
use crate::{Chat, Error, Result};
use matrix_sdk::{
    deserialized_responses::{TimelineEvent, TimelineEventKind, UnableToDecryptReason},
    room::MessagesOptions,
    ruma::RoomId,
};

#[derive(Debug)]
pub struct HistoryEntry {
    pub event_id: String,
    pub sender: String,
    pub body: Option<String>,
    pub mentions_self: bool,
    pub timestamp_ms: u64,
    pub decryption_issue: Option<String>,
}
#[derive(Debug)]
pub struct HistoryPage {
    /// Earliest invitation or membership of this installation's account
    /// observed on this page. No decrypted message is inferred from it.
    pub access_ms: Option<u64>,
    pub entries: Vec<HistoryEntry>,
    pub next: Option<String>,
}
fn issue(reason: &UnableToDecryptReason) -> &'static str {
    match reason {
        UnableToDecryptReason::MissingMegolmSession {
            withheld_code: None,
        } => "missing_room_key",
        UnableToDecryptReason::MissingMegolmSession { .. } => "room_key_withheld",
        UnableToDecryptReason::UnknownMegolmMessageIndex => "missing_key_history",
        UnableToDecryptReason::SenderIdentityNotTrusted(_) => "sender_not_trusted",
        UnableToDecryptReason::MismatchedIdentityKeys => "identity_key_mismatch",
        _ => "unable_to_decrypt",
    }
}
fn mentions_self(content: &serde_json::Value, user: &str) -> bool {
    content
        .get("m.mentions")
        .and_then(|m| m.get("user_ids"))
        .and_then(|ids| ids.as_array())
        .is_some_and(|ids| ids.iter().any(|id| id.as_str() == Some(user)))
}

pub(super) fn entry(event: TimelineEvent, user: &str) -> Option<HistoryEntry> {
    let id = event.event_id()?.to_string();
    let timestamp_ms = event.timestamp.map(|t| u64::from(t.0)).unwrap_or(0);
    let raw: serde_json::Value = serde_json::from_str(event.raw().json().get()).ok()?;
    let sender = raw.get("sender")?.as_str()?.to_owned();
    match &event.kind {
        TimelineEventKind::Decrypted(_) => {
            if raw.get("type")?.as_str()? != "m.room.message" {
                return None;
            }
            let content = raw.get("content")?;
            // Edits/reactions are not standalone original messages.
            if content
                .get("m.relates_to")
                .and_then(|r| r.get("rel_type"))
                .and_then(|v| v.as_str())
                == Some("m.replace")
            {
                return None;
            }
            let body = content.get("body")?.as_str()?.to_owned();
            Some(HistoryEntry {
                event_id: id,
                sender,
                body: Some(body),
                mentions_self: mentions_self(content, user),
                timestamp_ms,
                decryption_issue: None,
            })
        }
        TimelineEventKind::UnableToDecrypt { utd_info, .. } => Some(HistoryEntry {
            event_id: id,
            sender,
            body: None,
            mentions_self: false,
            timestamp_ms,
            decryption_issue: Some(issue(&utd_info.reason).into()),
        }),
        TimelineEventKind::PlainText { .. } => None,
    }
}
impl Chat {
    /// Find the latest message even when newer events are membership changes.
    pub async fn latest_message_time(&self, room: &str) -> Result<Option<u64>> {
        let mut cursor = None;
        loop {
            let page = self.room_history(room, cursor.clone(), 50).await?;
            if let Some(entry) = page.entries.last() {
                return Ok(Some(entry.timestamp_ms));
            }
            if page.next.is_none() {
                return Ok(None);
            }
            if cursor == page.next {
                return Err(Error::Room);
            }
            cursor = page.next;
        }
    }

    /// Backwards pages use the SDK's existing keys and configured sender-trust policy.
    /// Calling again can decrypt an event whose key arrived after its initial sync.
    pub async fn room_history(
        &self,
        room_id: &str,
        from: Option<String>,
        limit: u32,
    ) -> Result<HistoryPage> {
        let id = RoomId::parse(room_id).map_err(|_| Error::Invalid)?;
        if !(1..=100).contains(&limit) || from.as_ref().is_some_and(|s| s.len() > 4096) {
            return Err(Error::Invalid);
        }
        self.with_room_client(async move |client| {
            let room = client.get_room(&id).ok_or(Error::Room)?;
            let mut options = MessagesOptions::backward();
            options.from = from;
            options.limit = limit.into();
            let page = room.messages(options).await?;
            let access_ms = page
                .chunk
                .iter()
                .filter_map(|event| {
                    let raw: serde_json::Value =
                        serde_json::from_str(event.raw().json().get()).ok()?;
                    if raw["type"] == "m.room.member"
                        && raw["state_key"] == self.user_id()
                        && matches!(
                            raw["content"]["membership"].as_str(),
                            Some("invite" | "join")
                        )
                    {
                        raw["origin_server_ts"].as_u64()
                    } else {
                        None
                    }
                })
                .min();
            let mut entries: Vec<_> = page
                .chunk
                .into_iter()
                .filter_map(|e| entry(e, self.user_id()))
                .collect();
            entries.reverse();
            Ok(HistoryPage {
                access_ms,
                entries,
                next: page.end,
            })
        })
        .await
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::{
        deserialized_responses::UnableToDecryptInfo,
        ruma::{events::AnySyncTimelineEvent, serde::Raw},
    };
    #[test]
    fn only_an_exact_user_mention_counts() {
        let user = "@me:example.test";
        for content in [
            serde_json::json!({"body":user}),
            serde_json::json!({"m.mentions":{"room":true}}),
            serde_json::json!({"m.mentions":{"user_ids":["@Me:example.test","@me:other.test"]}}),
            serde_json::json!({"m.mentions":{"user_ids":user}}),
        ] {
            assert!(!mentions_self(&content, user));
        }
        assert!(mentions_self(
            &serde_json::json!({"m.mentions":{"user_ids":["@you:example.test", user]}}),
            user
        ));
    }
    fn raw() -> Raw<AnySyncTimelineEvent> {
        Raw::from_json(
            serde_json::value::to_raw_value(&serde_json::json!({
                "event_id":"$test", "sender":"@a:example.test", "origin_server_ts":123,
                "type":"m.room.message", "content":{"msgtype":"m.text", "body":"must not leak"}
            }))
            .unwrap(),
        )
    }
    #[test]
    fn plaintext_is_not_promoted_to_encrypted_history() {
        assert!(entry(TimelineEvent::from_plaintext(raw()), "@b:example.test").is_none());
    }
    #[test]
    fn placeholder_keeps_id_but_never_body() {
        let event = TimelineEvent::from_utd(
            raw(),
            UnableToDecryptInfo {
                session_id: None,
                reason: UnableToDecryptReason::MissingMegolmSession {
                    withheld_code: None,
                },
            },
        );
        let item = entry(event, "@b:example.test").unwrap();
        assert_eq!(item.event_id, "$test");
        assert!(item.body.is_none());
        assert_eq!(item.decryption_issue.as_deref(), Some("missing_room_key"));
    }
}
