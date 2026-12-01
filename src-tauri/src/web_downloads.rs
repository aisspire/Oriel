//! Session-wide downloads started by the embedded page WebViews.
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Webview};

#[cfg(windows)]
#[path = "web_downloads_windows.rs"]
mod platform;
#[cfg(windows)]
pub(crate) use platform::attach;

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum DownloadState {
    Active,
    Paused,
    Complete,
    Failed,
    Canceled,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadTask {
    id: String,
    entry_id: String,
    source: String,
    file_name: String,
    state: DownloadState,
    received_bytes: u64,
    total_bytes: Option<u64>,
    can_resume: bool,
    can_open_folder: bool,
    error: Option<&'static str>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadAction {
    Pause,
    Resume,
    Cancel,
    OpenFolder,
}

#[tauri::command]
pub async fn web_downloads(caller: Webview, app: AppHandle) -> Result<Vec<DownloadTask>, String> {
    super::web_pages::authorize(&caller)?;
    #[cfg(windows)]
    return platform::on_ui(app, || Ok(platform::snapshot())).await;
    #[cfg(not(windows))]
    {
        let _ = app;
        Ok(Vec::new())
    }
}

#[tauri::command]
pub async fn web_download_action(
    caller: Webview,
    app: AppHandle,
    id: String,
    action: DownloadAction,
) -> Result<(), String> {
    super::web_pages::authorize(&caller)?;
    #[cfg(windows)]
    return platform::on_ui(app.clone(), move || platform::act(&app, &id, action)).await;
    #[cfg(not(windows))]
    {
        let _ = (app, id, action);
        Err("下载管理仅在 Windows 桌面可用。".into())
    }
}
