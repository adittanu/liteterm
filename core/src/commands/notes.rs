use std::fs;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::STANDARD, Engine};
use crate::AppHandle;

use crate::store::db;
use crate::store::models::Note;
use crate::store::vaults::{self, Teamed};
use crate::Db;

pub fn list_notes(db: &Db) -> Result<Vec<Note>, String> {
    let conn = db.0.lock().map_err(|_| "database busy")?;
    db::list_notes(&conn).map_err(|e| e.to_string())
}

/// `team_id` is the vault the note goes in (None: personal)
pub fn create_note(
    db: &Db,
    title: Option<String>,
    body: Option<String>,
    team_id: Option<String>,
) -> Result<Note, String> {
    let conn = db.0.lock().map_err(|_| "database busy")?;
    vaults::check(&conn, team_id.as_deref())?;
    db::create_note(
        &conn,
        title.as_deref().unwrap_or(""),
        body.as_deref().unwrap_or(""),
        team_id.as_deref(),
    )
    .map_err(|e| e.to_string())
}

/// Opens the database for a change to note `id`, refused when it is in a
/// team this account only views
fn writable_note<'a>(db: &'a Db, id: i64) -> Result<std::sync::MutexGuard<'a, rusqlite::Connection>, String> {
    let conn = db.0.lock().map_err(|_| "database busy")?;
    vaults::check_row(&conn, Teamed::Notes, id)?;
    Ok(conn)
}

pub fn update_note(db: &Db, id: i64, title: String, body: String) -> Result<Note, String> {
    let conn = writable_note(db, id)?;
    db::update_note(&conn, id, &title, &body).map_err(|e| e.to_string())
}

pub fn set_note_pinned(db: &Db, id: i64, pinned: bool) -> Result<Note, String> {
    let conn = writable_note(db, id)?;
    db::set_note_pinned(&conn, id, pinned).map_err(|e| e.to_string())
}

pub fn set_note_archived(db: &Db, id: i64, archived: bool) -> Result<Note, String> {
    let conn = writable_note(db, id)?;
    db::set_note_archived(&conn, id, archived).map_err(|e| e.to_string())
}

pub fn set_note_tags(db: &Db, id: i64, tags: Vec<String>) -> Result<Note, String> {
    let conn = writable_note(db, id)?;
    db::set_note_tags(&conn, id, &tags).map_err(|e| e.to_string())
}

pub fn set_note_host(db: &Db, id: i64, host_id: Option<i64>) -> Result<Note, String> {
    let conn = writable_note(db, id)?;
    db::set_note_host(&conn, id, host_id).map_err(|e| e.to_string())
}

pub fn reorder_notes(db: &Db, ids: Vec<i64>) -> Result<(), String> {
    let conn = db.0.lock().map_err(|_| "database busy")?;
    db::reorder_notes(&conn, &ids).map_err(|e| e.to_string())
}

pub fn delete_note(db: &Db, id: i64) -> Result<(), String> {
    let conn = writable_note(db, id)?;
    db::delete_note(&conn, id).map_err(|e| e.to_string())
}

const NOTE_IMAGE_EXTS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];
const MAX_NOTE_IMAGE_BYTES: usize = 25 * 1024 * 1024;

/// Store a pasted or dropped image under `<app data>/note-images/` and
/// return its absolute path. The note body keeps only the asset URL, so
/// the SQLite row stays small no matter how big the picture is.
pub fn save_note_image(app: &AppHandle, data_base64: String, ext: String) -> Result<String, String> {
    let ext = ext.to_ascii_lowercase();
    if !NOTE_IMAGE_EXTS.contains(&ext.as_str()) {
        return Err("unsupported image type".into());
    }
    let bytes = STANDARD.decode(data_base64.as_bytes()).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_NOTE_IMAGE_BYTES {
        return Err("image is larger than 25 MB".into());
    }

    let dir = app.data_dir().join("note-images");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let path = dir.join(format!("{nanos}-{}.{ext}", std::process::id()));
    fs::write(&path, &bytes).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

/// A picture a note shows from the web, as it is there. Whether it is one shows
/// when it is decoded, as in a browser, which doesn't mind the status either.
pub async fn fetch_note_image(url: &str) -> Result<Vec<u8>, String> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("LiteTerm/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;
    let mut res = client.get(url).send().await.map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|e| e.to_string())? {
        if bytes.len() + chunk.len() > MAX_NOTE_IMAGE_BYTES {
            return Err("image is larger than 25 MB".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
