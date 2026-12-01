use super::{DownloadAction, DownloadState, DownloadTask};
use std::{
    cell::RefCell,
    collections::VecDeque,
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Emitter, EventTarget};
use webview2_com::{
    take_pwstr, DownloadStartingEventHandler, Microsoft::Web::WebView2::Win32::*,
    StateChangedEventHandler,
};
use windows::{
    core::{w, Interface, BOOL, HSTRING, PCWSTR, PWSTR},
    Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
};

const RECENT_LIMIT: usize = 32;

struct TrackedDownload {
    task: DownloadTask,
    operation: Option<ICoreWebView2DownloadOperation>,
    superseded: Vec<ICoreWebView2DownloadOperation>,
    target: Option<DownloadTarget>,
    folder: Option<PathBuf>,
}

#[derive(PartialEq, Eq)]
struct DownloadTarget {
    view_label: String,
    path: PathBuf,
}

thread_local! {
    // WebView2 handles belong to the UI thread. Clone a handle before calling
    // it, since Resume/Pause/Cancel can trigger the state event.
    static DOWNLOADS: RefCell<VecDeque<TrackedDownload>> = const { RefCell::new(VecDeque::new()) };
}

pub(super) async fn on_ui<T: Send + 'static>(
    app: AppHandle,
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (tx, mut rx) = tauri::async_runtime::channel(1);
    app.run_on_main_thread(move || {
        let _ = tx.try_send(f());
    })
    .map_err(|error| error.to_string())?;
    rx.recv().await.ok_or("下载管理主线程响应中断。")?
}

fn notify(app: &AppHandle) {
    for label in ["main", "overlay"] {
        let _ = app.emit_to(EventTarget::webview(label), "web-downloads-changed", ());
    }
}

pub(crate) fn attach(
    core: &ICoreWebView2,
    app: AppHandle,
    entry_id: String,
    view_label: String,
    source: String,
) -> windows::core::Result<()> {
    // Isolated debug runs keep their downloaded fixtures with the test data.
    if let Some(root) = super::super::web_pages::development_data_root() {
        let folder = HSTRING::from(root.join("downloads").as_os_str());
        unsafe {
            core.cast::<ICoreWebView2_13>()
                .and_then(|core| core.Profile())
                .and_then(|profile| profile.SetDefaultDownloadFolderPath(&folder))?;
        }
    }
    let result = unsafe {
        core.cast::<ICoreWebView2_4>().and_then(|core| {
            let handler = DownloadStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    if let Err(error) = track(&app, &args, &entry_id, &view_label, &source) {
                        eprintln!("无法跟踪网页下载：{error}");
                    }
                }
                Ok(())
            }));
            core.add_DownloadStarting(&handler, &mut 0)
        })
    };
    if let Err(error) = result {
        eprintln!("无法监听网页下载：{error}");
    }
    Ok(())
}

fn take_path(value: PWSTR) -> PathBuf {
    PathBuf::from(take_pwstr(value))
}

fn file_name(path: &Path) -> Option<String> {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
}

fn track(
    app: &AppHandle,
    args: &ICoreWebView2DownloadStartingEventArgs,
    entry_id: &str,
    view_label: &str,
    source: &str,
) -> windows::core::Result<()> {
    // The original WebView owns the request and destination. Wry already
    // hides the native dialog on this pinned version.
    let operation = unsafe { args.DownloadOperation()? };
    let mut path = PWSTR::null();
    let path = unsafe { args.ResultFilePath(&mut path) }
        .ok()
        .map(|_| take_path(path));
    let name = path.as_deref().and_then(file_name);
    let target = path
        .filter(|path| path.is_absolute())
        .map(|path| DownloadTarget {
            view_label: view_label.to_owned(),
            path,
        });
    // Automatic retries can deliver a new COM operation while the previous
    // wrapper still reports InProgress. The native destination identifies the
    // existing task in that view. Separate concurrent files get unique paths.
    let existing = DOWNLOADS.with_borrow(|downloads| {
        downloads.iter().find_map(|record| {
            let current = record.operation.as_ref()?;
            let same_operation = current.as_raw() == operation.as_raw();
            let same_target = target.is_some() && record.target == target;
            (same_operation || same_target).then(|| (record.task.id.clone(), same_operation))
        })
    });
    if existing.as_ref().is_some_and(|(_, same)| *same) {
        return Ok(());
    }
    let id = existing
        .map(|(id, _)| id)
        .unwrap_or_else(oriel_core::unique_id);
    let task = DownloadTask {
        id: id.clone(),
        entry_id: entry_id.to_owned(),
        source: source.to_owned(),
        file_name: name.unwrap_or_else(|| "下载文件".into()),
        state: DownloadState::Active,
        received_bytes: 0,
        total_bytes: None,
        can_resume: false,
        can_open_folder: false,
        error: None,
    };
    let handler = StateChangedEventHandler::create(Box::new({
        let app = app.clone();
        let id = id.clone();
        move |sender, _| {
            if let Some(sender) = sender {
                refresh(&id, &sender);
                notify(&app);
            }
            Ok(())
        }
    }));
    if let Err(error) = unsafe { operation.add_StateChanged(&handler, &mut 0) } {
        eprintln!("无法监听下载状态：{error}");
    }
    DOWNLOADS.with_borrow_mut(|downloads| {
        if let Some(record) = downloads.iter_mut().find(|record| record.task.id == id) {
            // WebView2 ties state delivery to the underlying transfer. Keep
            // older wrappers alive while the task can still transfer data.
            if let Some(previous) = record.operation.replace(operation.clone()) {
                record.superseded.push(previous);
            }
            record.task = task;
        } else {
            downloads.push_front(TrackedDownload {
                task,
                operation: Some(operation.clone()),
                superseded: Vec::new(),
                target,
                folder: None,
            });
        }
    });
    refresh(&id, &operation);
    notify(app);
    Ok(())
}

fn reason_text(reason: COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON) -> &'static str {
    match reason {
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_ACCESS_DENIED => "无法写入保存位置",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE => "磁盘空间不足",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NAME_TOO_LONG => "文件名过长",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_BLOCKED_BY_POLICY
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_MALICIOUS
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_SECURITY_CHECK_FAILED => "下载被安全策略阻止",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_DISCONNECTED
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_FAILED
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_TIMEOUT => "网络连接中断",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNAUTHORIZED
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FORBIDDEN => "服务器拒绝下载",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CONTENT_LENGTH_MISMATCH
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_SHORT
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_HASH_MISMATCH => "文件传输不完整或校验失败",
        _ => "下载已中断",
    }
}

fn refresh(id: &str, operation: &ICoreWebView2DownloadOperation) {
    let mut native_state = COREWEBVIEW2_DOWNLOAD_STATE::default();
    let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
    let mut can_resume = BOOL::default();
    let mut bytes = 0;
    let mut total = -1;
    let mut path = PWSTR::null();
    let (state, error, path) = unsafe {
        let _ = operation.BytesReceived(&mut bytes);
        let _ = operation.TotalBytesToReceive(&mut total);
        match operation.State(&mut native_state).map(|_| native_state) {
            Ok(COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS) => (DownloadState::Active, None, None),
            Ok(COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED) => (
                DownloadState::Complete,
                None,
                operation
                    .ResultFilePath(&mut path)
                    .ok()
                    .map(|_| take_path(path)),
            ),
            Ok(COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED) => {
                let _ = operation.InterruptReason(&mut reason);
                let _ = operation.CanResume(&mut can_resume);
                match reason {
                    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED => {
                        (DownloadState::Paused, None, None)
                    }
                    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED => {
                        (DownloadState::Canceled, None, None)
                    }
                    _ => (DownloadState::Failed, Some(reason_text(reason)), None),
                }
            }
            _ => (DownloadState::Failed, Some("下载连接已关闭"), None),
        }
    };
    let can_resume =
        can_resume.as_bool() && matches!(state, DownloadState::Paused | DownloadState::Failed);
    let keep_operation =
        matches!(state, DownloadState::Active | DownloadState::Paused) || can_resume;
    let (retired, superseded, removed) = DOWNLOADS.with_borrow_mut(|downloads| {
        let Some(record) = downloads.iter_mut().find(|record| record.task.id == id) else {
            return (None, Vec::new(), Vec::new());
        };
        // Ignore callbacks from terminal or replaced native operations.
        if record
            .operation
            .as_ref()
            .is_none_or(|current| current.as_raw() != operation.as_raw())
        {
            return (None, Vec::new(), Vec::new());
        }
        record.task.state = state;
        record.task.received_bytes = bytes.max(0) as u64;
        record.task.total_bytes = u64::try_from(total).ok();
        record.task.can_resume = can_resume;
        record.task.error = error;
        if let Some(path) = path {
            if let Some(name) = file_name(&path) {
                record.task.file_name = name;
            }
            if path.is_absolute() {
                record.folder = path.parent().map(Path::to_owned);
            }
        }
        record.task.can_open_folder = state == DownloadState::Complete && record.folder.is_some();
        let (retired, superseded) = if keep_operation {
            (None, Vec::new())
        } else {
            (
                record.operation.take(),
                std::mem::take(&mut record.superseded),
            )
        };
        let mut removed = Vec::new();
        let mut recent = 0;
        let mut index = 0;
        while index < downloads.len() {
            let state = downloads[index].task.state;
            if !matches!(state, DownloadState::Active | DownloadState::Paused) {
                recent += 1;
                if recent > RECENT_LIMIT {
                    removed.push(downloads.remove(index));
                    continue;
                }
            }
            index += 1;
        }
        (retired, superseded, removed)
    });
    // Release native handles after the mutable borrow has ended.
    drop((retired, superseded, removed));
}

pub(super) fn snapshot() -> Vec<DownloadTask> {
    let operations: Vec<_> = DOWNLOADS.with_borrow(|downloads| {
        downloads
            .iter()
            .filter_map(|record| {
                record
                    .operation
                    .clone()
                    .map(|operation| (record.task.id.clone(), operation))
            })
            .collect()
    });
    for (id, operation) in operations {
        refresh(&id, &operation);
    }
    DOWNLOADS.with_borrow(|downloads| downloads.iter().map(|record| record.task.clone()).collect())
}

pub(super) fn act(app: &AppHandle, id: &str, action: DownloadAction) -> Result<(), String> {
    let operation = DOWNLOADS.with_borrow(|downloads| {
        downloads
            .iter()
            .find(|record| record.task.id == id)
            .and_then(|record| record.operation.clone())
    });
    if let Some(operation) = &operation {
        refresh(id, operation);
    }
    let (task, folder) = DOWNLOADS
        .with_borrow(|downloads| {
            downloads
                .iter()
                .find(|record| record.task.id == id)
                .map(|record| (record.task.clone(), record.folder.clone()))
        })
        .ok_or("找不到此下载任务。")?;
    if matches!(action, DownloadAction::OpenFolder) && task.can_open_folder {
        return open_folder(folder.as_deref().ok_or("下载位置不可用。")?);
    }
    let operation = operation.ok_or("此下载已结束。")?;
    let result = unsafe {
        match action {
            DownloadAction::Pause if task.state == DownloadState::Active => operation.Pause(),
            DownloadAction::Resume if task.can_resume => operation.Resume(),
            DownloadAction::Cancel
                if matches!(task.state, DownloadState::Active | DownloadState::Paused) =>
            {
                operation.Cancel()
            }
            _ => return Err("此下载当前无法执行该操作。".into()),
        }
    };
    refresh(id, &operation);
    notify(app);
    result.map_err(|error| format!("下载操作失败：{error}"))
}

fn open_folder(folder: &Path) -> Result<(), String> {
    if !folder.is_dir() {
        return Err("下载所在文件夹已移动或不可访问。".into());
    }
    let folder = HSTRING::from(folder.as_os_str());
    // Invoke the shell's folder verb with the native path, without a shell
    // command line or a path supplied by the renderer.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("explore"),
            &folder,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        return Err("无法打开下载所在文件夹。".into());
    }
    Ok(())
}
