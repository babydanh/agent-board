//! Agent Board desktop app (task 1.5): runs the board host in-process
//! (`pa_cli::host::run`), which spawns the bundled Node board, and shows the
//! board in its window. One instance, tray menu, close-to-tray.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod board;
mod navigation;
mod owner;
mod probe;
mod resources;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager as _, WindowEvent};

/// Label of the only window (`tauri.conf.json`, `capabilities/default.json`).
const MAIN_WINDOW: &str = "main";
const MENU_OPEN: &str = "open";
const MENU_RESTART: &str = "restart";
const MENU_QUIT: &str = "quit";

fn main() {
    let app = tauri::Builder::default()
        // First plugin on purpose: a second launch hands over and exits here.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            show_window(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        // The window may show only the local wait page and the board it opened.
        .plugin(
            tauri::plugin::Builder::<_, ()>::new("navigation-guard")
                .on_navigation(|webview, url| {
                    navigation::allowed(url, board::shown_port(webview.app_handle()))
                })
                .build(),
        )
        .manage(board::Board::default())
        .setup(|app| {
            tray(app.handle())?;
            board::start(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                // Close-to-tray: the server and its agents keep running.
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|_, _| {}),
        Err(error) => eprintln!("[Agent Board] cannot start: {error}"),
    }
}

fn tray(app: &AppHandle) -> tauri::Result<()> {
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, MENU_OPEN, "Mở board", true, None::<&str>)?,
            &MenuItem::with_id(
                app,
                MENU_RESTART,
                "Khởi động lại server",
                true,
                None::<&str>,
            )?,
            &MenuItem::with_id(app, MENU_QUIT, "Thoát", true, None::<&str>)?,
        ],
    )?;
    let mut builder = TrayIconBuilder::new()
        .menu(&menu)
        .tooltip("Agent Board")
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_OPEN => show_window(app),
            MENU_RESTART => board::restart(app),
            MENU_QUIT => board::quit(app.clone()),
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

/// Shows, restores and focuses the window (tray "Mở board", second launch).
pub fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
