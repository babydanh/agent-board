//! The Orchestra desktop app: serves the page and the conductors' socket in this process
//! ([`pa_server::orchestra`]) and shows them in a window. The Board is a process of its own: the one
//! that already runs, else the engine beside this program. One instance, tray menu. Closing the
//! window drops its web view and frees its memory; the conductors and the Board keep working.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod account;
#[cfg(windows)]
mod autostart;
#[cfg(windows)]
mod memory;
mod navigation;
mod one_dialog;
mod page;
mod server;
mod waiting;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::webview::PermissionResponse;
use tauri::{AppHandle, Manager as _, RunEvent};
use tauri_plugin_notification::NotificationExt as _;

const MENU_OPEN: &str = "open";
const MENU_RESTART: &str = "restart";
const MENU_QUIT: &str = "quit";

fn main() {
    #[cfg(windows)]
    if account::started_again() {
        return;
    }
    let app = tauri::Builder::default()
        // First plugin on purpose: a second launch hands over and exits here.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            server::show(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        // The window may show only the page this app serves.
        .plugin(
            tauri::plugin::Builder::<_, ()>::new("navigation-guard")
                .on_navigation(|webview, url| {
                    navigation::allowed(url, server::port(webview.app_handle()))
                })
                .build(),
        )
        .on_permission_request(|webview, kind| {
            let port = server::port(webview.app_handle());
            let granted = webview
                .url()
                .is_ok_and(|url| navigation::grants(kind, &url, port));
            if granted {
                PermissionResponse::Allow
            } else {
                PermissionResponse::Deny
            }
        })
        .on_window_event(|window, event| {
            #[cfg(windows)]
            if matches!(event, tauri::WindowEvent::Resized(_)) {
                memory::follow(window);
            }
            #[cfg(not(windows))]
            let _ = (window, event);
        })
        .manage(server::Server::default())
        .setup(|app| {
            let app = app.handle();
            tray(app)?;
            // A press on a notification brings the window.
            let opener = app.clone();
            app.notification()
                .on_action(move |_| server::show(&opener))?;
            if started_in_tray() {
                server::start_in_tray(app);
            } else {
                server::show(app);
            }
            Ok(())
        })
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|_, event| {
            // No code: the last window was closed. The app stays in the tray.
            if let RunEvent::ExitRequested {
                code: None, api, ..
            } = event
            {
                api.prevent_exit();
            }
        }),
        Err(error) => eprintln!("[Orchestra] cannot start: {error}"),
    }
}

#[cfg(windows)]
fn started_in_tray() -> bool {
    std::env::args_os().any(|arg| arg == autostart::IN_TRAY)
}

#[cfg(not(windows))]
fn started_in_tray() -> bool {
    false
}

fn tray(app: &AppHandle) -> tauri::Result<()> {
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, MENU_OPEN, "Mở", true, None::<&str>)?,
            &MenuItem::with_id(app, MENU_RESTART, "Khởi động lại", true, None::<&str>)?,
            &MenuItem::with_id(app, MENU_QUIT, "Thoát", true, None::<&str>)?,
        ],
    )?;
    let mut builder = TrayIconBuilder::new()
        .menu(&menu)
        .tooltip("Orchestra")
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_OPEN => server::show(app),
            MENU_RESTART => server::restart(app),
            MENU_QUIT => server::quit(app),
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}
