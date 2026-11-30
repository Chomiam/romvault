use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use rand::RngCore;
use sha2::{Digest, Sha256};

const ENC_PREFIX: &str = "enc:v1:";

fn derive_key(secret: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"romvault-cred-key-v1:");
    hasher.update(secret.as_bytes());
    let digest = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

/// Encrypt a plaintext credential using AES-256-GCM with a random 96-bit nonce.
pub fn encrypt_secret(plaintext: &str, master_secret: &str) -> String {
    if plaintext.is_empty() {
        return String::new();
    }
    if plaintext.starts_with(ENC_PREFIX) {
        return plaintext.to_string();
    }

    let key = derive_key(master_secret);
    let cipher = Aes256Gcm::new_from_slice(&key).expect("32-byte key");

    let mut nonce_bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);

    match cipher.encrypt(nonce, plaintext.as_bytes()) {
        Ok(ciphertext) => {
            let mut combined = Vec::with_capacity(12 + ciphertext.len());
            combined.extend_from_slice(&nonce_bytes);
            combined.extend_from_slice(&ciphertext);
            format!("{}{}", ENC_PREFIX, B64.encode(combined))
        }
        Err(_) => String::new(),
    }
}

/// Decrypt a stored credential. Transparently handles legacy unencrypted values.
pub fn decrypt_secret(stored: &str, master_secret: &str) -> String {
    if stored.is_empty() {
        return String::new();
    }
    let Some(b64_data) = stored.strip_prefix(ENC_PREFIX) else {
        // Legacy plaintext value
        return stored.to_string();
    };

    let Ok(combined) = B64.decode(b64_data) else {
        return String::new();
    };
    if combined.len() <= 12 {
        return String::new();
    }

    let (nonce_bytes, ciphertext) = combined.split_at(12);
    let key = derive_key(master_secret);
    let Ok(cipher) = Aes256Gcm::new_from_slice(&key) else {
        return String::new();
    };
    let nonce = Nonce::from_slice(nonce_bytes);

    match cipher.decrypt(nonce, ciphertext) {
        Ok(plain) => String::from_utf8(plain).unwrap_or_default(),
        Err(_) => String::new(),
    }
}
