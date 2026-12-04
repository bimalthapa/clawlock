use orion::kdf::SecretKey;
use std::sync::Mutex;
use std::time::Instant;

pub struct VaultState {
    encryption_key: Mutex<Option<SecretKey>>,
    last_activity: Mutex<Option<Instant>>,
    lock_timeout_secs: Mutex<u64>,
}

impl VaultState {
    pub fn new() -> Self {
        Self {
            encryption_key: Mutex::new(None),
            last_activity: Mutex::new(None),
            lock_timeout_secs: Mutex::new(300),
        }
    }

    pub fn is_unlocked(&self) -> bool {
        self.encryption_key.lock().unwrap().is_some()
    }

    pub fn set_key(&self, key: SecretKey) {
        *self.encryption_key.lock().unwrap() = Some(key);
        self.touch();
    }

    /// Swap in a new key only if a key is still held (i.e. nobody locked the
    /// vault meanwhile). Check and swap happen under one lock. Returns true if swapped.
    pub fn replace_key_if_unlocked(&self, key: SecretKey) -> bool {
        let mut guard = self.encryption_key.lock().unwrap();
        if guard.is_none() {
            return false;
        }
        *guard = Some(key);
        drop(guard);
        self.touch();
        true
    }

    pub fn clear_key(&self) {
        *self.encryption_key.lock().unwrap() = None;
        *self.last_activity.lock().unwrap() = None;
    }

    pub fn with_key<F, R>(&self, f: F) -> Option<R>
    where
        F: FnOnce(&SecretKey) -> R,
    {
        let guard = self.encryption_key.lock().unwrap();
        guard.as_ref().map(f)
    }

    pub fn touch(&self) {
        *self.last_activity.lock().unwrap() = Some(Instant::now());
    }

    pub fn set_timeout(&self, secs: u64) {
        *self.lock_timeout_secs.lock().unwrap() = secs;
    }

    pub fn should_auto_lock(&self) -> bool {
        if !self.is_unlocked() {
            return false;
        }
        let timeout = *self.lock_timeout_secs.lock().unwrap();
        if timeout == 0 {
            return false;
        }
        match *self.last_activity.lock().unwrap() {
            Some(t) => t.elapsed().as_secs() >= timeout,
            None => false,
        }
    }
}
