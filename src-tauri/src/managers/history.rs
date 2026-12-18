use anyhow::{anyhow, Result};
use chrono::{DateTime, Local, Utc};
use log::{debug, error, info, warn};
use rusqlite::{params, Connection, OptionalExtension};
use rusqlite_migration::{MigrationDefinitionError, Migrations, M};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use tauri::AppHandle;
use tauri_specta::Event;

use crate::language_detection::{LanguageDecision, LanguageSource};

fn is_plain_file_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(parts.next(), Some(Component::Normal(part)) if part == name) && parts.next().is_none()
}

/// Opens the database so that what is deleted from it is overwritten.
fn open_database(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    // Answers with the new value, so not `pragma_update`.
    conn.query_row("PRAGMA secure_delete = ON", [], |_| Ok(()))?;
    Ok(conn)
}

/// "Prrt", in the database's `application_id` once `rewrite_once` is done.
const REWRITTEN: i32 = i32::from_be_bytes(*b"Prrt");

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

    for name in &stray {
        fs::remove_file(recordings_dir.join(name))?;
    }
    Ok(stray.len())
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
}

/// A transcription's language as its two columns.
fn split_language(language: Option<LanguageDecision>) -> (Option<String>, Option<LanguageSource>) {
    match language {
        Some(decision) => (decision.language, Some(decision.source)),
        None => (None, None),
    }
}

impl HistoryManager {
    pub fn new(app_handle: &AppHandle) -> Result<Self> {
        // Create recordings directory in app data dir
        let app_data_dir = crate::portable::app_data_dir(app_handle)?;
        let recordings_dir = app_data_dir.join("recordings");
        let db_path = app_data_dir.join("history.db");

        // Ensure recordings directory exists
        if !recordings_dir.exists() {
            fs::create_dir_all(&recordings_dir)?;
            debug!("Created recordings directory: {:?}", recordings_dir);
        }

        let manager = Self {
            app_handle: app_handle.clone(),
            recordings_dir,
            db_path,
            unsaved: Unsaved::default(),
        };

        // Initialize database and run migrations synchronously
        manager.init_database()?;
        manager.delete_stray_recordings();

        Ok(manager)
    }

    fn init_database(&self) -> Result<()> {
        info!("Initializing database at {:?}", self.db_path);

        let mut conn = open_database(&self.db_path)?;

        // Handle migration from tauri-plugin-sql to rusqlite_migration
        // tauri-plugin-sql used _sqlx_migrations table, rusqlite_migration uses user_version pragma
        self.migrate_from_tauri_plugin_sql(&conn)?;

        // Validate migrations in debug builds
        #[cfg(debug_assertions)]
        Migrations::new(MIGRATIONS.to_vec())
            .validate()
            .expect("Invalid migrations");

        // Get current version before migration
        let version_before: i32 =
            conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        debug!("Database version before migration: {}", version_before);

        Self::apply_migrations(&mut conn)?;

        // Get version after migration
        let version_after: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;

        if version_after > version_before {
            info!(
                "Database migrated from version {} to {}",
                version_before, version_after
            );
        } else {
            debug!("Database already at latest version {}", version_after);
        }

        // History works without it, and the next start tries again.
        if let Err(e) = rewrite_once(&conn) {
            warn!("Failed to rewrite the history: {e}");
        }

        Ok(())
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
    fn migrate_from_tauri_plugin_sql(&self, conn: &Connection) -> Result<()> {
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

    fn delete_stray_recordings(&self) {
        let deleted = self
            .get_connection()
            .and_then(|conn| delete_stray_recordings(&conn, &self.recordings_dir, &self.unsaved));
        match deleted {
            Ok(0) => {}
            Ok(count) => info!("Deleted {count} recordings that History doesn't have"),
            Err(e) => warn!("Failed to look for recordings that History doesn't have: {e}"),
        }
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

        // The entry is saved all the same.
        if let Err(e) = self.cleanup_old_entries() {
            error!("Failed to delete old history entries: {e}");
        }

        Ok(entry)
    }

    /// Save the entry for a file whose audio is already at `file_name`.
    /// Retention never removes it (only deleting it does); never
    /// post-processed.
    pub fn save_file_entry(&self, file_name: String, source_name: String) -> Result<HistoryEntry> {
        self.insert_entry(HistoryEntry {
            id: 0,
            file_name,
            timestamp: Utc::now().timestamp(),
            saved: false,
            title: String::new(),
            transcription_text: String::new(),
            post_processed_text: None,
            post_process_prompt: None,
            post_process_requested: false,
            source_name: Some(source_name),
            language: None,
            language_source: None,
        })
    }

    /// Insert `entry`, filling in its id and title, and announce it.
    fn insert_entry(&self, mut entry: HistoryEntry) -> Result<HistoryEntry> {
        entry.title = self.format_timestamp_title(entry.timestamp);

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

    /// Update an existing history entry with new transcription results (used by retry).
    pub fn update_transcription(
        &self,
        id: i64,
        transcription_text: String,
        post_processed_text: Option<String>,
        post_process_prompt: Option<String>,
        language: Option<LanguageDecision>,
    ) -> Result<HistoryEntry> {
        let (language, language_source) = split_language(language);
        let conn = self.get_connection()?;
        let updated = conn.execute(
            "UPDATE transcription_history
             SET transcription_text = ?1,
                 post_processed_text = ?2,
                 post_process_prompt = ?3,
                 language = ?4,
                 language_source = ?5
             WHERE id = ?6",
            params![
                transcription_text,
                post_processed_text,
                post_process_prompt,
                language,
                language_source.map(LanguageSource::as_str),
                id
            ],
        )?;

        if updated == 0 {
            return Err(anyhow!("History entry {} not found", id));
        }

        let entry = conn.query_row(
            &format!("SELECT {ENTRY_COLUMNS} FROM transcription_history WHERE id = ?1"),
            params![id],
            Self::map_history_entry,
        )?;

        debug!("Updated transcription for history entry {}", id);
        crate::tray::update_tray_menu(&self.app_handle);

        if let Err(e) = (HistoryUpdatePayload::Updated {
            entry: entry.clone(),
        })
        .emit(&self.app_handle)
        {
            error!("Failed to emit history-updated event: {}", e);
        }

        Ok(entry)
    }

    pub fn cleanup_old_entries(&self) -> Result<()> {
        let retention_period = crate::settings::get_recording_retention_period(&self.app_handle);

        let result = match retention_period {
            crate::settings::RecordingRetentionPeriod::Never => {
                // Don't delete anything
                Ok(())
            }
            crate::settings::RecordingRetentionPeriod::PreserveLimit => {
                // Use the old count-based logic with history_limit
                let limit = crate::settings::get_history_limit(&self.app_handle);
                self.cleanup_by_count(limit)
            }
            _ => {
                // Use time-based logic
                self.cleanup_by_time(retention_period)
            }
        };
        crate::tray::update_tray_menu(&self.app_handle);
        result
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

    fn cleanup_by_count(&self, limit: usize) -> Result<()> {
        let conn = self.get_connection()?;

        // Unsaved dictations, newest first. Transcribed files are only ever
        // deleted explicitly, and don't count toward the limit.
        let mut stmt = conn.prepare(
            "SELECT id, file_name FROM transcription_history WHERE saved = 0 AND source_name IS NULL ORDER BY timestamp DESC"
        )?;

        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, i64>("id")?, row.get::<_, String>("file_name")?))
        })?;

        let mut entries: Vec<(i64, String)> = Vec::new();
        for row in rows {
            entries.push(row?);
        }

        if entries.len() > limit {
            let entries_to_delete = &entries[limit..];
            let deleted_count = self.delete_entries_and_files(entries_to_delete)?.len();

            if deleted_count > 0 {
                debug!("Cleaned up {} old history entries by count", deleted_count);
            }
        }

        Ok(())
    }

    fn cleanup_by_time(
        &self,
        retention_period: crate::settings::RecordingRetentionPeriod,
    ) -> Result<()> {
        let conn = self.get_connection()?;

        // Calculate cutoff timestamp (current time minus retention period)
        let now = Utc::now().timestamp();
        let Some(kept_for) = retention_period.duration_secs() else {
            return Ok(());
        };
        let cutoff_timestamp = now - kept_for;

        // Unsaved dictations older than the cutoff; transcribed files are only
        // ever deleted explicitly.
        let mut stmt = conn.prepare(
            "SELECT id, file_name FROM transcription_history WHERE saved = 0 AND source_name IS NULL AND timestamp < ?1",
        )?;

        let rows = stmt.query_map(params![cutoff_timestamp], |row| {
            Ok((row.get::<_, i64>("id")?, row.get::<_, String>("file_name")?))
        })?;

        let mut entries_to_delete: Vec<(i64, String)> = Vec::new();
        for row in rows {
            entries_to_delete.push(row?);
        }

        let deleted_count = self.delete_entries_and_files(&entries_to_delete)?.len();

        if deleted_count > 0 {
            debug!(
                "Cleaned up {} old history entries based on retention period",
                deleted_count
            );
        }

        Ok(())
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

    pub async fn toggle_saved_status(&self, id: i64) -> Result<()> {
        let conn = self.get_connection()?;

        // Get current saved status
        let current_saved: bool = conn.query_row(
            "SELECT saved FROM transcription_history WHERE id = ?1",
            params![id],
            |row| row.get("saved"),
        )?;

        let new_saved = !current_saved;

        conn.execute(
            "UPDATE transcription_history SET saved = ?1 WHERE id = ?2",
            params![new_saved, id],
        )?;

        debug!("Toggled saved status for entry {}: {}", id, new_saved);

        // Emit history updated event
        if let Err(e) = (HistoryUpdatePayload::Toggled { id }).emit(&self.app_handle) {
            error!("Failed to emit history-updated event: {}", e);
        }

        Ok(())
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
        self.delete_stray_recordings();
        crate::tray::update_tray_menu(&self.app_handle);
        match entries.len() - deleted.len() {
            0 => Ok(()),
            left => Err(anyhow!("{left} entries could not be deleted")),
        }
    }

    fn format_timestamp_title(&self, timestamp: i64) -> String {
        if let Some(utc_datetime) = DateTime::from_timestamp(timestamp, 0) {
            // Convert UTC to local timezone
            let local_datetime = utc_datetime.with_timezone(&Local);
            local_datetime.format("%B %e, %Y - %l:%M%p").to_string()
        } else {
            format!("Recording {}", timestamp)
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
