use crate::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs::OpenOptions, os::unix::fs::OpenOptionsExt, path::Path};
pub struct Store(pub Connection);
impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        let p = dir.join("client.sqlite");
        if !p.exists() {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&p)?;
        }
        crate::identity::private_file(&p)?;
        let db = Connection::open(p)?;
        db.execute_batch("PRAGMA synchronous=FULL;
          CREATE TABLE IF NOT EXISTS owner(id INTEGER PRIMARY KEY CHECK(id=1),user TEXT NOT NULL,master TEXT NOT NULL,setup_room TEXT NOT NULL,locked INTEGER NOT NULL,verified INTEGER NOT NULL,approved_ms INTEGER NOT NULL);
          CREATE TABLE IF NOT EXISTS pending_joins(room TEXT PRIMARY KEY,owner TEXT NOT NULL,leaving INTEGER NOT NULL);
          CREATE TABLE IF NOT EXISTS provider(id INTEGER PRIMARY KEY CHECK(id=1),issuer TEXT NOT NULL);
          CREATE TABLE IF NOT EXISTS binding(id INTEGER PRIMARY KEY CHECK(id=1), home TEXT NOT NULL, namespace TEXT NOT NULL, did TEXT NOT NULL);
          CREATE TABLE IF NOT EXISTS inbox(room TEXT NOT NULL,event TEXT NOT NULL,sender TEXT NOT NULL,body TEXT,ts INTEGER NOT NULL,issue TEXT,ack INTEGER NOT NULL DEFAULT 0,lease INTEGER NOT NULL DEFAULT 0,attempts INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(room,event));
          DROP INDEX IF EXISTS pending_events;
          CREATE INDEX IF NOT EXISTS eligible_events ON inbox(room,lease) WHERE ack=0 AND body IS NOT NULL;
          CREATE TABLE IF NOT EXISTS unreadable(room TEXT PRIMARY KEY,since_ms INTEGER NOT NULL);
          CREATE INDEX IF NOT EXISTS missing_keys ON inbox(room) WHERE body IS NULL;
          CREATE TABLE IF NOT EXISTS watches(room TEXT PRIMARY KEY,peer TEXT NOT NULL,wake INTEGER NOT NULL DEFAULT 0);
          CREATE TABLE IF NOT EXISTS notified(room TEXT NOT NULL,event TEXT NOT NULL,PRIMARY KEY(room,event));
          CREATE TABLE IF NOT EXISTS catchup(room TEXT PRIMARY KEY, frontier TEXT, target TEXT, cursor TEXT);
          CREATE TABLE IF NOT EXISTS scans(room TEXT PRIMARY KEY,cursor TEXT);
          CREATE TABLE IF NOT EXISTS outbox(key TEXT PRIMARY KEY,hash TEXT NOT NULL,event TEXT);")?;
        // A legacy intent without an event remains uncertain by default.
        if !db
            .prepare("SELECT * FROM outbox")?
            .column_names()
            .contains(&"not_started")
        {
            db.execute(
                "ALTER TABLE outbox ADD COLUMN not_started INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }
        if !db
            .prepare("SELECT * FROM inbox")?
            .column_names()
            .contains(&"mentions_self")
        {
            db.execute(
                "ALTER TABLE inbox ADD COLUMN mentions_self INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }
        // Release invalidates the lease immediately. The separate retry time
        // survives release, restarts and redelivery under a different lease ID.
        if !db
            .prepare("SELECT * FROM inbox")?
            .column_names()
            .contains(&"retry_at")
        {
            db.execute(
                "ALTER TABLE inbox ADD COLUMN retry_at INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }
        if !db
            .prepare("SELECT * FROM inbox")?
            .column_names()
            .contains(&"first_seen")
        {
            db.execute_batch(
                "ALTER TABLE inbox ADD COLUMN first_seen INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        db.execute(
            "UPDATE inbox SET first_seen=?1 WHERE first_seen=0 AND body IS NULL",
            [crate::now()],
        )?;
        // Keep the same eligibility rule for fresh wakes, reminders and leases.
        // Derive authority from the current watch and verified owner, never the tag.
        db.execute_batch("
          CREATE INDEX IF NOT EXISTS mentions ON inbox(room,ts DESC,event DESC) WHERE mentions_self=1;
          CREATE TABLE IF NOT EXISTS room_access(room TEXT PRIMARY KEY, since_ms INTEGER NOT NULL);
          CREATE INDEX IF NOT EXISTS delivery_timers ON inbox(room)
            WHERE ack=0 AND (lease>0 OR retry_at>0 OR body IS NULL);
          CREATE TEMP VIEW routed AS
            SELECT i.*, w.peer AS watch_peer,
              CASE WHEN i.body IS NOT NULL THEN 0
                   WHEN i.sender=o.user AND i.ts>=o.approved_ms AND i.ts>=a.since_ms
                   THEN i.first_seen+300 END AS readable_at
            FROM inbox i LEFT JOIN room_access a ON a.room=i.room
            LEFT JOIN watches w ON w.room=i.room
            LEFT JOIN owner o ON o.user=w.peer AND o.verified=1
            WHERE i.sender=COALESCE(w.peer,i.sender)
               OR (o.id IS NOT NULL AND i.mentions_self=1 AND i.ts>=o.approved_ms
                   AND i.event IN (SELECT t.event FROM inbox t WHERE t.room=i.room
                     AND t.mentions_self=1 AND t.sender<>w.peer AND t.ts>=o.approved_ms
                     ORDER BY t.ts DESC,t.event DESC LIMIT 20));")?;
        let store = Self(db);
        store.bound_timers(crate::now())?;
        Ok(store)
    }

    // A corrected clock cannot leave a delivery further in the future than
    // its full original delay. Keep the lease ID valid for the current worker.
    pub fn bound_timers(&self, now: i64) -> Result<()> {
        self.0.execute(
            "UPDATE inbox SET
                lease=min(lease, ?1 + CASE WHEN attempts>5 THEN 3600 ELSE 600 END),
                retry_at=min(retry_at, ?1+3600),
                first_seen=min(first_seen, ?1)
             WHERE ack=0 AND (lease>0 OR retry_at>0 OR body IS NULL)
               AND (lease > ?1 + CASE WHEN attempts>5 THEN 3600 ELSE 600 END
                    OR retry_at > ?1+3600 OR first_seen > ?1)",
            [now],
        )?;
        Ok(())
    }
    pub fn bind(&self, home: &str, namespace: &str, did: &str) -> Result<()> {
        self.0.execute(
            "INSERT OR IGNORE INTO binding VALUES(1,?1,?2,?3)",
            params![home, namespace, did],
        )?;
        let found = self.binding()?.ok_or("missing_binding")?;
        if found != (home.into(), namespace.into(), did.into()) {
            return Err("state_bound_to_other_identity_or_server".into());
        }
        Ok(())
    }
    pub fn binding(&self) -> Result<Option<(String, String, String)>> {
        Ok(self
            .0
            .query_row(
                "SELECT home,namespace,did FROM binding WHERE id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?)
    }
    pub fn ingest(
        &self,
        room: &str,
        page: &did_chat_core::HistoryPage,
        owner: &str,
        peer: &str,
        save_cursor: bool,
    ) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        Self::ingest_rows(&tx, room, page, owner, peer)?;
        if save_cursor {
            tx.execute("INSERT INTO scans VALUES(?1,?2) ON CONFLICT(room) DO UPDATE SET cursor=excluded.cursor",params![room,page.next])?;
        }
        tx.commit()?;
        Ok(())
    }
    fn ingest_rows(
        db: &Connection,
        room: &str,
        page: &did_chat_core::HistoryPage,
        owner: &str,
        peer: &str,
    ) -> Result<()> {
        let approval: Option<i64> = db
            .query_row(
                "SELECT approved_ms FROM owner WHERE verified=1 AND user=?1",
                [peer],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(since) = page.access_ms {
            db.execute("INSERT INTO room_access VALUES(?1,?2) ON CONFLICT(room) DO UPDATE SET since_ms=min(room_access.since_ms,excluded.since_ms)",params![room,since])?;
        }
        let mut tagged = false;
        for e in &page.entries {
            if e.sender == owner {
                continue;
            }
            if e.sender != peer {
                if !e.mentions_self || !approval.is_some_and(|t| e.timestamp_ms as i64 >= t) {
                    continue;
                }
                tagged = true;
            }
            db.execute("INSERT INTO inbox(room,event,sender,body,ts,issue,mentions_self,first_seen) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
              ON CONFLICT(room,event) DO UPDATE SET body=excluded.body,issue=excluded.issue,mentions_self=excluded.mentions_self
              WHERE excluded.body IS NOT NULL AND inbox.body IS NULL",
              params![room,e.event_id,e.sender,e.body,e.timestamp_ms,e.decryption_issue,e.mentions_self,crate::now()])?;
        }
        if tagged {
            // The window includes acknowledged items so backfill never revives
            // overflow. Retain delivered rows for outstanding leases and acks.
            db.execute("DELETE FROM inbox WHERE room=?1 AND attempts=0 AND sender<>?2 AND mentions_self=1
                AND event NOT IN (SELECT event FROM inbox WHERE room=?1 AND sender<>?2 AND mentions_self=1
                                  ORDER BY ts DESC,event DESC LIMIT 20)", params![room, peer])?;
        }
        Ok(())
    }
    pub fn restart_catchup(&self, room: &str) -> Result<()> {
        self.0.execute(
            "UPDATE catchup SET cursor=NULL,target=NULL WHERE room=?1",
            [room],
        )?;
        Ok(())
    }
    pub fn catchup_cursor(&self, room: &str) -> Result<Option<String>> {
        Ok(self
            .0
            .query_row("SELECT cursor FROM catchup WHERE room=?1", [room], |r| {
                r.get(0)
            })
            .optional()?
            .flatten())
    }
    // Frontier advances only when every page down to the previous frontier has
    // been durably ingested. Independent from the older-history scan cursor.
    pub fn catchup_page(
        &self,
        room: &str,
        page: &did_chat_core::HistoryPage,
        owner: &str,
        peer: &str,
    ) -> Result<bool> {
        let tx = self.0.unchecked_transaction()?;
        let (frontier, target): (Option<String>, Option<String>) = tx
            .query_row(
                "SELECT frontier,target FROM catchup WHERE room=?1",
                [room],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .unwrap_or_default();
        let target = target.or_else(|| page.entries.last().map(|e| e.event_id.clone()));
        let complete = page.next.is_none()
            || frontier
                .as_ref()
                .is_some_and(|id| page.entries.iter().any(|e| &e.event_id == id));
        Self::ingest_rows(&tx, room, page, owner, peer)?;
        let (new_frontier, new_target, cursor) = if complete {
            (target.or(frontier), None, None)
        } else {
            (frontier, target, page.next.clone())
        };
        tx.execute("INSERT INTO catchup VALUES(?1,?2,?3,?4) ON CONFLICT(room) DO UPDATE SET frontier=excluded.frontier,target=excluded.target,cursor=excluded.cursor", params![room,new_frontier,new_target,cursor])?;
        tx.commit()?;
        Ok(complete)
    }
    pub fn peer(&self, room: &str) -> Result<String> {
        Ok(self
            .0
            .query_row("SELECT peer FROM watches WHERE room=?1", [room], |r| {
                r.get(0)
            })?)
    }
    pub fn cursor(&self, room: &str) -> Result<Option<String>> {
        Ok(self
            .0
            .query_row("SELECT cursor FROM scans WHERE room=?1", [room], |r| {
                r.get(0)
            })
            .optional()?
            .flatten())
    }
    pub fn pending(&self, room: &str, now: i64) -> Result<i64> {
        Ok(self.0.query_row("SELECT count(*) FROM routed WHERE room=?1 AND ack=0 AND readable_at<=?2 AND lease<=?2 AND retry_at<=?2 AND ts>=COALESCE((SELECT approved_ms FROM owner WHERE user=routed.sender),0)",params![room,now],|r|r.get(0))?)
    }
    pub fn recovery_pending(&self, room: &str) -> Result<bool> {
        Ok(self.catchup_cursor(room)?.is_some()
            || self.cursor(room)?.is_some()
            || self.0.query_row(
                "SELECT EXISTS(SELECT 1 FROM inbox WHERE room=?1 AND body IS NULL)",
                [room],
                |r| r.get(0),
            )?)
    }
    #[cfg(test)]
    fn lease(&mut self, room: &str, now: i64, limit: u32) -> Result<Value> {
        let peer = self.peer(room).or_else(|_| {
            self.0
                .query_row(
                    "SELECT sender FROM inbox WHERE room=?1 LIMIT 1",
                    [room],
                    |r| r.get(0),
                )
                .optional()
                .map(Option::unwrap_or_default)
        })?;
        self.lease_routes(
            &[crate::owner::Route {
                room: room.to_owned(),
                peer,
                others: 0,
            }],
            now,
            limit,
        )
    }

    pub fn lease_routes(
        &mut self,
        routes: &[crate::owner::Route],
        now: i64,
        limit: u32,
    ) -> Result<Value> {
        let owner = self.owner()?.filter(|o| o.verified);
        let targets: Vec<_> = routes
            .iter()
            .map(|r| (&r.room, &r.peer, r.others))
            .collect();
        let mut out = Vec::new();
        let mut earliest = None;
        let tx = self.0.transaction()?;
        {
            // A room with an incomplete forward scan waits for its missing
            // middle. Other rooms still participate in the global limit.
            let mut q = tx.prepare(
                "SELECT room,event,sender,body,ts,attempts,json_extract(value,'$[2]'),mentions_self
                FROM json_each(?1) JOIN routed i ON i.room=json_extract(value,'$[0]') AND COALESCE(i.watch_peer,i.sender)=json_extract(value,'$[1]')
                WHERE ack=0 AND readable_at<=?2 AND lease<=?2 AND retry_at<=?2
                AND NOT EXISTS(SELECT 1 FROM catchup c WHERE c.room=i.room AND c.cursor IS NOT NULL)
                ORDER BY (i.sender IS ?4) DESC,ts,room,event LIMIT ?3",
            )?;
            let rows = q
                .query_map(
                    params![
                        serde_json::to_string(&targets)?,
                        now,
                        limit,
                        owner.as_ref().map(|o| &o.user)
                    ],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, Option<String>>(3)?,
                            r.get::<_, i64>(4)?,
                            r.get::<_, i64>(5)?,
                            r.get::<_, usize>(6)?,
                            r.get::<_, bool>(7)?,
                        ))
                    },
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for (room, event, sender, body, ts, attempts, others, mentions_self) in rows {
                let expires = now + if attempts < 5 { 600 } else { 3600 };
                earliest = Some(earliest.map_or(expires, |end: i64| end.min(expires)));
                tx.execute(
                    "UPDATE inbox SET lease=?3,retry_at=?4,attempts=attempts+1 WHERE room=?1 AND event=?2",
                    params![room, event, expires, if attempts < 5 {0} else {expires}],
                )?;
                let from = owner.as_ref().filter(|o| o.user == sender);
                out.push(json!({
                    "message_id":event, "room_id":room, "sender":sender, "text":body,
                    "sent_at_ms":ts, "delivery_count":attempts+1, "lease_id":(attempts+1).to_string(),
                    "other_members":others, "mentions_self":mentions_self, "unreadable":body.is_none(),"from_owner":body.is_some() && from.is_some(),
                    "before_approval":from.is_some_and(|o|ts<o.approval)
                }));
            }
        }
        tx.commit()?;
        self.with_progress(
            routes,
            json!({"messages":out,"lease_expires_at":earliest.unwrap_or(now+600)}),
        )
    }
    pub fn finish(
        &self,
        room: &str,
        event: &str,
        lease_id: &str,
        now: i64,
        ack: bool,
    ) -> Result<Value> {
        let status: Option<(i64, i64, i64)> = self
            .0
            .query_row(
                "SELECT ack,attempts,lease FROM inbox WHERE room=?1 AND event=?2",
                params![room, event],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let state = match status {
            None => "unknown",
            Some((_, attempts, _)) if lease_id != attempts.to_string() => "stale_lease",
            Some((1, _, _)) => "already_acked",
            Some((_, _, expiry)) if expiry <= now => "stale_lease",
            Some(_) => {
                self.0.execute(
                    "UPDATE inbox SET ack=?3,lease=0 WHERE room=?1 AND event=?2",
                    params![room, event, ack],
                )?;
                if ack { "acked" } else { "released" }
            }
        };
        Ok(json!({"message_id":event,"lease_id":lease_id,"status":state}))
    }
    pub fn previous_send(&self, key: &str, room: &str, text: &str) -> Result<Option<Value>> {
        let hash = format!("{:x}", Sha256::digest(serde_json::to_vec(&(room, text))?));
        let existing: Option<(String, Option<String>, bool)> = self
            .0
            .query_row(
                "SELECT hash,event,not_started FROM outbox WHERE key=?1",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        match existing {
            Some((old, _, _)) if old != hash => Err("idempotency_key_content_mismatch".into()),
            Some((_, Some(event), _)) => Ok(Some(
                json!({"status":"sent","event_id":event,"duplicate":true}),
            )),
            Some((_, None, true)) => Ok(None),
            Some((_, None, false)) => {
                Ok(Some(json!({"status":"uncertain","retry_suppressed":true})))
            }
            None => Ok(None),
        }
    }
    pub fn prepare_send(&self, key: &str, room: &str, text: &str) -> Result<Option<Value>> {
        let hash = format!("{:x}", Sha256::digest(serde_json::to_vec(&(room, text))?));
        if let Some(previous) = self.previous_send(key, room, text)? {
            return Ok(Some(previous));
        }
        // Restore conservative crash semantics atomically before another attempt.
        if self.0.execute(
            "INSERT INTO outbox(key,hash) VALUES(?1,?2)
             ON CONFLICT(key) DO UPDATE SET not_started=0
             WHERE outbox.not_started=1 AND outbox.hash=excluded.hash AND outbox.event IS NULL",
            params![key, hash],
        )? != 1
        {
            return Err("idempotency_key_content_mismatch".into());
        }
        Ok(None)
    }
    pub fn not_started(&self, key: &str) -> Result<()> {
        self.0.execute(
            "UPDATE outbox SET not_started=1 WHERE key=?1 AND event IS NULL",
            [key],
        )?;
        Ok(())
    }
    pub fn sent(&self, key: &str, event: &str) -> Result<()> {
        self.0.execute(
            "UPDATE outbox SET event=?2 WHERE key=?1",
            params![key, event],
        )?;
        Ok(())
    }
    pub fn watch(&self, room: &str, peer: &str) -> Result<()> {
        self.0.execute(
            "INSERT OR IGNORE INTO watches(room,peer) VALUES(?1,?2)",
            params![room, peer],
        )?;
        let previous: String =
            self.0
                .query_row("SELECT peer FROM watches WHERE room=?1", [room], |r| {
                    r.get(0)
                })?;
        if previous != peer {
            return Err("room_bound_to_other_peer".into());
        }
        Ok(())
    }
    pub fn set_cursor(&self, room: &str, cursor: Option<String>) -> Result<()> {
        self.0.execute("INSERT INTO scans VALUES(?1,?2) ON CONFLICT(room) DO UPDATE SET cursor=excluded.cursor",params![room,cursor])?;
        Ok(())
    }
    pub fn wake(&self, room: &str, now: i64) -> Result<i64> {
        let count = self.pending(room, now)?;
        if count == 0 {
            return Ok(0);
        }
        let tx = self.0.unchecked_transaction()?;
        // A fresh eligible event, including one decrypted late, must wake
        // immediately even if the previous message arrived a second ago.
        let fresh = tx.execute(
            "INSERT OR IGNORE INTO notified SELECT room,event FROM routed
             WHERE room=?1 AND ack=0 AND readable_at<=?2 AND lease<=?2 AND retry_at<=?2 AND ts>=COALESCE((SELECT approved_ms FROM owner WHERE user=routed.sender),0)",
            params![room, now],
        )?;
        let last: i64 = tx.query_row("SELECT wake FROM watches WHERE room=?1", [room], |r| {
            r.get(0)
        })?;
        let signal = fresh > 0 || now < last || now - last >= 60;
        if signal {
            tx.execute(
                "UPDATE watches SET wake=?2 WHERE room=?1",
                params![room, now],
            )?;
        }
        tx.commit()?;
        Ok(if signal { count } else { 0 })
    }
    pub fn with_progress(&self, routes: &[crate::owner::Route], mut out: Value) -> Result<Value> {
        let (mut catchup, mut backfill) = (false, false);
        for r in routes {
            catchup |= self.catchup_cursor(&r.room)?.is_some();
            backfill |= self.cursor(&r.room)?.is_some();
        }
        out["catchup_pending"] = json!(catchup);
        out["backfill_pending"] = json!(backfill);
        Ok(out)
    }
    pub fn wait_routes(&self, routes: &[crate::owner::Route], now: i64) -> Result<Value> {
        let mut count = 0;
        for r in routes {
            count += self.wake(&r.room, now)?;
        }
        self.with_progress(routes, json!({"wake":count>0,"count":count}))
    }
    pub fn counts(&self) -> Result<Value> {
        let (pending,failed,undecryptable):(i64,i64,i64)=self.0.query_row("SELECT coalesce(sum(ack=0 AND attempts<5 AND body IS NOT NULL),0),coalesce(sum(ack=0 AND attempts>=5),0),coalesce(sum(ack=0 AND body IS NULL),0) FROM routed",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        Ok(json!({"pending":pending,"failed":failed,"undecryptable":undecryptable}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use did_chat_core::{HistoryEntry, HistoryPage};
    fn page(body: Option<&str>) -> HistoryPage {
        HistoryPage {
            access_ms: None,
            entries: vec![HistoryEntry {
                mentions_self: false,
                event_id: "$one".into(),
                sender: "@peer:example.test".into(),
                body: body.map(str::to_owned),
                timestamp_ms: 1,
                decryption_issue: if body.is_none() {
                    Some("missing_room_key".into())
                } else {
                    None
                },
            }],
            next: Some("older".into()),
        }
    }
    fn history(high: usize, low: usize) -> HistoryPage {
        let end = high.saturating_sub(50).max(low);
        HistoryPage {
            access_ms: None,
            entries: (end..high)
                .map(|n| HistoryEntry {
                    mentions_self: false,
                    event_id: format!("${n}"),
                    sender: "peer".into(),
                    body: Some(format!("message {n}")),
                    timestamp_ms: n as u64,
                    decryption_issue: None,
                })
                .collect(),
            next: (end > low).then(|| end.to_string()),
        }
    }
    #[test]
    fn undecryptable_wake_is_delayed_and_never_grants_authority() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path()).unwrap();
        let peer = "@peer:example.test";
        s.save_owner(peer, "pin", "!room", 100).unwrap();
        s.0.execute("UPDATE owner SET verified=1", []).unwrap();
        s.track_owner("!room", peer).unwrap();
        let start = crate::now();
        for (ts, sender) in [(50, peer), (150, peer), (250, "other"), (300, peer)] {
            let mut p = page(None);
            p.entries[0].timestamp_ms = ts;
            p.entries[0].event_id = format!("event-{ts}");
            p.entries[0].sender = sender.into();
            s.ingest("!room", &p, "me", peer, false).unwrap();
        }
        s.0.execute("INSERT INTO room_access VALUES('!room',200)", [])
            .unwrap();
        assert_eq!(s.wake("!room", start + 299).unwrap(), 0);
        assert_eq!(s.wake("!room", start + 301).unwrap(), 1);
        let b = s
            .lease_routes(
                &[crate::owner::Route {
                    room: "!room".into(),
                    peer: peer.into(),
                    others: 1,
                }],
                start + 301,
                20,
            )
            .unwrap();
        assert_eq!(b["messages"].as_array().unwrap().len(), 1);
        let m = &b["messages"][0];
        assert_eq!(m["message_id"], "event-300");
        assert_eq!(m["unreadable"], true);
        assert_eq!(m["from_owner"], false);
        assert_eq!(m["text"], Value::Null);
    }
    #[test]
    fn preflight_retry_preserves_content_binding_and_crash_suppression() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        assert!(s.prepare_send("k", "room", "body").unwrap().is_none());
        s.not_started("k").unwrap();
        drop(s);
        let s = Store::open(dir.path()).unwrap();
        assert!(s.prepare_send("k", "room", "other").is_err());
        assert!(s.prepare_send("k", "room", "body").unwrap().is_none());
        drop(s); // Crash after reserving the retry.
        let s = Store::open(dir.path()).unwrap();
        let status = s.prepare_send("k", "room", "body").unwrap().unwrap();
        assert_eq!(status["status"], "uncertain");
        assert_eq!(status["retry_suppressed"], true);
    }
    #[test]
    fn clock_correction_bounds_leases_and_late_keys_without_early_redelivery() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        let peer = "@peer:example.test";
        s.save_owner(peer, "pin", "!room", 1).unwrap();
        s.0.execute("UPDATE owner SET verified=1", []).unwrap();
        s.track_owner("!room", peer).unwrap();
        s.0.execute("INSERT INTO room_access VALUES('!room',1)", [])
            .unwrap();
        let now = crate::now();
        let future = now + 86400;
        s.0.execute(
            "INSERT INTO inbox(room,event,sender,body,ts,attempts,lease,retry_at,first_seen) VALUES
            ('!room','leased',?1,'first',2,1,?2+600,0,?2),
            ('!room','released',?1,'sixth',3,6,0,?2+3600,?2),
            ('!room','late',?1,NULL,4,0,0,0,?2)",
            params![peer, future],
        )
        .unwrap();
        drop(s);
        let mut s = Store::open(dir.path()).unwrap();
        let now: i64 =
            s.0.query_row("SELECT first_seen FROM inbox WHERE event='late'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(now <= crate::now());
        assert_eq!(s.pending("!room", now).unwrap(), 0);
        assert_eq!(s.wake("!room", now + 301).unwrap(), 1);
        let late = s.lease("!room", now + 301, 1).unwrap();
        assert_eq!(late["messages"][0]["unreadable"], true);
        assert_eq!(
            s.finish("!room", "late", "1", now + 302, true).unwrap()["status"],
            "acked"
        );
        assert_eq!(s.pending("!room", now + 599).unwrap(), 0);
        assert_eq!(
            s.lease("!room", now + 601, 1).unwrap()["messages"][0]["delivery_count"],
            2
        );
        assert_eq!(
            s.finish("!room", "leased", "1", now + 602, true).unwrap()["status"],
            "stale_lease"
        );
        assert_eq!(
            s.finish("!room", "leased", "2", now + 602, true).unwrap()["status"],
            "acked"
        );
        assert_eq!(s.pending("!room", now + 3599).unwrap(), 0);
        assert_eq!(
            s.lease("!room", now + 3601, 1).unwrap()["messages"][0]["delivery_count"],
            7
        );
    }

    #[test]
    fn acknowledged_unreadable_is_not_an_outstanding_problem() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        s.ingest("!room", &page(None), "me", "@peer:example.test", false)
            .unwrap();
        assert_eq!(s.counts().unwrap()["undecryptable"], 1);
        s.0.execute("UPDATE inbox SET ack=1", []).unwrap();
        assert_eq!(s.counts().unwrap()["undecryptable"], 0);
    }

    #[test]
    fn stale_delivery_cannot_ack_or_release_newer_lease_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path()).unwrap();
        s.ingest(
            "!room",
            &page(Some("hello")),
            "@owner",
            "@peer:example.test",
            false,
        )
        .unwrap();
        let a = s.lease("!room", 100, 1).unwrap()["messages"][0]["lease_id"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            s.finish("!room", "$one", &a, 701, false).unwrap()["status"],
            "stale_lease"
        );
        let b = s.lease("!room", 701, 1).unwrap()["messages"][0]["lease_id"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_ne!(a, b);
        drop(s);
        let mut s = Store::open(dir.path()).unwrap();
        for ack in [false, true] {
            assert_eq!(
                s.finish("!room", "$one", &a, 702, ack).unwrap()["status"],
                "stale_lease"
            );
            assert_eq!(s.pending("!room", 702).unwrap(), 0);
        }
        assert_eq!(
            s.finish("!room", "$one", &b, 702, false).unwrap()["status"],
            "released"
        );
        let c = s.lease("!room", 703, 1).unwrap()["messages"][0]["lease_id"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            s.finish("!room", "$one", &b, 704, true).unwrap()["status"],
            "stale_lease"
        );
        assert_eq!(
            s.finish("!room", "$one", &c, 704, true).unwrap()["status"],
            "acked"
        );
        assert_eq!(
            s.finish("!room", "$one", &c, 705, true).unwrap()["status"],
            "already_acked"
        );
        assert_eq!(
            s.finish("!room", "$one", &a, 705, true).unwrap()["status"],
            "stale_lease"
        );
    }
    #[test]
    fn burst_over_page_and_budget_survives_restart_without_skipping_middle() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        // Existing frontier, plus an unrelated older backfill cursor.
        assert!(
            s.catchup_page("room", &history(50, 0), "owner", "peer")
                .unwrap()
        );
        s.set_cursor("room", Some("old-backfill".into())).unwrap();
        let mut high = 1250;
        // More than the 10-page budget arrives between invocations.
        for _ in 0..10 {
            let p = history(high, 0);
            high = p.next.as_ref().unwrap().parse().unwrap();
            assert!(!s.catchup_page("room", &p, "owner", "peer").unwrap());
        }
        drop(s);
        let s = Store::open(dir.path()).unwrap();
        assert_eq!(s.cursor("room").unwrap().as_deref(), Some("old-backfill"));
        loop {
            let high = s.catchup_cursor("room").unwrap().unwrap().parse().unwrap();
            if s.catchup_page("room", &history(high, 0), "owner", "peer")
                .unwrap()
            {
                break;
            }
        }
        assert_eq!(s.pending("room", 10000).unwrap(), 1250);
        // Another >50 burst while old catch-up was in flight: a new pass starts
        // at the head, reaches the committed frontier, and deduplicates overlap.
        let mut high = 1400;
        loop {
            let p = history(high, 0);
            if s.catchup_page("room", &p, "owner", "peer").unwrap() {
                break;
            }
            high = s.catchup_cursor("room").unwrap().unwrap().parse().unwrap();
        }
        assert_eq!(s.pending("room", 10000).unwrap(), 1400);
        assert!(s.catchup_cursor("room").unwrap().is_none());
    }
    #[test]
    fn restart_leases_ack_and_late_keys() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path()).unwrap();
        s.ingest("!room", &page(None), "@owner", "@peer:example.test", true)
            .unwrap();
        assert_eq!(s.pending("!room", 100).unwrap(), 0);
        s.ingest(
            "!room",
            &page(Some("hello")),
            "@owner",
            "@peer:example.test",
            true,
        )
        .unwrap();
        let batch = s.lease("!room", 100, 20).unwrap();
        assert_eq!(batch["messages"].as_array().unwrap().len(), 1);
        drop(s);
        let mut s = Store::open(dir.path()).unwrap();
        assert_eq!(s.cursor("!room").unwrap().as_deref(), Some("older"));
        assert_eq!(s.pending("!room", 200).unwrap(), 0);
        assert_eq!(
            s.lease("!room", 701, 20).unwrap()["messages"][0]["delivery_count"],
            2
        );
        assert_eq!(
            s.finish("!room", "$one", "2", 702, true).unwrap()["status"],
            "acked"
        );
        assert_eq!(
            s.finish("!room", "$one", "2", 702, true).unwrap()["status"],
            "already_acked"
        );
        s.ingest(
            "!room",
            &page(Some("hello")),
            "@owner",
            "@peer:example.test",
            false,
        )
        .unwrap();
        assert_eq!(s.pending("!room", 2000).unwrap(), 0);
        assert_eq!(
            s.finish("!other", "$one", "2", 702, true).unwrap()["status"],
            "unknown"
        );
    }
    #[test]
    fn uncertain_send_is_durable_and_never_repeated() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        assert!(s.prepare_send("key", "!room", "hello").unwrap().is_none());
        drop(s);
        let s = Store::open(dir.path()).unwrap();
        assert_eq!(
            s.prepare_send("key", "!room", "hello").unwrap().unwrap()["status"],
            "uncertain"
        );
        assert!(s.prepare_send("key", "!room", "changed").is_err());
        s.sent("key", "$sent").unwrap();
        assert_eq!(
            s.prepare_send("key", "!room", "hello").unwrap().unwrap()["event_id"],
            "$sent"
        );
    }
    #[test]
    fn binding_and_peer_cannot_change_and_wait_never_leases() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path()).unwrap();
        s.bind("https://example.test", "org.oma3.chat", "did:test")
            .unwrap();
        assert!(
            s.bind("https://other.test", "org.oma3.chat", "did:test")
                .is_err()
        );
        s.watch("!room", "@peer:example.test").unwrap();
        assert!(s.watch("!room", "@other").is_err());
        s.ingest(
            "!room",
            &page(Some("hello")),
            "@owner",
            "@peer:example.test",
            true,
        )
        .unwrap();
        assert_eq!(s.wake("!room", 100).unwrap(), 1);
        assert_eq!(s.wake("!room", 101).unwrap(), 0);
        assert_eq!(s.pending("!room", 101).unwrap(), 1);
        assert_eq!(
            s.lease("!room", 101, 20).unwrap()["messages"][0]["delivery_count"],
            1
        );
    }
    #[test]
    fn only_reminders_have_a_cooldown_even_across_restarts_and_late_keys() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        let peer = "@peer:example.test";
        s.watch("!room", peer).unwrap();
        s.ingest("!room", &page(Some("first")), "@owner", peer, false)
            .unwrap();
        assert_eq!(s.wake("!room", 100).unwrap(), 1);
        drop(s);
        let mut s = Store::open(dir.path()).unwrap();
        let mut second = page(None);
        second.entries[0].event_id = "$two".into();
        s.ingest("!room", &second, "@owner", peer, false).unwrap();
        assert!(s.recovery_pending("!room").unwrap());
        assert_eq!(s.wake("!room", 101).unwrap(), 0);
        second.entries[0].body = Some("decrypted".into());
        second.entries[0].decryption_issue = None;
        s.ingest("!room", &second, "@owner", peer, false).unwrap();
        assert!(!s.recovery_pending("!room").unwrap());
        assert_eq!(s.wake("!room", 102).unwrap(), 2);
        s.ingest("!room", &second, "@owner", peer, false).unwrap();
        assert_eq!(s.wake("!room", 161).unwrap(), 0);
        assert_eq!(s.wake("!room", 162).unwrap(), 2);
        assert_eq!(
            s.lease("!room", 163, 2).unwrap()["messages"][1]["delivery_count"],
            1
        );
    }
    #[test]
    fn recovery_reopens_old_failed_messages_and_backs_off_after_five() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        s.ingest(
            "!room",
            &page(Some("hello")),
            "@owner",
            "@peer:example.test",
            true,
        )
        .unwrap();
        drop(s);
        let mut now = 100;
        for attempt in 1..=7 {
            let mut s = Store::open(dir.path()).unwrap();
            assert_eq!(
                s.pending("!room", now).unwrap(),
                1,
                "lost delivery {attempt}"
            );
            let batch = s.lease("!room", now, 1).unwrap();
            assert_eq!(batch["messages"][0]["delivery_count"], attempt);
            let end = now + if attempt < 6 { 600 } else { 3600 };
            assert_eq!(batch["lease_expires_at"], end);
            if attempt >= 5 {
                assert_eq!(s.counts().unwrap()["failed"], 1);
            }
            let id = attempt.to_string();
            if attempt == 5 {
                // Existing stores contain this exact expired fifth lease.
                now = end;
                continue;
            }
            let ack = attempt == 7;
            assert_eq!(
                s.finish("!room", "$one", &id, now + 1, ack).unwrap()["status"],
                if ack { "acked" } else { "released" }
            );
            if !ack {
                assert_eq!(
                    s.finish("!room", "$one", &id, now + 2, true).unwrap()["status"],
                    "stale_lease"
                );
                if attempt >= 6 {
                    assert_eq!(s.pending("!room", end - 1).unwrap(), 0);
                    now = end;
                } else {
                    now += 2;
                }
            }
        }
        let s = Store::open(dir.path()).unwrap();
        assert_eq!(s.pending("!room", now + 7200).unwrap(), 0);
        assert_eq!(s.counts().unwrap()["failed"], 0);
    }
    #[test]
    fn other_senders_and_owner_are_not_delivered() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        s.ingest("!room", &page(Some("hello")), "@owner", "@different", true)
            .unwrap();
        s.ingest(
            "!room",
            &page(Some("hello")),
            "@peer:example.test",
            "@peer:example.test",
            true,
        )
        .unwrap();
        assert_eq!(s.pending("!room", 1000).unwrap(), 0);
    }

    #[test]
    fn owner_epoch_survives_reconnect_and_backlog_leases_are_ordered() {
        let tmp = tempfile::tempdir().unwrap();
        let mut s = Store::open(tmp.path()).unwrap();
        s.save_owner("peer", "master", "room", 100).unwrap();
        s.0.execute("UPDATE owner SET locked=1, verified=1", [])
            .unwrap();
        s.save_owner("peer", "master", "room2", 600).unwrap();
        assert_eq!(s.owner().unwrap().unwrap().approval, 100);
        s.track_owner("room", "peer").unwrap();
        s.ingest("room", &history(50, 0), "me", "peer", false)
            .unwrap();
        assert_eq!(s.wake("room", 1000).unwrap(), 0);
        for high in (50..751).step_by(50).rev() {
            s.catchup_page("room", &history(high, 0), "me", "peer")
                .unwrap();
            if high > 50 {
                assert_eq!(s.lease("room", 1001, 20).unwrap()["messages"], json!([]))
            }
        }
        assert_eq!(s.wake("room", 1001).unwrap(), 650);
        for offset in (0..750).step_by(20) {
            let leased = s.lease("room", 1002, 20).unwrap();
            for (n, msg) in leased["messages"].as_array().unwrap().iter().enumerate() {
                assert_eq!(msg["from_owner"], true);
                assert_eq!(msg["sent_at_ms"], offset + n);
                assert_eq!(msg["before_approval"], offset + n < 100);
            }
        }
        assert_eq!(s.lease("room", 1003, 20).unwrap()["messages"], json!([]));
        s.save_owner("new", "master2", "other", 1005).unwrap();
        assert!(s.owner().unwrap().unwrap().locked);
        assert_eq!(
            s.lease("room", 2000, 1).unwrap()["messages"][0]["from_owner"],
            false
        );
    }

    #[test]
    fn owner_backlogs_are_independent_across_restarts() {
        let tmp = tempfile::tempdir().unwrap();
        let mut db = Store::open(tmp.path()).unwrap();
        db.save_owner("peer", "master", "busy", 1).unwrap();
        db.0.execute("UPDATE owner SET verified=1", []).unwrap();
        let routes = ["busy", "quiet", "third"].map(|room| crate::owner::Route {
            room: room.into(),
            peer: "peer".into(),
            others: 0,
        });
        for r in &routes {
            db.track_owner(&r.room, &r.peer).unwrap();
        }
        for n in (51..=251).step_by(50) {
            db.ingest("busy", &history(n, 1), "me", "peer", false)
                .unwrap();
        }
        for room in ["quiet", "third"] {
            db.ingest(room, &history(2, 1), "me", "peer", false)
                .unwrap();
        }
        assert_eq!(db.wait_routes(&routes, 500).unwrap()["count"], 252);
        db.set_cursor("busy", Some("older".into())).unwrap();
        db.0.execute("INSERT INTO catchup(room,cursor) VALUES('busy','more')", [])
            .unwrap();
        let batch = db.lease_routes(&routes, 501, 20).unwrap();
        assert_eq!(batch["catchup_pending"], true);
        assert_eq!(batch["messages"].as_array().unwrap().len(), 2);
        assert_eq!(
            db.finish("quiet", "$1", "1", 502, true).unwrap()["status"],
            "acked"
        );
        assert_eq!(
            db.finish("third", "$1", "1", 502, false).unwrap()["status"],
            "released"
        );
        db.0.execute("DELETE FROM catchup", []).unwrap();
        drop(db);
        let mut seen = std::collections::HashSet::new();
        loop {
            let mut db = Store::open(tmp.path()).unwrap();
            let batch = db.lease_routes(&routes, 503, 20).unwrap();
            let messages = batch["messages"].as_array().unwrap();
            if messages.is_empty() {
                break;
            }
            for m in messages {
                assert!(seen.insert((m["room_id"].clone(), m["message_id"].clone())));
            }
        }
        assert_eq!(seen.len(), 251);
    }

    #[test]
    fn upgrade_preserves_a_pinned_chat_and_its_acknowledgements() {
        let tmp = tempfile::tempdir().unwrap();
        let mut db = Store::open(tmp.path()).unwrap();
        db.bind("https://example.test", "org.oma3.chat", "did:test")
            .unwrap();
        db.watch("room", "peer").unwrap();
        db.ingest("room", &history(4, 1), "me", "peer", false)
            .unwrap();
        db.lease("room", 1000, 2).unwrap();
        db.finish("room", "$1", "1", 1001, true).unwrap();
        // Recreate the published client's inbox shape with one ack, one
        // active lease, and one message the agent has never received.
        db.0.execute_batch(
            "DROP VIEW routed; DROP INDEX mentions;
            ALTER TABLE inbox DROP COLUMN mentions_self;",
        )
        .unwrap();
        drop(db);
        let mut upgraded = Store::open(tmp.path()).unwrap();
        assert_eq!(upgraded.binding().unwrap().unwrap().2, "did:test");
        assert_eq!(upgraded.peer("room").unwrap(), "peer");
        let batch = upgraded.lease("room", 1002, 20).unwrap();
        assert_eq!(batch["messages"].as_array().unwrap().len(), 1);
        assert_eq!(batch["messages"][0]["message_id"], "$3");
        assert_eq!(batch["messages"][0]["mentions_self"], false);
        assert_eq!(
            upgraded.finish("room", "$2", "1", 1003, true).unwrap()["status"],
            "acked"
        );
        assert_eq!(
            upgraded.finish("room", "$1", "1", 1003, true).unwrap()["status"],
            "already_acked"
        );
    }

    #[test]
    fn tags_follow_approval_and_leases_across_replay_and_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let mut db = Store::open(tmp.path()).unwrap();
        db.save_owner("peer", "key", "room", 100).unwrap();
        db.0.execute("UPDATE owner SET verified=1", []).unwrap();
        db.track_owner("room", "peer").unwrap();
        let mut early = history(100, 99);
        early.entries[0].sender = "guest".into();
        early.entries[0].mentions_self = true;
        db.ingest("room", &early, "me", "peer", false).unwrap();
        assert_eq!(db.wake("room", 999).unwrap(), 0);
        assert_eq!(db.lease("room", 999, 1).unwrap()["messages"], json!([]));
        let mut events = history(120, 90);
        for entry in &mut events.entries {
            entry.sender = "guest".into();
            entry.mentions_self = true;
        }
        db.ingest("room", &events, "me", "peer", false).unwrap();
        assert_eq!(db.wake("room", 1000).unwrap(), 20);
        let batch = db.lease("room", 1000, 20).unwrap();
        let first = &batch["messages"][0];
        assert_eq!(first["sent_at_ms"], 100);
        assert_eq!(first["from_owner"], false);
        assert_eq!(first["mentions_self"], true);
        let id = first["message_id"].as_str().unwrap();
        db.finish("room", id, "1", 1001, false).unwrap();
        drop(db);
        let mut db = Store::open(tmp.path()).unwrap();
        assert_eq!(db.wake("room", 1002).unwrap(), 0);
        assert_eq!(db.wake("room", 1061).unwrap(), 1);
        assert_eq!(
            db.lease("room", 1062, 1).unwrap()["messages"][0]["lease_id"],
            "2"
        );
        db.finish("room", id, "2", 1063, true).unwrap();
        db.ingest("room", &events, "me", "peer", false).unwrap();
        assert_eq!(db.lease("room", 1064, 100).unwrap()["messages"], json!([]));
        assert_eq!(
            db.0.query_row("SELECT count(*) FROM inbox WHERE ts<100", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}
