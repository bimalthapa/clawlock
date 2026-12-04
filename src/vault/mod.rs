//! Clawlock's vault core: everything except the UI.
//!
//! Ported from the Tauri app's `src-tauri/src/{crypto,db,state,commands}.rs`.
//! The on-disk format is unchanged (same schema, same encrypted JSON payload),
//! so a Tauri `vault.db` can be opened by Clawlock.

pub mod clipboard;
pub mod crypto;
pub mod db;
pub mod generator;
pub mod state;

use std::path::Path;
use std::sync::Mutex;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use state::VaultState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VaultStatus {
    pub initialized: bool,
    pub unlocked: bool,
}

/// What gets encrypted inside each entry's blob. Secrets are zeroized on drop.
#[derive(Default, Serialize, Deserialize)]
pub struct Credential {
    pub title: String,
    pub username: String,
    pub password: String,
    pub website: String,
    pub category: String,
    pub notes: String,
}

impl Drop for Credential {
    fn drop(&mut self) {
        self.password.zeroize();
        self.notes.zeroize();
    }
}

/// An entry as shown in lists — never carries the password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordEntry {
    pub id: String,
    pub title: String,
    pub username: String,
    pub website: String,
    pub category: String,
    pub notes: String,
    pub created_at: i64,
    pub updated_at: i64,
}

impl PasswordEntry {
    fn from_credential(id: String, mut c: Credential, created: &str, updated: &str) -> Self {
        Self {
            id,
            title: std::mem::take(&mut c.title),
            username: std::mem::take(&mut c.username),
            website: std::mem::take(&mut c.website),
            category: std::mem::take(&mut c.category),
            notes: std::mem::take(&mut c.notes),
            created_at: iso_to_millis(created),
            updated_at: iso_to_millis(updated),
        }
    }
}

fn iso_to_millis(iso: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(iso)
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0)
}

const LOCKED: &str = "Vault is locked";

/// Shortest master password allowed (same rule as the Tauri app).
pub const MIN_MASTER_LEN: usize = 8;

/// The vault: one SQLite connection plus the in-memory key.
/// `Send + Sync`, so slow work (Argon2 unlock) can run off the UI thread.
pub struct Vault {
    conn: Mutex<Connection>,
    state: VaultState,
}

impl Vault {
    /// Open (or create) the vault database at `path`.
    pub fn open(path: &Path) -> Result<Self, String> {
        let conn = db::open_db(path)?;
        db::initialize_schema(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            state: VaultState::new(),
        })
    }

    /// Open the vault at the default location (see `db::default_db_path`).
    pub fn open_default() -> Result<Self, String> {
        Self::open(&db::default_db_path()?)
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap()
    }

    pub fn status(&self) -> Result<VaultStatus, String> {
        Ok(VaultStatus {
            initialized: db::is_vault_initialized(&self.conn())?,
            unlocked: self.state.is_unlocked(),
        })
    }

    /// First-time setup. Zeroizes `master_password` whether or not it succeeds.
    pub fn initialize(&self, master_password: &mut String) -> Result<(), String> {
        let result = (|| {
            let conn = self.conn();
            if db::is_vault_initialized(&conn)? {
                return Err("Vault is already initialized".to_string());
            }
            let salt = crypto::generate_salt();
            let key = crypto::derive_key(master_password, &salt)?;
            let token = crypto::create_verification_token(&key)?;
            db::set_meta(&conn, "salt", &salt)?;
            db::set_meta(&conn, "verification_token", &token)?;
            self.state.set_key(key);
            Ok(())
        })();
        master_password.zeroize();
        result
    }

    /// Unlock with the master password. Zeroizes `master_password` either way.
    /// Slow by design (Argon2id, 64 MB): call it off the UI thread.
    pub fn unlock(&self, master_password: &mut String) -> Result<(), String> {
        let result = (|| {
            // Read what we need, then release the DB lock before the slow KDF.
            let (salt, token) = {
                let conn = self.conn();
                let salt = db::get_meta(&conn, "salt")?
                    .ok_or("Vault not initialized: no salt found")?;
                let token = db::get_meta(&conn, "verification_token")?
                    .ok_or("Vault not initialized: no verification token found")?;
                (salt, token)
            };
            let key = crypto::derive_key(master_password, &salt)?;
            if !crypto::verify_master_password(&key, &token) {
                return Err("Invalid master password".to_string());
            }
            self.state.set_key(key);
            Ok(())
        })();
        master_password.zeroize();
        result
    }

    /// Change the master password: check `current`, then re-encrypt every
    /// entry under a key from `new` (fresh salt) in one transaction, so the
    /// vault is never left half old, half new. Stays unlocked with the new key.
    /// Zeroizes both inputs. Slow (two Argon2id runs): call it off the UI thread.
    pub fn change_master_password(&self, current: &mut String, new: &mut String) -> Result<(), String> {
        let result = (|| {
            if !self.state.is_unlocked() {
                return Err(LOCKED.to_string());
            }
            if new.chars().count() < MIN_MASTER_LEN {
                return Err(format!("The new master password needs at least {MIN_MASTER_LEN} characters"));
            }
            let (salt, token) = {
                let conn = self.conn();
                let salt = db::get_meta(&conn, "salt")?.ok_or("Vault not initialized: no salt found")?;
                let token = db::get_meta(&conn, "verification_token")?
                    .ok_or("Vault not initialized: no verification token found")?;
                (salt, token)
            };
            let old_key = crypto::derive_key(current, &salt)?;
            if !crypto::verify_master_password(&old_key, &token) {
                return Err("Invalid master password".to_string());
            }
            let new_salt = crypto::generate_salt();
            let new_key = crypto::derive_key(new, &new_salt)?;
            let new_token = crypto::create_verification_token(&new_key)?;

            let mut conn = self.conn();
            let tx = conn.transaction().map_err(|e| format!("Failed to start transaction: {}", e))?;
            for (id, blob, _, _) in db::get_all_entries(&tx)? {
                let mut plain = crypto::decrypt(&old_key, &blob)?;
                let encrypted = crypto::encrypt(&new_key, &plain);
                plain.zeroize();
                db::replace_entry_blob(&tx, &id, &encrypted?)?;
            }
            db::set_meta(&tx, "salt", &new_salt)?;
            db::set_meta(&tx, "verification_token", &new_token)?;
            // Dropping `tx` without commit (any `?` above) rolls everything back.
            tx.commit().map_err(|e| format!("Failed to save the new master password: {}", e))?;

            // If the vault was locked while this ran, stay locked: the new
            // password is saved either way.
            self.state.replace_key_if_unlocked(new_key);
            Ok(())
        })();
        current.zeroize();
        new.zeroize();
        result
    }

    /// Forget the key and clear a password we copied from the clipboard.
    pub fn lock(&self) {
        self.state.clear_key();
        clipboard::clear_now();
    }

    pub fn add_entry(&self, credential: Credential) -> Result<PasswordEntry, String> {
        let conn = self.conn();
        self.state
            .with_key(|key| {
                let mut payload = serde_json::to_vec(&credential)
                    .map_err(|e| format!("Failed to serialize entry: {}", e))?;
                let encrypted = crypto::encrypt(key, &payload);
                payload.zeroize();
                let encrypted = encrypted?;

                let id = uuid::Uuid::new_v4().to_string();
                let now = chrono::Utc::now().to_rfc3339();
                db::insert_entry(&conn, &id, &encrypted, &now, &now)?;
                Ok(PasswordEntry::from_credential(id, credential, &now, &now))
            })
            .ok_or(LOCKED)?
    }

    /// All entries, decrypted, without passwords.
    pub fn entries(&self) -> Result<Vec<PasswordEntry>, String> {
        let conn = self.conn();
        let rows = db::get_all_entries(&conn)?;
        self.state
            .with_key(|key| {
                rows.into_iter()
                    .map(|(id, blob, created, updated)| {
                        let cred = decrypt_credential(key, &blob)?;
                        Ok(PasswordEntry::from_credential(id, cred, &created, &updated))
                    })
                    .collect()
            })
            .ok_or(LOCKED)?
    }

    pub fn update_entry(&self, id: &str, credential: Credential) -> Result<(), String> {
        let conn = self.conn();
        self.state
            .with_key(|key| {
                let mut payload = serde_json::to_vec(&credential)
                    .map_err(|e| format!("Failed to serialize entry: {}", e))?;
                let encrypted = crypto::encrypt(key, &payload);
                payload.zeroize();
                let now = chrono::Utc::now().to_rfc3339();
                db::update_entry_row(&conn, id, &encrypted?, &now)
            })
            .ok_or(LOCKED)?
    }

    pub fn delete_entry(&self, id: &str) -> Result<(), String> {
        if !self.state.is_unlocked() {
            return Err(LOCKED.to_string());
        }
        db::delete_entry(&self.conn(), id)
    }

    /// One entry's plaintext password (e.g. to pre-fill the edit form).
    /// Wiped from memory when the returned value is dropped.
    pub fn password(&self, id: &str) -> Result<Zeroizing<String>, String> {
        let (blob, _, _) = db::get_entry_by_id(&self.conn(), id)?;
        self.state
            .with_key(|key| {
                let mut cred = decrypt_credential(key, &blob)?;
                Ok(Zeroizing::new(std::mem::take(&mut cred.password)))
            })
            .ok_or(LOCKED)?
    }

    /// Decrypt one entry's password straight onto the clipboard (auto-clears).
    pub fn copy_password(&self, id: &str) -> Result<(), String> {
        let pw = self.password(id)?;
        clipboard::copy_with_auto_clear(String::clone(&pw), clipboard::CLEAR_AFTER)
    }

    // ----- auto-lock -----

    /// Record user activity (resets the auto-lock timer).
    pub fn touch(&self) {
        self.state.touch();
    }

    /// Auto-lock timeout in seconds; 0 disables it. Default 300.
    pub fn set_lock_timeout(&self, secs: u64) {
        self.state.set_timeout(secs);
    }

    /// Lock if idle past the timeout. Returns true if it just locked.
    pub fn auto_lock_if_idle(&self) -> bool {
        if self.state.should_auto_lock() {
            self.lock();
            true
        } else {
            false
        }
    }
}

fn decrypt_credential(key: &orion::kdf::SecretKey, blob: &[u8]) -> Result<Credential, String> {
    let mut plain = crypto::decrypt(key, blob)?;
    let cred = serde_json::from_slice(&plain)
        .map_err(|e| format!("Failed to deserialize entry: {}", e));
    plain.zeroize();
    cred
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A vault in a fresh temp file, removed when the guard drops.
    struct TempVault {
        vault: Vault,
        path: std::path::PathBuf,
    }
    impl Drop for TempVault {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
    fn temp_vault() -> TempVault {
        let path = std::env::temp_dir().join(format!("clawlock-test-{}.db", uuid::Uuid::new_v4()));
        TempVault {
            vault: Vault::open(&path).unwrap(),
            path,
        }
    }

    fn cred(title: &str, pw: &str) -> Credential {
        Credential {
            title: title.into(),
            username: "me@example.com".into(),
            password: pw.into(),
            website: "example.com".into(),
            category: "Work".into(),
            notes: "note".into(),
        }
    }

    #[test]
    fn full_lifecycle() {
        let t = temp_vault();
        let v = &t.vault;
        assert_eq!(v.status().unwrap(), VaultStatus { initialized: false, unlocked: false });

        let mut master = String::from("correct horse battery staple");
        v.initialize(&mut master).unwrap();
        assert!(master.is_empty(), "master password must be zeroized");
        assert_eq!(v.status().unwrap(), VaultStatus { initialized: true, unlocked: true });

        // Can't initialize twice.
        assert!(v.initialize(&mut "x".to_string()).is_err());

        // CRUD
        let e = v.add_entry(cred("GitHub", "s3cret")).unwrap();
        assert_eq!(v.entries().unwrap(), vec![e.clone()]);
        assert_eq!(&*v.password(&e.id).unwrap(), "s3cret");

        v.update_entry(&e.id, cred("GitHub (work)", "n3w")).unwrap();
        let listed = v.entries().unwrap();
        assert_eq!(listed[0].title, "GitHub (work)");
        assert_eq!(&*v.password(&e.id).unwrap(), "n3w");

        // Lock: everything that needs the key fails.
        v.lock();
        assert!(!v.status().unwrap().unlocked);
        assert!(v.entries().is_err());
        assert!(v.password(&e.id).is_err());
        assert!(v.add_entry(cred("x", "y")).is_err());
        assert!(v.delete_entry(&e.id).is_err());

        // Wrong password rejected, right one works.
        let mut wrong = String::from("nope");
        assert_eq!(v.unlock(&mut wrong).unwrap_err(), "Invalid master password");
        assert!(wrong.is_empty());
        v.unlock(&mut "correct horse battery staple".to_string()).unwrap();
        assert_eq!(v.entries().unwrap().len(), 1);

        v.delete_entry(&e.id).unwrap();
        assert!(v.entries().unwrap().is_empty());
        assert!(v.delete_entry(&e.id).is_err());
    }

    #[test]
    fn data_survives_reopen_and_is_encrypted_at_rest() {
        let t = temp_vault();
        t.vault.initialize(&mut "pw-12345678".to_string()).unwrap();
        t.vault.add_entry(cred("Bank", "very-secret-value")).unwrap();

        // Raw file must not contain plaintext.
        let bytes = std::fs::read(&t.path).unwrap();
        let hay = String::from_utf8_lossy(&bytes);
        assert!(!hay.contains("very-secret-value"));
        assert!(!hay.contains("Bank"));

        let reopened = Vault::open(&t.path).unwrap();
        assert_eq!(reopened.status().unwrap(), VaultStatus { initialized: true, unlocked: false });
        reopened.unlock(&mut "pw-12345678".to_string()).unwrap();
        assert_eq!(reopened.entries().unwrap()[0].title, "Bank");
    }

    #[test]
    fn change_master_password_reencrypts_everything() {
        let t = temp_vault();
        let v = &t.vault;
        v.initialize(&mut "old-password-1".to_string()).unwrap();
        let a = v.add_entry(cred("GitHub", "gh-secret")).unwrap();
        let b = v.add_entry(cred("Bank", "bank-secret")).unwrap();
        let before = v.entries().unwrap();
        let salt_before = db::get_meta(&v.conn(), "salt").unwrap();

        let mut current = "old-password-1".to_string();
        let mut new = "new-password-2".to_string();
        v.change_master_password(&mut current, &mut new).unwrap();
        assert!(current.is_empty() && new.is_empty(), "both inputs are zeroized");

        // Still unlocked, same entries (dates untouched), same passwords.
        assert_eq!(v.entries().unwrap(), before);
        assert_eq!(&*v.password(&a.id).unwrap(), "gh-secret");
        assert_eq!(&*v.password(&b.id).unwrap(), "bank-secret");
        assert_ne!(db::get_meta(&v.conn(), "salt").unwrap(), salt_before, "fresh salt");

        // Only the new password opens it now.
        v.lock();
        assert_eq!(v.unlock(&mut "old-password-1".to_string()).unwrap_err(), "Invalid master password");
        v.unlock(&mut "new-password-2".to_string()).unwrap();
        assert_eq!(&*v.password(&b.id).unwrap(), "bank-secret");
    }

    #[test]
    fn change_master_password_rejects_wrong_current_or_short_new() {
        let t = temp_vault();
        let v = &t.vault;
        v.initialize(&mut "old-password-1".to_string()).unwrap();
        let e = v.add_entry(cred("GitHub", "gh-secret")).unwrap();

        let mut wrong = "not-it-at-all".to_string();
        let mut new = "new-password-2".to_string();
        assert_eq!(
            v.change_master_password(&mut wrong, &mut new).unwrap_err(),
            "Invalid master password"
        );
        assert!(wrong.is_empty() && new.is_empty());

        let mut short = "short".to_string();
        assert!(v.change_master_password(&mut "old-password-1".to_string(), &mut short).is_err());

        // Nothing changed: the old password still works and data is intact.
        v.lock();
        v.unlock(&mut "old-password-1".to_string()).unwrap();
        assert_eq!(&*v.password(&e.id).unwrap(), "gh-secret");

        // A key is only swapped in while unlocked (locking mid-change stays locked).
        v.lock();
        assert!(!v.state.replace_key_if_unlocked(crypto::derive_key("x", &crypto::generate_salt()).unwrap()));
        assert!(!v.status().unwrap().unlocked);

        // Needs an unlocked vault.
        assert!(v.change_master_password(&mut "old-password-1".to_string(), &mut "new-password-2".to_string()).is_err());
    }

    #[test]
    fn auto_lock() {
        let t = temp_vault();
        t.vault.initialize(&mut "pw-12345678".to_string()).unwrap();
        t.vault.set_lock_timeout(0); // disabled
        assert!(!t.vault.auto_lock_if_idle());
        t.vault.set_lock_timeout(1);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        assert!(t.vault.auto_lock_if_idle());
        assert!(!t.vault.status().unwrap().unlocked);
    }
}
