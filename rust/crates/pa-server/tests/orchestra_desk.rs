//! The desk over a real socket, and the pages on it over HTTP.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/orchestra.rs"]
mod support;

use std::path::Path;

use serde_json::{Value, json};
use support::{Lab, Ws, ask, next, until};

const BLOCK: &str = "Xong.\n```lavish\n{\"file\":\"xem.html\",\"title\":\"Xem\",\"question\":\"Lấy bản nào?\"}\n```\n";

async fn call(ws: &mut Ws, id: &str, name: &str, params: Value) -> Value {
    ask(ws, id, &json!({ "type": name, "params": params })).await;
    until(ws, |m| m["commandId"] == id).await
}

/// A lab whose conductor named a page, a socket that follows the desk, and the item.
async fn shown() -> (Lab, Ws, Value) {
    let lab = Lab::new().await;
    let mut ws = lab.with_conductor().await;
    let pages = lab.root.join("project").join(".lavish");
    std::fs::create_dir_all(pages.join("anh")).unwrap();
    std::fs::write(pages.join("xem.html"), "<!doctype html>bản một").unwrap();
    std::fs::write(pages.join("anh").join("a.svg"), "<svg/>").unwrap();
    std::fs::write(pages.join("ghi.txt"), "ghi").unwrap();
    std::fs::write(pages.join(".an.html"), "ẩn").unwrap();
    std::fs::write(lab.root.join("project").join("ngoai.html"), "ngoài").unwrap();
    let said = json!({ "type": "assistant", "parent_tool_use_id": null,
        "message": { "content": [{ "type": "text", "text": BLOCK }] } });
    let over = json!({ "type": "result", "subtype": "success", "is_error": false, "result": "" });
    let file = lab.root.join("replay.jsonl");
    std::fs::write(&file, format!("{said}\n{over}")).unwrap();
    let text = format!("REPLAY {}", file.display());
    ask(
        &mut ws,
        "s",
        &json!({ "type": "send", "id": "o1", "text": text }),
    )
    .await;
    ask(
        &mut ws,
        "d",
        &json!({ "type": "open", "topic": "desk", "params": {} }),
    )
    .await;
    let desk = until(&mut ws, |m| {
        m["open"] == "d" && m["data"]["items"][0].is_object()
    })
    .await;
    let item = desk["data"]["items"][0].clone();
    (lab, ws, item)
}

async fn get(lab: &Lab, path: &str) -> String {
    let port = lab.server.port;
    let request =
        format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    lab.http(&request).await
}

fn link(to: &Path, at: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
    #[cfg(windows)]
    let _ = std::os::windows::fs::symlink_file(to, at);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_is_shown_with_no_network_and_no_way_to_the_app() {
    let (lab, _ws, item) = shown().await;
    let url = item["page"]["url"].as_str().unwrap().to_owned();
    let page = get(&lab, &url).await;
    assert!(page.starts_with("HTTP/1.1 200"), "{page}");
    assert!(page.contains("bản một"));
    let head = page.split("\r\n\r\n").next().unwrap().to_lowercase();
    for said in [
        "content-type: text/html; charset=utf-8",
        "x-content-type-options: nosniff",
        "referrer-policy: no-referrer",
        "cache-control: no-store",
        "content-security-policy: sandbox allow-scripts; default-src 'none';",
        "connect-src 'none'",
        "frame-ancestors 'self'",
    ] {
        assert!(head.contains(said), "{said}: {head}");
    }
    assert!(!head.contains("allow-same-origin"));
    assert_eq!(head.matches("content-security-policy").count(), 1);
    let folder = url.strip_suffix("xem.html").unwrap();
    let picture = get(&lab, &format!("{folder}anh/a.svg")).await;
    assert!(picture.contains("image/svg+xml") && picture.contains("sandbox allow-scripts"));
    // The app itself frames only what comes from here, and is framed by nobody.
    let app = get(&lab, "/").await.to_lowercase();
    assert!(app.contains("frame-src 'self'") && app.contains("frame-ancestors 'none'"));
    assert!(!app.contains("sandbox"));
    lab.end().await;
}

/// Alone in a tab nothing would keep a page from going elsewhere, so there it stands in a frame too.
#[tokio::test(flavor = "multi_thread")]
async fn a_page_in_a_tab_of_its_own_stands_in_a_frame_of_the_app() {
    let (lab, _ws, item) = shown().await;
    let url = item["page"]["url"].as_str().unwrap().to_owned();
    let alone = url.replace("/orchestra-page/", "/orchestra-view/");
    let page = get(&lab, &alone).await;
    assert!(page.starts_with("HTTP/1.1 200"), "{page}");
    assert!(page.contains(&format!("sandbox=\"allow-scripts\" src=\"{url}\"")));
    assert!(!page.contains("bản một") && !page.contains("<script"));
    let head = page.split("\r\n\r\n").next().unwrap().to_lowercase();
    assert!(head.contains("default-src 'none'") && head.contains("frame-src 'self'"));
    let odd = get(&lab, "/orchestra-view/a/%22%3E%3Cscript%3E\"'<b>").await;
    assert!(!odd.contains("<script>") && !odd.contains("<b>"), "{odd}");
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_but_the_folder_of_pages_is_shown() {
    let (lab, _ws, item) = shown().await;
    let url = item["page"]["url"].as_str().unwrap().to_owned();
    let folder = url.strip_suffix("xem.html").unwrap();
    let pages = lab.root.join("project").join(".lavish");
    link(
        &lab.root.join("project").join("ngoai.html"),
        &pages.join("link.html"),
    );
    link(&pages.join("ghi.txt"), &pages.join("doi.html"));
    for wrong in [
        "../ngoai.html",
        "..%2fngoai.html",
        "%2e%2e/ngoai.html",
        "%2e%2e%2fngoai.html",
        "..%5cngoai.html",
        "anh/../../ngoai.html",
        "anh/%2e%2e/%2e%2e/ngoai.html",
        "%2fetc%2fhosts",
        "/etc/hosts",
        "C:%5cngoai.html",
        "C:/ngoai.html",
        "xem.html::$DATA",
        "xem.html%00.html",
        "link.html",
        "doi.html",
        "ghi.txt",
        ".an.html",
        "anh",
        "anh/",
        "",
        "khong-co.html",
    ] {
        let page = get(&lab, &format!("{folder}{wrong}")).await;
        assert!(!page.starts_with("HTTP/1.1 200"), "{wrong}: {page}");
        assert!(!page.contains("ngoài") && !page.contains("ghi"), "{wrong}");
    }
    let guessed = get(&lab, "/orchestra-page/o1/xem.html").await;
    assert!(guessed.starts_with("HTTP/1.1 404"), "{guessed}");
    // Under another name than this computer's own, nothing at all.
    let strange = format!("GET {url} HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n");
    assert!(lab.http(&strange).await.starts_with("HTTP/1.1 403"));
    // The folder itself may not lead out either.
    #[cfg(unix)]
    {
        std::fs::rename(&pages, lab.root.join("kho")).unwrap();
        link(&lab.root.join("kho"), &pages);
        assert!(!get(&lab, &url).await.starts_with("HTTP/1.1 200"));
        // Nor to the rest of the project.
        std::fs::remove_file(&pages).unwrap();
        link(&lab.root.join("project"), &pages);
        let outside = get(&lab, &format!("{folder}ngoai.html")).await;
        assert!(!outside.starts_with("HTTP/1.1 200"), "{outside}");
    }
    lab.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_desk_is_followed_and_answered_over_the_socket() {
    let (lab, mut ws, item) = shown().await;
    let id = item["id"].clone();
    assert_eq!(
        (&item["kind"], &item["who"]),
        (&json!("page"), &json!("Cáo"))
    );
    let later = call(&mut ws, "l", "desk.later", json!({ "id": id, "on": true })).await;
    assert_eq!(later["type"], "ack", "{later}");
    let gone = call(
        &mut ws,
        "g",
        "desk.later",
        json!({ "id": "o1/x", "on": true }),
    )
    .await;
    assert_eq!(gone["type"], "refused");
    let answer = json!({ "id": id, "values": ["Bản một"] });
    ask(
        &mut ws,
        "a",
        &json!({ "type": "desk.answer", "params": answer }),
    )
    .await;
    let (mut acked, mut empty) = (false, false);
    while !(acked && empty) {
        let message = next(&mut ws).await;
        assert_ne!(message["type"], "refused", "{message}");
        acked |= message["commandId"] == "a";
        empty |= message["open"] == "d" && message["data"]["items"] == json!([]);
    }
    let twice = call(&mut ws, "b", "desk.answer", answer.clone()).await;
    assert_eq!(twice["type"], "refused");
    let talk = lab.server.service().orchestra("o1").unwrap().chat;
    assert!(serde_json::to_string(&talk).unwrap().contains("Bản một"));
    lab.end().await;
}
