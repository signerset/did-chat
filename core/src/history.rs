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
    pub timestamp_ms: u64,
    pub decryption_issue: Option<String>,
}
#[derive(Debug)]
pub struct HistoryPage {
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
pub(super) fn entry(event: TimelineEvent) -> Option<HistoryEntry> {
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
                timestamp_ms,
                decryption_issue: None,
            })
        }
        TimelineEventKind::UnableToDecrypt { utd_info, .. } => Some(HistoryEntry {
            event_id: id,
            sender,
            body: None,
            timestamp_ms,
            decryption_issue: Some(issue(&utd_info.reason).into()),
        }),
        TimelineEventKind::PlainText { .. } => None,
    }
}
impl Chat {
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
        self.with_client(async move |client| {
            let room = client.get_room(&id).ok_or(Error::Room)?;
            let mut options = MessagesOptions::backward();
            options.from = from;
            options.limit = limit.into();
            let page = room.messages(options).await?;
            let mut entries: Vec<_> = page.chunk.into_iter().filter_map(entry).collect();
            entries.reverse();
            Ok(HistoryPage {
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
        assert!(entry(TimelineEvent::from_plaintext(raw())).is_none());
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
        let item = entry(event).unwrap();
        assert_eq!(item.event_id, "$test");
        assert!(item.body.is_none());
        assert_eq!(item.decryption_issue.as_deref(), Some("missing_room_key"));
    }
}
