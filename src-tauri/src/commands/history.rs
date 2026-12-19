use crate::managers::history::{HistoryManager, PaginatedHistory};
use std::sync::Arc;
use tauri::{AppHandle, State};

#[tauri::command]
#[specta::specta]
pub async fn get_history_entries(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    cursor: Option<i64>,
    limit: Option<usize>,
) -> Result<PaginatedHistory, String> {
    history_manager
        .get_history_entries(cursor, limit)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn get_audio_file_path(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    file_name: String,
) -> Result<String, String> {
    let path = history_manager
        .get_audio_file_path(&file_name)
        .map_err(|e| e.to_string())?;
    path.to_str()
        .ok_or_else(|| "Invalid file path".to_string())
        .map(|s| s.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn delete_history_entry(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    id: i64,
) -> Result<(), String> {
    history_manager
        .delete_entry(id)
        .await
        .map_err(|e| e.to_string())
}

/// How many entries History has, and the size of their recordings.
#[tauri::command]
#[specta::specta]
pub fn get_history_stats(
    history_manager: State<'_, Arc<HistoryManager>>,
) -> Result<crate::managers::history::HistoryStats, String> {
    history_manager.stats().map_err(|e| e.to_string())
}

/// Deletes every entry and recording.
#[tauri::command]
#[specta::specta]
pub async fn delete_all_history(
    history_manager: State<'_, Arc<HistoryManager>>,
) -> Result<(), String> {
    history_manager.delete_all().map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn update_history_limit(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    limit: usize,
) -> Result<(), String> {
    let mut settings = crate::settings::get_settings(&app);
    settings.history_limit = limit;
    crate::settings::write_settings(&app, settings);

    // Says so itself if something old can't be deleted: the setting holds anyway.
    history_manager.tidy();

    Ok(())
}

/// Whether new dictations keep the voice. Recordings that are there stay: deleting
/// those is what Delete all is for.
#[tauri::command]
#[specta::specta]
pub fn change_keep_recordings_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    let mut settings = crate::settings::get_settings(&app);
    settings.keep_recordings = enabled;
    crate::settings::write_settings(&app, settings);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn update_recording_retention_period(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    period: String,
) -> Result<(), String> {
    use crate::settings::RecordingRetentionPeriod;

    // The names the settings use, and the older spelling without "_".
    let retention_period = match period.as_str() {
        "never" => RecordingRetentionPeriod::Never,
        "preserve_limit" => RecordingRetentionPeriod::PreserveLimit,
        "day_1" | "day1" => RecordingRetentionPeriod::Day1,
        "days_3" | "days3" => RecordingRetentionPeriod::Days3,
        "week_1" | "week1" => RecordingRetentionPeriod::Week1,
        "weeks_2" | "weeks2" => RecordingRetentionPeriod::Weeks2,
        "month_1" | "month1" => RecordingRetentionPeriod::Month1,
        "months_3" | "months3" => RecordingRetentionPeriod::Months3,
        _ => return Err(format!("Invalid retention period: {}", period)),
    };

    let mut settings = crate::settings::get_settings(&app);
    settings.recording_retention_period = retention_period;
    crate::settings::write_settings(&app, settings);

    // Says so itself if something old can't be deleted: the setting holds anyway.
    history_manager.tidy();

    Ok(())
}
