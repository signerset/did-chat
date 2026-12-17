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
        if !path.exists() && create {
            // Never silently replace a lost key belonging to an existing store.
            if dir.join("client.sqlite").exists() || dir.join("session").exists() {
                return Err("identity_missing_existing_store".into());
            }
            let mut seed = [0; 32];
            rand::rngs::OsRng.try_fill_bytes(&mut seed)?;
            let tmp = dir.join("identity.new");
            let mut f = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)?;
            f.write_all(&seed)?;
            f.sync_all()?;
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
pub fn lock_file(dir: &Path, name: &str) -> Result<File> {
    if !dir.exists() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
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

/// Announce the foreground command before waiting for the listener to
/// hand off the store. Competing foreground commands still fail promptly.
pub async fn foreground(dir: &Path) -> Result<(File, File)> {
    let request = lock_file(dir, "foreground.lock")?;
    let state = lock_file(dir, "process.lock")?;
    if !try_exclusive(&request)? {
        // The listener briefly probes this file while a sync is outstanding.
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        if !try_exclusive(&request)? {
            return Err("state_busy_retry_later".into());
        }
    }
    if !try_exclusive(&state)? {
        if try_exclusive(&lock_file(dir, "listener.lock")?)? {
            return Err("state_busy_retry_later".into());
        }
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while !try_exclusive(&state)? {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        })
        .await
        .map_err(|_| "state_busy_retry_later")??;
    }
    Ok((state, request))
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
