use std::time::Duration;
use zeroize::Zeroize;

/// How long a copied secret stays on the clipboard.
pub const CLEAR_AFTER: Duration = Duration::from_secs(30);

/// Copy text to the system clipboard, then clear it after `clear_after`
/// — but only if the clipboard still holds the value we put there.
/// Takes ownership so every copy of the secret can be zeroized.
pub fn copy_with_auto_clear(mut text: String, clear_after: Duration) -> Result<(), String> {
    let mut clipboard =
        arboard::Clipboard::new().map_err(|e| format!("Failed to access clipboard: {}", e))?;
    let result = clipboard
        .set_text(&text)
        .map_err(|e| format!("Failed to copy to clipboard: {}", e));
    if let Err(e) = result {
        text.zeroize();
        return Err(e);
    }

    let mut text_clone = text.clone();
    // The clipboard has the value and the thread owns its own copy.
    text.zeroize();

    std::thread::spawn(move || {
        std::thread::sleep(clear_after);
        if let Ok(mut cb) = arboard::Clipboard::new() {
            if let Ok(mut current) = cb.get_text() {
                if current == text_clone {
                    let _ = cb.set_text("");
                }
                current.zeroize();
            }
        }
        text_clone.zeroize();
    });

    Ok(())
}
