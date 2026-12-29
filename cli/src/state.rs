//! Local recovery while holding process.lock. Only rebuildable derived
//! data can be moved aside. An I/O error never authorizes replacement.
use crate::Result;
use rusqlite::{Connection, ErrorCode, OpenFlags};
use std::{
    fs, io,
    os::unix::fs::DirBuilderExt,
    path::Path,
    time::{Duration, Instant},
};

pub fn require_directory(dir: &Path) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err("state_unavailable".into()),
        Err(e) => return Err(e.into()),
    };
    for entry in entries {
        let name = entry?.file_name();
        if !matches!(
            name.to_str(),
            Some(
                "process.lock"
                    | "foreground.lock"
                    | "listener.lock"
                    | "renewal.lock"
                    | "local.lock"
            )
        ) {
            return Ok(());
        }
    }
    Err("state_unavailable".into())
}

pub fn corruption(err: &rusqlite::Error) -> bool {
    matches!(
        err.sqlite_error_code(),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

// A normal open checks SQLite's header and schema. quick_check also catches
// partial files with a valid header. Avoid running it on every healthy poll.
pub fn damaged(path: &Path) -> Result<bool> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() {
        return Err("unsafe_state_file".into());
    }
    if meta.len() == 0 {
        return Ok(true);
    }
    // The last SDK connection can still be closing its WAL after handoff.
    // Bound the entire probe so a detector can promptly yield the store.
    let deadline = Instant::now() + Duration::from_millis(250);
    let check = || -> rusqlite::Result<bool> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(deadline.saturating_duration_since(Instant::now()))?;
        let size: i64 = db.query_row("PRAGMA page_size", [], |r| r.get(0))?;
        let pages: i64 = db.query_row("PRAGMA page_count", [], |r| r.get(0))?;
        // A WAL can have the newest pages. SQLite must check the combined
        // view before we conclude the file was truncated.
        let verify = pages == 0 || meta.len() != (pages * size) as u64;
        if verify {
            return db.query_row("PRAGMA quick_check(1)", [], |r| {
                Ok(r.get::<_, String>(0)? != "ok" || pages == 0)
            });
        }
        db.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            Ok(r.get::<_, i64>(0)? == 0)
        })
    };
    loop {
        match check() {
            // Some SQLite lock conflicts bypass the busy handler. Reopen
            // the read-only connection within the same budget in that case.
            Err(e)
                if matches!(
                    e.sqlite_error_code(),
                    Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
                ) =>
            {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err("state_busy_retry_later".into());
                }
                std::thread::sleep(remaining.min(Duration::from_millis(10)));
            }
            Err(e) if corruption(&e) => return Ok(true),
            result => return Ok(result?),
        }
    }
}

fn quarantine(path: &Path) -> Result<()> {
    let parent = path.parent().ok_or("unsafe_state_file")?;
    let dest = parent.join(format!("damaged-{:016x}", rand::random::<u64>()));
    fs::DirBuilder::new().mode(0o700).create(&dest)?;
    let base = path.file_name().ok_or("unsafe_state_file")?;
    // Keep all bytes together. Move the primary last, so an interruption
    // leaves the damaged file visible for the next preflight.
    for suffix in ["-shm", "-wal", "-journal", ""] {
        let mut file = base.to_owned();
        file.push(suffix);
        let src = parent.join(&file);
        if src.try_exists()? {
            fs::rename(src, dest.join(file))?;
        }
    }
    fs::File::open(dest)?.sync_all()?;
    fs::File::open(parent)?.sync_all()?;
    Ok(())
}

pub fn validate(dir: &Path, session: bool) -> Result<()> {
    let client = dir.join("client.sqlite");
    if client.try_exists()? {
        crate::identity::private_file(&client)?;
        if damaged(&client)? {
            return Err("state_damaged".into());
        }
    } else if dir.join("session").try_exists()? {
        return Err("state_damaged".into());
    }
    if !session {
        return Ok(());
    }
    let session = dir.join("session");
    let matrix = session.join("matrix");
    let crypto = matrix.join("matrix-sdk-crypto.sqlite3");
    if crypto.try_exists()? {
        if damaged(&crypto)? {
            return Err("state_damaged".into());
        }
    } else if client.try_exists()? {
        let conn = Connection::open_with_flags(&client, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        if conn.table_exists(None, "owner")?
            && conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM owner WHERE setup_room<>'')",
                [],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Err("state_damaged".into());
        }
    }
    for path in [
        session.join("core.sqlite"),
        matrix.join("matrix-sdk-state.sqlite3"),
        matrix.join("matrix-sdk-event-cache.sqlite3"),
        matrix.join("matrix-sdk-media.sqlite3"),
    ] {
        if path.try_exists()? && damaged(&path)? {
            quarantine(&path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn database_check_waits_for_a_brief_exclusive_lock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("core.sqlite");
        let writer = Connection::open(&path).unwrap();
        writer
            .execute_batch("CREATE TABLE saved(id INTEGER); BEGIN EXCLUSIVE")
            .unwrap();
        let release = thread::spawn(move || {
            thread::sleep(Duration::from_millis(80));
            writer.execute_batch("ROLLBACK").unwrap();
        });
        let result = damaged(&path);
        release.join().unwrap();
        assert!(!result.unwrap());
    }

    #[test]
    fn persistent_database_lock_is_retryable_and_preserves_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let session = dir.path().join("session");
        fs::create_dir(&session).unwrap();
        let _store = crate::Store::open(dir.path()).unwrap();
        let path = session.join("core.sqlite");
        let writer = Connection::open(&path).unwrap();
        writer
            .execute_batch("CREATE TABLE saved(id INTEGER); BEGIN EXCLUSIVE")
            .unwrap();
        let start = Instant::now();
        let err = validate(dir.path(), true).unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(5));
        assert_eq!(
            crate::error_output(err.as_ref()),
            serde_json::json!({"error":"state_busy_retry_later","retryable":true})
        );
        writer.execute_batch("ROLLBACK").unwrap();
        validate(dir.path(), true).unwrap();
        assert!(
            Connection::open(path)
                .unwrap()
                .table_exists(None, "saved")
                .unwrap()
        );
        assert_eq!(fs::read_dir(session).unwrap().count(), 1);
    }
}
