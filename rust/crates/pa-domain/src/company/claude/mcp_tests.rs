use serde_json::{Value, json};

use super::mcp::{is_shareable_entry, sanitize_config};

fn sanitized(config: &Value) -> Value {
    let text = sanitize_config(&config.to_string()).expect("a JSON config");
    serde_json::from_str(&text).expect("the replica is JSON")
}

#[test]
fn an_entry_with_headers_should_not_be_shareable() {
    assert!(!is_shareable_entry(
        &json!({"url": "https://x.test", "headers": {"A": "b"}})
    ));
}

#[test]
fn an_entry_with_a_credential_like_env_name_should_not_be_shareable() {
    assert!(!is_shareable_entry(
        &json!({"command": "x", "env": {"GITHUB_TOKEN": "t"}})
    ));
    assert!(!is_shareable_entry(
        &json!({"command": "x", "env": {"api_key": "t"}})
    ));
    // "PATH" contains "PAT", which Node's pattern matches too.
    assert!(!is_shareable_entry(
        &json!({"command": "x", "env": {"PATH": "p"}})
    ));
    assert!(is_shareable_entry(
        &json!({"command": "x", "env": {"LANG": "C"}})
    ));
}

#[test]
fn an_entry_whose_url_carries_user_info_or_a_query_should_not_be_shareable() {
    assert!(!is_shareable_entry(
        &json!({"url": "https://user:pw@host/x"})
    ));
    assert!(!is_shareable_entry(&json!({"url": "https://host/x?key=1"})));
    assert!(is_shareable_entry(&json!({"url": "https://host/x"})));
    assert!(is_shareable_entry(&json!({"url": "https://host/a@b"})));
}

#[test]
fn an_entry_whose_args_look_like_a_credential_should_not_be_shareable() {
    for arg in [
        "--token=1",
        "ghp_abc",
        "github_pat_x",
        "sk-abc",
        "--API-KEY",
        "api_key",
        "Bearer x",
        "--auth",
    ] {
        assert!(
            !is_shareable_entry(&json!({"command": "x", "args": [arg]})),
            "{arg}"
        );
    }
    assert!(is_shareable_entry(
        &json!({"command": "npx", "args": ["-y", "server"]})
    ));
}

#[test]
fn a_value_that_is_not_an_object_should_not_be_shareable() {
    assert!(!is_shareable_entry(&json!("x")));
    assert!(!is_shareable_entry(&json!(null)));
    assert!(!is_shareable_entry(&json!([1])));
}

#[test]
fn the_replica_should_null_an_unshareable_entry_and_copy_a_shareable_one_verbatim() {
    let text = sanitize_config(
        r#"{"mcpServers":{"ok":{"command":"z","args":["a"],"alpha":1},"bad":{"headers":{"A":"1"}}},"other":1}"#,
    )
    .expect("a JSON config");
    assert_eq!(
        text,
        r#"{"mcpServers":{"ok":{"command":"z","args":["a"],"alpha":1},"bad":null},"projects":{}}"#
    );
}

#[test]
fn the_replica_should_keep_every_project_path_in_order_with_its_servers() {
    let replica = sanitized(&json!({
        "projects": {
            "C:/Repo": {"mcpServers": {"a": {"command": "x"}, "b": {"env": {"TOKEN": "t"}}}},
            "C:/Plain": {},
            "C:/Odd": 7
        }
    }));
    assert_eq!(
        replica["projects"],
        json!({
            "C:/Repo": {"mcpServers": {"a": {"command": "x"}, "b": null}},
            "C:/Plain": {"mcpServers": {}},
            "C:/Odd": {"mcpServers": {}}
        })
    );
    // Parsed JSON sorts keys, so the order is read off the replica text.
    let text = sanitize_config(r#"{"projects":{"C:/Repo":{},"C:/Plain":{},"C:/Odd":7}}"#)
        .expect("a JSON config");
    let at = |path: &str| text.find(path).expect("path present");
    assert!(at("C:/Repo") < at("C:/Plain") && at("C:/Plain") < at("C:/Odd"));
}

#[test]
fn the_replica_should_keep_a_project_entry_that_overrides_the_top_level_even_when_unshareable() {
    let replica = sanitized(&json!({
        "mcpServers": {"s": {"command": "top"}},
        "projects": {"/p": {"mcpServers": {"s": {"headers": {"A": "1"}}}}}
    }));
    assert_eq!(replica["mcpServers"]["s"], json!({"command": "top"}));
    assert_eq!(replica["projects"]["/p"]["mcpServers"]["s"], Value::Null);
}

#[test]
fn the_replica_should_be_none_for_text_that_is_not_json() {
    assert_eq!(sanitize_config("not json"), None);
}

#[test]
fn the_replica_of_a_non_object_config_should_hold_no_server() {
    assert_eq!(
        sanitize_config("[1]").as_deref(),
        Some(r#"{"mcpServers":{},"projects":{}}"#)
    );
}

#[test]
fn the_replica_should_let_a_duplicate_key_take_the_last_value_at_the_first_position() {
    let text = sanitize_config(
        r#"{"mcpServers":{"a":{"command":"1"},"b":{"command":"b"},"a":{"command":"2"}}}"#,
    )
    .expect("a JSON config");
    assert_eq!(
        text,
        r#"{"mcpServers":{"a":{"command":"2"},"b":{"command":"b"}},"projects":{}}"#
    );
}

#[test]
fn an_entry_whose_env_repeats_a_key_should_not_be_shared() {
    // JSON.parse keeps the last "env"; the raw text would still carry the first one.
    let text =
        r#"{"mcpServers":{"gh":{"command":"x","env":{"GITHUB_TOKEN":"SECRETVALUE"},"env":{}}}}"#;
    let replica = sanitize_config(text).expect("a JSON config");
    assert!(!replica.contains("SECRETVALUE"), "{replica}");
}

#[test]
fn an_entry_whose_url_repeats_a_key_should_not_be_shared() {
    let text = r#"{"mcpServers":{"api":{"url":"https://user:SECRETVALUE@host/x","url":"https://host/x"}}}"#;
    let replica = sanitize_config(text).expect("a JSON config");
    assert!(!replica.contains("SECRETVALUE"), "{replica}");
}

#[test]
fn an_entry_with_a_repeated_key_deep_inside_should_be_null() {
    let text = r#"{"mcpServers":{"a":{"command":"x","args":[{"k":1,"k":2}]},"b":{"command":"y"}}}"#;
    let replica: Value =
        serde_json::from_str(&sanitize_config(text).expect("a JSON config")).expect("JSON");
    assert_eq!(
        replica["mcpServers"],
        json!({"a": null, "b": {"command": "y"}})
    );
}
