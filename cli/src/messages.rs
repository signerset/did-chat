use crate::{Chat, Result, Store, owner};
use crate::{RoomEncryption, RoomMembership};
use serde_json::{Value, json};

pub async fn history(
    chat: &Chat,
    store: &Store,
    room: &str,
    peer: Option<&str>,
    limit: u32,
) -> Result<Value> {
    if store.pending_join(room)? {
        return Err("joined_encrypted_room_required".into());
    }
    chat.sync_once(0).await?;
    let account = store.owner()?.filter(|o| peer.is_none_or(|p| p == o.user));
    if let Some(o) = &account {
        if !o.verified || owner::member_count(chat, room, &o.user).await?.is_none() {
            return Err("owner_not_in_room".into());
        }
        owner::check_pin(chat, o).await?;
    } else {
        let peer = peer.ok_or("owner_required")?;
        crate::validate_room(chat, room, peer).await?;
        if store.peer(room).is_ok_and(|p| p != peer) {
            return Err("room_bound_to_other_peer".into());
        }
    }
    let mut messages = Vec::new();
    let mut cursor = None;
    loop {
        let page = chat.room_history(room, cursor.clone(), 50).await?;
        for e in page.entries.into_iter().rev() {
            if account.is_some() || Some(e.sender.as_str()) == peer || e.sender == chat.user_id() {
                messages.push(json!({"message_id":e.event_id,"sender":e.sender,"unreadable":e.body.is_none(),"from_owner":e.body.is_some() && account.as_ref().is_some_and(|o|o.user==e.sender),"from_self":e.body.is_some() && e.sender==chat.user_id(),"text":e.body,"sent_at_ms":e.timestamp_ms}));
                if messages.len() == limit as usize {
                    break;
                }
            }
        }
        if messages.len() == limit as usize || page.next.is_none() {
            break;
        }
        if page.next == cursor {
            return Err("history_cursor_did_not_advance".into());
        }
        cursor = page.next;
    }
    messages.reverse();
    Ok(json!({"messages":messages}))
}

pub enum Recipient {
    Owner(owner::Owner, bool),
    Peer(String),
}

// Resolve the destination before reserving the outbox key. The core repeats
// membership, encryption and pin checks inside the final serialized send.
pub async fn recipient(chat: &Chat, store: &Store, room: &str) -> Result<Recipient> {
    if store.pending_join(room)? {
        return Err("joined_encrypted_room_required".into());
    }
    if let Some(o) = store.owner()? {
        if o.verified && owner::member_count(chat, room, &o.user).await?.is_some() {
            owner::check_pin(chat, &o).await?;
            return Ok(Recipient::Owner(o, false));
        }
        if o.setup_room == room
            && chat.room_membership(room).await? == RoomMembership::Joined
            && chat.room_encryption(room).await? == RoomEncryption::Encrypted
        {
            let members = chat.room_members(room).await?;
            if members.len() == 2
                && members.iter().any(|m| {
                    m.user_id == o.user
                        && matches!(
                            m.membership,
                            RoomMembership::Invited | RoomMembership::Joined
                        )
                })
            {
                owner::check_pin(chat, &o).await?;
                return Ok(Recipient::Owner(o, true));
            }
        }
        if store.peer(room).is_ok_and(|p| p == o.user) {
            return Err("owner_not_in_room".into());
        }
    }
    let peer = store.peer(room)?;
    crate::validate_room(chat, room, &peer).await?;
    Ok(Recipient::Peer(peer))
}
impl Recipient {
    pub async fn send(self, chat: &Chat, room: &str, text: &str) -> did_chat_core::Result<String> {
        match self {
            Self::Owner(o, pending) => {
                chat.send_text_to_account(room, text, &o.user, &o.master, pending)
                    .await
            }
            Self::Peer(peer) => chat.send_text_to_peer(room, text, &peer).await,
        }
    }
}
