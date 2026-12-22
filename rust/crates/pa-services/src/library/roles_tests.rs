use std::cmp::Ordering;

use serde_json::json;

use super::error::LibraryError;
use super::roles::{
    frontmatter, latest_version_cmp, replace_frontmatter_field, scan_roles, set_claude_role,
};
use super::test_support::TempDir;

#[test]
fn frontmatter_should_read_fields_and_dash_lists_of_tools() {
    let parsed = frontmatter("---\nname: x\ntools:\n  - Read\n  - Write\nmodel: 'opus'\n---\nBody")
        .expect("frontmatter");
    assert_eq!(parsed.get("name"), Some("x"));
    assert_eq!(parsed.get("tools"), Some(",Read,Write"));
    assert_eq!(parsed.get("model"), Some("opus"));
    assert_eq!(parsed.body, "Body");
}

#[test]
fn frontmatter_should_be_absent_without_the_opening_and_closing_rule() {
    assert!(frontmatter("name: x\n").is_none());
    assert!(frontmatter("---\nname: x\n").is_none());
}

#[test]
fn replace_frontmatter_field_should_replace_a_present_line_in_place() {
    assert_eq!(
        replace_frontmatter_field(
            "---\nname: x\nmodel: inherit\n---\nB",
            "model",
            Some("sonnet")
        ),
        Ok("---\nname: x\nmodel: sonnet\n---\nB".to_owned())
    );
}

#[test]
fn replace_frontmatter_field_should_insert_after_the_model_line_or_at_the_end() {
    assert_eq!(
        replace_frontmatter_field(
            "---\nname: x\nmodel: sonnet\n---\nB",
            "effort",
            Some("high")
        ),
        Ok("---\nname: x\nmodel: sonnet\neffort: high\n---\nB".to_owned())
    );
    assert_eq!(
        replace_frontmatter_field("---\nname: x\n---\nB", "effort", Some("high")),
        Ok("---\nname: x\neffort: high\n---\nB".to_owned())
    );
}

#[test]
fn replace_frontmatter_field_should_remove_a_line_and_leave_a_missing_one_alone() {
    let with = "---\nname: x\nmodel: sonnet\neffort: high\n---\nB";
    assert_eq!(
        replace_frontmatter_field(with, "effort", None),
        Ok("---\nname: x\nmodel: sonnet\n---\nB".to_owned())
    );
    assert_eq!(
        replace_frontmatter_field("---\nname: x\n---\nB", "effort", None),
        Ok("---\nname: x\n---\nB".to_owned())
    );
}

#[test]
fn replace_frontmatter_field_should_keep_crlf_line_endings() {
    assert_eq!(
        replace_frontmatter_field("---\r\nname: x\r\nmodel: a\r\n---\r\nB", "model", Some("b")),
        Ok("---\r\nname: x\r\nmodel: b\r\n---\r\nB".to_owned())
    );
}

#[test]
fn replace_frontmatter_field_should_refuse_a_file_without_frontmatter() {
    assert_eq!(
        replace_frontmatter_field("no frontmatter", "model", Some("opus")),
        Err(LibraryError::user("Không tìm thấy frontmatter của role."))
    );
}

#[test]
fn latest_version_cmp_should_compare_numeric_parts_as_numbers() {
    assert_eq!(latest_version_cmp("1.10.0", "1.9.0"), Ordering::Greater);
    assert_eq!(latest_version_cmp("1.0", "1.0.1"), Ordering::Less);
    assert_eq!(latest_version_cmp("1.0.0", "1.0.0"), Ordering::Equal);
    assert_eq!(latest_version_cmp("a", "b"), Ordering::Less);
}

#[test]
fn scan_roles_should_list_the_three_built_ins_first() {
    let home = TempDir::new("roles");
    let roles = scan_roles(&home.text());
    let ids: Vec<_> = roles.iter().map(|role| role["id"].clone()).collect();
    assert_eq!(
        ids,
        [
            json!("builtin:Explore"),
            json!("builtin:Plan"),
            json!("builtin:general-purpose")
        ]
    );
    assert_eq!(
        roles[2],
        json!({
            "id": "builtin:general-purpose", "name": "general-purpose", "source": "builtin",
            "description": "Thực hiện các tác vụ tổng quát, có thể sửa tệp.", "model": "inherit", "effort": null,
            "writesFiles": true, "editable": true, "enabled": true, "overridden": false,
        })
    );
}

#[test]
fn scan_roles_should_mark_a_built_in_overridden_and_a_denied_role_disabled() {
    let home = TempDir::new("roles");
    home.write(
        ".claude/agents/Explore.md",
        "---\nname: Explore\nmodel: sonnet\neffort: high\n---\nB",
    );
    home.write(
        ".claude/settings.json",
        r#"{"permissions":{"deny":["Agent(Plan)"]}}"#,
    );
    let roles = scan_roles(&home.text());
    assert_eq!(roles[0]["overridden"], true);
    assert_eq!(
        (roles[0]["model"].as_str(), roles[0]["effort"].as_str()),
        (Some("sonnet"), Some("high"))
    );
    assert_eq!(roles[1]["enabled"], false);
    assert_eq!(roles.len(), 3);
}

#[test]
fn set_claude_role_should_keep_both_edits_when_two_threads_edit_one_role_at_once() {
    let home = TempDir::new("roles");
    let role = ".claude/agents/custom.md";
    home.write(
        role,
        "---\nname: custom\ndescription: x\nmodel: sonnet\neffort: high\n---\nBody\n",
    );
    let text = home.text();
    let pairs = [("opus", "low"), ("sonnet", "max")];
    for round in 0..40 {
        let (model, effort) = pairs[round % 2];
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                barrier.wait();
                set_claude_role(&text, &json!({"name": "custom", "model": model})).expect("model");
            });
            scope.spawn(|| {
                barrier.wait();
                set_claude_role(&text, &json!({"name": "custom", "effort": effort}))
                    .expect("effort");
            });
        });
        let content = std::fs::read_to_string(home.path().join(role)).expect("role");
        assert!(
            content.contains(&format!("model: {model}\n"))
                && content.contains(&format!("effort: {effort}\n")),
            "round {round} lost an edit: {content}"
        );
    }
}
