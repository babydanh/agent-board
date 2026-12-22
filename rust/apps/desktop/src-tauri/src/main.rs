//! The Orchestra desktop app: serves the page and its socket in this process
//! ([`pa_server::orchestra`]) and shows them in a window. One instance, tray menu. Closing the
//! window drops its web view and frees its memory; the conductors keep working.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod navigation;
mod page;
mod server;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager as _, RunEvent};

const MENU_OPEN: &str = "open";
const MENU_RESTART: &str = "restart";
const MENU_QUIT: &str = "quit";

fn main() {
    let app = tauri::Builder::default()
        // First plugin on purpose: a second launch hands over and exits here.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            server::show(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        // The window may show only the page this app serves.
        .plugin(
            tauri::plugin::Builder::<_, ()>::new("navigation-guard")
                .on_navigation(|webview, url| {
                    navigation::allowed(url, server::port(webview.app_handle()))
                })
                .build(),
        )
        .manage(server::Server::default())
        .setup(|app| {
            tray(app.handle())?;
            server::show(app.handle());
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
