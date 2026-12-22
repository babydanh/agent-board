#![expect(
    clippy::disallowed_methods,
    reason = "tests set up real files, a real link and a real escape through std::fs / std::process"
)]

use std::path::{Path, PathBuf};

use pa_protocol::messages::{
    CompanyRole, VerificationCommand, WriteScope, WriteScopeKind, WriteScopeOperationsItem,
};
use serde_json::json;

use super::*;
use crate::company::store::FileStore;
use crate::company::store::std_fs::StdFs;
use crate::company::store::tests::TempHome;

fn scope(path: &str) -> WriteScope {
    WriteScope {
        path: path.to_owned(),
        kind: WriteScopeKind::Directory,
        operations: vec![
            WriteScopeOperationsItem::Create,
            WriteScopeOperationsItem::Modify,
        ],
    }
}

fn args(value: &serde_json::Value) -> ToolArgs {
    ToolArgs::parse(&value.to_string()).unwrap()
}

/// A temp home with the Node fixture: workspace/src/app.ts and workspace/secret.env.
fn fixture() -> TempHome {
    let home = TempHome::new("policy");
    let workspace = home.0.join("workspace");
    std::fs::create_dir_all(workspace.join("src")).unwrap();
    std::fs::write(workspace.join("src/app.ts"), "export const a = 1;\n").unwrap();
    std::fs::write(workspace.join("secret.env"), "TOKEN=abc\n").unwrap();
    home
}

struct Call {
    role: CompanyRole,
    tool: &'static str,
    args: serde_json::Value,
    scopes: Vec<WriteScope>,
    approved: Vec<VerificationCommand>,
}

/// Node's test helper "call": a worker writing src/app.ts inside scope "src".
fn call() -> Call {
    Call {
        role: CompanyRole::Worker,
        tool: "write",
        args: json!({"path": "src/app.ts", "content": "x"}),
        scopes: vec![scope("src")],
        approved: Vec::new(),
    }
}

fn decide(home: &TempHome, call: &Call) -> PermissionDecision {
    let tool_args = args(&call.args);
    let workspace = home.0.join("workspace");
    decide_tool_call(
        &StdFs,
        &ToolCallRequest {
            role: call.role,
            tool: call.tool,
            args: &tool_args,
            workspace_root: &workspace,
            write_scopes: &call.scopes,
            approved_commands: &call.approved,
        },
    )
}

fn is_allowed(decision: &PermissionDecision) -> bool {
    matches!(decision, PermissionDecision::Allow { .. })
}

fn is_ask(decision: &PermissionDecision) -> bool {
    matches!(decision, PermissionDecision::Ask { .. })
}

fn is_deny(decision: &PermissionDecision) -> bool {
    matches!(decision, PermissionDecision::Deny { .. })
}

fn whole_workspace() -> Vec<WriteScope> {
    vec![scope("")]
}

fn write_to(path: &str) -> Call {
    Call {
        args: json!({"path": path, "content": "x"}),
        scopes: whole_workspace(),
        ..call()
    }
}

// Node: "allows a worker to write inside an approved scope"
#[test]
fn allows_a_worker_to_write_inside_an_approved_scope() {
    let home = fixture();
    assert!(is_allowed(&decide(&home, &call())));
}

// Node: "asks the user for a write outside every approved scope"
#[test]
fn asks_for_a_write_outside_every_approved_scope() {
    let home = fixture();
    let c = Call {
        args: json!({"path": "docs/readme.md", "content": "x"}),
        ..call()
    };
    assert!(is_ask(&decide(&home, &c)));
}

// Node: "refuses a traversal out of the workspace even when approval is granted"
#[test]
fn refuses_a_traversal_out_of_the_workspace_and_it_is_not_approvable() {
    let home = fixture();
    let c = Call {
        args: json!({"path": "../outside.txt", "content": "x"}),
        ..call()
    };
    let decision = decide(&home, &c);
    assert!(is_deny(&decision), "{decision:?}");
}

#[test]
fn refuses_an_absolute_path_outside_the_workspace() {
    let home = fixture();
    let outside = home.0.join("outside.txt");
    let c = write_to(&outside.to_string_lossy());
    assert!(is_deny(&decide(&home, &c)));
}

// Node: "asks before deleting, even inside an approved scope"
#[test]
fn asks_before_deleting_even_inside_an_approved_scope() {
    let home = fixture();
    let c = Call {
        tool: "bash",
        args: json!({"command": "rm src/app.ts"}),
        ..call()
    };
    assert!(is_ask(&decide(&home, &c)));
}

// Node: "asks before touching a lockfile, a secret file or a database file"
#[test]
fn asks_before_touching_a_lockfile_a_secret_file_or_a_database_file() {
    let home = fixture();
    for path in ["package-lock.json", "secret.env", "data/users.sqlite"] {
        let decision = decide(&home, &write_to(path));
        assert!(is_ask(&decision), "{path}: {decision:?}");
    }
}

#[test]
fn sensitive_paths_ask_and_ordinary_ones_do_not() {
    let home = fixture();
    let sensitive = [
        "yarn.lock",
        "pnpm-lock.yaml",
        "bun.lockb",
        "bun.lock",
        "sub/Package-Lock.JSON",
        ".env",
        "prod.env.local",
        "env.example",
        "a/b/.env.production",
        "credentials",
        "x/secrets",
        ".npmrc",
        "id_rsa",
        "keys/id_rsa.pub",
        "cert.pem",
        "private.key",
        "db.sqlite3",
        "app.db",
        "src/migrations/001_init.sql",
        "migrate/run.sql",
        "src/.git/config",
        "src/node_modules/x/index.js",
        "./secret.env",
        "src\\.env",
    ];
    for path in sensitive {
        let decision = decide(&home, &write_to(path));
        assert!(is_ask(&decision), "{path}: {decision:?}");
    }
    let ordinary = [
        "src/app.ts",
        "environment.ts",
        "src/keyboard.ts",
        "src/migrations.ts",
        "src/secretive.ts",
        "src/gitignore",
        "src/mydb.dbx",
    ];
    for path in ordinary {
        let decision = decide(&home, &write_to(path));
        assert!(is_allowed(&decision), "{path}: {decision:?}");
    }
}

#[test]
fn a_scope_covers_its_directory_case_insensitively_and_not_a_sibling_prefix() {
    let home = fixture();
    let run = |scopes: Vec<WriteScope>, path: &str| {
        decide(
            &home,
            &Call {
                args: json!({"path": path, "content": "x"}),
                scopes,
                ..call()
            },
        )
    };
    assert!(is_allowed(&run(vec![scope("SRC")], "src/app.ts")));
    assert!(is_allowed(&run(vec![scope("./src")], "src/app.ts")));
    assert!(is_allowed(&run(vec![scope("src/app.ts")], "src/app.ts")));
    assert!(is_allowed(&run(vec![scope(".")], "src/app.ts")));
    assert!(is_ask(&run(vec![scope("src")], "src2/app.ts")));
    assert!(is_ask(&run(Vec::new(), "src/app.ts")));
}

#[test]
fn a_write_without_a_path_asks() {
    let home = fixture();
    for tool_args in [json!({"content": "x"}), json!({"path": "", "content": "x"})] {
        let c = Call {
            args: tool_args,
            ..call()
        };
        assert!(is_ask(&decide(&home, &c)));
    }
}

// Node: "auto-runs only an exact approved verification command"
#[test]
fn auto_runs_only_an_exact_approved_verification_command() {
    let home = fixture();
    let workspace = home.0.join("workspace").to_string_lossy().into_owned();
    let approved = VerificationCommand {
        id: "cmd-1".to_owned(),
        executable: "npm".to_owned(),
        argv: vec!["test".to_owned(), "--".to_owned(), "--runInBand".to_owned()],
        cwd: workspace.clone(),
        timeout_seconds: 60,
    };
    let verify = |argv: serde_json::Value, executable: &str, cwd: &str| Call {
        role: CompanyRole::Qa,
        tool: "company_verify",
        args: json!({"id": "cmd-1", "executable": executable, "argv": argv, "cwd": cwd}),
        approved: vec![approved.clone()],
        ..call()
    };
    let exact = json!(["test", "--", "--runInBand"]);
    let allowed = decide(&home, &verify(exact.clone(), "npm", &workspace));
    assert!(is_allowed(&allowed), "{allowed:?}");
    assert!(is_ask(&decide(
        &home,
        &verify(json!(["test"]), "npm", &workspace)
    )));
    assert!(is_ask(&decide(
        &home,
        &verify(exact.clone(), "pnpm", &workspace)
    )));
    assert!(is_ask(&decide(
        &home,
        &verify(json!(["test", "--", 1]), "npm", &workspace)
    )));
    let other_cwd = home.0.to_string_lossy().into_owned();
    assert!(is_ask(&decide(
        &home,
        &verify(exact.clone(), "npm", &other_cwd)
    )));
    // The same directory spelled with a "." segment and a trailing separator is the same cwd.
    let sep = std::path::MAIN_SEPARATOR;
    let spelled = format!("{workspace}{sep}.{sep}");
    let same_cwd = decide(&home, &verify(exact, "npm", &spelled));
    assert!(is_allowed(&same_cwd), "{same_cwd:?}");
}

// Node: "never auto-runs a shell string with operators"
#[test]
fn never_auto_runs_a_shell_string_with_operators() {
    let home = fixture();
    for command in [
        "npm test && rm -rf /",
        "npm test; echo done",
        "cat file | sh",
        "echo `whoami`",
        "a > b",
        "a < b",
        "echo $(id)",
        "echo ${HOME}",
        "a\nb",
    ] {
        let c = Call {
            tool: "bash",
            args: json!({"command": command}),
            ..call()
        };
        let PermissionDecision::Ask { reason } = decide(&home, &c) else {
            panic!("{command} must ask")
        };
        assert!(reason.starts_with("Toán tử shell"), "{command}: {reason}");
    }
    for tool in ["bash", "exec", "eval"] {
        let c = Call {
            tool,
            args: json!({"command": "ls"}),
            ..call()
        };
        let PermissionDecision::Ask { reason } = decide(&home, &c) else {
            panic!("{tool} must ask")
        };
        assert!(reason.starts_with("Shell tùy ý"), "{tool}: {reason}");
    }
}

// Node: "keeps non-worker roles off any effectful tool"
#[test]
fn keeps_read_only_roles_off_any_effectful_tool() {
    let home = fixture();
    for role in [
        CompanyRole::Director,
        CompanyRole::Advisor,
        CompanyRole::Judge,
    ] {
        assert!(is_deny(&decide(&home, &Call { role, ..call() })));
        let shell = Call {
            role,
            tool: "bash",
            args: json!({"command": "ls"}),
            ..call()
        };
        assert!(is_deny(&decide(&home, &shell)));
    }
}

// Node: "gives QA the verification tool but not general shell access"
#[test]
fn gives_qa_the_verification_tool_but_not_general_shell_access() {
    let home = fixture();
    let unknown_command = Call {
        role: CompanyRole::Qa,
        tool: "company_verify",
        args: json!({"id": "cmd-1"}),
        ..call()
    };
    assert!(is_ask(&decide(&home, &unknown_command)));
    let shell = Call {
        role: CompanyRole::Qa,
        tool: "bash",
        args: json!({"command": "ls"}),
        ..call()
    };
    assert!(is_deny(&decide(&home, &shell)));
    let write = Call {
        role: CompanyRole::Qa,
        ..call()
    };
    assert!(is_deny(&decide(&home, &write)));
}

#[test]
fn only_qa_runs_verification_commands() {
    let home = fixture();
    for role in [
        CompanyRole::Worker,
        CompanyRole::Director,
        CompanyRole::Judge,
    ] {
        let c = Call {
            role,
            tool: "company_verify",
            args: json!({"id": "cmd-1"}),
            ..call()
        };
        assert!(is_deny(&decide(&home, &c)), "{role:?}");
    }
}

// Node: "lets every role read"
#[test]
fn lets_every_role_read() {
    let home = fixture();
    let roles = [
        CompanyRole::Director,
        CompanyRole::Advisor,
        CompanyRole::Worker,
        CompanyRole::Qa,
        CompanyRole::Judge,
    ];
    let tools = [
        "read", "grep", "glob", "ls", "list_dir", "search", "ask", "todo", "wait", "sleep",
    ];
    for role in roles {
        for tool in tools {
            let c = Call {
                role,
                tool,
                args: json!({"path": "src/app.ts"}),
                ..call()
            };
            assert!(is_allowed(&decide(&home, &c)), "{role:?} {tool}");
        }
    }
}

#[test]
fn chat_is_never_gated_and_company_metadata_tools_are_allowed() {
    let home = fixture();
    let chat = Call {
        role: CompanyRole::Chat,
        tool: "bash",
        args: json!({"command": "rm -rf /"}),
        ..call()
    };
    assert!(is_allowed(&decide(&home, &chat)));
    for role in [CompanyRole::Director, CompanyRole::Worker, CompanyRole::Qa] {
        let c = Call {
            role,
            tool: "company_report",
            args: json!({}),
            ..call()
        };
        assert!(is_allowed(&decide(&home, &c)), "{role:?}");
    }
}

#[test]
fn worker_tools_that_run_things_ask_and_unknown_tools_fail_closed() {
    let home = fixture();
    let task = Call {
        tool: "task",
        args: json!({}),
        ..call()
    };
    let PermissionDecision::Ask { reason } = decide(&home, &task) else {
        panic!("task must ask")
    };
    assert_eq!(reason, "task cần người dùng trước khi chạy.");
    let unknown = Call {
        tool: "mystery",
        args: json!({}),
        ..call()
    };
    assert_eq!(
        decide(&home, &unknown),
        PermissionDecision::Deny {
            reason: "Unknown tool \"mystery\" fails closed.".to_owned()
        }
    );
}

// Node: "refuses a write that escapes through a junction or symlink"
#[test]
fn refuses_a_write_that_escapes_through_a_junction_or_symlink() {
    let home = fixture();
    let outside = home.0.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("target.txt"), "secret\n").unwrap();
    link_dir(&home.0.join("workspace").join("escape"), &outside);
    let decision = decide(&home, &write_to("escape/target.txt"));
    assert!(is_deny(&decision), "{decision:?}");
}

#[cfg(unix)]
fn link_dir(link: &Path, target: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

/// A junction needs no elevation on Windows (Node uses the same). A host that cannot create the
/// link fails the test instead of skipping the escape case.
#[cfg(windows)]
fn link_dir(link: &Path, target: &Path) {
    let output = std::process::Command::new("cmd")
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(link)
        .arg(target)
        .output()
        .unwrap();
    assert!(output.status.success(), "mklink /J failed: {output:?}");
}

fn canonical(path: &Path) -> PathBuf {
    StdFs.canonicalize(path).unwrap()
}

#[test]
fn resolves_a_new_file_under_a_new_directory_and_rejects_leaving_the_root() {
    let home = fixture();
    let workspace = home.0.join("workspace");
    let resolved = resolve_workspace_target(&StdFs, &workspace, "src/new/deep/file.ts").unwrap();
    assert_eq!(resolved, canonical(&workspace).join("src/new/deep/file.ts"));
    assert_eq!(
        resolve_workspace_target(&StdFs, &workspace, "src/../../x"),
        None
    );
    assert!(resolve_workspace_target(&StdFs, &workspace, "src/../src/app.ts").is_some());
    // Node: a relative path that merely starts with two dots is treated as leaving the root.
    assert_eq!(resolve_workspace_target(&StdFs, &workspace, "..foo"), None);
    // A root that is not absolute cannot be resolved without a cwd: fail closed.
    assert_eq!(
        resolve_workspace_target(&StdFs, Path::new("workspace"), "a.ts"),
        None
    );
    // A root that does not exist cannot be canonicalized.
    assert_eq!(
        resolve_workspace_target(&StdFs, &home.0.join("missing"), "a.ts"),
        None
    );
}

fn digest(args_json: &str, run_epoch: i64, tool: &str) -> String {
    let tool_args = ToolArgs::parse(args_json).unwrap();
    action_digest(&ApprovalBinding {
        session_id: "s1",
        task_id: "t1",
        run_epoch,
        tool_call_id: "call-1",
        tool,
        args: &tool_args,
    })
}

// Node: "binds an approval to the exact action payload"
#[test]
fn binds_an_approval_to_the_exact_action_payload() {
    let one = r#"{"path":"src/app.ts","content":"one"}"#;
    let first = digest(one, 2, "write");
    assert_eq!(first.len(), 64);
    assert!(
        first
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
    // The value Node's actionDigest gives for this binding.
    assert_eq!(
        first,
        "c1c17df80aba7d05300e6bbf98e4d90ec50751c6aa0b552785b91c990da42d06"
    );
    assert_ne!(
        digest(r#"{"path":"src/app.ts","content":"two"}"#, 2, "write"),
        first
    );
    assert_ne!(digest(one, 3, "write"), first);
    assert_eq!(digest(one, 2, "write"), first);
    assert_ne!(
        digest(r#"{"command":"npm test","cwd":"C:/elsewhere"}"#, 2, "bash"),
        first
    );
}

#[test]
fn digest_keeps_member_order_and_prints_json_like_node() {
    let raw = r#"{"path":"src/app.ts","content":"café \"q\" \n\t\u0001","z":[1,1.0,1.5,-0,1e21,1e-7,123456789012345678,{"b":2,"a":1}],"a":null,"t":true}"#;
    let parsed = ToolArgs::parse(raw).unwrap();
    // Node: JSON.stringify(JSON.parse(raw))
    assert_eq!(
        parsed.to_js_json(),
        r#"{"path":"src/app.ts","content":"café \"q\" \n\t\u0001","z":[1,1,1.5,0,1e+21,1e-7,123456789012345680,{"b":2,"a":1}],"a":null,"t":true}"#
    );
    assert_eq!(
        digest(raw, 2, "write"),
        "a7c1eac5b86615d7f1429f8afc5e65c6607545ca6ff6c6b826e40cfc4709628c"
    );
    // Reordered keys are a different payload, as with JSON.stringify.
    assert_ne!(
        digest(r#"{"a":1,"b":2}"#, 2, "write"),
        digest(r#"{"b":2,"a":1}"#, 2, "write")
    );
}

#[test]
fn tool_args_reject_non_objects_and_a_repeated_key_keeps_its_first_position() {
    assert!(ToolArgs::parse("[1]").is_err());
    assert!(ToolArgs::parse("not json").is_err());
    let args = ToolArgs::parse(r#"{"a":1,"b":2,"a":3}"#).unwrap();
    assert_eq!(args.to_js_json(), r#"{"a":3,"b":2}"#);
    assert_eq!(args.string("a"), None);
    let args = ToolArgs::parse(r#"{"s":"x","e":""}"#).unwrap();
    assert_eq!(
        (args.string("s"), args.string("e"), args.string("n")),
        (Some("x"), None, None)
    );
}

#[test]
fn sensitive_names_match_after_windows_folds_trailing_dots_and_spaces() {
    let home = fixture();
    for path in [
        "src/.env ",
        ".git./hooks/pre-commit",
        "src/app.key.",
        "package-lock.json.",
        "src/.env. .",
        "node_modules /x/index.js",
        "id_rsa.pub. ",
    ] {
        let decision = decide(&home, &write_to(path));
        assert!(is_ask(&decision), "{path:?}: {decision:?}");
    }
}

#[test]
fn an_alternate_data_stream_or_a_short_8_3_name_is_sensitive() {
    let home = fixture();
    for path in [
        "src/.env::$DATA",
        "src/app.ts:hidden",
        "PACKAG~1.JSO",
        "src/SECRET~1",
        "MIGRAT~1/001.sql",
    ] {
        let decision = decide(&home, &write_to(path));
        assert!(is_ask(&decision), "{path:?}: {decision:?}");
    }
}

#[test]
fn an_absolute_path_inside_the_workspace_is_judged_relative_to_it() {
    let home = fixture();
    let inside = canonical(&home.0.join("workspace"))
        .join("src")
        .join("app.ts");
    let decision = decide(&home, &write_to(&inside.to_string_lossy()));
    assert!(is_allowed(&decision), "{decision:?}");
}

#[test]
fn the_sensitive_check_follows_a_link_inside_the_workspace_to_its_real_path() {
    let home = fixture();
    let workspace = home.0.join("workspace");
    std::fs::create_dir_all(workspace.join(".git").join("hooks")).unwrap();
    link_dir(&workspace.join("cfg"), &workspace.join(".git"));
    let decision = decide(&home, &write_to("cfg/hooks/pre-commit"));
    assert!(is_ask(&decision), "{decision:?}");
}

#[test]
fn a_dangling_link_is_refused_instead_of_judged_by_its_parent() {
    let home = fixture();
    let workspace = home.0.join("workspace");
    link_dir(&workspace.join("dangling"), &home.0.join("outside-missing"));
    for path in ["dangling", "dangling/x.txt"] {
        let decision = decide(&home, &write_to(path));
        assert!(is_deny(&decision), "{path}: {decision:?}");
    }
}

/// A link to a FIFO outside: `is_file` and `is_dir` both say no, so the old walk judged the
/// parent; the no-follow probe sees the link and its real target.
#[cfg(unix)]
#[test]
fn a_link_to_a_fifo_outside_the_workspace_is_refused() {
    let home = fixture();
    let fifo = home.0.join("outside.fifo");
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(status.success());
    std::os::unix::fs::symlink(&fifo, home.0.join("workspace").join("pipe")).unwrap();
    let decision = decide(&home, &write_to("pipe"));
    assert!(is_deny(&decision), "{decision:?}");
}

#[test]
fn lockfile_names_match_exactly_not_with_any_character_for_the_dot() {
    let home = fixture();
    for path in [
        "yarnxlock",
        "package-lockxjson",
        "bun-lockb",
        "pnpm-lockXyaml",
    ] {
        let decision = decide(&home, &write_to(path));
        assert!(is_allowed(&decision), "{path}: {decision:?}");
    }
}

#[test]
fn array_index_keys_print_first_in_ascending_order_like_json_stringify() {
    let args = ToolArgs::parse(r#"{"b":1,"1":2}"#).unwrap();
    assert_eq!(args.to_js_json(), r#"{"1":2,"b":1}"#);
    // Node: JSON.stringify(JSON.parse(raw)). Index keys are canonical decimals below 2^32 - 1.
    let raw =
        r#"{"z":0,"10":1,"2":2,"01":3,"4294967295":4,"4294967294":5,"-1":6,"n":{"b":0,"0":1}}"#;
    assert_eq!(
        ToolArgs::parse(raw).unwrap().to_js_json(),
        r#"{"2":2,"10":1,"4294967294":5,"z":0,"01":3,"4294967295":4,"-1":6,"n":{"0":1,"b":0}}"#
    );
    assert_eq!(
        digest(r#"{"b":1,"1":2}"#, 2, "write"),
        digest(r#"{"1":2,"b":1}"#, 2, "write")
    );
}
