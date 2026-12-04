use orion::aead;
use orion::kdf;

const SALT_LENGTH: usize = 32;
const KDF_ITERATIONS: u32 = 3;
const KDF_MEMORY_KIB: u32 = 65536; // 64 MB

/// Generate a random salt for key derivation.
pub fn generate_salt() -> Vec<u8> {
    use orion::util;
    let mut salt = vec![0u8; SALT_LENGTH];
    util::secure_rand_bytes(&mut salt).expect("Failed to generate random salt");
    salt
}

/// Derive a secret key from a master password and salt using Argon2id.
pub fn derive_key(password: &str, salt: &[u8]) -> Result<kdf::SecretKey, String> {
    let password = kdf::Password::from_slice(password.as_bytes())
        .map_err(|e| format!("Invalid password: {}", e))?;
    let salt =
        kdf::Salt::from_slice(salt).map_err(|e| format!("Invalid salt: {}", e))?;

    kdf::derive_key(&password, &salt, KDF_ITERATIONS, KDF_MEMORY_KIB, 32)
        .map_err(|e| format!("Key derivation failed: {}", e))
}

/// Encrypt plaintext using XChaCha20-Poly1305 with the derived key.
pub fn encrypt(key: &kdf::SecretKey, plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let secret_key = aead::SecretKey::from_slice(key.unprotected_as_bytes())
        .map_err(|e| format!("Invalid key: {}", e))?;
    aead::seal(&secret_key, plaintext).map_err(|e| format!("Encryption failed: {}", e))
}

/// Decrypt ciphertext using XChaCha20-Poly1305 with the derived key.
pub fn decrypt(key: &kdf::SecretKey, ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    let secret_key = aead::SecretKey::from_slice(key.unprotected_as_bytes())
        .map_err(|e| format!("Invalid key: {}", e))?;
    aead::open(&secret_key, ciphertext).map_err(|e| format!("Decryption failed: {}", e))
}

/// Create a verification token — encrypt a known string so we can later verify
/// the master password is correct by attempting to decrypt it.
pub fn create_verification_token(key: &kdf::SecretKey) -> Result<Vec<u8>, String> {
    encrypt(key, b"pwmanager-verify")
}

/// Verify the master password by attempting to decrypt the verification token.
pub fn verify_master_password(key: &kdf::SecretKey, token: &[u8]) -> bool {
    match decrypt(key, token) {
        Ok(plaintext) => plaintext == b"pwmanager-verify",
        Err(_) => false,
    }
}
