//! Offline identity replacement. All locks stay at the state root. Publish a
//! complete new directory in one rename of a small manifest, then archive the
//! inactive files. Interrupted archiving is idempotent and never selects a
//! mixture of two identities.
use crate::{Identity, Result, Store, identity};
use did_chat_core::onboarding::short_code;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

const CURRENT: &str = "current.json";
#[derive(Serialize, Deserialize)]
struct Generation {
    current: String,
    old: Option<String>,
    previous_code: String,
    #[serde(default)]
    owner_unavailable: bool,
}
fn private_dir(dir: &Path) -> Result<()> {
    let meta = dir.symlink_metadata()?;
    if !meta.is_dir() || meta.permissions().mode() & 0o077 != 0 {
        return Err("unsafe_generation".into());
    }
    Ok(())
}
fn generation(root: &Path) -> Result<Option<Generation>> {
    let path = root.join(CURRENT);
    if !path.try_exists()? {
        return Ok(None);
    }
    identity::private_file(&path)?;
    let bytes = fs::read(path)?;
    let g: Generation = serde_json::from_slice(&bytes).map_err(|_| "invalid_generation")?;
    for name in std::iter::once(&g.current).chain(g.old.iter()) {
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
            return Err("invalid_generation".into());
        }
    }
    if g.old.as_ref() == Some(&g.current) {
        return Err("invalid_generation".into());
    }
    Ok(Some(g))
}

pub fn active(root: &Path) -> Result<PathBuf> {
    let Some(g) = generation(root)? else {
        return Ok(root.into());
    };
    let dir = root.join(format!("identity-{}", g.current));
    private_dir(&dir)?;
    Ok(dir)
}

fn archive(root: &Path, g: &Generation) -> Result<PathBuf> {
    let old = g.old.as_ref().map_or_else(
        || root.to_path_buf(),
        |n| root.join(format!("identity-{n}")),
    );
    let dest = root.join(format!("previous-{}", g.current));
    if g.old.is_some() {
        if !dest.try_exists()? {
            private_dir(&old)?;
            fs::rename(&old, &dest)?;
        }
    } else {
        // Original-layout stores share a directory with the process locks.
        // Move only files belonging to this identity.
        if !dest.try_exists()? {
            fs::DirBuilder::new().mode(0o700).create(&dest)?
        }
        private_dir(&dest)?;
        for name in [
            "identity.seed",
            "identity.new",
            "session",
            "client.sqlite",
            "client.sqlite-journal",
            "client.sqlite-wal",
            "client.sqlite-shm",
        ] {
            if old.join(name).try_exists()? {
                if dest.join(name).try_exists()? {
                    return Err("archive_conflict".into());
                }
                fs::rename(old.join(name), dest.join(name))?;
            }
        }
    }
    private_dir(&dest)?;
    File::open(&dest)?.sync_all()?;
    File::open(root)?.sync_all()?;
    Ok(dest)
}

fn existing(dir: &Path) -> Result<Option<Store>> {
    let db = dir.join("client.sqlite");
    if !db.try_exists()? {
        if dir.join("session").try_exists()? {
            return Err("missing_account_binding".into());
        }
        return Ok(None);
    }
    identity::private_file(&db)?;
    Ok(Some(Store(Connection::open_with_flags(
        db,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)))
}

pub fn run(root: &Path, confirm: Option<&str>) -> Result<Value> {
    // A detector may temporarily yield process.lock. Never reset under it.
    let listener = identity::lock_file(root, "listener.lock")?;
    if !identity::try_exclusive(&listener)? {
        return Err(crate::listener::DetectorBusy.into());
    }
    replace(root, confirm, |_| Ok(()))
}

fn replace(
    root: &Path,
    confirm: Option<&str>,
    fault: impl Fn(&str) -> Result<()>,
) -> Result<Value> {
    let dir = active(root)?;
    let previous = generation(root)?;
    let client = dir.join("client.sqlite");
    let owner_unavailable = if client.try_exists()? {
        identity::private_file(&client)?;
        crate::state::damaged(&client)?
    } else {
        dir.join("session").try_exists()?
    };
    let saved = if owner_unavailable {
        None
    } else {
        existing(&dir)?
    };
    let binding = saved.as_ref().map(Store::binding).transpose()?.flatten();
    // A damaged seed may still have a known public identity. Never fabricate
    // a confirmation code when neither trusted record exists.
    let did = if let Some((_, _, did)) = &binding {
        did.clone()
    } else {
        Identity::load(&dir, false)?.did()?
    };
    let current = short_code(&did);
    let Some(confirm) = confirm else {
        return Ok(
            json!({"status":"confirmation_required","short_code":current,
            "owner_unavailable":owner_unavailable,
            "message":if owner_unavailable {"The saved owner is unavailable. A new setup will supply the owner. All old files will be archived."}else{"Replace the local key, session and messages. Keep the owner and homeserver. The old files stay private here and the old account remains on its server."}}),
        );
    };
    if confirm != current {
        if let Some(g) = previous.as_ref().filter(|g| g.previous_code == confirm) {
            let path = archive(root, g)?;
            return Ok(
                json!({"status":"reset","did":did,"previous":path,"owner_unavailable":g.owner_unavailable}),
            );
        }
        return Err("confirmation_mismatch".into());
    }
    if let Some(g) = &previous {
        archive(root, g)?;
    }
    let date: String =
        Connection::open_in_memory()?
            .query_row("SELECT strftime('%Y-%m-%d','now')", [], |r| r.get(0))?;
    let tag = format!("{date}-{}", rand::random::<u64>());
    let fresh = root.join(format!("identity-{tag}"));
    fs::DirBuilder::new().mode(0o700).create(&fresh)?;
    let next = Identity::load(&fresh, true)?.did()?;
    fault("seed")?;
    {
        let new = Store::open(&fresh)?;
        if let Some((home, namespace, _)) = binding {
            new.bind(&home, &namespace, &next)?;
        }
        if let Some(old) = &saved {
            if old.0.table_exists(None, "owner")?
                && let Some(o) = old.owner()?
            {
                // No old room or verification carries to the new identity.
                new.0.execute(
                    "INSERT INTO owner VALUES(1,?1,?2,'',1,0,0)",
                    params![o.user, o.master],
                )?;
            }
            if old.0.table_exists(None, "provider")?
                && let Some(issuer) = old
                    .0
                    .query_row("SELECT issuer FROM provider WHERE id=1", [], |r| {
                        r.get::<_, String>(0)
                    })
                    .optional()?
            {
                new.0
                    .execute("INSERT INTO provider VALUES(1,?1)", [issuer])?;
            }
        }
    }
    drop(saved);
    // Setup remains incomplete until connect supplies a new room.
    File::open(fresh.join("client.sqlite"))?.sync_all()?;
    File::open(&fresh)?.sync_all()?;
    fault("store")?;
    let marker = root.join(format!("pending-{tag}"));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&marker)?;
    let g = Generation {
        current: tag,
        old: previous.map(|g| g.current),
        previous_code: current,
        owner_unavailable,
    };
    file.write_all(&serde_json::to_vec(&g)?)?;
    file.sync_all()?;
    File::open(root)?.sync_all()?;
    fault("prepared")?;
    fs::rename(marker, root.join(CURRENT))?;
    File::open(root)?.sync_all()?;
    fault("committed")?;
    let path = archive(root, &g)?;
    fault("archived")?;
    Ok(json!({"status":"reset","did":next,"previous":path,"owner_unavailable":owner_unavailable}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_replacement_has_one_complete_active_generation() {
        for stage in ["seed", "store", "prepared", "committed", "archived"] {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path();
            fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
            let did = Identity::load(root, true).unwrap().did().unwrap();
            let code = short_code(&did);
            let store = Store::open(root).unwrap();
            store
                .bind("https://example.invalid", "org.oma3.chat", &did)
                .unwrap();
            store.save_owner("peer", "master", "room", 100).unwrap();
            store
                .0
                .execute(
                    "INSERT INTO outbox(key,hash,event) VALUES('old','hash',NULL)",
                    [],
                )
                .unwrap();
            drop(store);
            let result = replace(root, Some(&code), |step| {
                if stage == step {
                    Err(std::io::Error::from_raw_os_error(28).into())
                } else {
                    Ok(())
                }
            });
            assert!(result.is_err());
            let active = active(root).unwrap();
            let selected = Identity::load(&active, false).unwrap().did().unwrap();
            let db = Store::open(&active).unwrap();
            assert_eq!(db.binding().unwrap().unwrap().2, selected);
            let count: i32 =
                db.0.query_row("SELECT count(*) FROM outbox", [], |r| r.get(0))
                    .unwrap();
            assert_eq!(count, i32::from(did == selected));
            assert_eq!(db.owner().unwrap().unwrap().user, "peer");
            drop(db);
            let done = run(root, Some(&code)).unwrap();
            assert_ne!(done["did"], did);
            if did != selected {
                assert_eq!(done["did"], selected)
            }
            let archived = Path::new(done["previous"].as_str().unwrap());
            assert_eq!(Identity::load(archived, false).unwrap().did().unwrap(), did);
            private_dir(archived).unwrap();
        }
    }
}
