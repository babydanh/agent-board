//! The server in this process and the window that shows it.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};

use pa_server::orchestra::{self, Board, BoardSettings, Config, Engine, Running};
use tauri::async_runtime::{self, Mutex};
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager as _, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_dialog::{
    DialogExt as _, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};
use tauri_plugin_notification::NotificationExt as _;

use crate::navigation;
use crate::one_dialog::OneDialog;
use crate::page;
use crate::waiting::{self, Notice};

/// Label of the only window (`tauri.conf.json`).
const MAIN_WINDOW: &str = "main";
/// Kept across starts: the page's remembered choices belong to its address.
const PORT: u16 = 3198;
/// The Board's usual port. Holding it also keeps a Board started by hand from being a second one.
const BOARD_PORT: u16 = 3197;
/// The installed app. A build under another name is a trial: it takes free ports, so it never meets
/// the user's own.
const INSTALLED: &str = "com.pixel-agents.orchestra";

/// Holding the lock is having the only start, restart or quit in flight.
#[derive(Default)]
pub struct Server {
    running: Mutex<Option<Running>>,
    /// The only port the window may show; 0 before the first start.
    port: AtomicU16,
}

/// The port the navigation guard allows.
pub fn port(app: &AppHandle) -> u16 {
    app.try_state::<Server>()
        .map_or(0, |server| server.port.load(Ordering::Acquire))
}

/// Shows the window; starts the server first when none runs.
pub fn show(app: &AppHandle) {
    let app = app.clone();
    async_runtime::spawn(async move {
        let server = app.state::<Server>();
        let mut running = server.running.lock().await;
        let shown = open(&app, &mut running).await;
        report(&app, shown);
    });
}

/// At sign-in: the server runs, the window waits for the tray.
pub fn start_in_tray(app: &AppHandle) {
    let app = app.clone();
    async_runtime::spawn(async move {
        let server = app.state::<Server>();
        let mut running = server.running.lock().await;
        let ready = ready(&app, &mut running).await.map(drop);
        report(&app, ready);
    });
}

/// Tray "Khởi động lại": ends every conductor's process and starts afresh. The Board goes on.
/// A click while another start is in flight does nothing.
pub fn restart(app: &AppHandle) {
    let app = app.clone();
    async_runtime::spawn(async move {
        let server = app.state::<Server>();
        let Ok(mut running) = server.running.try_lock() else {
            return;
        };
        if let Some(old) = running.take() {
            old.shutdown().await;
        }
        let shown = open(&app, &mut running).await;
        report(&app, shown);
    });
}

/// Tray "Thoát". The Board's agents end with it, so when this app started the Board the user is asked
/// first; a Board somebody else started just goes on.
pub fn quit(app: &AppHandle) {
    let app = app.clone();
    async_runtime::spawn(async move {
        let board = {
            let server = app.state::<Server>();
            let running = server.running.lock().await;
            running.as_ref().and_then(|server| server.board().cloned())
        };
        let end_board = match board {
            Some(board) if board.is_ours() => match ask(&app).await {
                Some(end) => end.then_some(board),
                None => return,
            },
            _ => None,
        };
        end(&app, end_board).await;
    });
}

/// Whether the agents are to stop too; `None` when the user stays.
async fn ask(app: &AppHandle) -> Option<bool> {
    const GO_ON: &str = "Để agent chạy tiếp";
    const STOP: &str = "Dừng hết";
    static DIALOG: OneDialog = OneDialog::new();
    // Asked already: that dialog has the answer.
    let _shown = DIALOG.claim()?;
    let (tell, told) = tokio::sync::oneshot::channel();
    app.dialog()
        .message("Dừng luôn các agent của Board? Phiên bị dừng mở lại được sau.")
        .title("Thoát Orchestra")
        .buttons(MessageDialogButtons::YesNoCancelCustom(
            GO_ON.to_owned(),
            STOP.to_owned(),
            "Huỷ".to_owned(),
        ))
        .show_with_result(|result| {
            let _ = tell.send(result);
        });
    match told.await.ok()? {
        MessageDialogResult::Yes => Some(false),
        MessageDialogResult::No => Some(true),
        MessageDialogResult::Custom(label) if label == GO_ON => Some(false),
        MessageDialogResult::Custom(label) if label == STOP => Some(true),
        _ => None,
    }
}

/// Saves, ends every conductor's process and `board`, then exits.
async fn end(app: &AppHandle, board: Option<Arc<Board>>) {
    let server = app.state::<Server>();
    let mut running = server.running.lock().await;
    if let Some(old) = running.take() {
        old.shutdown().await;
    }
    if let Some(board) = board
        && let Err(message) = board.stop().await
    {
        // Its agents go on: the user asked for the opposite and has to know.
        app.dialog()
            .message(message)
            .title("Thoát Orchestra")
            .kind(MessageDialogKind::Error)
            .blocking_show();
    }
    // Never released: `exit` only asks the event loop, and nothing may start until it obeys.
    std::mem::forget(running);
    app.exit(0);
}

/// The server, started when none runs.
async fn ready<'a>(
    app: &AppHandle,
    running: &'a mut Option<Running>,
) -> Result<&'a Running, String> {
    let server = match running.take() {
        Some(server) => server,
        None => start(app).await?,
    };
    app.state::<Server>()
        .port
        .store(server.port, Ordering::Release);
    Ok(running.insert(server))
}

async fn open(app: &AppHandle, running: &mut Option<Running>) -> Result<(), String> {
    let server = ready(app, running).await?;
    if let Some(board) = server.board().cloned() {
        // The page asks for it too; asked now it is ready sooner, and a failure is said once.
        let app = app.clone();
        async_runtime::spawn(async move { report(&app, board.target().await.map(drop)) });
    }
    // The address carries the token: never log it.
    let url: Url = server
        .token_url
        .parse()
        .map_err(|_| "Địa chỉ trang không hợp lệ.".to_owned())?;
    window(app, url).map_err(|error| format!("Không mở được cửa sổ: {error}"))
}

/// Where the window opens after `--aside`: on a screen besides the main one, whose corner this is
/// near. The keyboard stays where it is, so a script that starts the app never covers the user.
fn aside(app: &AppHandle) -> tauri::Result<Option<(f64, f64)>> {
    const MARGIN: f64 = 60.0;
    if !std::env::args_os().any(|arg| arg == "--aside") {
        return Ok(None);
    }
    let main = app.primary_monitor()?.map(|monitor| *monitor.position());
    let other = (app.available_monitors()?.into_iter()).find(|one| Some(*one.position()) != main);
    Ok(other.map(|monitor| {
        let corner = monitor.position().to_logical::<f64>(monitor.scale_factor());
        (corner.x + MARGIN, corner.y + MARGIN)
    }))
}

async fn start(app: &AppHandle) -> Result<Running, String> {
    let dist = page::find(app.path().resource_dir().ok().as_deref())?;
    let home = std::env::home_dir().ok_or("Không tìm thấy thư mục home.")?;
    let installed = app.config().identifier == INSTALLED;
    let args = if installed {
        Vec::new()
    } else {
        // Nor the user's own folder, nor the browsers of the whole computer.
        let folder = home.to_string_lossy().into_owned();
        vec![
            "--no-browser-reaper".to_owned(),
            "--workspace".to_owned(),
            folder,
        ]
    };
    let mut config = Config::new(home, dist.join("webview"));
    config.share_dir = dist.join("orchestra");
    config.port = if installed { PORT } else { 0 };
    config.board = Some(BoardSettings {
        engine: Some(Engine {
            program: page::engine()?,
            dist,
            args,
        }),
        port: if installed { BOARD_PORT } else { 0 },
    });
    #[cfg(windows)]
    {
        config.start_with_system = crate::autostart::at_sign_in();
    }
    let server = serve(config)
        .await
        .map_err(|error| format!("Không khởi động được: {error}"))?;
    let service = Arc::downgrade(server.service());
    let app = app.clone();
    async_runtime::spawn(waiting::watch(service, move |notice| tell(&app, notice)));
    Ok(server)
}

/// A notification of Windows; most are left out while the user has the window in front.
fn tell(app: &AppHandle, notice: Notice) {
    let window = app.get_webview_window(MAIN_WINDOW);
    if !notice.in_front && window.is_some_and(|window| is_in_front(&window)) {
        return;
    }
    let notification = app.notification().builder();
    let shown = notification.title(notice.title).body(notice.body).show();
    if let Err(error) = shown {
        eprintln!("[Orchestra] cannot notify: {error}");
    }
}

/// `is_focused` says no while the page inside the window has the keyboard, so Windows is asked.
#[cfg(windows)]
#[expect(unsafe_code, reason = "Win32 has no safe call for the window in front")]
fn is_in_front(window: &WebviewWindow) -> bool {
    // SAFETY: takes nothing and only returns a handle, which is compared and never used.
    let front = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    window.hwnd().is_ok_and(|window| window.0 == front)
}

#[cfg(not(windows))]
fn is_in_front(window: &WebviewWindow) -> bool {
    window.is_focused().unwrap_or(false)
}

/// Serves on the config's port, or on a free one when another program has it or Windows reserved it.
async fn serve(mut config: Config) -> io::Result<Running> {
    match orchestra::serve(config.clone()).await {
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied
            ) =>
        {
            config.port = 0;
            orchestra::serve(config).await
        }
        served => served,
    }
}

/// Brings the window to the front, on `url`; builds it when it was closed.
fn window(app: &AppHandle, url: Url) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        // Another address: the server was started again.
        if window.url()?.port() != url.port() || window.url()?.query() != url.query() {
            window.navigate(url)?;
        }
        window.show()?;
        window.unminimize()?;
        return window.set_focus();
    }
    let Some(config) = app.config().app.windows.first() else {
        return Err(tauri::Error::WindowNotFound);
    };
    let mut config = config.clone();
    config.url = WebviewUrl::External(url);
    let mut builder = WebviewWindowBuilder::from_config(app, &config)?;
    if let Some((x, y)) = aside(app)? {
        // That screen is free, and the canvas wants room.
        builder = builder.position(x, y).maximized(true).focused(false);
    }
    builder
        // No second window: a link of the page opens in the user's browser.
        .on_new_window(|url, _| {
            navigation::open_outside(&url);
            NewWindowResponse::Deny
        })
        .build()?;
    Ok(())
}

/// Says a failure once: while its dialog is open, the next ones are only logged.
fn report(app: &AppHandle, result: Result<(), String>) {
    static DIALOG: OneDialog = OneDialog::new();
    if let Err(message) = result {
        let Some(shown) = DIALOG.claim() else {
            eprintln!("[Orchestra] {message}");
            return;
        };
        app.dialog()
            .message(message)
            .title("Orchestra")
            .kind(MessageDialogKind::Error)
            .show(move |_| drop(shown));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_port_falls_back_to_a_free_one() {
        let root = std::env::temp_dir().join(format!("orchestra-app-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = taken.local_addr().unwrap().port();
        let mut config = Config::new(root.clone(), root.clone());
        config.port = port;
        let bound = async_runtime::block_on(async {
            let server = serve(config).await.unwrap();
            let bound = server.port;
            server.shutdown().await;
            bound
        });
        let _ = std::fs::remove_dir_all(&root);
        assert!(bound != 0 && bound != port);
    }

    #[test]
    fn the_window_is_built_by_this_module_only() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let window = &config["app"]["windows"][0];
        assert_eq!(window["label"], MAIN_WINDOW);
        assert_eq!(window["create"], false);
    }

    #[test]
    fn the_page_gets_the_images_dropped_on_it() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        // Else the window takes them and the page never sees a drop.
        assert_eq!(config["app"]["windows"][0]["dragDropEnabled"], false);
    }
}
