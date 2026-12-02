use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use did_login_client::{Error as SignError, PlatformSignature, Signer};
use ed25519_dalek::{Signer as _, SigningKey};
use rand::RngCore;
use serde_json::{Value, json};
use std::{fs, path::Path, sync::Arc};
struct Software {
    seed: [u8; 32],
    ec: bool,
}
#[async_trait]
impl Signer for Software {
    fn public_jwk(&self) -> Result<Value, SignError> {
        if self.ec {
            let key = p256::ecdsa::SigningKey::from_slice(&self.seed).unwrap();
            let p = key.verifying_key().to_encoded_point(false);
            let raw = p.as_bytes();
            Ok(
                json!({"kty":"EC","crv":"P-256","x":URL_SAFE_NO_PAD.encode(&raw[1..33]),"y":URL_SAFE_NO_PAD.encode(&raw[33..])}),
            )
        } else {
            Ok(
                json!({"kty":"OKP","crv":"Ed25519","x":URL_SAFE_NO_PAD.encode(SigningKey::from_bytes(&self.seed).verifying_key().as_bytes())}),
            )
        }
    }
    async fn sign(&self, msg: &[u8]) -> Result<PlatformSignature, SignError> {
        if self.ec {
            let sig: p256::ecdsa::Signature = p256::ecdsa::SigningKey::from_slice(&self.seed)
                .unwrap()
                .sign(msg);
            Ok(PlatformSignature::P256Der(sig.to_der().to_bytes().to_vec()))
        } else {
            Ok(PlatformSignature::Raw(
                SigningKey::from_bytes(&self.seed).sign(msg).to_bytes(),
            ))
        }
    }
}
pub fn private(dir: &Path, ec: bool) -> Result<Arc<dyn Signer>, Box<dyn std::error::Error>> {
    fs::create_dir_all(dir)?;
    let path = dir.join("software-signer");
    let mut seed = [0; 32];
    if path.exists() {
        seed.copy_from_slice(&fs::read(path)?);
    } else {
        rand::rngs::OsRng.fill_bytes(&mut seed);
        fs::write(path, seed)?;
    }
    Ok(Arc::new(Software { seed, ec }))
}
