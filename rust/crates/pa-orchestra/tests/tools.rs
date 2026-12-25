//! The tool servers a lean conductor may be given are listed by name, and nothing else of them.
#![allow(clippy::unwrap_used)]

use pa_orchestra::conductor::Conductor;
use pa_orchestra::tools::server_names;

#[test]
fn servers_are_listed_by_name_from_the_user_the_folder_and_its_own_file() {
    let dir = std::env::temp_dir().join(format!("pa-tools-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let folder = dir.to_str().unwrap().replace('\\', "/");
    let user = dir.join(".claude.json");
    let config = serde_json::json!({
        "mcpServers": { "codegraph": { "env": { "TOKEN": "secret-value" } } },
        "projects": { folder.clone(): { "mcpServers": { "mine": { "command": "x" } } } },
        "oauthAccount": { "emailAddress": "a@b.c" },
    });
    std::fs::write(&user, config.to_string()).unwrap();
    std::fs::write(dir.join(".mcp.json"), r#"{"mcpServers":{"repo":{}}}"#).unwrap();
    assert_eq!(server_names(&user, &folder), ["codegraph", "mine", "repo"]);
    assert_eq!(
        server_names(&dir.join("none"), "/nowhere"),
        Vec::<String>::new()
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_new_conductor_is_lean_and_one_saved_before_stays_full() {
    let new = Conductor::new("o1", "Cáo", "/work", 0);
    assert_eq!(new.view().tools, Some(Vec::new()));
    let before = serde_json::json!({ "id": "o1", "name": "Cáo", "folder": "/work", "look": 0,
        "session": "s", "next": 1, "jobs": [], "chat": [] });
    let old = Conductor::restore(serde_json::from_value(before).unwrap());
    assert_eq!(old.view().tools, None);
}

#[test]
fn another_tool_set_keeps_the_conversation() {
    let mut conductor = Conductor::new("o1", "Cáo", "/work", 0);
    conductor.adopt("s1");
    let chosen = Some(vec!["codegraph".to_owned()]);
    assert_eq!(conductor.choose_tools(chosen.clone()).unwrap().len(), 0);
    assert_eq!(conductor.view().tools, chosen);
    assert_eq!(conductor.session_to_check(), Some("s1"));
}
