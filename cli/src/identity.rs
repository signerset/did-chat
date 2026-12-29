use crate::Result;
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use did_login_client::{PlatformSignature, Signer, SignerError};
use ed25519_dalek::{Signer as _, SigningKey};
use rand::RngCore;
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::Path,
};

pub struct Identity(SigningKey);
#[async_trait]
impl Signer for Identity {
    fn public_jwk(&self) -> std::result::Result<Value, SignerError> {
        Ok(
            json!({"kty":"OKP","crv":"Ed25519","x":URL_SAFE_NO_PAD.encode(self.0.verifying_key().as_bytes())}),
        )
    }
    async fn sign(&self, bytes: &[u8]) -> std::result::Result<PlatformSignature, SignerError> {
        Ok(PlatformSignature::Raw(self.0.sign(bytes).to_bytes()))
    }
}
impl Identity {
    pub fn did(&self) -> Result<String> {
        let raw = format!(
            "did:jwk:{}",
            URL_SAFE_NO_PAD.encode(self.public_jwk()?.to_string())
        );
        Ok(did_sig::PublicKey::from_did(&raw)
            .map_err(|_| "invalid_public_identity")?
            .canonical_did())
    }
    pub fn load(dir: &Path, create: bool) -> Result<Self> {
        let path = dir.join("identity.seed");
        if !create && !path.try_exists()? {
            return Err("identity_missing_existing_store".into());
        }
        if create && !path.try_exists()? {
            // Never silently replace a lost key belonging to an existing store.
            if fs::read_dir(dir)?.any(|entry| {
                !entry.is_ok_and(|e| {
                    matches!(
                        e.file_name().to_str(),
                        Some(
                            "foreground.lock"
                                | "process.lock"
                                | "listener.lock"
                                | "identity.new"
                                | "local.lock"
                                | "renewal.lock"
                        )
                    )
                })
            }) {
                return Err("identity_missing_existing_store".into());
            }
            let tmp = dir.join("identity.new");
            if tmp.try_exists()? {
                // The first setup may have stopped immediately before publication.
                private_file(&tmp)?;
                if tmp.metadata()?.len() != 32 {
                    return Err("invalid_identity_store".into());
                }
                File::open(&tmp)?.sync_all()?;
            } else {
                let mut seed = [0; 32];
                rand::rngs::OsRng.try_fill_bytes(&mut seed)?;
                let mut f = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&tmp)?;
                f.write_all(&seed)?;
                f.sync_all()?;
            }
            // Atomic no-clobber publication; interruption leaves a recoverable file, never a partial identity.
            fs::hard_link(&tmp, &path)?;
            fs::remove_file(tmp)?;
            File::open(dir)?.sync_all()?;
        }
        private_file(&path)?;
        let mut bytes = Vec::new();
        File::open(&path)?.take(33).read_to_end(&mut bytes)?;
        let seed: [u8; 32] = bytes.try_into().map_err(|_| "invalid_identity_store")?;
        Ok(Self(SigningKey::from_bytes(&seed)))
    }
}
pub fn private_file(path: &Path) -> Result<()> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_file() || m.permissions().mode() & 0o077 != 0 {
        return Err("unsafe_state_file".into());
    }
    Ok(())
}
pub fn create_directory(dir: &Path) -> Result<()> {
    if !dir.try_exists()? {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    Ok(())
}

pub fn lock_file(dir: &Path, name: &str) -> Result<File> {
    let m = fs::symlink_metadata(dir)?;
    if !m.is_dir() || m.permissions().mode() & 0o077 != 0 {
        return Err("state_directory_must_be_private".into());
    }
    let p = dir.join(name);
    if p.exists() {
        private_file(&p)?;
    }
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&p)?;
    private_file(&p)?;
    Ok(f)
}

pub fn try_exclusive(file: &File) -> Result<bool> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(std::fs::TryLockError::WouldBlock) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub fn try_shared(file: &File) -> Result<bool> {
    match file.try_lock_shared() {
        Ok(()) => Ok(true),
        Err(std::fs::TryLockError::WouldBlock) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Shared intent means a CLI-only operation. It never opens a Matrix client,
/// changes an identity or accesses the SDK store. The separate local mutex
/// still serializes these commands. All commands require process.lock.
pub async fn foreground(dir: &Path, local: bool) -> Result<(File, File, Option<File>)> {
    let request = lock_file(dir, "foreground.lock")?;
    let state = lock_file(dir, "process.lock")?;
    // The detector can still hold shared intent for a handoff tick
    // after the preceding command returned. All lock acquisitions share
    // one foreground budget, including this transition.
    let start = tokio::time::Instant::now();
    let local_lock = if local {
        let f = lock_file(dir, "local.lock")?;
        while !try_exclusive(&f)? {
            if start.elapsed().as_secs() >= 5 {
                return Err("state_busy_retry_later".into());
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        Some(f)
    } else {
        None
    };
    let acquire = || {
        if local {
            try_shared(&request)
        } else {
            try_exclusive(&request)
        }
    };
    while !acquire()? {
        if start.elapsed().as_secs() >= 5 {
            return Err("state_busy_retry_later".into());
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    while !try_exclusive(&state)? {
        if start.elapsed().as_secs() >= 5 {
            let renewal = lock_file(dir, "renewal.lock")?;
            if start.elapsed().as_secs() >= 35 || try_exclusive(&renewal)? {
                // The detector may have handed off between our two probes.
                if try_exclusive(&state)? {
                    break;
                }
                return Err("state_busy_retry_later".into());
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    Ok((state, request, local_lock))
}
use std::os::unix::fs::DirBuilderExt;

#[cfg(test)]
mod tests {
    use super::*;
    fn lock(dir: &Path) -> Result<File> {
        let state = lock_file(dir, "process.lock")?;
        if !try_exclusive(&state)? {
            return Err("state_busy_retry_later".into());
        }
        Ok(state)
    }
    #[tokio::test]
    async fn full_handoff_just_after_local_access() {
        let temp = tempfile::tempdir().unwrap();
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o700)).unwrap();
        // Model the reader still resuming at its 50 ms handoff tick after
        // status returned. The next command must outwait this shared intent.
        let request = lock_file(temp.path(), "foreground.lock").unwrap();
        request.lock_shared().unwrap();
        let resume = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            request.unlock().unwrap();
        });
        let next = foreground(temp.path(), false).await;
        resume.await.unwrap();
        assert!(next.is_ok(), "{next:?}");
    }

    #[test]
    fn identity_survives_restart_and_is_canonical() {
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let _lock = lock(dir.path()).unwrap();
        let first = Identity::load(dir.path(), true).unwrap().did().unwrap();
        assert_eq!(
            Identity::load(dir.path(), true).unwrap().did().unwrap(),
            first
        );
        assert_eq!(
            did_sig::PublicKey::from_did(&first)
                .unwrap()
                .canonical_did(),
            first
        );
        assert_eq!(
            fs::metadata(dir.path().join("identity.seed"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        fs::remove_file(dir.path().join("identity.seed")).unwrap();
        fs::create_dir(dir.path().join("session")).unwrap();
        assert!(Identity::load(dir.path(), true).is_err());
    }
    #[test]
    fn pending_first_key_resumes_only_if_complete() {
        let d = tempfile::tempdir().unwrap();
        let tmp = d.path().join("identity.new");
        fs::write(&tmp, [4; 31]).unwrap();
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(Identity::load(d.path(), true).is_err());
        fs::write(&tmp, [4; 32]).unwrap();
        let id = Identity::load(d.path(), true).unwrap();
        assert_eq!(id.0.to_bytes(), [4; 32]);
        assert!(!tmp.exists());
    }
    #[test]
    fn concurrent_processes_and_unsafe_files_fail_closed() {
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let _guard = lock(dir.path()).unwrap();
        assert!(lock(dir.path()).is_err());
        let _ = Identity::load(dir.path(), true).unwrap();
        fs::set_permissions(
            dir.path().join("identity.seed"),
            fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        assert!(Identity::load(dir.path(), false).is_err());
    }
    #[test]
    fn public_directory_is_rejected_without_weakening_policy() {
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(lock(dir.path()).is_err());
        assert!(!dir.path().join("identity.seed").exists());
    }
    #[test]
    fn symlink_identity_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let target = dir.path().join("target");
        fs::write(&target, [0u8; 32]).unwrap();
        std::os::unix::fs::symlink(target, dir.path().join("identity.seed")).unwrap();
        assert!(Identity::load(dir.path(), true).is_err());
    }
}
