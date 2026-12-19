use std::collections::HashMap;

use super::mcp::{
    Status, merge_candidates, parse_claude_mcp_list, parse_mcp_servers, safe_endpoint,
};
use super::ojson::Json;

fn parsed(text: &str) -> Json {
    Json::parse(text).expect("valid json")
}

#[test]
fn safe_endpoint_should_keep_scheme_host_and_path_only() {
    assert_eq!(
        safe_endpoint("https://user:pw@Example.com:443/mcp?key=1#frag").as_deref(),
        Some("https://example.com/mcp")
    );
    assert_eq!(
        safe_endpoint("http://127.0.0.1:8080/a b").as_deref(),
        Some("http://127.0.0.1:8080/a%20b")
    );
}

#[test]
fn safe_endpoint_should_refuse_other_schemes_and_garbage() {
    assert_eq!(safe_endpoint("ftp://example.com/x"), None);
    assert_eq!(safe_endpoint("not a url"), None);
    assert_eq!(safe_endpoint(""), None);
}

#[test]
fn parse_mcp_servers_should_build_the_narrow_public_model() {
    let config = parsed(
        r#"{"mcpServers":{"fs":{"command":"C:\\tools\\fs-server.exe","args":["x"],"env":{"K":"v"}},"web":{"url":"https://u:p@h.com:443/mcp?k=1","type":"http"},"bad":{"url":"ftp://x"},"events":{"url":"https://h.com/sse?x"},"typed":{"url":"https://h.com/x","type":"SSE"},"junk":5}}"#,
    );
    let servers = parse_mcp_servers(&config, "claude");
    let shape: Vec<_> = servers
        .iter()
        .map(|s| {
            (
                s.name.as_str(),
                s.transport,
                s.command_name.as_deref(),
                s.endpoint.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        shape,
        [
            ("fs", "stdio", Some("fs-server.exe"), None),
            ("web", "http", None, Some("https://h.com/mcp")),
            ("events", "sse", None, Some("https://h.com/sse")),
            ("typed", "sse", None, Some("https://h.com/x")),
        ]
    );
}

#[test]
fn parse_mcp_servers_should_read_a_file_without_the_wrapper_key() {
    let servers = parse_mcp_servers(&parsed(r#"{"a":{"command":"x"}}"#), "omp");
    assert_eq!(servers.len(), 1);
    assert!(parse_mcp_servers(&parsed("[1]"), "omp").is_empty());
}

#[test]
fn parse_claude_mcp_list_should_read_the_status_marker_of_each_line() {
    let output = "fs: fs-server - √ Connected\r\nweb: https://h.com - ✗ Failed to connect\nauth: x - ! Needs authentication (OAuth)\nnoise\n  spaced : y - √  connected  \n";
    assert_eq!(
        parse_claude_mcp_list(output),
        [
            ("fs".to_owned(), Status::Connected),
            ("web".to_owned(), Status::Error),
            ("auth".to_owned(), Status::Error),
            ("spaced".to_owned(), Status::Connected),
        ]
    );
}

#[test]
fn merge_candidates_should_join_tools_by_name_and_apply_the_latest_status() {
    let first = parse_mcp_servers(&parsed(r#"{"fs":{"command":"a"}}"#), "omp");
    let second = parse_mcp_servers(
        &parsed(r#"{"fs":{"command":"b"},"x":{"url":"https://h.com/p"}}"#),
        "claude",
    );
    let statuses = HashMap::from([("fs".to_owned(), "connected".to_owned())]);
    let merged = merge_candidates(&[first, second].concat(), &statuses);
    assert_eq!(
        serde_json::Value::Array(merged),
        serde_json::json!([
            {"name": "fs", "tools": ["omp", "claude"], "transport": "stdio", "status": "connected", "commandName": "a"},
            {"name": "x", "tools": ["claude"], "transport": "http", "status": "unchecked", "endpoint": "https://h.com/p"},
        ])
    );
}
