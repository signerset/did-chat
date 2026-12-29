//! The owner is an account. A watch is a routing hint, never authorization.
use crate::{Chat, Result, RoomEncryption, RoomMembership, Store};
use futures_util::{StreamExt, stream::FuturesUnordered};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::time::Instant;

#[derive(Debug, Clone)]
pub struct Owner {
    pub user: String,
    pub master: String,
    pub setup_room: String,
    pub locked: bool,
    pub verified: bool,
    pub approval: i64,
}

#[derive(Debug)]
pub struct Route {
    pub room: String,
    pub peer: String,
    pub others: usize,
}

pub fn timestamp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

impl Store {
    pub fn owner(&self) -> Result<Option<Owner>> {
        Ok(self
            .0
            .query_row(
                "SELECT user,master,setup_room,locked,verified,approved_ms FROM owner WHERE id=1",
                [],
                |r| {
                    Ok(Owner {
                        user: r.get(0)?,
                        master: r.get(1)?,
                        setup_room: r.get(2)?,
                        locked: r.get(3)?,
                        verified: r.get(4)?,
                        approval: r.get(5)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn save_owner(&self, user: &str, master: &str, room: &str, approval: i64) -> Result<()> {
        // Changing rooms must not move approval past unprocessed messages.
        // Once locked, the switch confirmation is permanent across changes.
        self.0.execute("INSERT INTO owner VALUES(1,?1,?2,?3,0,0,?4)
            ON CONFLICT(id) DO UPDATE SET user=?1,master=?2,setup_room=?3,
            verified=CASE WHEN user=?1 AND master=?2 THEN verified ELSE 0 END,
            approved_ms=CASE WHEN user=?1 AND master=?2 AND approved_ms>0 THEN approved_ms ELSE ?4 END",
            params![user,master,room,approval])?;
        Ok(())
    }

    pub fn require_setup(&self) -> Result<()> {
        if self.owner()?.is_some_and(|o| o.setup_room.is_empty()) {
            return Err("setup_required".into());
        }
        Ok(())
    }

    // A shared group can contain both the former and the next owner. Re-scan
    // for the new sender without erasing acknowledgements from the old one.
    pub fn track_owner(&self, room: &str, user: &str) -> Result<()> {
        if self.peer(room).is_ok_and(|existing| existing == user) {
            return Ok(());
        }
        let tx = self.0.unchecked_transaction()?;
        if tx.execute(
            "UPDATE watches SET peer=?2,wake=0 WHERE room=?1 AND peer<>?2",
            params![room, user],
        )? > 0
        {
            tx.execute("DELETE FROM catchup WHERE room=?1", [room])?;
            tx.execute("DELETE FROM scans WHERE room=?1", [room])?;
        }
        tx.execute(
            "INSERT OR IGNORE INTO watches(room,peer) VALUES(?1,?2)",
            params![room, user],
        )?;
        tx.commit()?;
        Ok(())
    }
}

pub async fn check_pin(chat: &Chat, o: &Owner) -> Result<()> {
    if o.verified {
        chat.require_account_key(&o.user, &o.master).await?;
    } else if chat.master_public_key(&o.user).await? != o.master {
        return Err(did_chat_core::Error::VerifiedUserChangedIdentity.into());
    }
    Ok(())
}

async fn check_setup(chat: &Chat, store: &Store, o: &mut Owner) -> Result<()> {
    if o.verified {
        return check_pin(chat, o).await;
    }
    if chat.room_membership(&o.setup_room).await? != RoomMembership::Joined {
        return Err("setup_room_unavailable".into());
    }
    if chat.room_encryption(&o.setup_room).await? != RoomEncryption::Encrypted {
        return Err("encryption_required".into());
    }
    let members = chat.room_members(&o.setup_room).await?;
    match members
        .iter()
        .find(|m| m.user_id == o.user)
        .map(|m| m.membership)
    {
        Some(RoomMembership::Invited) => return check_pin(chat, o).await,
        Some(RoomMembership::Joined) => {}
        _ => return Err("invitation_declined".into()),
    }
    chat.verify_account_key(&o.user, &o.master).await?;
    store
        .0
        .execute("UPDATE owner SET locked=1,verified=1 WHERE id=1", [])?;
    o.verified = true;
    Ok(())
}

impl Store {
    pub fn pending_join(&self, room: &str) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM pending_joins WHERE room=?1)",
            [room],
            |row| row.get(0),
        )?)
    }
}

// Never turn a bad room into a global error. Authentication, store errors,
// deadlines and the owner pin are account-wide and must still propagate.
pub fn room_failure(err: &did_chat_core::Error) -> bool {
    use did_chat_core::Error;
    match err {
        Error::Room | Error::MatrixUnavailable(_) => true,
        Error::RoomLeaveUncertain { matrix_code, .. } => !matches!(
            matrix_code.as_deref(),
            Some("M_UNKNOWN_TOKEN" | "M_MISSING_TOKEN")
        ),
        Error::Matrix(_) => err.is_room_http_failure(),
        _ => false,
    }
}

/// A room under backoff must not put the sync loop to sleep. Keep the
/// deadline across foreground handoffs and revisit the room on the next sync.
#[derive(Default)]
pub struct Retries(HashMap<String, (u32, Instant)>);

impl Retries {
    pub fn pending(&self, room: &str) -> bool {
        self.0
            .get(room)
            .is_some_and(|(_, until)| Instant::now() < *until)
    }
    pub fn timeout(&self, poll_ms: u32) -> u32 {
        let now = Instant::now();
        self.0
            .values()
            .filter(|(_, until)| *until > now)
            .fold(poll_ms, |ms, (_, until)| {
                ms.min((*until - now).as_millis().min(u32::MAX as u128) as u32)
            })
    }
    pub fn clear(&mut self, room: &str) {
        self.0.remove(room);
    }
    pub fn defer(&mut self, room: &str, error: &did_chat_core::Error) {
        let minimum = error.matrix_read_retry_delay().unwrap_or_default();
        let (failures, deadline) = self.0.entry(room.into()).or_insert((0, Instant::now()));
        let delay = Duration::from_secs((1_u64 << (*failures).min(5)).min(30)).max(minimum);
        *failures = failures.saturating_add(1);
        *deadline = Instant::now()
            .checked_add(delay)
            .unwrap_or_else(|| Instant::now() + Duration::from_secs(u32::MAX.into()));
        eprintln!(
            "{}",
            serde_json::json!({"status":"reconnecting","retry_ms":delay.as_millis()})
        );
    }
}

pub async fn member_count(chat: &Chat, room: &str, user: &str) -> Result<Option<usize>> {
    if chat.room_membership(room).await? != RoomMembership::Joined
        || chat.room_encryption(room).await? != RoomEncryption::Encrypted
    {
        return Ok(None);
    }
    let members = chat.room_members(room).await?;
    Ok(members
        .iter()
        .any(|m| m.user_id == user && m.membership == RoomMembership::Joined)
        .then(|| members.len().saturating_sub(2)))
}

impl Store {
    fn tracked(&self, room: &str) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM watches WHERE room=?1)",
            [room],
            |r| r.get(0),
        )?)
    }
    fn unavailable_since(&self, room: &str) -> Result<Option<i64>> {
        Ok(self
            .0
            .query_row(
                "SELECT since_ms FROM unreadable WHERE room=?1",
                [room],
                |r| r.get(0),
            )
            .optional()?)
    }

    fn readable(&self, room: &str) -> Result<()> {
        self.0
            .execute("DELETE FROM unreadable WHERE room=?1", [room])?;
        Ok(())
    }
}

#[derive(Default)]
pub struct Batch {
    pub routes: Vec<Route>,
    unreadable: BTreeMap<String, i64>,
}

impl Batch {
    pub fn report(&self, mut value: Value) -> Value {
        value["unreadable_rooms"] = Value::Array(
            self.unreadable
                .iter()
                .map(|(room, since)| json!({"room_id":room,"since_ms":since}))
                .collect(),
        );
        value
    }
}

pub enum Progress<'a> {
    Ready,
    Checked(Option<&'a Route>, &'a Batch),
}

pub struct Updates<'a> {
    pub inbox: &'a did_chat_core::InboxSync,
    pub previous: &'a HashSet<String>,
    pub periodic: bool,
    pub setup: bool,
}

// A job owns just one room. No transaction or mutable store borrow crosses
// an await. An interrupted join/leave is reconciled from the next sync.
struct Job {
    room: String,
    peer: String,
    owner: bool,
    invited: bool,
    named: bool,
}

impl Job {
    async fn read(
        &self,
        chat: &Chat,
        store: &Store,
        updates: Option<&Updates<'_>>,
    ) -> Result<Option<Route>> {
        let (room, peer) = (&self.room, &self.peer);
        let pending: Option<(String, bool)> = store
            .0
            .query_row(
                "SELECT owner,leaving FROM pending_joins WHERE room=?1",
                [room],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if self.invited {
            if !self.owner || chat.invitation_sender(room).await? != *peer {
                return self.absent();
            }
            store.0.execute(
                "INSERT OR REPLACE INTO pending_joins VALUES(?1,?2,0)",
                params![room, peer],
            )?;
            chat.join(room).await?;
        }
        let others = if self.owner {
            if self.invited || pending.is_some() {
                match chat.room_membership(room).await? {
                    RoomMembership::Joined => (),
                    RoomMembership::Left | RoomMembership::Banned => {
                        store
                            .0
                            .execute("DELETE FROM pending_joins WHERE room=?1", [room])?;
                        return self.absent();
                    }
                    _ => return self.absent(),
                }
                // Once a leave was decided, a later encryption event cannot
                // make the room eligible for reads or sends.
                let leaving = !self.invited
                    && pending.is_some_and(|(user, leaving)| leaving || user != *peer);
                let count = if leaving {
                    None
                } else {
                    member_count(chat, room, peer).await?
                };
                let Some(count) = count else {
                    store
                        .0
                        .execute("UPDATE pending_joins SET leaving=1 WHERE room=?1", [room])?;
                    chat.leave(room).await?;
                    return self.absent();
                };
                store
                    .0
                    .execute("DELETE FROM pending_joins WHERE room=?1", [room])?;
                count
            } else {
                let Some(count) = member_count(chat, room, peer).await? else {
                    return self.absent();
                };
                count
            }
        } else {
            if pending.is_some() {
                return Err("joined_encrypted_room_required".into());
            }
            crate::validate_room(chat, room, peer).await?;
            0
        };
        if self.owner {
            store.track_owner(room, peer)?;
        } else {
            store.watch(room, peer)?;
        }
        if let Some(u) = updates
            && let Some(page) = u.inbox.rooms.get(room)
        {
            store.ingest(room, page, chat.user_id(), peer, false)?;
        }
        let reconcile = match updates {
            None => true,
            // The setup probe finishes when the owner is verified. Re-read
            // the head with that trust if sync did not already show work.
            // Leave all history cursors untouched for poll and the hook.
            Some(u) if u.setup => {
                if store.pending(room, crate::now())? == 0 {
                    let head = chat.room_history(room, None, 50).await?;
                    store.ingest(room, &head, chat.user_id(), peer, false)?;
                }
                false
            }
            Some(u) => {
                u.inbox.reconcile
                    || !u.previous.contains(room)
                    || u.periodic && store.recovery_pending(room)?
            }
        };
        if reconcile {
            crate::recover(chat, store, room, peer).await?;
        }
        Ok(Some(Route {
            room: room.clone(),
            peer: peer.clone(),
            others,
        }))
    }

    fn absent(&self) -> Result<Option<Route>> {
        if self.named {
            Err("owner_not_in_room".into())
        } else {
            Ok(None)
        }
    }
}

/// Resolve the owner pin once for this sync, before starting any room job.
/// Run independent requests together, so a stalled room costs at most one
/// transport timeout. Only successful rooms contribute to leases and wakes.
pub async fn scan(
    chat: &Chat,
    store: &Store,
    rooms: &[String],
    peers: &[String],
    retries: &mut Retries,
    updates: Option<Updates<'_>>,
    mut ready: impl FnMut(Progress<'_>) -> Result<()>,
) -> Result<Batch> {
    let mut batch = Batch::default();
    let mut owner = store.owner()?;
    let named = !rooms.is_empty();
    if !named && owner.is_none() {
        return Err("owner_required".into());
    }
    let mut invites = HashSet::new();
    if let Some(o) = owner.as_mut().filter(|o| !named || peers.contains(&o.user)) {
        check_setup(chat, store, o).await?;
        if o.verified {
            invites.extend(chat.invites().await?);
        } else if !named {
            ready(Progress::Ready)?;
            return Ok(batch);
        }
    }
    if !named {
        ready(Progress::Ready)?;
    }
    let targets: Vec<_> = if named {
        rooms.iter().cloned().zip(peers.iter().cloned()).collect()
    } else {
        let user = &owner.as_ref().ok_or("owner_required")?.user;
        let mut ids = chat.joined_room_ids().await?;
        ids.extend(invites.iter().cloned());
        ids.extend(
            store
                .0
                .prepare("SELECT room FROM pending_joins")?
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        );
        ids.sort();
        ids.dedup();
        ids.into_iter().map(|id| (id, user.clone())).collect()
    };
    let mut jobs = FuturesUnordered::new();
    let updates = updates.as_ref();
    for (room, peer) in targets {
        let saved = owner.as_ref().filter(|o| o.user == peer);
        if let Some(o) = saved
            && !o.verified
        {
            if room == o.setup_room {
                continue;
            }
            return Err("owner_not_verified".into());
        }
        let invited = invites.contains(&room);
        // A timed wait may return while a retry is still in flight.
        // Carry the first failure forward until the read actually succeeds.
        if let Some(since) = store.unavailable_since(&room)? {
            batch.unreadable.insert(room.clone(), since);
        }
        if retries.pending(&room) {
            continue;
        }
        let job = Job {
            room,
            peer,
            owner: saved.is_some(),
            invited,
            named,
        };
        jobs.push(async move {
            let result = job.read(chat, store, updates).await;
            (job, result)
        });
    }
    while let Some((job, result)) = jobs.next().await {
        let room = &job.room;
        let route = match result {
            Ok(route) => {
                retries.clear(room);
                store.readable(room)?;
                batch.unreadable.remove(room);
                route
            }
            Err(err) if err.downcast_ref().is_some_and(room_failure) => {
                let error = *err.downcast::<did_chat_core::Error>()?;
                if !store.pending_join(room)? && (!job.invited || store.tracked(room)?) {
                    store.0.execute(
                        "INSERT OR IGNORE INTO unreadable VALUES(?1,?2)",
                        params![room, timestamp()],
                    )?;
                    if let Some(since) = store.unavailable_since(room)? {
                        batch.unreadable.insert(room.clone(), since);
                    }
                }
                if named {
                    return Err(did_chat_core::Error::MatrixUnavailable(
                        error.matrix_read_retry_delay().unwrap_or_default(),
                    )
                    .into());
                }
                retries.defer(room, &error);
                None
            }
            Err(e) => return Err(e),
        };
        if named && route.is_some() && batch.routes.is_empty() {
            ready(Progress::Ready)?;
        }
        ready(Progress::Checked(route.as_ref(), &batch))?;
        if let Some(route) = route {
            batch.routes.push(route);
        }
    }
    if named && batch.routes.is_empty() {
        ready(Progress::Ready)?;
    }
    Ok(batch)
}
