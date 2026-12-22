//! Where the window may go: the page this app serves. Anything else (a link, a redirect, a script)
//! is refused.

use tauri::Url;

/// Whether the window may navigate to `url`; `port` is the app's own server (0 before it runs).
pub fn allowed(url: &Url, port: u16) -> bool {
    url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && port != 0
        && url.port() == Some(port)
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
    fn the_main_window_refuses_new_windows() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["app"]["windows"][0]["onNewWindow"]["action"], "deny");
    }
}
