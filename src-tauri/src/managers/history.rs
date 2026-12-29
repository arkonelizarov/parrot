use anyhow::{anyhow, Result};
use chrono::{DateTime, Local, Utc};
use log::{debug, error, info, warn};
use rusqlite::{params, Connection, ErrorCode, OptionalExtension};
use rusqlite_migration::{MigrationDefinitionError, Migrations, M};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};
use tauri::AppHandle;
use tauri_specta::Event;

use crate::language_detection::{LanguageDecision, LanguageSource};
use crate::notices::{self, Notice, NoticeCode, NoticeSource};
use crate::settings::RecordingRetentionPeriod;

fn is_plain_file_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(parts.next(), Some(Component::Normal(part)) if part == name) && parts.next().is_none()
}

/// Opens the database so that what is deleted from it is overwritten.
fn open_database(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    // Claude may be reading, for up to two seconds.
    conn.busy_timeout(Duration::from_secs(5))?;
    // Answers with the new value, so not `pragma_update`.
    conn.query_row("PRAGMA secure_delete = ON", [], |_| Ok(()))?;
    Ok(conn)
}

/// "Prrt", in the database's `application_id` once `rewrite_once` is done.
pub const REWRITTEN: i32 = i32::from_be_bytes(*b"Prrt");

/// Rewrites the file, so that it is all as `open_database` keeps it.
fn rewrite_once(conn: &Connection) -> Result<()> {
    let mark: i32 = conn.pragma_query_value(None, "application_id", |row| row.get(0))?;
    if mark != REWRITTEN {
        conn.execute_batch("VACUUM")?;
        conn.pragma_update(None, "application_id", REWRITTEN)?;
        info!("Rewrote the history");
    }
    Ok(())
}

/// Deletes an entry and its recording. The entry stays if the recording can't be
/// deleted, so that it can be tried again.
fn delete_with_recording(
    conn: &Connection,
    recordings_dir: &Path,
    id: i64,
    file_name: &str,
) -> Result<()> {
    // Any other name can't be a recording of ours, so there is only the entry.
    if is_plain_file_name(file_name) {
        match fs::remove_file(recordings_dir.join(file_name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(anyhow!("Failed to delete recording {file_name}: {e}"));
            }
            _ => {}
        }
    }
    conn.execute(
        "DELETE FROM transcription_history WHERE id = ?1",
        params![id],
    )?;
    Ok(())
}

/// The names of recordings that History doesn't have yet.
type Unsaved = Arc<Mutex<HashSet<String>>>;

/// A recording on its way into History. Deleted when dropped, unless it got there.
pub struct NewRecording {
    path: PathBuf,
    file_name: String,
    unsaved: Unsaved,
    kept: bool,
}

impl NewRecording {
    fn new(recordings_dir: &Path, file_name: &str, unsaved: &Unsaved) -> Self {
        unsaved
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(file_name.to_string());
        Self {
            path: recordings_dir.join(file_name),
            file_name: file_name.to_string(),
            unsaved: Arc::clone(unsaved),
            kept: false,
        }
    }

    /// For when its entry is saved.
    pub fn keep(mut self) {
        self.kept = true;
    }
}

impl Drop for NewRecording {
    fn drop(&mut self) {
        if !self.kept {
            match fs::remove_file(&self.path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    error!("Failed to delete recording {}: {e}", self.file_name);
                }
                _ => {}
            }
        }
        self.unsaved
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.file_name);
    }
}

/// What became of the history when Parrot started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryHealth {
    Fine,
    /// It was damaged, so this is a new one. What is left of the old one is next to it.
    Reset,
    /// It couldn't be opened for a reason that may pass, so it was left as it is.
    Unavailable,
}

/// What SQLite keeps next to a database.
const SIDE_FILES: [&str; 3] = ["-journal", "-wal", "-shm"];

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Whether `error` says that the file isn't a history any more. A full disk, a lock
/// or missing rights say nothing about what is in it.
fn is_damage(error: &anyhow::Error) -> bool {
    let of_sqlite = error.chain().find_map(|cause| {
        cause
            .downcast_ref::<rusqlite::Error>()
            .or_else(|| match cause.downcast_ref() {
                Some(rusqlite_migration::Error::RusqliteError { err, .. }) => Some(err),
                _ => None,
            })
    });
    match of_sqlite {
        Some(error) => !matches!(
            error.sqlite_error_code(),
            Some(
                ErrorCode::CannotOpen
                    | ErrorCode::PermissionDenied
                    | ErrorCode::ReadOnly
                    | ErrorCode::DiskFull
                    | ErrorCode::SystemIoFailure
                    | ErrorCode::DatabaseBusy
                    | ErrorCode::DatabaseLocked
                    | ErrorCode::FileLockingProtocolFailed
                    | ErrorCode::OutOfMemory
            )
        ),
        None => error.downcast_ref::<rusqlite_migration::Error>().is_some(),
    }
}

/// Opens the history, or starts a new one if it is damaged.
fn open_or_replace(db_path: &Path, recordings_dir: &Path) -> HistoryHealth {
    let mut health = HistoryHealth::Fine;
    let mut opened = prepare_database(db_path, recordings_dir);
    if let Some(e) = opened.as_ref().err().filter(|e| is_damage(e)) {
        warn!("The history is damaged: {e}");
        health = HistoryHealth::Reset;
        opened = set_aside(db_path).and_then(|aside| {
            info!("The damaged history is in {}", aside.display());
            prepare_database(db_path, recordings_dir)
        });
    }
    match opened {
        Ok(0) => health,
        // Recordings without a history: its file was emptied or deleted.
        Ok(_) => HistoryHealth::Reset,
        Err(e) => {
            error!("The history can't be opened: {e}");
            HistoryHealth::Unavailable
        }
    }
}

/// Moves a damaged history out of the way, never over one that was moved before.
fn set_aside(db_path: &Path) -> Result<PathBuf> {
    let aside = (1..)
        .map(|number| db_path.with_extension(format!("damaged-{number}.db")))
        .find(|aside| aside.symlink_metadata().is_err())
        .ok_or_else(|| anyhow!("no name is free"))?;
    fs::rename(db_path, &aside)?;
    // Its time starts now: the last dictation may be older than History keeps any, and
    // then the only copy would be gone at once.
    if let Err(e) = fs::OpenOptions::new()
        .append(true)
        .open(&aside)
        .and_then(|file| file.set_modified(SystemTime::now()))
    {
        warn!("Failed to date {}: {e}", aside.display());
    }
    for suffix in SIDE_FILES {
        match fs::rename(with_suffix(db_path, suffix), with_suffix(&aside, suffix)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    Ok(aside)
}

/// The files of every history that was set aside.
fn damaged_copies(db_path: &Path) -> std::io::Result<Vec<PathBuf>> {
    let (Some(folder), Some(name)) = (db_path.parent(), db_path.file_stem()) else {
        return Ok(Vec::new());
    };
    let start = format!("{}.damaged-", name.to_string_lossy());
    let mut copies = Vec::new();
    for file in fs::read_dir(folder)? {
        let file = file?;
        if file.file_name().to_string_lossy().starts_with(&start) && file.file_type()?.is_file() {
            copies.push(file.path());
        }
    }
    Ok(copies)
}

/// Deletes the damaged histories that `last_write` says are old enough. They hold
/// texts too, so they go by the same rules as the history.
fn delete_damaged_copies(db_path: &Path, is_old: impl Fn(SystemTime) -> bool) -> Result<()> {
    let mut left = 0;
    for copy in damaged_copies(db_path)? {
        let deleted = copy
            .metadata()
            .and_then(|meta| meta.modified())
            .and_then(|at| {
                if is_old(at) {
                    fs::remove_file(&copy)
                } else {
                    Ok(())
                }
            });
        match deleted {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                error!("Failed to delete {}: {e}", copy.display());
                left += 1;
            }
            _ => {}
        }
    }
    match left {
        0 => Ok(()),
        _ => Err(anyhow!("{left} damaged files could not be deleted")),
    }
}

/// What a failed check means. A page that the disk didn't give is a finding like any
/// other for SQLite, but says nothing about the file: "… error code=10".
fn code_of_check(finding: &str) -> i32 {
    finding
        .split_once("error code=")
        .map(|(_, rest)| rest.chars().take_while(char::is_ascii_digit))
        .and_then(|digits| digits.collect::<String>().parse().ok())
        .unwrap_or(rusqlite::ffi::SQLITE_CORRUPT)
}

/// Opens the database and brings it up to date. Returns how many recordings a new
/// history took in.
fn prepare_database(path: &Path, recordings_dir: &Path) -> Result<usize> {
    let mut conn = open_database(path)?;
    let found: String = conn.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    if found != "ok" {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(code_of_check(&found)),
            Some(found),
        )
        .into());
    }

    // tauri-plugin-sql used _sqlx_migrations table, rusqlite_migration uses user_version pragma
    HistoryManager::migrate_from_tauri_plugin_sql(&conn)?;

    // Validate migrations in debug builds
    #[cfg(debug_assertions)]
    Migrations::new(MIGRATIONS.to_vec())
        .validate()
        .expect("Invalid migrations");

    let version_before: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    HistoryManager::apply_migrations(&mut conn)?;
    let version_after: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version_after > version_before {
        info!("Database migrated from version {version_before} to {version_after}");
    }

    let taken_in = take_in_recordings(&mut conn, recordings_dir)?;

    // History works without it, and the next start tries again.
    if let Err(e) = rewrite_once(&conn) {
        warn!("Failed to rewrite the history: {e}");
    }
    Ok(taken_in)
}

/// Gives every recording an entry without a text if the history is new: otherwise
/// nobody could find them, and they would be deleted as strays.
fn take_in_recordings(conn: &mut Connection, recordings_dir: &Path) -> Result<usize> {
    let is_new: bool = conn.query_row(
        "SELECT (SELECT application_id FROM pragma_application_id) != ?1
            AND NOT EXISTS (SELECT 1 FROM transcription_history)",
        [REWRITTEN],
        |row| row.get(0),
    )?;
    if !is_new {
        return Ok(0);
    }
    let mut recordings = Vec::new();
    for file in fs::read_dir(recordings_dir)? {
        let file = file?;
        if let (true, Ok(name)) = (file.file_type()?.is_file(), file.file_name().into_string()) {
            if recording_name(&name) == Some(&name) {
                recordings.push((recorded_at(&name, &file), name));
            }
        }
    }
    recordings.sort();
    let all = conn.transaction()?;
    for (timestamp, name) in &recordings {
        all.execute(
            "INSERT INTO transcription_history
                (file_name, timestamp, saved, title, transcription_text)
                VALUES (?1, ?2, 0, ?3, '')",
            params![name, timestamp, title_of(*timestamp)],
        )?;
    }
    all.commit()?;
    Ok(recordings.len())
}

/// When a recording was made, in seconds: its name says it in milliseconds, and up
/// to some version in seconds.
fn recorded_at(name: &str, file: &fs::DirEntry) -> i64 {
    const FIRST_IN_MILLISECONDS: i64 = 100_000_000_000;
    let in_name = name
        .strip_prefix("handy-")
        .and_then(|name| name.strip_suffix(".wav"))
        .and_then(|number| number.parse::<i64>().ok())
        .filter(|number| *number > 0)
        .map(|number| {
            if number >= FIRST_IN_MILLISECONDS {
                number / 1000
            } else {
                number
            }
        });
    in_name.unwrap_or_else(|| {
        file.metadata()
            .and_then(|meta| meta.modified())
            .map_or_else(|_| Utc::now(), DateTime::<Utc>::from)
            .timestamp()
    })
}

fn title_of(timestamp: i64) -> String {
    match DateTime::from_timestamp(timestamp, 0) {
        Some(at) => at
            .with_timezone(&Local)
            .format("%B %e, %Y - %l:%M%p")
            .to_string(),
        None => format!("Recording {timestamp}"),
    }
}

/// The recording a file in the folder is, or was going to be.
fn recording_name(file_name: &str) -> Option<&str> {
    let name = file_name.strip_suffix(".partial").unwrap_or(file_name);
    (name.starts_with("handy-") && name.ends_with(".wav")).then_some(name)
}

/// Deletes the recordings that no entry has, which nobody could find to delete.
fn delete_stray_recordings(
    conn: &Connection,
    recordings_dir: &Path,
    unsaved: &Unsaved,
) -> Result<usize> {
    // In this order: a recording leaves `unsaved` only after its entry is saved.
    let mut stray = Vec::new();
    for file in fs::read_dir(recordings_dir)? {
        let file = file?;
        if let (true, Ok(name)) = (file.file_type()?.is_file(), file.file_name().into_string()) {
            if recording_name(&name).is_some() {
                stray.push(name);
            }
        }
    }
    {
        let unsaved = unsaved.lock().unwrap_or_else(PoisonError::into_inner);
        stray.retain(|name| recording_name(name).is_some_and(|name| !unsaved.contains(name)));
    }
    let saved = conn
        .prepare("SELECT file_name FROM transcription_history")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<HashSet<String>>>()?;
    stray.retain(|name| !saved.contains(name));

    let mut left = 0;
    for name in &stray {
        match fs::remove_file(recordings_dir.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                error!("Failed to delete recording {name}: {e}");
                left += 1;
            }
            _ => {}
        }
    }
    match left {
        0 => Ok(stray.len()),
        _ => Err(anyhow!("{left} recordings could not be deleted")),
    }
}

/// The dictations History no longer keeps. Transcribed files are only ever deleted
/// explicitly, and don't count toward the limit.
fn old_entries(
    conn: &Connection,
    period: RecordingRetentionPeriod,
    limit: usize,
    now: i64,
) -> Result<Vec<(i64, String)>> {
    let (written_before, skipped) = match (period, period.duration_secs()) {
        (RecordingRetentionPeriod::PreserveLimit, _) => (i64::MAX, limit as i64),
        (_, Some(kept_for)) => (now - kept_for, 0),
        (_, None) => return Ok(Vec::new()),
    };
    Ok(conn
        .prepare(
            "SELECT id, file_name FROM transcription_history
             WHERE saved = 0 AND source_name IS NULL AND timestamp < ?1
             ORDER BY timestamp DESC LIMIT -1 OFFSET ?2",
        )?
        .query_map(params![written_before, skipped], |row| {
            Ok((row.get("id")?, row.get("file_name")?))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// Database migrations for transcription history.
/// Each migration is applied in order. The library tracks which migrations
/// have been applied using SQLite's user_version pragma.
///
/// Note: For users upgrading from tauri-plugin-sql, migrate_from_tauri_plugin_sql()
/// converts the old _sqlx_migrations table tracking to the user_version pragma,
/// ensuring migrations don't re-run on existing databases.
static MIGRATIONS: &[M] = &[
    M::up(
        "CREATE TABLE IF NOT EXISTS transcription_history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            file_name TEXT NOT NULL,
            timestamp INTEGER NOT NULL,
            saved BOOLEAN NOT NULL DEFAULT 0,
            title TEXT NOT NULL,
            transcription_text TEXT NOT NULL
        );",
    ),
    M::up("ALTER TABLE transcription_history ADD COLUMN post_processed_text TEXT;"),
    M::up("ALTER TABLE transcription_history ADD COLUMN post_process_prompt TEXT;"),
    M::up("ALTER TABLE transcription_history ADD COLUMN post_process_requested BOOLEAN NOT NULL DEFAULT 0;"),
];

/// The `user_version` of a history that is up to date.
pub const NEWEST_VERSION: i32 = MIGRATIONS.len() as i32;

/// As a new Parrot makes it.
#[cfg(test)]
pub fn empty_history(path: &Path) {
    let mut conn = open_database(path).unwrap();
    HistoryManager::apply_migrations(&mut conn).unwrap();
    rewrite_once(&conn).unwrap();
}

/// Nullable columns added outside [`MIGRATIONS`]; see
/// [`HistoryManager::apply_migrations`].
const ADDED_COLUMNS: &[&str] = &["source_name", "language", "language_source"];

/// Every column a [`HistoryEntry`] is read from.
const ENTRY_COLUMNS: &str = "id, file_name, timestamp, saved, title, transcription_text, \
    post_processed_text, post_process_prompt, post_process_requested, source_name, language, \
    language_source";

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct PaginatedHistory {
    pub entries: Vec<HistoryEntry>,
    pub has_more: bool,
}

#[derive(Clone, Debug, Serialize, Type)]
pub struct HistoryStats {
    pub count: u32,
    /// The size of the recordings folder.
    pub bytes: f64,
    /// Whether there is a damaged history that Delete all would delete.
    pub has_damaged_copy: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(tag = "action")]
pub enum HistoryUpdatePayload {
    #[serde(rename = "added")]
    Added { entry: HistoryEntry },
    #[serde(rename = "updated")]
    Updated { entry: HistoryEntry },
    #[serde(rename = "deleted")]
    Deleted { id: i64 },
    #[serde(rename = "toggled")]
    Toggled { id: i64 },
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct HistoryEntry {
    pub id: i64,
    pub file_name: String,
    pub timestamp: i64,
    pub saved: bool,
    pub title: String,
    pub transcription_text: String,
    pub post_processed_text: Option<String>,
    pub post_process_prompt: Option<String>,
    pub post_process_requested: bool,
    /// The name of the file this entry was transcribed from; `None` for a
    /// dictation.
    pub source_name: Option<String>,
    /// The language it was transcribed in, when known.
    pub language: Option<String>,
    /// How that language was chosen; `None` before it was recorded.
    pub language_source: Option<LanguageSource>,
}

pub struct HistoryManager {
    app_handle: AppHandle,
    recordings_dir: PathBuf,
    db_path: PathBuf,
    unsaved: Unsaved,
    health: HistoryHealth,
    /// Whether the last try to delete what is too old failed.
    tidying_failed: AtomicBool,
}

/// How often what is too old for History is looked for. Short, because a timer
/// stands still while the Mac sleeps.
const TIDY_EVERY: Duration = Duration::from_secs(10 * 60);

/// A transcription's language as its two columns.
fn split_language(language: Option<LanguageDecision>) -> (Option<String>, Option<LanguageSource>) {
    match language {
        Some(decision) => (decision.language, Some(decision.source)),
        None => (None, None),
    }
}

impl HistoryManager {
    /// A history that can't be opened is no reason to fail: without it, Parrot still
    /// dictates and updates itself.
    pub fn new(app_handle: &AppHandle) -> Result<Self> {
        let app_data_dir = crate::portable::app_data_dir(app_handle)?;
        let recordings_dir = app_data_dir.join("recordings");
        let db_path = app_data_dir.join("history.db");
        if let Err(e) = fs::create_dir_all(&recordings_dir) {
            error!("The recordings folder can't be made: {e}");
        }
        let health = open_or_replace(&db_path, &recordings_dir);
        Ok(Self {
            app_handle: app_handle.clone(),
            recordings_dir,
            db_path,
            unsaved: Unsaved::default(),
            health,
            tidying_failed: AtomicBool::new(false),
        })
    }

    /// Says what went wrong with the history, and from now on deletes what is too
    /// old for it. Once, when Parrot has started.
    pub fn watch(self: &Arc<Self>) {
        let code = match self.health {
            HistoryHealth::Fine => None,
            HistoryHealth::Reset => Some(NoticeCode::HistoryReset),
            HistoryHealth::Unavailable => Some(NoticeCode::HistoryUnavailable),
        };
        if let Some(code) = code {
            notices::raise(&self.app_handle, Notice::new(code, NoticeSource::History));
        }
        if self.health == HistoryHealth::Unavailable {
            return;
        }
        let history = Arc::clone(self);
        std::thread::spawn(move || loop {
            history.tidy();
            std::thread::sleep(TIDY_EVERY);
        });
    }

    /// Bring the schema up to date. A newer Handy's database opens as is:
    /// migrations only add columns, and every query names its columns.
    fn apply_migrations(conn: &mut Connection) -> Result<()> {
        match Migrations::new(MIGRATIONS.to_vec()).to_latest(conn) {
            Err(rusqlite_migration::Error::MigrationDefinition(
                MigrationDefinitionError::DatabaseTooFarAhead,
            )) => {
                warn!("history.db is from a newer version of Handy; opening it without migrating")
            }
            other => other?,
        }

        // Not a migration: a higher user_version makes released builds refuse
        // the database, while an extra nullable column is invisible to them.
        for column in ADDED_COLUMNS {
            if !Self::has_column(conn, column)? {
                conn.execute(
                    &format!("ALTER TABLE transcription_history ADD COLUMN {column} TEXT"),
                    [],
                )?;
                info!("Added the {column} column to transcription history");
            }
        }

        Ok(())
    }

    fn has_column(conn: &Connection, name: &str) -> Result<bool> {
        Ok(conn.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('transcription_history') WHERE name = ?1",
            [name],
            |row| row.get(0),
        )?)
    }

    /// Migrate from tauri-plugin-sql's migration tracking to rusqlite_migration's.
    /// tauri-plugin-sql used a _sqlx_migrations table, while rusqlite_migration uses
    /// SQLite's user_version pragma. This function checks if the old system was in use
    /// and sets the user_version accordingly so migrations don't re-run.
    fn migrate_from_tauri_plugin_sql(conn: &Connection) -> Result<()> {
        // Check if the old _sqlx_migrations table exists
        let has_sqlx_migrations: bool = conn
            .query_row(
                "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type='table' AND name='_sqlx_migrations'",
                [],
                |row| row.get(0),
            )
            .unwrap_or(false);

        if !has_sqlx_migrations {
            return Ok(());
        }

        // Check current user_version
        let current_version: i32 =
            conn.pragma_query_value(None, "user_version", |row| row.get(0))?;

        if current_version > 0 {
            // Already migrated to rusqlite_migration system
            return Ok(());
        }

        // Get the highest version from the old migrations table
        let old_version: i32 = conn
            .query_row(
                "SELECT COALESCE(MAX(version), 0) FROM _sqlx_migrations WHERE success = 1",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0);

        if old_version > 0 {
            info!(
                "Migrating from tauri-plugin-sql (version {}) to rusqlite_migration",
                old_version
            );

            // Set user_version to match the old migration state
            conn.pragma_update(None, "user_version", old_version)?;

            // Optionally drop the old migrations table (keeping it doesn't hurt)
            // conn.execute("DROP TABLE IF EXISTS _sqlx_migrations", [])?;

            info!(
                "Migration tracking converted: user_version set to {}",
                old_version
            );
        }

        Ok(())
    }

    fn get_connection(&self) -> Result<Connection> {
        open_database(&self.db_path)
    }

    fn map_history_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryEntry> {
        Ok(HistoryEntry {
            id: row.get("id")?,
            file_name: row.get("file_name")?,
            timestamp: row.get("timestamp")?,
            saved: row.get("saved")?,
            title: row.get("title")?,
            transcription_text: row.get("transcription_text")?,
            post_processed_text: row.get("post_processed_text")?,
            post_process_prompt: row.get("post_process_prompt")?,
            post_process_requested: row.get("post_process_requested")?,
            source_name: row.get("source_name")?,
            language: row.get("language")?,
            language_source: row
                .get::<_, Option<String>>("language_source")?
                .as_deref()
                .and_then(LanguageSource::parse),
        })
    }

    /// Takes charge of a recording before its file is written.
    pub fn new_recording(&self, file_name: &str) -> NewRecording {
        NewRecording::new(&self.recordings_dir, file_name, &self.unsaved)
    }

    fn delete_stray_recordings(&self) -> Result<()> {
        let conn = self.get_connection()?;
        let deleted = delete_stray_recordings(&conn, &self.recordings_dir, &self.unsaved)?;
        if deleted > 0 {
            info!("Deleted {deleted} recordings that History doesn't have");
        }
        Ok(())
    }

    pub fn recordings_dir(&self) -> &std::path::Path {
        &self.recordings_dir
    }

    /// Save a new history entry to the database.
    /// The WAV file should already have been written to the recordings directory.
    pub fn save_entry(
        &self,
        file_name: String,
        transcription_text: String,
        post_process_requested: bool,
        post_processed_text: Option<String>,
        post_process_prompt: Option<String>,
        language: Option<LanguageDecision>,
    ) -> Result<HistoryEntry> {
        let (language, language_source) = split_language(language);
        let entry = self.insert_entry(HistoryEntry {
            id: 0,
            file_name,
            timestamp: Utc::now().timestamp(),
            saved: false,
            title: String::new(),
            transcription_text,
            post_processed_text,
            post_process_prompt,
            post_process_requested,
            source_name: None,
            language,
            language_source,
        })?;

        self.tidy();

        Ok(entry)
    }

    /// Insert `entry`, filling in its id and title, and announce it.
    fn insert_entry(&self, mut entry: HistoryEntry) -> Result<HistoryEntry> {
        entry.title = title_of(entry.timestamp);

        let conn = self.get_connection()?;
        conn.execute(
            "INSERT INTO transcription_history (
                file_name,
                timestamp,
                saved,
                title,
                transcription_text,
                post_processed_text,
                post_process_prompt,
                post_process_requested,
                source_name,
                language,
                language_source
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                &entry.file_name,
                entry.timestamp,
                entry.saved,
                &entry.title,
                &entry.transcription_text,
                &entry.post_processed_text,
                &entry.post_process_prompt,
                entry.post_process_requested,
                &entry.source_name,
                &entry.language,
                entry.language_source.map(LanguageSource::as_str),
            ],
        )?;
        entry.id = conn.last_insert_rowid();

        debug!("Saved history entry with id {}", entry.id);

        crate::tray::update_tray_menu(&self.app_handle);
        // Emit typed event for real-time frontend updates
        if let Err(e) = (HistoryUpdatePayload::Added {
            entry: entry.clone(),
        })
        .emit(&self.app_handle)
        {
            error!("Failed to emit history-updated event: {}", e);
        }

        Ok(entry)
    }

    /// Deletes what the user doesn't want kept any longer, and says so if it can't.
    pub fn tidy(&self) {
        if self.health == HistoryHealth::Unavailable {
            return;
        }
        let source = NoticeSource::HistoryCleanup;
        // Each of them, even if another one fails.
        let failed: Vec<_> = [self.delete_stray_recordings(), self.delete_what_is_old()]
            .into_iter()
            .filter_map(Result::err)
            .collect();
        let failed_before = self
            .tidying_failed
            .swap(!failed.is_empty(), Ordering::SeqCst);
        if failed.is_empty() {
            notices::clear(&self.app_handle, source);
            return;
        }
        for e in &failed {
            error!("Failed to delete what is too old for History: {e}");
        }
        // Once, not at every new try.
        if !failed_before {
            notices::raise(
                &self.app_handle,
                Notice::new(NoticeCode::HistoryNotDeleted, source),
            );
        }
    }

    /// Says whether a dictation got into the history.
    pub fn report_saved(&self, saved: bool) {
        let source = NoticeSource::HistoryEntry;
        if saved {
            notices::clear(&self.app_handle, source);
        } else if self.health != HistoryHealth::Unavailable {
            notices::raise(
                &self.app_handle,
                Notice::new(NoticeCode::HistoryNotSaved, source),
            );
        }
    }

    fn delete_what_is_old(&self) -> Result<()> {
        let settings = crate::settings::get_settings(&self.app_handle);
        let period = settings.recording_retention_period;
        let conn = self.get_connection()?;
        let now = Utc::now().timestamp();
        let old = old_entries(&conn, period, settings.history_limit, now)?;
        let deleted = self.delete_entries_and_files(&old)?;
        for id in &deleted {
            if let Err(e) = (HistoryUpdatePayload::Deleted { id: *id }).emit(&self.app_handle) {
                error!("Failed to emit history-updated event: {e}");
            }
        }
        let deleted = deleted.len();
        if deleted > 0 {
            debug!("Deleted {deleted} old history entries");
            crate::tray::update_tray_menu(&self.app_handle);
        }
        if let Some(seconds) = period.duration_secs() {
            let kept_for = Duration::from_secs(seconds.max(0) as u64);
            delete_damaged_copies(&self.db_path, |at| {
                at.elapsed().is_ok_and(|age| age > kept_for)
            })?;
        }
        match old.len() - deleted {
            0 => Ok(()),
            left => Err(anyhow!("{left} entries could not be deleted")),
        }
    }

    /// The newest texts with something in them, for the tray menu: the AI's
    /// version where there is one.
    pub fn recent_texts(&self, count: usize) -> Vec<(i64, String)> {
        let read = || -> Result<Vec<(i64, String)>> {
            let conn = self.get_connection()?;
            let mut stmt = conn.prepare(
                "SELECT id, transcription_text, post_processed_text FROM transcription_history
                 ORDER BY timestamp DESC, id DESC LIMIT 20",
            )?;
            let rows = stmt.query_map([], |row| {
                let plain: String = row.get(1)?;
                let processed: Option<String> = row.get(2)?;
                Ok((
                    row.get::<_, i64>(0)?,
                    processed.filter(|t| !t.trim().is_empty()).unwrap_or(plain),
                ))
            })?;
            Ok(rows
                .filter_map(|row| row.ok())
                .filter(|(_, text)| !text.trim().is_empty())
                .take(count)
                .collect())
        };
        read().unwrap_or_else(|e| {
            error!("Failed to read recent history for the tray: {}", e);
            Vec::new()
        })
    }

    /// How many entries there are, and how much room their recordings take.
    pub fn stats(&self) -> Result<HistoryStats> {
        let conn = self.get_connection()?;
        let count: i64 =
            conn.query_row("SELECT COUNT(*) FROM transcription_history", [], |row| {
                row.get(0)
            })?;
        let bytes = fs::read_dir(&self.recordings_dir)
            .map(|dir| {
                dir.filter_map(|entry| entry.ok()?.metadata().ok())
                    .filter(|meta| meta.is_file())
                    .map(|meta| meta.len())
                    .sum::<u64>()
            })
            .unwrap_or(0);
        Ok(HistoryStats {
            count: count.max(0) as u32,
            bytes: bytes as f64,
            has_damaged_copy: damaged_copies(&self.db_path).is_ok_and(|all| !all.is_empty()),
        })
    }

    /// The text an entry put out: the AI's version where there is one.
    pub fn entry_text(&self, id: i64) -> Option<String> {
        let conn = self.get_connection().ok()?;
        conn.query_row(
            "SELECT transcription_text, post_processed_text FROM transcription_history WHERE id = ?1",
            params![id],
            |row| {
                let plain: String = row.get(0)?;
                let processed: Option<String> = row.get(1)?;
                Ok(processed.filter(|t| !t.trim().is_empty()).unwrap_or(plain))
            },
        )
        .ok()
        .filter(|text| !text.trim().is_empty())
    }

    /// Deletes what it can, and returns the ids that are gone.
    fn delete_entries_and_files(&self, entries: &[(i64, String)]) -> Result<Vec<i64>> {
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.get_connection()?;
        Ok(entries
            .iter()
            .filter(|(id, file_name)| {
                delete_with_recording(&conn, &self.recordings_dir, *id, file_name)
                    .inspect_err(|e| error!("{e}"))
                    .is_ok()
            })
            .map(|(id, _)| *id)
            .collect())
    }

    pub async fn get_history_entries(
        &self,
        cursor: Option<i64>,
        limit: Option<usize>,
    ) -> Result<PaginatedHistory> {
        let conn = self.get_connection()?;
        let limit = limit.map(|l| l.min(100));

        let mut entries: Vec<HistoryEntry> = match (cursor, limit) {
            (Some(cursor_id), Some(lim)) => {
                let fetch_count = (lim + 1) as i64;
                let mut stmt = conn.prepare(&format!(
                    "SELECT {ENTRY_COLUMNS}
                     FROM transcription_history
                     WHERE id < ?1
                     ORDER BY id DESC
                     LIMIT ?2"
                ))?;
                let result = stmt
                    .query_map(params![cursor_id, fetch_count], Self::map_history_entry)?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                result
            }
            (None, Some(lim)) => {
                let fetch_count = (lim + 1) as i64;
                let mut stmt = conn.prepare(&format!(
                    "SELECT {ENTRY_COLUMNS}
                     FROM transcription_history
                     ORDER BY id DESC
                     LIMIT ?1"
                ))?;
                let result = stmt
                    .query_map(params![fetch_count], Self::map_history_entry)?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                result
            }
            (_, None) => {
                let mut stmt = conn.prepare(&format!(
                    "SELECT {ENTRY_COLUMNS}
                     FROM transcription_history
                     ORDER BY id DESC"
                ))?;
                let result = stmt
                    .query_map([], Self::map_history_entry)?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                result
            }
        };

        let has_more = limit.is_some_and(|lim| entries.len() > lim);
        if has_more {
            entries.pop();
        }

        Ok(PaginatedHistory { entries, has_more })
    }

    #[cfg(test)]
    fn get_latest_entry_with_conn(conn: &Connection) -> Result<Option<HistoryEntry>> {
        let mut stmt = conn.prepare(&format!(
            "SELECT {ENTRY_COLUMNS}
             FROM transcription_history
             ORDER BY timestamp DESC
             LIMIT 1"
        ))?;

        let entry = stmt.query_row([], Self::map_history_entry).optional()?;
        Ok(entry)
    }

    /// Where a recording is. Only a plain file name is taken, so nothing outside
    /// the recordings folder can be read or deleted through it.
    pub fn get_audio_file_path(&self, file_name: &str) -> Result<PathBuf> {
        if !is_plain_file_name(file_name) {
            return Err(anyhow!("Not a recording's name: {file_name}"));
        }
        Ok(self.recordings_dir.join(file_name))
    }

    pub async fn get_entry_by_id(&self, id: i64) -> Result<Option<HistoryEntry>> {
        let conn = self.get_connection()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {ENTRY_COLUMNS}
             FROM transcription_history
             WHERE id = ?1"
        ))?;

        let entry = stmt.query_row([id], Self::map_history_entry).optional()?;

        Ok(entry)
    }

    pub async fn delete_entry(&self, id: i64) -> Result<()> {
        let conn = self.get_connection()?;

        if let Some(entry) = self.get_entry_by_id(id).await? {
            delete_with_recording(&conn, &self.recordings_dir, id, &entry.file_name)?;
        }

        debug!("Deleted history entry with id: {}", id);

        crate::tray::update_tray_menu(&self.app_handle);
        // Emit history updated event
        if let Err(e) = (HistoryUpdatePayload::Deleted { id }).emit(&self.app_handle) {
            error!("Failed to emit history-updated event: {}", e);
        }

        Ok(())
    }

    /// Deletes every entry and its recording. Fails if any had to stay.
    pub fn delete_all(&self) -> Result<()> {
        let conn = self.get_connection()?;
        let mut stmt = conn.prepare("SELECT id, file_name FROM transcription_history")?;
        let entries = stmt
            .query_map([], |row| {
                Ok((row.get::<_, i64>("id")?, row.get::<_, String>("file_name")?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        let deleted = self.delete_entries_and_files(&entries)?;
        for id in &deleted {
            if let Err(e) = (HistoryUpdatePayload::Deleted { id: *id }).emit(&self.app_handle) {
                error!("Failed to emit history-updated event: {}", e);
            }
        }
        debug!("Deleted {} of {} entries", deleted.len(), entries.len());
        // Both, even if the first one fails.
        let strays = self.delete_stray_recordings();
        let damaged = delete_damaged_copies(&self.db_path, |_| true);
        crate::tray::update_tray_menu(&self.app_handle);
        match entries.len() - deleted.len() {
            0 => strays.and(damaged),
            left => Err(anyhow!("{left} entries could not be deleted")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "a text nobody should find again";

    fn holds_the_secret(path: &Path) -> bool {
        fs::read(path)
            .unwrap()
            .windows(SECRET.len())
            .any(|part| part == SECRET.as_bytes())
    }

    /// A database file with enough entries to fill several pages.
    fn fill_database(conn: &mut Connection) {
        HistoryManager::apply_migrations(conn).unwrap();
        for n in 0..200 {
            insert_entry(conn, n, SECRET, None);
        }
    }

    #[test]
    fn a_deleted_text_is_gone_from_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.db");
        let mut conn = open_database(&path).unwrap();
        fill_database(&mut conn);
        assert!(holds_the_secret(&path));

        conn.execute("DELETE FROM transcription_history", [])
            .unwrap();
        assert!(!holds_the_secret(&path));
    }

    #[test]
    fn an_older_file_is_rewritten_once() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.db");
        let mut conn = Connection::open(&path).unwrap();
        fill_database(&mut conn);
        insert_entry(&conn, 1000, "kept", None);
        conn.execute(
            "DELETE FROM transcription_history WHERE timestamp < 1000",
            [],
        )
        .unwrap();
        let version = user_version(&conn);
        assert!(holds_the_secret(&path));

        rewrite_once(&conn).unwrap();
        assert!(!holds_the_secret(&path));
        assert_eq!(user_version(&conn), version);
        let entry = HistoryManager::get_latest_entry_with_conn(&conn)
            .unwrap()
            .unwrap();
        assert_eq!((entry.id, entry.transcription_text.as_str()), (201, "kept"));
        let mark: i32 = conn
            .pragma_query_value(None, "application_id", |row| row.get(0))
            .unwrap();
        assert_eq!(mark, REWRITTEN);
    }

    #[test]
    fn an_entry_stays_while_its_recording_cannot_be_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let conn = setup_conn();
        let count = || -> i64 {
            conn.query_row("SELECT COUNT(*) FROM transcription_history", [], |row| {
                row.get(0)
            })
            .unwrap()
        };
        insert_entry(&conn, 1, "text", None);

        // A folder can't be deleted as a file.
        let recording = folder.path().join("1.wav");
        fs::create_dir(&recording).unwrap();
        assert!(delete_with_recording(&conn, folder.path(), 1, "1.wav").is_err());
        assert_eq!(count(), 1);

        fs::remove_dir(&recording).unwrap();
        fs::write(&recording, "sound").unwrap();
        delete_with_recording(&conn, folder.path(), 1, "1.wav").unwrap();
        assert_eq!(count(), 0);
        assert!(!recording.exists());

        // Already deleted in Finder, or not a name of ours.
        for name in ["2.wav", "../1.wav"] {
            insert_entry(&conn, 2, "text", None);
            let id = conn.last_insert_rowid();
            delete_with_recording(&conn, folder.path(), id, name).unwrap();
            assert_eq!(count(), 0, "{name}");
        }
    }

    #[test]
    fn a_new_recording_stays_only_if_kept() {
        let folder = tempfile::tempdir().unwrap();
        let unsaved = Unsaved::default();
        for keep in [false, true] {
            let recording = NewRecording::new(folder.path(), "handy-1.wav", &unsaved);
            let path = folder.path().join("handy-1.wav");
            fs::write(&path, "sound").unwrap();
            assert!(unsaved.lock().unwrap().contains("handy-1.wav"));
            if keep {
                recording.keep();
            } else {
                drop(recording);
            }
            assert_eq!(path.exists(), keep);
            assert!(unsaved.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn only_recordings_without_an_entry_are_stray() {
        let folder = tempfile::tempdir().unwrap();
        let conn = setup_conn();
        insert_entry(&conn, 1, "text", None);
        conn.execute(
            "UPDATE transcription_history SET file_name = 'handy-saved.wav'",
            [],
        )
        .unwrap();
        let unsaved = Unsaved::default();
        let recording = NewRecording::new(folder.path(), "handy-file-2.wav", &unsaved);
        let kept = [
            "handy-saved.wav",
            "handy-file-2.wav",
            "handy-file-2.wav.partial",
            "music.wav",
            "handy-notes.txt",
        ];
        for name in kept
            .iter()
            .chain(&["handy-3.wav", "handy-file-4.wav.partial"])
        {
            fs::write(folder.path().join(name), "sound").unwrap();
        }
        fs::create_dir(folder.path().join("handy-5.wav")).unwrap();

        let stray = || delete_stray_recordings(&conn, folder.path(), &unsaved).unwrap();
        assert_eq!(stray(), 2);
        assert_eq!(stray(), 0);
        for name in kept.iter().chain(&["handy-5.wav"]) {
            assert!(folder.path().join(name).exists(), "{name}");
        }
        recording.keep();
    }

    /// The app's folder, with these recordings in it.
    struct Data {
        folder: tempfile::TempDir,
    }

    impl Data {
        fn with(recordings: &[&str]) -> Self {
            let data = Self {
                folder: tempfile::tempdir().unwrap(),
            };
            fs::create_dir(data.recordings()).unwrap();
            for name in recordings {
                fs::write(data.recordings().join(name), "voice").unwrap();
            }
            data
        }

        fn recordings(&self) -> PathBuf {
            self.folder.path().join("recordings")
        }

        fn db(&self) -> PathBuf {
            self.folder.path().join("history.db")
        }

        fn open(&self) -> HistoryHealth {
            open_or_replace(&self.db(), &self.recordings())
        }

        /// What History shows: the recording, its time and its text.
        fn entries(&self) -> Vec<(String, i64, String)> {
            let conn = open_database(&self.db()).unwrap();
            let mut entries = conn
                .prepare(
                    "SELECT file_name, timestamp, transcription_text
                     FROM transcription_history ORDER BY id",
                )
                .unwrap();
            let entries = entries.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)));
            entries.unwrap().map(Result::unwrap).collect()
        }

        fn strays(&self) -> usize {
            let conn = open_database(&self.db()).unwrap();
            delete_stray_recordings(&conn, &self.recordings(), &Unsaved::default()).unwrap()
        }
    }

    #[test]
    fn a_damaged_history_is_set_aside_and_its_recordings_stay() {
        let mut random = crate::random_test_data::Random::new();
        let good = {
            let data = Data::with(&[]);
            assert_eq!(data.open(), HistoryHealth::Fine);
            let conn = open_database(&data.db()).unwrap();
            for n in 0..200 {
                insert_entry(&conn, n, SECRET, None);
            }
            drop(conn);
            fs::read(data.db()).unwrap()
        };
        // Cut in the middle, with pages of something else, and not a database at all.
        let mut overwritten = good.clone();
        let middle = good.len() / 2;
        overwritten[4096..middle].fill(0xa5);
        let damaged: [&[u8]; 3] = [&good[..middle], &overwritten, b"not a database, but text"];
        for bytes in damaged {
            let data = Data::with(&["handy-1700000000000.wav", "handy-1800000000000.wav"]);
            fs::write(data.db(), bytes).unwrap();
            assert_eq!(data.open(), HistoryHealth::Reset);

            let aside = data.folder.path().join("history.damaged-1.db");
            assert_eq!(fs::read(&aside).unwrap(), bytes);
            let text = String::new;
            assert_eq!(
                data.entries(),
                [
                    ("handy-1700000000000.wav".to_string(), 1_700_000_000, text()),
                    ("handy-1800000000000.wav".to_string(), 1_800_000_000, text()),
                ]
            );
            assert_eq!(data.strays(), 0);
            // It's an ordinary history from now on.
            assert_eq!(data.open(), HistoryHealth::Fine);
            assert_eq!(data.entries().len(), 2);
        }
        // Whatever else is wrong with it, it must not stop the start.
        for _ in 0..50 {
            let data = Data::with(&["handy-1700000000000.wav"]);
            fs::write(data.db(), random.damage(&good)).unwrap();
            assert_ne!(data.open(), HistoryHealth::Unavailable, "{random:?}");
        }
    }

    #[test]
    fn a_lost_history_takes_its_recordings_in() {
        let data = Data::with(&["handy-1700000000000.wav", "notes.txt"]);
        fs::write(data.db(), "").unwrap();
        assert_eq!(data.open(), HistoryHealth::Reset);
        assert_eq!(data.entries().len(), 1);

        // Nothing is lost where there was nothing.
        let first_start = Data::with(&[]);
        assert_eq!(first_start.open(), HistoryHealth::Fine);
        assert_eq!(first_start.open(), HistoryHealth::Fine);
        // A recording without an entry is a stray once there is a history.
        fs::write(first_start.recordings().join("handy-1.wav"), "voice").unwrap();
        assert_eq!(first_start.open(), HistoryHealth::Fine);
        assert_eq!(first_start.strays(), 1);
    }

    #[test]
    fn a_history_that_cannot_be_opened_now_is_left_alone() {
        let data = Data::with(&[]);
        assert_eq!(data.open(), HistoryHealth::Fine);
        insert_entry(&open_database(&data.db()).unwrap(), 1, "kept", None);
        let other = open_database(&data.db()).unwrap();
        other.busy_timeout(Duration::ZERO).unwrap();
        other.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let was = open_database(&data.db()).unwrap();
        was.busy_timeout(Duration::ZERO).unwrap();
        let busy = was
            .query_row("SELECT 1 FROM transcription_history", [], |_| Ok(()))
            .unwrap_err();
        assert!(!is_damage(&busy.into()));
        other.execute_batch("ROLLBACK").unwrap();

        // A folder in its place can't be opened either, and isn't a history.
        let blocked = Data::with(&["handy-1.wav"]);
        fs::create_dir(blocked.db()).unwrap();
        assert_eq!(blocked.open(), HistoryHealth::Unavailable);
        assert!(blocked.db().is_dir() && blocked.recordings().join("handy-1.wav").exists());
        assert_eq!(data.entries().len(), 1);
    }

    #[test]
    fn a_disk_that_fails_is_not_a_damaged_history() {
        let failure = |finding: &str| {
            is_damage(
                &rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(code_of_check(finding)),
                    None,
                )
                .into(),
            )
        };
        assert!(!failure(
            "Tree 4 page 9: unable to get the page. error code=10"
        ));
        assert!(!failure(
            "Tree 4 page 9: unable to get the page. error code=266"
        ));
        assert!(failure(
            "Tree 4 page 9: unable to get the page. error code=11"
        ));
        assert!(failure("Page 7: never used"));
    }

    #[test]
    fn an_old_history_is_not_deleted_right_after_it_was_set_aside() {
        let data = Data::with(&[]);
        fs::write(data.db(), "damaged").unwrap();
        let long_ago = SystemTime::now() - Duration::from_secs(1_000_000);
        let file = fs::OpenOptions::new().append(true).open(data.db());
        file.unwrap().set_modified(long_ago).unwrap();
        let aside = set_aside(&data.db()).unwrap();
        delete_damaged_copies(&data.db(), |at| at <= long_ago).unwrap();
        assert!(aside.exists());
    }

    #[test]
    fn set_aside_histories_never_replace_each_other_and_can_be_deleted() {
        let data = Data::with(&[]);
        for n in 1..=2 {
            fs::write(data.db(), format!("damaged {n}")).unwrap();
            fs::write(with_suffix(&data.db(), "-wal"), "its log").unwrap();
            let aside = set_aside(&data.db()).unwrap();
            assert_eq!(fs::read_to_string(&aside).unwrap(), format!("damaged {n}"));
            assert!(with_suffix(&aside, "-wal").exists());
        }
        fs::write(data.db(), "the history").unwrap();
        delete_damaged_copies(&data.db(), |_| false).unwrap();
        assert_eq!(damaged_copies(&data.db()).unwrap().len(), 4);
        delete_damaged_copies(&data.db(), |_| true).unwrap();
        assert!(damaged_copies(&data.db()).unwrap().is_empty());
        assert!(data.db().exists());
    }

    #[test]
    fn what_is_old_goes_without_a_new_dictation() {
        use RecordingRetentionPeriod::*;
        const DAY: i64 = 24 * 60 * 60;
        let conn = setup_conn();
        let now = 100 * DAY;
        for days_ago in [0, 2, 40] {
            insert_entry(&conn, now - days_ago * DAY, "text", None);
        }
        let old = |period, limit| old_entries(&conn, period, limit, now).unwrap().len();
        assert_eq!(old(Day1, 1000), 2);
        assert_eq!(old(Month1, 0), 1);
        assert_eq!(old(Never, 0), 0);
        assert_eq!(old(PreserveLimit, 1), 2);
        assert_eq!(old(PreserveLimit, 1000), 0);
    }

    #[test]
    fn a_recording_is_named_by_a_plain_file_name() {
        assert!(is_plain_file_name("handy-1766077527.wav"));
        for name in [
            "",
            ".",
            "..",
            "/etc/hosts",
            "../history.db",
            "a/b.wav",
            "a.wav/",
            "./a.wav",
        ] {
            assert!(!is_plain_file_name(name), "{name}");
        }
    }
    use rusqlite::{params, Connection};

    fn setup_conn() -> Connection {
        let conn = Connection::open_in_memory().expect("open in-memory db");
        conn.execute_batch(
            "CREATE TABLE transcription_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                file_name TEXT NOT NULL,
                timestamp INTEGER NOT NULL,
                saved BOOLEAN NOT NULL DEFAULT 0,
                title TEXT NOT NULL,
                transcription_text TEXT NOT NULL,
                post_processed_text TEXT,
                post_process_prompt TEXT,
                post_process_requested BOOLEAN NOT NULL DEFAULT 0,
                source_name TEXT,
                language TEXT,
                language_source TEXT
            );",
        )
        .expect("create transcription_history table");
        conn
    }

    fn insert_entry(conn: &Connection, timestamp: i64, text: &str, post_processed: Option<&str>) {
        conn.execute(
            "INSERT INTO transcription_history (
                file_name,
                timestamp,
                saved,
                title,
                transcription_text,
                post_processed_text,
                post_process_prompt,
                post_process_requested
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                format!("handy-{}.wav", timestamp),
                timestamp,
                false,
                format!("Recording {}", timestamp),
                text,
                post_processed,
                Option::<String>::None,
                false,
            ],
        )
        .expect("insert history entry");
    }

    fn user_version(conn: &Connection) -> i32 {
        conn.pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("read user_version")
    }

    #[test]
    fn migrating_adds_columns_without_raising_the_version() {
        let mut conn = Connection::open_in_memory().expect("open in-memory db");
        HistoryManager::apply_migrations(&mut conn).expect("migrate");
        for column in ADDED_COLUMNS {
            assert!(HistoryManager::has_column(&conn, column).expect("read table info"));
        }
        assert_eq!(user_version(&conn), MIGRATIONS.len() as i32);

        // Opening it again changes nothing.
        HistoryManager::apply_migrations(&mut conn).expect("migrate again");
        assert_eq!(user_version(&conn), MIGRATIONS.len() as i32);
    }

    #[test]
    fn a_database_from_a_newer_handy_still_opens() {
        let mut conn = Connection::open_in_memory().expect("open in-memory db");
        HistoryManager::apply_migrations(&mut conn).expect("migrate");
        conn.execute(
            "ALTER TABLE transcription_history ADD COLUMN from_the_future TEXT",
            [],
        )
        .expect("add newer column");
        conn.pragma_update(None, "user_version", MIGRATIONS.len() as i32 + 3)
            .expect("set newer version");

        HistoryManager::apply_migrations(&mut conn).expect("open newer database");
        insert_entry(&conn, 100, "still works", None);
        let entry = HistoryManager::get_latest_entry_with_conn(&conn)
            .expect("fetch latest entry")
            .expect("entry exists");
        assert_eq!(entry.transcription_text, "still works");
    }

    #[test]
    fn reads_the_language_and_ignores_an_unknown_source() {
        let conn = setup_conn();
        let latest = |source: &str| {
            conn.execute(
                "INSERT INTO transcription_history (file_name, timestamp, title, transcription_text, language, language_source)
                 VALUES ('a.wav', (SELECT COUNT(*) FROM transcription_history), 'a', 'hallo', 'de', ?1)",
                [source],
            )
            .expect("insert entry");
            HistoryManager::get_latest_entry_with_conn(&conn)
                .unwrap()
                .unwrap()
        };
        let entry = latest("detected");
        assert_eq!(entry.language.as_deref(), Some("de"));
        assert_eq!(entry.language_source, Some(LanguageSource::Detected));
        assert_eq!(latest("from_the_future").language_source, None);
    }

    #[test]
    fn get_latest_entry_returns_none_when_empty() {
        let conn = setup_conn();
        let entry = HistoryManager::get_latest_entry_with_conn(&conn).expect("fetch latest entry");
        assert!(entry.is_none());
    }

    #[test]
    fn get_latest_entry_returns_newest_entry() {
        let conn = setup_conn();
        insert_entry(&conn, 100, "first", None);
        insert_entry(&conn, 200, "second", Some("processed"));

        let entry = HistoryManager::get_latest_entry_with_conn(&conn)
            .expect("fetch latest entry")
            .expect("entry exists");

        assert_eq!(entry.timestamp, 200);
        assert_eq!(entry.transcription_text, "second");
        assert_eq!(entry.post_processed_text.as_deref(), Some("processed"));
    }
}
