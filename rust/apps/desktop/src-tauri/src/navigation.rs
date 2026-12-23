//! Where the window may go: the page this app serves. Anything else (a link, a redirect, a script)
//! is refused. What that page may use of the computer is decided here too.

use tauri::Url;
use tauri::webview::PermissionKind;

/// Whether the window may navigate to `url`; `port` is the app's own server (0 before it runs).
pub fn allowed(url: &Url, port: u16) -> bool {
    url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && port != 0
        && url.port() == Some(port)
}

/// Whether the page at `url` gets what it asks the web view for: the microphone, for the message box,
/// and only for the page this app serves. Without an answer the web view would ask the user in a
/// prompt of its own, for a camera or a location too.
pub fn grants(kind: PermissionKind, url: &Url, port: u16) -> bool {
    kind == PermissionKind::Microphone && allowed(url, port)
}

/// Whether a link the window will not follow opens in the user's browser: web addresses only, never a
/// file or a program's own scheme.
pub fn leaves(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

/// Opens `url` in the user's browser. An address reaches the system percent-encoded, as one argument
/// and past no shell.
pub fn open_outside(url: &Url) {
    if !leaves(url) {
        return;
    }
    let opened = if cfg!(windows) {
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", url.as_str()])
            .spawn()
    } else {
        let program = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        std::process::Command::new(program)
            .arg(url.as_str())
            .spawn()
    };
    // The address may hold a secret: never log it.
    if let Err(error) = opened {
        eprintln!("[Orchestra] cannot open the browser: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: u16 = 3198;

    fn allows(url: &str, port: u16) -> bool {
        allowed(&Url::parse(url).unwrap(), port)
    }

    #[test]
    fn the_page_on_its_port_is_allowed() {
        assert!(allows("http://127.0.0.1:3198/?token=abc", PAGE));
    }

    #[test]
    fn another_loopback_port_is_refused() {
        assert!(!allows("http://127.0.0.1:4000/", PAGE));
    }

    #[test]
    fn nothing_is_allowed_before_the_server_runs() {
        assert!(!allows("http://127.0.0.1:3198/", 0));
    }

    #[test]
    fn localhost_by_name_is_refused() {
        assert!(!allows("http://localhost:3198/", PAGE));
    }

    #[test]
    fn the_default_http_port_is_not_the_page() {
        assert!(!allows("http://127.0.0.1/", PAGE));
    }

    #[test]
    fn external_sites_and_files_are_refused() {
        assert!(
            !allows("https://example.com/", PAGE)
                && !allows("file:///C:/Windows/win.ini", PAGE)
                && !allows("http://tauri.localhost/", PAGE)
        );
    }

    #[test]
    fn only_the_page_gets_the_microphone_and_nothing_else() {
        let page = Url::parse("http://127.0.0.1:3198/?token=abc").unwrap();
        let other = Url::parse("http://127.0.0.1:4000/").unwrap();
        assert!(grants(PermissionKind::Microphone, &page, PAGE));
        assert!(!grants(PermissionKind::Microphone, &other, PAGE));
        for kind in [
            PermissionKind::Camera,
            PermissionKind::Geolocation,
            PermissionKind::Notifications,
            PermissionKind::ClipboardRead,
            PermissionKind::Other,
        ] {
            assert!(!grants(kind, &page, PAGE), "{kind:?}");
        }
    }

    #[test]
    fn only_web_addresses_leave_for_the_browser() {
        let leave = |url: &str| leaves(&Url::parse(url).unwrap());
        assert!(leave("https://github.com/a/b/issues/1"));
        assert!(leave("http://127.0.0.1:4000/lavish"));
        for kept in [
            "file:///C:/Windows/win.ini",
            "about:blank",
            "javascript:alert(1)",
            "ms-settings:privacy",
            "blob:http://127.0.0.1:3198/x",
        ] {
            assert!(!leave(kept), "{kept}");
        }
    }

    #[test]
    fn the_main_window_refuses_new_windows() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["app"]["windows"][0]["onNewWindow"]["action"], "deny");
    }
}
