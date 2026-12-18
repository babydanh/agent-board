//! Where the window may go: the local wait page and the board it opened.
//! Anything else (a link, a redirect, a script) is refused.

use tauri::Url;

/// Whether the main window may navigate to `url`; `board_port` is the board
/// the window was pointed at (0 before any).
pub fn allowed(url: &Url, board_port: u16) -> bool {
    match (url.scheme(), url.host_str()) {
        // The `frontendDist` page: `tauri://localhost`, or `http://tauri.localhost` on Windows.
        ("tauri", Some("localhost")) | ("http", Some("tauri.localhost")) => true,
        ("http", Some("127.0.0.1")) => board_port != 0 && url.port() == Some(board_port),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOARD: u16 = 3197;

    fn allows(url: &str, board_port: u16) -> bool {
        allowed(&Url::parse(url).unwrap(), board_port)
    }

    #[test]
    fn the_local_wait_page_is_allowed() {
        assert!(
            allows("tauri://localhost/", BOARD) && allows("http://tauri.localhost/index.html", 0)
        );
    }

    #[test]
    fn the_board_on_its_port_is_allowed() {
        assert!(allows("http://127.0.0.1:3197/?token=abc", BOARD));
    }

    #[test]
    fn another_loopback_port_is_refused() {
        assert!(!allows("http://127.0.0.1:4000/", BOARD));
    }

    #[test]
    fn no_board_is_allowed_before_one_was_opened() {
        assert!(!allows("http://127.0.0.1:3197/", 0));
    }

    #[test]
    fn localhost_by_name_is_refused() {
        assert!(!allows("http://localhost:3197/", BOARD));
    }

    #[test]
    fn the_default_http_port_is_not_the_board() {
        assert!(!allows("http://127.0.0.1/", BOARD));
    }

    #[test]
    fn external_sites_and_files_are_refused() {
        assert!(
            !allows("https://example.com/", BOARD)
                && !allows("file:///C:/Windows/win.ini", BOARD)
                && !allows("https://tauri.localhost/", BOARD)
        );
    }

    #[test]
    fn the_main_window_refuses_new_windows() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["app"]["windows"][0]["onNewWindow"]["action"], "deny");
    }
}
