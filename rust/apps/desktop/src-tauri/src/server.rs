//! The server in this process and the window that shows it.

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, Ordering};

use pa_server::orchestra::{self, Config, Running};
use tauri::async_runtime::{self, Mutex};
use tauri::{AppHandle, Manager as _, Url, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::{DialogExt as _, MessageDialogKind};

use crate::page;

/// Label of the only window (`tauri.conf.json`).
const MAIN_WINDOW: &str = "main";
/// Kept across starts: the page's remembered choices belong to its address.
const PORT: u16 = 3198;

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

/// Tray "Khởi động lại": ends every conductor's process and starts afresh.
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

/// Tray "Thoát": saves, ends every conductor's process, then exits.
pub fn quit(app: &AppHandle) {
    let app = app.clone();
    async_runtime::spawn(async move {
        let server = app.state::<Server>();
        let mut running = server.running.lock().await;
        if let Some(old) = running.take() {
            old.shutdown().await;
        }
        // Never released: `exit` only asks the event loop, and nothing may start until it obeys.
        std::mem::forget(running);
        app.exit(0);
    });
}

async fn open(app: &AppHandle, running: &mut Option<Running>) -> Result<(), String> {
    if running.is_none() {
        *running = Some(start(app).await?);
    }
    let Some(server) = running else {
        return Ok(());
    };
    app.state::<Server>()
        .port
        .store(server.port, Ordering::Release);
    // The address carries the token: never log it.
    let url: Url = server
        .token_url
        .parse()
        .map_err(|_| "Địa chỉ trang không hợp lệ.".to_owned())?;
    window(app, url).map_err(|error| format!("Không mở được cửa sổ: {error}"))
}

async fn start(app: &AppHandle) -> Result<Running, String> {
    let page = page::find(app.path().resource_dir().ok().as_deref())?;
    let home = std::env::home_dir().ok_or("Không tìm thấy thư mục home.")?;
    serve(home, page, PORT)
        .await
        .map_err(|error| format!("Không khởi động được: {error}"))
}

/// Serves on `port`, or on a free one when another program has it or Windows reserved it.
async fn serve(home: PathBuf, page: PathBuf, port: u16) -> io::Result<Running> {
    let mut config = Config::new(home, page);
    config.port = port;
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
    WebviewWindowBuilder::from_config(app, &config)?.build()?;
    Ok(())
}

fn report(app: &AppHandle, result: Result<(), String>) {
    if let Err(message) = result {
        app.dialog()
            .message(message)
            .title("Orchestra")
            .kind(MessageDialogKind::Error)
            .show(|_| {});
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
        let bound = async_runtime::block_on(async {
            let server = serve(root.clone(), root.clone(), port).await.unwrap();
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
}
