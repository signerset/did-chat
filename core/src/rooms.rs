//! Matrix room state and retry-safe direct-room creation.
use crate::{Chat, Error, Result, account_store};
use matrix_sdk::{
    EncryptionState, Room, RoomMemberships, RoomState,
    ruma::{
        RoomId, UserId,
        api::client::{membership::leave_room, room::create_room},
        events::{
            InitialStateEvent,
            room::{encryption::RoomEncryptionEventContent, member::MembershipState},
        },
    },
};
use rusqlite::params;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomEncryption {
    Unknown,
    Unencrypted,
    Encrypted,
}
impl From<EncryptionState> for RoomEncryption {
    fn from(state: EncryptionState) -> Self {
        if state.is_encrypted() {
            Self::Encrypted
        } else if state.is_unknown() {
            Self::Unknown
        } else {
            Self::Unencrypted
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomMembership {
    Invited,
    Joined,
    Left,
    Banned,
    Unknown,
}

fn membership(state: Option<RoomState>) -> RoomMembership {
    match state {
        Some(RoomState::Joined) => RoomMembership::Joined,
        Some(RoomState::Invited) => RoomMembership::Invited,
        Some(RoomState::Left) => RoomMembership::Left,
        Some(RoomState::Banned) => RoomMembership::Banned,
        _ => RoomMembership::Unknown,
    }
}

#[derive(Debug)]
pub struct RoomSummary {
    pub room_id: String,
    pub membership: RoomMembership,
    pub display_name: String,
    pub encryption: RoomEncryption,
}
#[derive(Debug)]
pub struct RoomMember {
    pub user_id: String,
    pub display_name: Option<String>,
    pub membership: RoomMembership,
}

async fn summary(room: &Room) -> Result<RoomSummary> {
    let membership = membership(Some(room.state()));
    Ok(RoomSummary {
        room_id: room.room_id().to_string(),
        membership,
        display_name: room
            .display_name()
            .await
            .map_err(|_| Error::Storage)?
            .to_string(),
        encryption: room.encryption_state().into(),
    })
}

impl Chat {
    /// Stable ordering for aggregate inbox reads. No display-name requests.
    pub async fn joined_room_ids(&self) -> Result<Vec<String>> {
        self.with_client(async |client| {
            let mut rooms: Vec<_> = client
                .joined_rooms()
                .iter()
                .map(|r| r.room_id().to_string())
                .collect();
            rooms.sort();
            Ok(rooms)
        })
        .await
    }

    /// Read the current synced joined/invited/left rooms, including before the first message.
    pub async fn room_summaries(&self) -> Result<Vec<RoomSummary>> {
        self.with_client(async |client| {
            let mut rooms = Vec::new();
            for room in client
                .joined_rooms()
                .into_iter()
                .chain(client.invited_rooms())
                .chain(client.left_rooms())
            {
                rooms.push(summary(&room).await?);
            }
            rooms.sort_by(|a, b| a.room_id.cmp(&b.room_id));
            Ok(rooms)
        })
        .await
    }

    /// Missing/knocked room is Unknown, never evidence of a successful leave.
    /// Call sync first when reconciling an interrupted request.
    pub async fn room_membership(&self, room_id: &str) -> Result<RoomMembership> {
        let id = RoomId::parse(room_id).map_err(|_| Error::Invalid)?;
        self.with_room_client(async |client| {
            Ok(membership(client.get_room(&id).map(|room| room.state())))
        })
        .await
    }

    /// Leave exactly this room without forgetting history or leaving predecessors.
    /// SDK Room::leave cascades; deliberately use its authenticated request transport instead.
    /// No automatic HTTP retry; after an error/cancellation reconcile membership via sync.
    pub async fn leave(&self, room_id: &str) -> Result<()> {
        let id = RoomId::parse(room_id).map_err(|_| Error::Invalid)?;
        self.with_room_client(async |client| {
            match membership(client.get_room(&id).map(|room| room.state())) {
                RoomMembership::Left => return Ok(()),
                RoomMembership::Joined | RoomMembership::Invited => {}
                _ => return Err(Error::Room),
            }
            client
                .send(leave_room::v3::Request::new(id))
                .with_request_config(client.request_config().disable_retry())
                .await
                .map_err(|error| {
                    if self.login.inbox_reader {
                        // The detector reconciles membership before retrying.
                        // Preserve rate-limit information for its scheduler.
                        Error::Matrix(error.into())
                    } else {
                        Error::RoomLeaveUncertain {
                            http_status: error
                                .as_client_api_error()
                                .map(|e| e.status_code.as_u16()),
                            matrix_code: error
                                .client_api_error_kind()
                                .map(|kind| kind.errcode().to_string()),
                        }
                    }
                })?;
            // The request's acknowledgement is not a synthetic sync event. Consumers must
            // sync and read room_membership before treating local presentation as left.
            Ok(())
        })
        .await
    }

    /// Resolve unknown encryption for a joined room using the SDK's state request.
    pub async fn room_encryption(&self, room_id: &str) -> Result<RoomEncryption> {
        let id = RoomId::parse(room_id).map_err(|_| Error::Invalid)?;
        self.with_room_client(async |client| {
            let room = client.get_room(&id).ok_or(Error::Room)?;
            Ok(if room.state() == RoomState::Joined {
                room.latest_encryption_state().await?
            } else {
                room.encryption_state()
            }
            .into())
        })
        .await
    }

    pub async fn room_members(&self, room_id: &str) -> Result<Vec<RoomMember>> {
        let id = RoomId::parse(room_id).map_err(|_| Error::Invalid)?;
        self.with_room_client(async |client| {
            let room = client.get_room(&id).ok_or(Error::Room)?;
            let active = RoomMemberships::JOIN | RoomMemberships::INVITE;
            let members = match room.state() {
                RoomState::Joined => room.members(active).await?,
                RoomState::Invited => room.members_no_sync(active).await?,
                _ => return Err(Error::Room),
            };
            let mut entries = Vec::new();
            for member in members {
                let membership = match member.membership() {
                    MembershipState::Join => RoomMembership::Joined,
                    MembershipState::Invite => RoomMembership::Invited,
                    _ => continue,
                };
                entries.push(RoomMember {
                    user_id: member.user_id().to_string(),
                    display_name: member.display_name().map(str::to_owned),
                    membership,
                });
            }
            entries.sort_by(|a, b| a.user_id.cmp(&b.user_id));
            Ok(entries)
        })
        .await
    }

    /// Accept the same local operation ID on every retry, including after a process restart.
    /// An ambiguous POST must be reconciled from sync; it is never reissued for that ID.
    pub async fn create_dm_once(&self, peer: &str, operation_id: &str) -> Result<String> {
        let user = UserId::parse(peer).map_err(|_| Error::Invalid)?;
        if operation_id.is_empty()
            || operation_id.len() > 128
            || !operation_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(Error::Invalid);
        }
        self.with_client(async |client| {
            let db = account_store(&self.login.directory)?;
            db.execute_batch(
                "CREATE TABLE IF NOT EXISTS dm_creates(
                operation_id TEXT PRIMARY KEY, peer TEXT NOT NULL, room_id TEXT
            )",
            )
            .map_err(|_| Error::Storage)?;
            let inserted = db
                .execute(
                    "INSERT INTO dm_creates(operation_id, peer) VALUES(?1,?2)
                ON CONFLICT(operation_id) DO NOTHING",
                    params![operation_id, peer],
                )
                .map_err(|_| Error::Storage)?;
            if inserted == 0 {
                let (saved_peer, room): (String, Option<String>) = db
                    .query_row(
                        "SELECT peer, room_id FROM dm_creates WHERE operation_id=?1",
                        [operation_id],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .map_err(|_| Error::Storage)?;
                if saved_peer != peer {
                    return Err(Error::Invalid);
                }
                return room.ok_or(Error::RoomCreationUncertain {
                    retry_after: None,
                    http_status: None,
                    matrix_code: None,
                });
            }
            // POST /createRoom has no Matrix transaction ID. Restrict this call's HTTP retry
            // policy without changing sync, encrypted sends or other SDK requests.
            let mut request = create_room::v3::Request::new();
            request.invite = vec![user.clone()];
            request.is_direct = true;
            request.preset = Some(create_room::v3::RoomPreset::TrustedPrivateChat);
            request.initial_state.push(
                InitialStateEvent::with_empty_state_key(
                    RoomEncryptionEventContent::with_recommended_defaults(),
                )
                .to_raw_any(),
            );
            let response = client
                .send(request)
                .with_request_config(client.request_config().disable_retry())
                .await
                .map_err(|error| {
                    let status = error.as_client_api_error().map(|e| e.status_code);
                    if let Some(code) = status.filter(|c| c.is_client_error()) {
                        // No remote room was created. Release the journal slot
                        // only on a definite refusal, never on a lost reply.
                        if db
                            .execute(
                                "DELETE FROM dm_creates WHERE operation_id=?1 AND room_id IS NULL",
                                [operation_id],
                            )
                            .is_err()
                        {
                            return Error::Storage;
                        }
                        let retry_after = Error::Matrix(error.into()).matrix_read_retry_delay();
                        return Error::RoomCreationRefused {
                            http_status: code.as_u16(),
                            retry_after,
                        };
                    }
                    Error::RoomCreationUncertain {
                        http_status: status.map(|s| s.as_u16()),
                        matrix_code: error
                            .client_api_error_kind()
                            .map(|kind| kind.errcode().to_string()),
                        retry_after: Error::Matrix(error.into())
                            .matrix_read_retry_delay()
                            .filter(|d| !d.is_zero()),
                    }
                })?;
            db.execute(
                "UPDATE dm_creates SET room_id=?1 WHERE operation_id=?2",
                params![response.room_id.as_str(), operation_id],
            )
            .map_err(|_| Error::RoomCreationUncertain {
                retry_after: None,
                http_status: None,
                matrix_code: None,
            })?;
            // The room already exists. Direct-room account data is a hint, as in SDK create_dm.
            let _ = client
                .account()
                .mark_as_dm(&response.room_id, &[user])
                .await;
            Ok(response.room_id.to_string())
        })
        .await
    }
}

#[cfg(test)]
mod leave_tests {
    use super::*;
    #[test]
    fn membership_never_conflates_missing_banned_or_knocked_with_left() {
        assert_eq!(membership(None), RoomMembership::Unknown);
        assert_eq!(
            membership(Some(RoomState::Knocked)),
            RoomMembership::Unknown
        );
        assert_eq!(membership(Some(RoomState::Banned)), RoomMembership::Banned);
        assert_eq!(membership(Some(RoomState::Left)), RoomMembership::Left);
        assert_eq!(membership(Some(RoomState::Joined)), RoomMembership::Joined);
        assert_eq!(
            membership(Some(RoomState::Invited)),
            RoomMembership::Invited
        );
    }
}

/// Exactly two joined participants, with no outstanding invitations. Display
/// names are never consulted. This is a current-state check, not a guarantee
/// against later server membership changes.
pub fn validate_direct_members(owner: &str, peer: &str, members: &[RoomMember]) -> Result<()> {
    if owner == peer
        || members.len() != 2
        || !members
            .iter()
            .any(|m| m.user_id == owner && m.membership == RoomMembership::Joined)
        || !members
            .iter()
            .any(|m| m.user_id == peer && m.membership == RoomMembership::Joined)
    {
        return Err(Error::Room);
    }
    Ok(())
}

#[cfg(test)]
mod direct_members_tests {
    use super::*;
    fn member(id: &str, membership: RoomMembership) -> RoomMember {
        RoomMember {
            user_id: id.into(),
            display_name: Some("same name".into()),
            membership,
        }
    }
    #[test]
    fn exact_peer_required_and_extra_invited_or_joined_rejected() {
        use RoomMembership::*;
        let valid = vec![member("owner", Joined), member("peer", Joined)];
        assert!(validate_direct_members("owner", "peer", &valid).is_ok());
        for state in [Joined, Invited] {
            assert!(
                validate_direct_members(
                    "owner",
                    "peer",
                    &[
                        member("owner", Joined),
                        member("peer", Joined),
                        member("third", state)
                    ]
                )
                .is_err()
            );
        }
        for state in [Invited, Left, Banned, Unknown] {
            assert!(
                validate_direct_members(
                    "owner",
                    "peer",
                    &[member("owner", Joined), member("peer", state)]
                )
                .is_err()
            );
        }
        assert!(validate_direct_members("owner", "other", &valid).is_err());
        assert!(validate_direct_members("owner", "owner", &valid).is_err());
        assert!(validate_direct_members("owner", "peer", &[member("peer", Joined)]).is_err());
    }
}
