use serde_json::json;

use super::error::LibraryError;
use super::skills::{
    is_ignored, parse_frontmatter, parse_ignored_patterns, preview, scan, set_claude_skill_mode,
    stable_id,
};
use super::test_support::TempDir;

fn description(content: &str) -> String {
    parse_frontmatter(content).description
}

#[test]
fn parse_frontmatter_should_read_name_and_plain_description() {
    let parsed = parse_frontmatter("---\nname: Foo\ndescription: Does things\n---\nbody");
    assert_eq!(parsed.name.as_deref(), Some("Foo"));
    assert_eq!(parsed.description, "Does things");
}

#[test]
fn parse_frontmatter_should_strip_one_pair_of_quotes_from_the_name() {
    assert_eq!(
        parse_frontmatter("---\nname: \"Foo Bar\"\n---\n")
            .name
            .as_deref(),
        Some("Foo Bar")
    );
}

#[test]
fn parse_frontmatter_should_join_a_literal_block_with_newlines_and_a_folded_one_with_spaces() {
    assert_eq!(
        description("---\ndescription: |\n  line one\n  line two\n---\n"),
        "line one\nline two"
    );
    assert_eq!(description("---\ndescription: >\n  a\n  b\n---\n"), "a b");
}

#[test]
fn parse_frontmatter_should_join_a_quoted_description_over_several_lines() {
    assert_eq!(
        description("---\ndescription: \"first\n  second\"\n---\n"),
        "first second"
    );
}

#[test]
fn parse_frontmatter_should_stop_reading_the_description_at_the_next_field() {
    assert_eq!(
        description("---\ndescription: one\nname: x\n  stray\n---\n"),
        "one"
    );
}

#[test]
fn parse_frontmatter_should_accept_crlf_and_report_no_frontmatter_as_empty() {
    assert_eq!(
        description("---\r\ndescription: crlf\r\n---\r\nbody"),
        "crlf"
    );
    let none = parse_frontmatter("no frontmatter");
    assert_eq!((none.name, none.description.as_str()), (None, ""));
}

#[test]
fn parse_frontmatter_should_treat_an_empty_name_as_missing() {
    assert_eq!(parse_frontmatter("---\nname:   \n---\n").name, None);
}

#[test]
fn parse_ignored_patterns_should_read_block_and_inline_lists() {
    let block = "skills:\n  ignoredSkills:\n    - foo\n    - \"bar*\" # note\nother: 1\n";
    assert_eq!(parse_ignored_patterns(block), ["foo", "bar*"]);
    let inline = "skills:\n  ignoredSkills: [\"a\", 'b' ,c]\n";
    assert_eq!(parse_ignored_patterns(inline), ["a", "b", "c"]);
    assert_eq!(
        parse_ignored_patterns("other:\n  ignoredSkills:\n    - x\n").len(),
        0
    );
}

#[test]
fn is_ignored_should_match_globs_case_insensitively_for_omp_and_agents_only() {
    let patterns = vec!["foo*".to_owned(), "agents/x".to_owned()];
    assert!(is_ignored(&patterns, "omp", "FooBar"));
    assert!(!is_ignored(&patterns, "claude", "foobar"));
    assert!(is_ignored(&patterns, "agents", "x"));
    assert!(!is_ignored(&patterns, "omp", "x"));
    assert!(!is_ignored(&["a.c".to_owned()], "omp", "abc"));
}

#[test]
fn stable_id_should_be_the_first_24_hex_digits_of_the_sha256_of_the_trimmed_lower_case_name() {
    assert_eq!(stable_id("  Hello "), "2cf24dba5fb0a30e26e83b2a");
}

#[test]
fn scan_should_group_a_skill_by_name_and_sort_the_groups() {
    let home = TempDir::new("skills");
    home.write(
        ".omp/agent/skills/Hello/SKILL.md",
        "---\nname: Hello\ndescription: from omp\n---\n",
    );
    home.write(
        ".claude/skills/hello/SKILL.md",
        "---\nname: hello\n---\nother\n",
    );
    home.write(".claude/skills/zeta/SKILL.md", "plain\n");
    home.write(
        ".claude/settings.json",
        r#"{"skillOverrides":{"Hello":"name-only"}}"#,
    );
    let scanned = scan(&home.text());
    assert_eq!(scanned.reason, None);
    let names: Vec<_> = scanned
        .skills
        .iter()
        .map(|skill| skill["name"].clone())
        .collect();
    assert_eq!(names, [json!("Hello"), json!("zeta")]);
    let hello = &scanned.skills[0];
    assert_eq!(hello["id"], "2cf24dba5fb0a30e26e83b2a");
    assert_eq!(hello["tools"], json!(["omp", "claude"]));
    assert_eq!(hello["claudeMode"], "name-only");
    assert_eq!(hello["hasContentDifferences"], true);
    assert_eq!(hello["sources"].as_array().map(Vec::len), Some(2));
    assert_eq!(hello["preferredSource"], "omp");
    assert!(scanned.paths.contains_key("2cf24dba5fb0a30e26e83b2a"));
}

#[test]
fn scan_should_say_so_when_no_skill_folder_exists() {
    let home = TempDir::new("skills");
    let scanned = scan(&home.text());
    assert_eq!(scanned.skills.len(), 0);
    assert_eq!(
        scanned.reason.as_deref(),
        Some("Không tìm thấy thư mục skill của omp, Claude, agents hoặc agy.")
    );
}

#[test]
fn preview_should_cut_at_64_kib_and_refuse_an_unknown_id() {
    let home = TempDir::new("skills");
    home.write(".claude/skills/big/SKILL.md", &"x".repeat(70_000));
    let scanned = scan(&home.text());
    let id = scanned.skills[0]["id"].as_str().expect("id").to_owned();
    let cut = preview(&scanned.paths, &id, None).expect("preview");
    assert_eq!((cut.content.len(), cut.truncated), (64 * 1024, true));
    assert_eq!(
        preview(&scanned.paths, "nope", None).map(|_| ()),
        Err(LibraryError::user("Không tìm thấy skill để xem trước."))
    );
}

#[test]
fn set_claude_skill_mode_should_change_only_skills_that_are_still_fully_loaded() {
    let home = TempDir::new("skills");
    home.write(".claude/skills/s1/SKILL.md", "a");
    home.write(".claude/skills/s2/SKILL.md", "b");
    home.write(".claude/skills/s3/SKILL.md", "c");
    home.write(
        ".claude/settings.json",
        r#"{"skillOverrides":{"s3":"off"}}"#,
    );
    let names = ["s1", "s2", "s3", "../x", "ghost"].map(str::to_owned);
    assert_eq!(
        set_claude_skill_mode(&home.text(), &names),
        Ok(vec!["s1".to_owned(), "s2".to_owned()])
    );
    assert_eq!(
        set_claude_skill_mode(&home.text(), &["ghost".to_owned()]),
        Err(LibraryError::user(
            "Không có skill nào trong ~/.claude/skills khớp tên đã chọn."
        ))
    );
}
