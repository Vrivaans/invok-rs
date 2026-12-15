use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use hkdf::Hkdf;
use rand::RngCore;
use sha2::{Digest, Sha256};

const V3_PREFIX: &str = "v3:";
const HKDF_SALT: &[u8] = b"invok-aes256gcm-v1";
const HKDF_INFO: &[u8] = b"secret-encryption";

const WEAK_PASSWORDS: &[&str] = &[
    "invok-secret-key",
    "invok-oss-default-key",
    "changeme",
    "password",
];

#[derive(Clone)]
pub struct EncryptionService {
    key: [u8; 32],
}

impl EncryptionService {
    pub fn new(raw_password: &str, is_prod: bool) -> anyhow::Result<Self> {
        let trimmed = raw_password.trim();
        let is_weak = trimmed.is_empty()
            || trimmed.len() < 16
            || WEAK_PASSWORDS
                .iter()
                .any(|w| w.eq_ignore_ascii_case(trimmed));

        if is_weak {
            if is_prod {
                anyhow::bail!(
                    "INVOK_ENCRYPTION_KEY is missing, shorter than 16 characters, or uses a known weak default in production."
                );
            }
            tracing::warn!(
                "INVOK_ENCRYPTION_KEY is weak or uses a development default. Set a >=16 character key in production."
            );
        }

        let hk = Hkdf::<Sha256>::new(Some(HKDF_SALT), trimmed.as_bytes());
        let mut okm = [0u8; 32];
        hk.expand(HKDF_INFO, &mut okm)
            .map_err(|e| anyhow::anyhow!("HKDF key expansion failed: {e}"))?;

        Ok(Self { key: okm })
    }

    pub fn encrypt(&self, plaintext: &str) -> anyhow::Result<String> {
        let cipher = Aes256Gcm::new_from_slice(&self.key)
            .map_err(|e| anyhow::anyhow!("AES-GCM init error: {e}"))?;

        let mut nonce_bytes = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);

        let ciphertext = cipher
            .encrypt(nonce, plaintext.as_bytes())
            .map_err(|e| anyhow::anyhow!("AES-GCM encryption failed: {e}"))?;

        let mut combined = Vec::with_capacity(12 + ciphertext.len());
        combined.extend_from_slice(&nonce_bytes);
        combined.extend_from_slice(&ciphertext);

        Ok(format!("{V3_PREFIX}{}", STANDARD.encode(combined)))
    }

    pub fn decrypt(&self, encoded: &str) -> anyhow::Result<String> {
        let payload = encoded.strip_prefix(V3_PREFIX).ok_or_else(|| {
            anyhow::anyhow!("Unsupported ciphertext format (expected v3: prefix)")
        })?;

        let decoded = STANDARD
            .decode(payload)
            .map_err(|e| anyhow::anyhow!("Base64 decode failed: {e}"))?;

        if decoded.len() < 13 {
            anyhow::bail!("Ciphertext payload too short");
        }

        let (nonce_bytes, ciphertext) = decoded.split_at(12);
        let cipher = Aes256Gcm::new_from_slice(&self.key)
            .map_err(|e| anyhow::anyhow!("AES-GCM init error: {e}"))?;

        let plaintext = cipher
            .decrypt(Nonce::from_slice(nonce_bytes), ciphertext)
            .map_err(|_| {
                anyhow::anyhow!("AES-GCM decryption failed (invalid key or tampered data)")
            })?;

        String::from_utf8(plaintext).map_err(|e| anyhow::anyhow!("Invalid UTF-8 plaintext: {e}"))
    }

    pub fn encrypt_opt(&self, value: Option<&str>) -> anyhow::Result<Option<String>> {
        value.map(|v| self.encrypt(v)).transpose()
    }

    pub fn decrypt_opt(&self, value: Option<&str>) -> anyhow::Result<Option<String>> {
        value.map(|v| self.decrypt(v)).transpose()
    }

    /// Mask an encrypted secret into `<first 8 chars without v3:>••••••••••••`.
    pub fn mask_encrypted(encrypted: &str) -> String {
        let raw = encrypted.strip_prefix(V3_PREFIX).unwrap_or(encrypted);
        let prefix_len = raw.chars().count().min(8);
        let prefix: String = raw.chars().take(prefix_len).collect();
        format!("{prefix}••••••••••••")
    }
}

pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn sha256_base64(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    STANDARD.encode(hasher.finalize())
}

pub fn random_base64_url(byte_len: usize) -> String {
    let mut bytes = vec![0u8; byte_len];
    rand::thread_rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn bcrypt_hash(input: &str) -> anyhow::Result<String> {
    bcrypt::hash(input, bcrypt::DEFAULT_COST)
        .map_err(|e| anyhow::anyhow!("BCrypt hash failed: {e}"))
}

pub fn bcrypt_verify(input: &str, hash: &str) -> bool {
    bcrypt::verify(input, hash).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_aes_gcm() {
        let svc = EncryptionService::new("super-strong-test-key-1234", true).unwrap();
        let enc = svc.encrypt("secret-token-value").unwrap();
        assert!(enc.starts_with("v3:"));
        assert_ne!(enc, "secret-token-value");
        let dec = svc.decrypt(&enc).unwrap();
        assert_eq!(dec, "secret-token-value");
    }

    #[test]
    fn rejects_weak_key_in_prod() {
        assert!(EncryptionService::new("invok-secret-key", true).is_err());
        assert!(EncryptionService::new("short", true).is_err());
        assert!(EncryptionService::new("invok-secret-key", false).is_ok());
    }

    #[test]
    fn wrong_key_fails_decryption() {
        let svc1 = EncryptionService::new("first-strong-key-0001", true).unwrap();
        let svc2 = EncryptionService::new("second-strong-key-0002", true).unwrap();
        let enc = svc1.encrypt("hello").unwrap();
        assert!(svc2.decrypt(&enc).is_err());
    }

    #[test]
    fn hashes_and_masks() {
        assert_eq!(sha256_hex("abc").len(), 64);
        assert!(!sha256_base64("abc").is_empty());
        assert_eq!(
            EncryptionService::mask_encrypted("v3:ABCDEFGHIJKLMNOP"),
            "ABCDEFGH••••••••••••"
        );
    }

    #[test]
    fn bcrypt_roundtrip() {
        let h = bcrypt_hash("admin1234").unwrap();
        assert!(bcrypt_verify("admin1234", &h));
        assert!(!bcrypt_verify("wrong", &h));
    }
}
