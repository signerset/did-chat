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
          CREATE TABLE IF NOT EXISTS binding(id INTEGER PRIMARY KEY CHECK(id=1), home TEXT NOT NULL, namespace TEXT NOT NULL, did TEXT NOT NULL);
          CREATE TABLE IF NOT EXISTS inbox(room TEXT NOT NULL,event TEXT NOT NULL,sender TEXT NOT NULL,body TEXT,ts INTEGER NOT NULL,issue TEXT,ack INTEGER NOT NULL DEFAULT 0,lease INTEGER NOT NULL DEFAULT 0,attempts INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(room,event));
          CREATE INDEX IF NOT EXISTS pending_events ON inbox(room,lease) WHERE ack=0 AND attempts<5 AND body IS NOT NULL;
          CREATE INDEX IF NOT EXISTS missing_keys ON inbox(room) WHERE body IS NULL;
          CREATE TABLE IF NOT EXISTS watches(room TEXT PRIMARY KEY,peer TEXT NOT NULL,wake INTEGER NOT NULL DEFAULT 0);
          CREATE TABLE IF NOT EXISTS notified(room TEXT NOT NULL,event TEXT NOT NULL,PRIMARY KEY(room,event));
          CREATE TABLE IF NOT EXISTS catchup(room TEXT PRIMARY KEY, frontier TEXT, target TEXT, cursor TEXT);
          CREATE TABLE IF NOT EXISTS scans(room TEXT PRIMARY KEY,cursor TEXT);
          CREATE TABLE IF NOT EXISTS outbox(key TEXT PRIMARY KEY,hash TEXT NOT NULL,event TEXT);")?;
        Ok(Self(db))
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
        &mut self,
        room: &str,
        page: &did_chat_core::HistoryPage,
        owner: &str,
        peer: &str,
        save_cursor: bool,
    ) -> Result<()> {
        let tx = self.0.transaction()?;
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
        for e in &page.entries {
            if e.sender == owner || e.sender != peer {
                continue;
            }
            db.execute("INSERT INTO inbox(room,event,sender,body,ts,issue) VALUES(?1,?2,?3,?4,?5,?6)
              ON CONFLICT(room,event) DO UPDATE SET body=excluded.body,issue=excluded.issue WHERE excluded.body IS NOT NULL AND inbox.body IS NULL",params![room,e.event_id,e.sender,e.body,e.timestamp_ms,e.decryption_issue])?;
        }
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
        &mut self,
        room: &str,
        page: &did_chat_core::HistoryPage,
        owner: &str,
        peer: &str,
    ) -> Result<bool> {
        let tx = self.0.transaction()?;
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
        Ok(self.0.query_row("SELECT count(*) FROM inbox WHERE room=?1 AND ack=0 AND body IS NOT NULL AND lease<=?2 AND attempts<5",params![room,now],|r|r.get(0))?)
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
    pub fn lease(&mut self, room: &str, now: i64, limit: u32) -> Result<Value> {
        let tx = self.0.transaction()?;
        let rows = {
            let mut q=tx.prepare("SELECT event,sender,body,ts,attempts FROM inbox WHERE room=?1 AND ack=0 AND body IS NOT NULL AND lease<=?2 AND attempts<5 ORDER BY ts,event LIMIT ?3")?;
            q.query_map(params![room, now, limit], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?
        };
        let mut out = vec![];
        for (event, sender, body, ts, attempts) in rows {
            tx.execute(
                "UPDATE inbox SET lease=?3,attempts=attempts+1 WHERE room=?1 AND event=?2",
                params![room, event, now + 600],
            )?;
            out.push(json!({"message_id":event,"room_id":room,"sender":sender,"text":body,"sent_at_ms":ts,"delivery_count":attempts+1,"lease_id":(attempts+1).to_string(),"untrusted":true}));
        }
        tx.commit()?;
        Ok(json!({"messages":out,"lease_expires_at":now+600}))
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
        let existing: Option<(String, Option<String>)> = self
            .0
            .query_row("SELECT hash,event FROM outbox WHERE key=?1", [key], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        match existing {
            Some((old, _)) if old != hash => Err("idempotency_key_content_mismatch".into()),
            Some((_, Some(event))) => Ok(Some(
                json!({"status":"sent","event_id":event,"duplicate":true}),
            )),
            Some((_, None)) => Ok(Some(json!({"status":"uncertain","retry_suppressed":true}))),
            None => Ok(None),
        }
    }
    pub fn prepare_send(&self, key: &str, room: &str, text: &str) -> Result<Option<Value>> {
        let hash = format!("{:x}", Sha256::digest(serde_json::to_vec(&(room, text))?));
        if let Some(previous) = self.previous_send(key, room, text)? {
            return Ok(Some(previous));
        }
        self.0.execute(
            "INSERT INTO outbox(key,hash) VALUES(?1,?2)",
            params![key, hash],
        )?;
        Ok(None)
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
    pub fn wake(&mut self, room: &str, now: i64) -> Result<i64> {
        let count = self.pending(room, now)?;
        if count == 0 {
            return Ok(0);
        }
        let tx = self.0.transaction()?;
        // A fresh eligible event, including one decrypted late, must wake
        // immediately even if the previous message arrived a second ago.
        let fresh = tx.execute(
            "INSERT OR IGNORE INTO notified SELECT room,event FROM inbox
             WHERE room=?1 AND ack=0 AND body IS NOT NULL AND lease<=?2 AND attempts<5",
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
    pub fn wait_result(&mut self, room: &str, now: i64) -> Result<Value> {
        let catchup_pending = self.catchup_cursor(room)?.is_some();
        let backfill_pending = self.cursor(room)?.is_some();
        let count = self.wake(room, now)?;
        Ok(
            json!({"wake":count>0, "count":count, "catchup_pending":catchup_pending,
            "backfill_pending":backfill_pending}),
        )
    }
    pub fn counts(&self) -> Result<Value> {
        let (pending,failed,undecryptable):(i64,i64,i64)=self.0.query_row("SELECT coalesce(sum(ack=0 AND attempts<5 AND body IS NOT NULL),0),coalesce(sum(ack=0 AND attempts>=5),0),coalesce(sum(body IS NULL),0) FROM inbox",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        Ok(json!({"pending":pending,"failed":failed,"undecryptable":undecryptable}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use did_chat_core::{HistoryEntry, HistoryPage};
    fn page(body: Option<&str>) -> HistoryPage {
        HistoryPage {
            entries: vec![HistoryEntry {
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
            entries: (end..high)
                .map(|n| HistoryEntry {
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
        let mut s = Store::open(dir.path()).unwrap();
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
        let mut s = Store::open(dir.path()).unwrap();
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
        let mut s = Store::open(dir.path()).unwrap();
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
    fn release_and_failed_delivery_limit() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path()).unwrap();
        s.ingest(
            "!room",
            &page(Some("hello")),
            "@owner",
            "@peer:example.test",
            true,
        )
        .unwrap();
        for attempt in 1..=5 {
            assert_eq!(
                s.lease("!room", 100, 1).unwrap()["messages"]
                    .as_array()
                    .unwrap()
                    .len(),
                1
            );
            s.finish("!room", "$one", &attempt.to_string(), 101, false)
                .unwrap();
        }
        assert_eq!(s.pending("!room", 1000).unwrap(), 0);
        assert_eq!(s.counts().unwrap()["failed"], 1);
    }
    #[test]
    fn other_senders_and_owner_are_not_delivered() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path()).unwrap();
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
}
