//! Starts, restarts and stops the in-process host and points the window at
//! the board. Before starting, a board that already answers (CLI, another
//! app) is offered for attach or stop instead of starting a second server.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use pa_cli::HostArgs;
use pa_cli::host;
use tauri::async_runtime::{self, JoinHandle};
use tauri::{AppHandle, Manager as _, Url};
use tauri_plugin_dialog::{
    DialogExt as _, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};

use crate::owner;
use crate::probe::{self, Probe, RunningBoard};
use crate::{MAIN_WINDOW, resources, show_window};

/// The port the app's own server binds (same as `board-start.ps1`).
const BOARD_PORT: u16 = 3197;
/// Node start-up, including the first workspace scan.
const READY_TIMEOUT: Duration = Duration::from_secs(60);
/// A stopped board must free its port within this time.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);
const POLL_EVERY: Duration = Duration::from_millis(300);
const TITLE: &str = "Agent Board";
const ATTACH: &str = "Mở board đó";
const STOP: &str = "Dừng board đó";
const QUIT: &str = "Thoát";

/// The app's own host, if it runs one (none while attached to another board).
#[derive(Default)]
pub struct Board {
    host: Mutex<Option<JoinHandle<()>>>,
    /// The start/restart in flight, so a double click does nothing.
    tasks: Exclusive,
    /// The port of the board the window was pointed at (0 before any): the
    /// only `http://127.0.0.1` origin the window may navigate to.
    shown_port: AtomicU16,
}

/// The board port the navigation guard allows (0 before any board).
pub fn shown_port(app: &AppHandle) -> u16 {
    app.try_state::<Board>()
        .map_or(0, |board| board.shown_port.load(Ordering::Acquire))
}

/// At most one start/restart in flight; quit closes it for good and aborts
/// the task in flight, so "Thoát" works while the app is busy.
#[derive(Default)]
struct Exclusive(Mutex<Slot>);

#[derive(Default)]
struct Slot {
    running: Option<(u64, JoinHandle<()>)>,
    next_id: u64,
    closed: bool,
}

impl Exclusive {
    /// Runs `spawn(id)` unless a task runs or quit began; the task calls
    /// `finish(id)` when it ends.
    fn try_start(&self, spawn: impl FnOnce(u64) -> JoinHandle<()>) -> bool {
        let mut slot = self.lock();
        if slot.closed || slot.running.is_some() {
            return false;
        }
        let id = slot.next_id;
        slot.next_id += 1;
        // Spawned under the lock: a task that ends at once waits in `finish`
        // until its handle is stored, so the slot never keeps a finished task.
        slot.running = Some((id, spawn(id)));
        true
    }

    /// Frees the slot if task `id` still holds it.
    fn finish(&self, id: u64) {
        let mut slot = self.lock();
        if slot
            .running
            .as_ref()
            .is_some_and(|(running, _)| *running == id)
        {
            slot.running = None;
        }
    }

    /// Refuses new tasks and aborts the one in flight; `false` when quit
    /// already began.
    fn close(&self) -> bool {
        let mut slot = self.lock();
        if std::mem::replace(&mut slot.closed, true) {
            return false;
        }
        if let Some((_, task)) = slot.running.take() {
            task.abort();
        }
        true
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Slot> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Choice {
    Attach,
    Stop,
    Quit,
}

/// First start, from `setup`.
pub fn start(app: &AppHandle) {
    run_exclusive(app, |app| async move { open(&app).await });
}

/// Tray "Khởi động lại server": stops the app's own server (and its agents),
/// then starts again through the same check as the first start.
pub fn restart(app: &AppHandle) {
    run_exclusive(app, |app| async move {
        stop_own(&app).await;
        open(&app).await
    });
}

/// Tray "Thoát": aborts a start/restart in flight, stops the app's own
/// server, then exits. Works while busy; a second click does nothing.
pub fn quit(app: AppHandle) {
    if !app.state::<Board>().tasks.close() {
        return;
    }
    async_runtime::spawn(async move {
        stop_own(&app).await;
        app.exit(0);
    });
}

fn run_exclusive<F, Fut>(app: &AppHandle, task: F)
where
    F: FnOnce(AppHandle) -> Fut + Send + 'static,
    Fut: Future<Output = Result<(), String>> + Send + 'static,
{
    let worker = app.clone();
    app.state::<Board>().tasks.try_start(move |id| {
        async_runtime::spawn(async move {
            if let Err(message) = task(worker.clone()).await {
                alert(&worker, &message);
            }
            worker.state::<Board>().tasks.finish(id);
        })
    });
}

async fn open(app: &AppHandle) -> Result<(), String> {
    let home = home()?;
    let found = blocking(move || probe::probe(&home, BOARD_PORT)).await?;
    let Probe::Running(board) = found else {
        return launch(app).await;
    };
    match ask(app, &board).await? {
        Choice::Attach => navigate(app, &board),
        Choice::Stop => {
            stop_foreign(&board).await?;
            launch(app).await
        }
        Choice::Quit => {
            app.exit(0);
            Ok(())
        }
    }
}

async fn ask(app: &AppHandle, board: &RunningBoard) -> Result<Choice, String> {
    let can_stop = board.can_stop();
    let (question, buttons) = if can_stop {
        (
            "Mở board đó trong app, hay dừng nó để app tự chạy server?",
            MessageDialogButtons::YesNoCancelCustom(
                ATTACH.to_owned(),
                STOP.to_owned(),
                QUIT.to_owned(),
            ),
        )
    } else {
        (
            "Mở board đó trong app?\n(Không xác minh được board đó là tiến trình của bạn: mở ra sẽ ở chế độ chỉ xem, và app không dừng nó.)",
            MessageDialogButtons::OkCancelCustom(ATTACH.to_owned(), QUIT.to_owned()),
        )
    };
    let text = format!(
        "Một board đang chạy ở cổng {} (PID {}).\n\n{question}",
        board.port, board.pid
    );
    let app = app.clone();
    let result = blocking(move || {
        app.dialog()
            .message(text)
            .title(TITLE)
            .kind(MessageDialogKind::Warning)
            .buttons(buttons)
            .blocking_show_with_result()
    })
    .await?;
    Ok(choice(result, can_stop))
}

/// The user's answer; "stop" counts only for a board that passed the owner check.
fn choice(result: MessageDialogResult, can_stop: bool) -> Choice {
    match result {
        MessageDialogResult::Yes | MessageDialogResult::Ok => Choice::Attach,
        MessageDialogResult::No if can_stop => Choice::Stop,
        MessageDialogResult::Custom(label) if label == ATTACH => Choice::Attach,
        MessageDialogResult::Custom(label) if can_stop && label == STOP => Choice::Stop,
        // Closing the dialog leaves the other board alone.
        _ => Choice::Quit,
    }
}

/// Starts the host in-process and waits until the board answers on our port.
async fn launch(app: &AppHandle) -> Result<(), String> {
    let resource_dir = app.path().resource_dir().ok();
    let paths = resources::resolve(
        resource_dir.as_deref(),
        resources::DEV_CLI_JS.map(Path::new),
    )?;
    let config = host::Config {
        node: paths.node,
        script: paths.script,
        args: HostArgs::parse(vec![
            "--port".into(),
            BOARD_PORT.to_string().into(),
            "--hide-token".into(),
        ]),
        log: host::board_log_path(),
        hide_console: true,
    };
    let ended = Arc::new(AtomicBool::new(false));
    let watcher = (app.clone(), Arc::clone(&ended));
    let handle = async_runtime::spawn(async move {
        // Returns only when the host ends by itself: an abort drops this future.
        let message = match host::run(config).await {
            Ok(code) => format!("Server đã dừng (mã {code}). Xem board.log."),
            Err(error) => format!("Không chạy được server: {error}. Xem board.log."),
        };
        watcher.1.store(true, Ordering::Release);
        alert(&watcher.0, &message);
    });
    *lock_host(app) = Some(handle);
    let board = wait_ready(&ended).await?;
    navigate(app, &board)
}

async fn wait_ready(ended: &AtomicBool) -> Result<RunningBoard, String> {
    let home = home()?;
    let deadline = Instant::now() + READY_TIMEOUT;
    while Instant::now() < deadline && !ended.load(Ordering::Acquire) {
        let at = home.clone();
        let found = blocking(move || probe::probe(&at, BOARD_PORT)).await?;
        if let Some(board) = found
            .running()
            .filter(|board| board.port == BOARD_PORT && board.has_token())
        {
            return Ok(board.clone());
        }
        async_runtime::spawn_blocking(|| std::thread::sleep(POLL_EVERY))
            .await
            .map_err(|error| error.to_string())?;
    }
    if ended.load(Ordering::Acquire) {
        // The host task already told the user why.
        return Err("Server không khởi động được.".to_owned());
    }
    Err(format!(
        "Board không trả lời ở cổng {BOARD_PORT} sau {}s. Xem board.log.",
        READY_TIMEOUT.as_secs()
    ))
}

/// Aborting the host task drops the board child (kill on drop) and, on
/// Windows, its Job Object, which ends every agent it started.
async fn stop_own(app: &AppHandle) {
    let Some(handle) = lock_host(app).take() else {
        return;
    };
    handle.abort();
    let _ = handle.await;
    let _ = wait_silent(BOARD_PORT).await;
}

/// Stops a board this app did not start (the user chose "Dừng board đó"),
/// re-checked right before the kill (`owner::stop_verified`).
async fn stop_foreign(board: &RunningBoard) -> Result<(), String> {
    let (pid, port) = (board.pid, board.port);
    blocking(move || owner::stop_verified(pid, port)).await??;
    if wait_silent(port).await? {
        return Ok(());
    }
    Err(format!(
        "Board ở cổng {port} vẫn chạy (có thể được tự khởi động lại). Hãy tắt nó rồi mở lại app."
    ))
}

/// Whether the port went silent within `STOP_TIMEOUT`.
async fn wait_silent(port: u16) -> Result<bool, String> {
    let deadline = Instant::now() + STOP_TIMEOUT;
    while Instant::now() < deadline {
        if blocking(move || probe::health_pid(port)).await?.is_none() {
            return Ok(true);
        }
        async_runtime::spawn_blocking(|| std::thread::sleep(POLL_EVERY))
            .await
            .map_err(|error| error.to_string())?;
    }
    Ok(false)
}

/// Opens the board in the window. The URL carries the token: never log it.
fn navigate(app: &AppHandle, board: &RunningBoard) -> Result<(), String> {
    let url: Url = board
        .url()
        .parse()
        .map_err(|error| format!("URL board không hợp lệ: {error}"))?;
    let window = app
        .get_webview_window(MAIN_WINDOW)
        .ok_or_else(|| "Không thấy cửa sổ chính.".to_owned())?;
    app.state::<Board>()
        .shown_port
        .store(board.port, Ordering::Release);
    window.navigate(url).map_err(|error| error.to_string())?;
    show_window(app);
    Ok(())
}

fn alert(app: &AppHandle, message: &str) {
    app.dialog()
        .message(message)
        .title(TITLE)
        .kind(MessageDialogKind::Error)
        .show(|_| {});
}

fn lock_host(app: &AppHandle) -> std::sync::MutexGuard<'_, Option<JoinHandle<()>>> {
    app.state::<Board>()
        .inner()
        .host
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// `~` as Node's `os.homedir()` sees it (USERPROFILE first on Windows).
fn home() -> Result<PathBuf, String> {
    std::env::home_dir().ok_or_else(|| "Không tìm thấy thư mục home.".to_owned())
}

async fn blocking<T, F>(task: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    async_runtime::spawn_blocking(task)
        .await
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    /// Reports when the task future is dropped (finished or aborted).
    struct OnDrop(mpsc::Sender<()>);

    impl Drop for OnDrop {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }

    fn endless(dropped: mpsc::Sender<()>) -> JoinHandle<()> {
        // Owned by the future from the start, so dropping it even before its
        // first poll reports.
        let guard = OnDrop(dropped);
        async_runtime::spawn(async move {
            let _guard = guard;
            std::future::pending::<()>().await;
        })
    }

    #[test]
    fn a_second_start_while_one_runs_is_ignored() {
        let tasks = Exclusive::default();
        let (tx, _rx) = mpsc::channel();
        let first = tasks.try_start(|_| endless(tx.clone()));
        let second = tasks.try_start(|_| endless(tx));
        assert!(first && !second);
    }

    #[test]
    fn a_finished_task_frees_the_slot() {
        let tasks = Exclusive::default();
        let (tx, _rx) = mpsc::channel();
        let mut first = None;
        tasks.try_start(|id| {
            first = Some(id);
            endless(tx.clone())
        });
        tasks.finish(first.unwrap());
        assert!(tasks.try_start(|_| endless(tx)));
    }

    #[test]
    fn closing_aborts_the_task_in_flight() {
        let tasks = Exclusive::default();
        let (tx, rx) = mpsc::channel();
        tasks.try_start(|_| endless(tx));
        assert!(tasks.close());
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
    }

    #[test]
    fn nothing_starts_after_close() {
        let tasks = Exclusive::default();
        tasks.close();
        let (tx, _rx) = mpsc::channel();
        assert!(!tasks.try_start(|_| endless(tx)));
    }

    #[test]
    fn quit_begins_only_once() {
        let tasks = Exclusive::default();
        let first = tasks.close();
        assert!(first && !tasks.close());
    }

    #[test]
    fn stop_is_chosen_for_a_verified_board() {
        assert_eq!(
            choice(MessageDialogResult::Custom(STOP.to_owned()), true),
            Choice::Stop
        );
    }

    #[test]
    fn a_stop_answer_for_an_unverified_board_stops_nothing() {
        assert_eq!(
            choice(MessageDialogResult::Custom(STOP.to_owned()), false),
            Choice::Quit
        );
    }

    #[test]
    fn a_no_answer_for_an_unverified_board_stops_nothing() {
        assert_eq!(choice(MessageDialogResult::No, false), Choice::Quit);
    }
}
