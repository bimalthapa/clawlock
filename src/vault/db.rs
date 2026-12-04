use rusqlite::{Connection, params, OptionalExtension};
use std::path::{Path, PathBuf};

/// A raw entry row from the database: (id, encrypted_data, created_at, updated_at).
type EntryRow = (String, Vec<u8>, String, String);

/// Default database path: <platform data dir>/clawlock/vault.db
/// (macOS: ~/Library/Application Support/clawlock/vault.db).
pub fn default_db_path() -> Result<PathBuf, String> {
    let app_dir = dirs::data_dir()
        .ok_or("Failed to resolve app data directory")?
        .join("clawlock");
    std::fs::create_dir_all(&app_dir)
        .map_err(|e| format!("Failed to create app data directory: {}", e))?;
    Ok(app_dir.join("vault.db"))
}

/// Open a connection to the SQLite database.
pub fn open_db(db_path: &Path) -> Result<Connection, String> {
    Connection::open(db_path).map_err(|e| format!("Failed to open database: {}", e))
}

/// Initialize the database schema.
pub fn initialize_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS vault_meta (
            key TEXT PRIMARY KEY,
            value BLOB NOT NULL
        );
        CREATE TABLE IF NOT EXISTS entries (
            id TEXT PRIMARY KEY,
            encrypted_data BLOB NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );"
    )
    .map_err(|e| format!("Failed to initialize schema: {}", e))
}

/// Store a metadata value (salt, verification token).
pub fn set_meta(conn: &Connection, key: &str, value: &[u8]) -> Result<(), String> {
    conn.execute(
        "INSERT OR REPLACE INTO vault_meta (key, value) VALUES (?1, ?2)",
        params![key, value],
    )
    .map_err(|e| format!("Failed to set meta '{}': {}", key, e))?;
    Ok(())
}

/// Retrieve a metadata value.
pub fn get_meta(conn: &Connection, key: &str) -> Result<Option<Vec<u8>>, String> {
    let mut stmt = conn
        .prepare("SELECT value FROM vault_meta WHERE key = ?1")
        .map_err(|e| format!("Failed to prepare query: {}", e))?;

    let result = stmt
        .query_row(params![key], |row| row.get(0))
        .optional()
        .map_err(|e| format!("Failed to get meta '{}': {}", key, e))?;

    Ok(result)
}

/// Check if the vault has been initialized (salt exists).
pub fn is_vault_initialized(conn: &Connection) -> Result<bool, String> {
    Ok(get_meta(conn, "salt")?.is_some())
}

/// Insert a new entry into the entries table.
pub fn insert_entry(
    conn: &Connection,
    id: &str,
    encrypted_data: &[u8],
    created_at: &str,
    updated_at: &str,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO entries (id, encrypted_data, created_at, updated_at) VALUES (?1, ?2, ?3, ?4)",
        params![id, encrypted_data, created_at, updated_at],
    )
    .map_err(|e| format!("Failed to insert entry: {}", e))?;
    Ok(())
}

/// Get all entries from the entries table.
pub fn get_all_entries(conn: &Connection) -> Result<Vec<EntryRow>, String> {
    let mut stmt = conn
        .prepare("SELECT id, encrypted_data, created_at, updated_at FROM entries")
        .map_err(|e| format!("Failed to prepare query: {}", e))?;

    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Vec<u8>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .map_err(|e| format!("Failed to query entries: {}", e))?;

    let mut entries = Vec::new();
    for row in rows {
        entries.push(row.map_err(|e| format!("Failed to read entry row: {}", e))?);
    }
    Ok(entries)
}

/// Get a single entry's raw row by ID.
pub fn get_entry_by_id(conn: &Connection, id: &str) -> Result<(Vec<u8>, String, String), String> {
    let mut stmt = conn
        .prepare("SELECT encrypted_data, created_at, updated_at FROM entries WHERE id = ?1")
        .map_err(|e| format!("Failed to prepare query: {}", e))?;

    stmt.query_row(params![id], |row| {
        Ok((
            row.get::<_, Vec<u8>>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })
    .map_err(|e| format!("Entry not found: {}", e))
}

/// Update an entry's encrypted data and updated_at timestamp.
pub fn update_entry_row(
    conn: &Connection,
    id: &str,
    encrypted_data: &[u8],
    updated_at: &str,
) -> Result<(), String> {
    let rows = conn
        .execute(
            "UPDATE entries SET encrypted_data = ?1, updated_at = ?2 WHERE id = ?3",
            params![encrypted_data, updated_at, id],
        )
        .map_err(|e| format!("Failed to update entry: {}", e))?;

    if rows == 0 {
        return Err("Entry not found".to_string());
    }
    Ok(())
}

/// Delete an entry by ID.
/// Replace an entry's encrypted blob without touching its dates
/// (for re-encrypting under a new master password).
pub fn replace_entry_blob(conn: &Connection, id: &str, encrypted: &[u8]) -> Result<(), String> {
    let changed = conn
        .execute("UPDATE entries SET encrypted_data = ?1 WHERE id = ?2", params![encrypted, id])
        .map_err(|e| format!("Failed to re-encrypt entry: {}", e))?;
    if changed != 1 {
        return Err(format!("Entry not found: {}", id));
    }
    Ok(())
}

pub fn delete_entry(conn: &Connection, id: &str) -> Result<(), String> {
    let rows = conn
        .execute("DELETE FROM entries WHERE id = ?1", params![id])
        .map_err(|e| format!("Failed to delete entry: {}", e))?;

    if rows == 0 {
        return Err("Entry not found".to_string());
    }
    Ok(())
}
