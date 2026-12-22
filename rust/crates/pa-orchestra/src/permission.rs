//! When a conductor stops to ask: merge, push or deploy, and secret files.
//!
//! Proven with Claude Code 2.1.355 against a mock API (`contract/orchestra/subagent-permission.jsonl`):
//! - `--permission-mode default` wins over the `defaultMode` of the settings files, and
//!   `--permission-prompt-tool stdio` then sends every edit and every command the CLI does not know
//!   as read-only to this app, from subagents too (with their `agent_id`).
//! - The `ask` rules cover what the CLI would let through without a request: reading a secret file, and
//!   commands the user's own settings allow. An `ask` rule beats an `allow` rule.
//! - Rules match loosely (`git commit -m "push x"` hits `git * push *`) and miss compound commands, so
//!   [`needs_user`] reads each request again and answers the harmless ones itself.
//!
//! The patterns are a convenience for the user, NOT a security boundary: a command can hide what it
//! does (`cat < .env`, a script that pushes). The user's hooks and deny rules stay active.

use serde_json::Value;

/// Commands the `ask` rules name, for each shell tool.
const COMMAND_RULES: [&str; 15] = [
    "git push *",
    "git * push",
    "git * push *",
    "git merge *",
    "git * merge *",
    "gh pr merge *",
    "*deploy*",
    "vercel *",
    "npm publish *",
    "cargo publish *",
    "docker push *",
    "terraform apply *",
    "kubectl apply *",
    "*.env*",
    "*credentials*",
];
/// File and other rules; `//` starts at the root of any drive.
const OTHER_RULES: [&str; 6] = [
    "Read(//**/.env*)",
    "Edit(//**/.env*)",
    "Read(//**/*credentials*)",
    "Edit(//**/*credentials*)",
    "mcp__github__merge_pull_request",
    "mcp__github__push_files",
];
const SHELL_TOOLS: [&str; 2] = ["Bash", "PowerShell"];

/// Programs that run the text they are given.
const INTERPRETERS: [&str; 18] = [
    "bash",
    "sh",
    "zsh",
    "dash",
    "cmd",
    "powershell",
    "pwsh",
    "eval",
    "wsl",
    "ssh",
    "su",
    "xargs",
    "python",
    "python3",
    "node",
    "bun",
    "perl",
    "ruby",
];
/// Programs whose arguments only name or show things, so "deploy" in them deploys nothing.
const READERS: [&str; 16] = [
    "cat", "ls", "head", "tail", "less", "wc", "grep", "rg", "find", "diff", "echo", "printf",
    "sed", "awk", "git", "test",
];
/// Git options that take the next word as their value.
const GIT_VALUE_OPTIONS: [&str; 5] = ["-C", "-c", "--git-dir", "--work-tree", "--namespace"];
/// How deep commands inside commands are read.
const MAX_DEPTH: usize = 4;

/// `ask` rules for `--settings`.
#[must_use]
pub fn ask_rules() -> Vec<String> {
    let shells = SHELL_TOOLS
        .iter()
        .flat_map(|tool| COMMAND_RULES.map(|rule| format!("{tool}({rule})")));
    shells
        .chain(OTHER_RULES.iter().map(|rule| (*rule).to_owned()))
        .collect()
}

/// Whether a `can_use_tool` request must be answered by the user.
#[must_use]
pub fn needs_user(request: &Value) -> bool {
    if request["requires_user_interaction"] == true {
        return true;
    }
    match request["decision_reason_type"].as_str() {
        None | Some("other" | "subcommandResults" | "workingDir" | "mode") => {}
        Some("rule") if request["decision_reason_rule_source"] == "flagSettings" => {}
        // The user's own rule or hook asks, or something this app does not know.
        Some(_) => return true,
    }
    let input = &request["input"];
    match request["tool_name"].as_str() {
        None => true,
        Some("Bash" | "PowerShell" | "Monitor") => input["command"]
            .as_str()
            .is_none_or(|text| command_asks(text, 0)),
        Some(tool) if tool.starts_with("mcp__") => tool
            .split('_')
            .any(|word| ["merge", "push", "deploy", "publish"].contains(&word)),
        Some("Glob") => input["pattern"].as_str().is_some_and(names_secret) || path_asks(input),
        Some(_) => path_asks(input),
    }
}

fn path_asks(input: &Value) -> bool {
    ["file_path", "notebook_path", "path"]
        .iter()
        .any(|key| input[*key].as_str().is_some_and(names_secret))
}

fn command_asks(text: &str, depth: usize) -> bool {
    // Nested deeper than anyone writes by hand: let the user look.
    depth > MAX_DEPTH
        || segments(text)
            .iter()
            .any(|words| segment_asks(words, depth))
}

fn segment_asks(words: &[String], depth: usize) -> bool {
    let command = words.iter().find(|word| !is_assignment(word));
    let command = command.map_or_default(|word| program(word));
    let nested = |word: &String| {
        let runs_text = INTERPRETERS.contains(&command.as_str()) && word.contains([' ', '(', '\n']);
        (runs_text || word.contains("$(") || word.contains('`')) && command_asks(word, depth + 1)
    };
    words.iter().any(|word| names_secret(word))
        || words.iter().any(nested)
        || (0..words.len()).any(|at| publishes(&program(&words[at]), &words[at + 1..]))
        || (!READERS.contains(&command.as_str()) && words.iter().any(|word| deploys(word)))
}

/// Whether `name rest…` pushes, merges or publishes. Tried at every word, so `env X=1 git push` counts.
fn publishes(name: &str, rest: &[String]) -> bool {
    let has = |wanted: &str| rest.iter().any(|word| word == wanted);
    match name {
        "git" => git_subcommand(rest).is_some_and(|sub| {
            sub == "push" || sub == "merge" || (sub == "subtree" && has("push"))
        }),
        "gh" => has("pr") && has("merge"),
        "npm" | "pnpm" | "yarn" | "bun" | "cargo" => {
            rest.first().is_some_and(|word| word == "publish")
        }
        "docker" => has("push"),
        "terraform" | "kubectl" => has("apply"),
        "vercel" => true,
        _ => false,
    }
}

fn git_subcommand(rest: &[String]) -> Option<&str> {
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        if GIT_VALUE_OPTIONS.contains(&word.as_str()) {
            words.next();
        } else if !word.starts_with('-') {
            return Some(word);
        }
    }
    None
}

/// The lower-case name of the program a word names, without folder and `.exe`.
fn program(word: &str) -> String {
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
    let name = name.to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_owned()
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

fn deploys(word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    word.contains("deploy") && !word.contains(".test.") && !word.contains(".spec.")
}

/// Whether a word names a `.env*` or credentials file.
fn names_secret(word: &str) -> bool {
    word.split(['/', '\\', '=', ':']).any(|part| {
        let part = part.to_ascii_lowercase();
        let (stem, kind) = part
            .trim_start_matches('.')
            .split_once('.')
            .unwrap_or((part.trim_start_matches('.'), ""));
        part.starts_with(".env")
            || (stem == "credentials"
                && ["", "json", "yml", "yaml", "ini", "toml", "db"].contains(&kind))
    })
}

/// The simple commands of a shell text, each as its words without quotes. Good enough to
/// recognize a command, not a shell parser.
fn segments(text: &str) -> Vec<Vec<String>> {
    let mut all = vec![Vec::new()];
    let mut word = String::new();
    let mut quote = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            // A line that goes on: "\" and the newline are no words.
            (None, '\\') if chars.peek() == Some(&'\n') => {
                chars.next();
            }
            (None, ';' | '&' | '|' | '\n' | '(' | ')' | '{' | '}' | '`') => {
                end_word(&mut all, &mut word);
                all.push(Vec::new());
            }
            (None, c) if c.is_whitespace() || c == '<' || c == '>' => end_word(&mut all, &mut word),
            (_, c) => word.push(c),
        }
    }
    end_word(&mut all, &mut word);
    all.retain(|words| !words.is_empty());
    all
}

fn end_word(all: &mut [Vec<String>], word: &mut String) {
    if !word.is_empty()
        && let Some(words) = all.last_mut()
    {
        words.push(std::mem::take(word));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn bash(command: &str) -> bool {
        needs_user(&json!({ "tool_name": "Bash", "input": { "command": command } }))
    }

    #[test]
    fn push_merge_and_deploy_ask_however_they_are_written() {
        for command in [
            "git push",
            "git push origin main",
            "git add . && git push",
            "git add .&&git push",
            "git -C x push",
            "git -C \"a b\" -c k=v push --force",
            "git --git-dir=x push",
            "FOO=1 git push",
            "timeout 5 git push",
            "echo hi; (git push)",
            "echo \"$(git push)\"",
            "echo `git push`",
            "bash -c \"git add . && git push\"",
            "powershell -Command 'git push'",
            "bash <<EOF\ngit push\nEOF",
            "git \\\n push",
            "\"C:/Program Files/Git/bin/git.exe\" push",
            "git merge main",
            "git subtree push -P x y z",
            "gh pr merge 12 --squash",
            "gh -R a/b pr merge 12",
            "npm run deploy:prod",
            "bash scripts/deploy/local.sh",
            "./deploy.sh",
            "npx vercel deploy",
            "vercel --prod",
            "npm publish",
            "docker push x/y",
            "docker compose push",
            "terraform apply",
            "kubectl apply -f x",
        ] {
            assert!(bash(command), "{command}");
        }
    }

    #[test]
    fn everyday_commands_do_not_ask() {
        for command in [
            "ls -la",
            "npm test",
            "cargo test -p x",
            "git status",
            "git add . && git commit -m \"push x\"",
            "git commit -m 'fix deploy; git push later'",
            "git log --grep push",
            "git merge-base HEAD main",
            "git stash list",
            "git fetch && git rebase origin/main",
            "cat docs/deploy.md",
            "grep -rn deploy src",
            "vitest run src/deploy.test.ts",
            "git config credential.helper",
            "gh pr view 3",
            "node -e \"1\"",
            "echo done > c.txt",
            "cat environment.ts",
        ] {
            assert!(!bash(command), "{command}");
        }
    }

    #[test]
    fn secret_files_ask_for_commands_and_file_tools() {
        for command in [
            "cat .env",
            "cat < .env",
            "cat config/.env.local",
            "echo A=1 >> .env",
            "echo A=1 >>.env",
            "cp .env.example .env",
            "cat ~/.claude/.credentials.json",
            "cat ~/.aws/credentials",
            "python -c \"print(open('.env').read())\"",
            "docker run --env-file=.env x",
        ] {
            assert!(bash(command), "{command}");
        }
        for (tool, input) in [
            ("Read", json!({ "file_path": "C:\\work\\x\\.env" })),
            (
                "Write",
                json!({ "file_path": "/x/.env.local", "content": "" }),
            ),
            ("Edit", json!({ "file_path": "credentials.json" })),
            ("Grep", json!({ "pattern": "x", "path": ".env" })),
            ("Glob", json!({ "pattern": "**/.env*" })),
        ] {
            assert!(
                needs_user(&json!({ "tool_name": tool, "input": input })),
                "{tool}"
            );
        }
    }

    #[test]
    fn normal_edits_and_tools_do_not_ask() {
        for (tool, input) in [
            ("Read", json!({ "file_path": "src/environment.ts" })),
            (
                "Write",
                json!({ "file_path": "n.txt", "content": ".env git push" }),
            ),
            ("Edit", json!({ "file_path": "src/credentials.service.ts" })),
            ("WebFetch", json!({ "url": "https://example.com" })),
            ("mcp__github__get_pull_request", json!({})),
        ] {
            assert!(
                !needs_user(&json!({ "tool_name": tool, "input": input })),
                "{tool}"
            );
        }
    }

    #[test]
    fn a_tool_of_another_server_that_merges_or_pushes_asks() {
        for tool in [
            "mcp__github__merge_pull_request",
            "mcp__github__push_files",
            "mcp__x__deploy",
        ] {
            assert!(
                needs_user(&json!({ "tool_name": tool, "input": {} })),
                "{tool}"
            );
        }
    }

    #[test]
    fn a_question_the_users_own_rule_or_hook_raised_is_never_answered_for_them() {
        let with = |kind: &str, source: &str| {
            needs_user(&json!({ "tool_name": "Bash", "input": { "command": "ls" },
                "decision_reason_type": kind, "decision_reason_rule_source": source }))
        };
        assert!(with("rule", "projectSettings"));
        assert!(with("rule", "userSettings"));
        assert!(with("hook", ""));
        assert!(with("somethingNew", ""));
        assert!(!with("rule", "flagSettings"), "our own rule, read again");
        assert!(!with("other", ""));
        assert!(!with("subcommandResults", ""));
    }

    #[test]
    fn a_tool_that_needs_a_person_or_has_no_name_asks() {
        assert!(needs_user(
            &json!({ "tool_name": "ExitPlanMode", "input": {}, "requires_user_interaction": true })
        ));
        assert!(needs_user(&json!({ "input": {} })));
        assert!(
            needs_user(&json!({ "tool_name": "Bash", "input": {} })),
            "no command to read"
        );
    }

    #[test]
    fn the_rules_name_push_and_secret_files() {
        let rules = ask_rules();
        for rule in [
            "Bash(git push *)",
            "Bash(git * push)",
            "PowerShell(git push *)",
            "Read(//**/.env*)",
        ] {
            assert!(rules.iter().any(|r| r == rule), "{rule}");
        }
    }
}
