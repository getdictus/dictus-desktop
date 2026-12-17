//! Tauri commands for meeting recording. All three run on blocking threads, never on the main
//! thread: starting waits for the devices to open, stopping waits for the files to be finalized.

use super::{MeetingError, MeetingRecorder, MeetingStatus};
use tauri::{AppHandle, State};

#[tauri::command]
#[specta::specta]
pub async fn start_meeting_recording(
    app: AppHandle,
    recorder: State<'_, MeetingRecorder>,
) -> Result<MeetingStatus, MeetingError> {
    let root = crate::portable::app_data_dir(&app)
        .map_err(|e| MeetingError::Io {
            message: format!("cannot find the app data folder: {e}"),
        })?
        .join("meetings");
    let recorder = recorder.inner().clone();
    blocking(move || recorder.start(&root)).await?
}

#[tauri::command]
#[specta::specta]
pub async fn stop_meeting_recording(
    recorder: State<'_, MeetingRecorder>,
) -> Result<MeetingStatus, MeetingError> {
    let recorder = recorder.inner().clone();
    blocking(move || recorder.stop()).await
}

#[tauri::command]
#[specta::specta]
pub async fn meeting_recording_status(
    recorder: State<'_, MeetingRecorder>,
) -> Result<MeetingStatus, MeetingError> {
    // Off the async workers too: the status waits while a stop finalizes the files.
    let recorder = recorder.inner().clone();
    blocking(move || recorder.status()).await
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, MeetingError> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| MeetingError::Io {
            message: e.to_string(),
        })
}
