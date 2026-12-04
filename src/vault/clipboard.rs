use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use zeroize::Zeroize;

/// How long a copied secret stays on the clipboard.
pub const CLEAR_AFTER: Duration = Duration::from_secs(30);

/// The secret we last put on the clipboard, so we can clear it later
/// (after the timeout, or on lock/quit) without wiping anything else.
static SECRET: Mutex<Option<String>> = Mutex::new(None);
/// Bumped on every copy, so an older timer doesn't clear a newer copy.
static GENERATION: AtomicU64 = AtomicU64::new(0);

fn set_clipboard(text: &str) -> Result<(), String> {
    arboard::Clipboard::new()
        .map_err(|e| format!("Failed to access clipboard: {}", e))?
        .set_text(text)
        .map_err(|e| format!("Failed to copy to clipboard: {}", e))
}

/// Forget the remembered secret (zeroized). Returns the new generation.
fn forget_secret() -> u64 {
    if let Some(mut old) = SECRET.lock().unwrap().take() {
        old.zeroize();
    }
    GENERATION.fetch_add(1, Ordering::SeqCst) + 1
}

/// Copy text to the system clipboard, then clear it after `clear_after`
/// — but only if the clipboard still holds the value we put there.
/// Takes ownership so every copy of the secret can be zeroized.
pub fn copy_with_auto_clear(mut text: String, clear_after: Duration) -> Result<(), String> {
    if let Err(e) = set_clipboard(&text) {
        text.zeroize();
        return Err(e);
    }
    let generation = forget_secret();
    *SECRET.lock().unwrap() = Some(text);

    std::thread::spawn(move || {
        std::thread::sleep(clear_after);
        if GENERATION.load(Ordering::SeqCst) == generation {
            clear_now();
        }
    });
    Ok(())
}

/// Copy something that isn't secret (a username): no auto-clear.
pub fn copy_plain(text: &str) -> Result<(), String> {
    set_clipboard(text)?;
    forget_secret();
    Ok(())
}

/// Clear the clipboard now if it still holds the secret we copied.
/// Call on lock and quit.
pub fn clear_now() {
    let Some(mut secret) = SECRET.lock().unwrap().take() else {
        return;
    };
    if let Ok(mut cb) = arboard::Clipboard::new() {
        if let Ok(mut current) = cb.get_text() {
            if current == secret {
                let _ = cb.set_text("");
            }
            current.zeroize();
        }
    }
    secret.zeroize();
}
