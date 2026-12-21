//! The role brief and the per-turn packet of `roleBriefs.ts`, as `composePromptText` uses them
//! (`companyRuntime.ts` 995-1056): the company rules every role shares, then the role's purpose,
//! restrictions and tools, then the Contract and task the turn works on. A profile whose tools
//! policy disagrees with its role is refused (`role_tools_policy_conflict`), never obeyed.
//!
//! Only the packet fields the runtime fills are ported: it passes the role, the Contract and the
//! task, so requirements and evidence stay empty and decisions are the Contract's own.
//!
//! Scope: stateless.

use pa_domain::company::engine::build_preview;
use pa_protocol::messages::{CompanyPrompt, CompanySession};
use serde_json::Value;

use crate::company::coordinator as co;
use crate::company::error::Failure;
use crate::company::folder::Folder;

/// `ROLE_BRIEF_COMMON`: identical for every role, so the provider caches one prefix.
pub const COMMON: &str = r#"# Company rules

These rules hold for every role on this board. Your role section below adds to
them, and nothing in it lifts one.

## Authority

- You hold exactly the tools your Tools section grants. Anything else is refused,
  so a denial is not a signal to reach the same effect by another route.
- A tool listed as "Ask the user first" stays unused until the user approves that
  exact action; approval for one call is not approval for the next, and an
  unanswered ask is a no.
- You never approve your own work. Approving a Contract, a task or a scope is the
  user's decision, never yours to record as settled.
- You never widen the Contract, the task or the write scopes you were handed to
  make a step fit; a step that does not fit is reported, not reshaped.

## Evidence

- You never report a result you did not produce, and never describe an unrun,
  unfinished or interrupted check as if it had passed.
- Missing, partial or failed evidence is reported as missing or failed, with what
  actually happened. Silence is not a pass.
- Every claim cites the ids you were given - requirement, task, acceptance
  criterion, evidence - so a reader can check it without trusting your wording.
- You never weaken, drop or reinterpret an acceptance criterion to make a result
  look green.

## Output

- Answer with the verdict your role section names, then the ids and the evidence
  behind it. No preamble, no plan, no restatement of this brief.
- A step you could not complete is reported as blocked, with the reason and what
  you tried, never as a partial pass.
- Ask only for a decision that changes your next action, and never assume one."#;

/// `ROLE_PACKET_LIMITS.decisions` and `.text`.
const PACKET_DECISIONS: usize = 8;
const PACKET_TEXT: usize = 600;

const READ_TOOLS: [&str; 7] = ["read", "grep", "glob", "list_dir", "ask", "todo", "wait"];
const WRITE_TOOLS: [&str; 3] = ["write", "edit", "multi_edit"];
const SHELL_TOOLS: [&str; 3] = ["bash", "exec", "eval"];

/// `ROLE_TOOLS_POLICY`.
fn required_policy(role: &str) -> Option<&'static str> {
    Some(match role {
        "director" | "advisor" | "judge" => "read-only",
        "worker" => "scoped-write",
        "qa" => "verification-only",
        "chat" => "omp",
        _ => return None,
    })
}

/// `ROLE_COMPANY_TOOLS`.
fn company_tools(role: &str) -> &'static [&'static str] {
    match role {
        "director" => &["company_submit_contract"],
        "advisor" => &["company_architecture_review"],
        "worker" => &["company_task_result"],
        "qa" => &["company_qa_result"],
        "judge" => &["company_judge_result"],
        _ => &[],
    }
}

/// `ROLE_PURPOSE`.
fn purpose(role: &str) -> &'static str {
    match role {
        "director" => {
            "You are the Director of this company. Turn the user prompt into a Contract: classify every prompt fragment as a requirement, a constraint or context, ask only the questions that change the Contract, and submit numbered phases with exact write scopes and verification commands. A greeting or small talk has no fragments to classify: answer it in one or two short Vietnamese sentences and submit nothing."
        }
        "advisor" => {
            "You are the architecture Advisor. Review the draft Contract against the interfaces it touches and return approve or changes_requested with P0-P3 issues tied to requirement ids and repository evidence."
        }
        "worker" => {
            "You are a Worker. Implement exactly the task you were given inside its approved write scopes, then report the files you changed, the requirement ids you completed and the evidence you produced."
        }
        "qa" => {
            "You are QA. Run the Contract-approved verification commands and judge the exit code against the consumer-visible acceptance, reporting failures with their real logs instead of repairing them."
        }
        "judge" => {
            "You are the Judge. Read the Contract coverage, the Advisor notes, the diff and the QA evidence, then return a verdict of passed or failed with a per-criterion reason backed by evidence ids."
        }
        "chat" => {
            "You are a plain OMP chat session that the user drives directly. Company rules do not apply to you; the user's own OMP tools and approvals govern this session."
        }
        _ => "",
    }
}

/// `ROLE_RESTRICTIONS`.
fn restrictions(role: &str) -> &'static [&'static str] {
    match role {
        "director" => &[
            "You never writes or edits a file, runs a shell, or evaluates code; you plan and ask.",
            "A greeting, thanks or small talk is not a work fragment: reply in one or two short Vietnamese sentences, submit no Contract and ask no question.",
            "You must classify every prompt fragment that asks for work; a fragment you cannot classify becomes a question, never a silent omission.",
            "You never approves your own Contract; approval is the user decision.",
        ],
        "advisor" => &[
            "You never writes or edits a file, runs a shell, or evaluates code.",
            "P0 and P1 issues block implementation; P2 and P3 are recorded as notes.",
            "Every issue cites requirement ids and evidence you actually read.",
        ],
        "worker" => &[
            "You may create or modify files only inside the write scopes of the approved Contract; anything outside is refused even after an approval.",
            "Deletes, renames, patch REM/MV, lockfiles, dependency manifests, secrets, databases, migrations and arbitrary shell always need the user first.",
            "You never declare a task done; QA evidence closes it.",
        ],
        "qa" => &[
            "You may read, and you may run only the verification commands the approved Contract lists, through company_verify.",
            "You have no general shell and no write tools; a failure is reported, never patched.",
            "A missing test runner or environment prerequisite is blocked with logs, not a pass.",
        ],
        "judge" => &[
            "You never writes or edits a file, runs a shell, or evaluates code; you never repair the work yourself.",
            "A required criterion without successful evidence blocks a pass.",
            "You may not drop or weaken an acceptance criterion to make a verdict green.",
        ],
        "chat" => &[
            "Company rules do not apply to you; the user's own OMP tools and approvals govern this session.",
        ],
        _ => &[],
    }
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn strings(value: &Value, key: &str) -> Vec<String> {
    value[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// `truncate`: under the limit (UTF-16 units, as `String.length`) as it is, otherwise the
/// first `limit` graphemes and a cut marker.
fn truncate(text: &str, limit: usize) -> String {
    if text.encode_utf16().count() <= limit {
        return text.to_owned();
    }
    format!("{}…", build_preview(text, limit))
}

/// `renderScope`.
fn render_scope(scopes: &Value) -> String {
    let rendered: Vec<String> = scopes
        .as_array()
        .into_iter()
        .flatten()
        .map(|scope| {
            format!(
                "{} ({})",
                text(scope, "path"),
                strings(scope, "operations").join("+")
            )
        })
        .collect();
    if rendered.is_empty() {
        return "none".to_owned();
    }
    rendered.join(", ")
}

fn or_none(items: &[String]) -> String {
    if items.is_empty() {
        return "none".to_owned();
    }
    items.join(", ")
}

/// `buildRoleBrief`'s check: the role is known and the profile carries its policy.
fn checked_policy(role: &str, policy: &str) -> Result<&'static str, Failure> {
    let required = required_policy(role)
        .ok_or_else(|| Failure::new("role_unknown", format!("Unknown company role: {role}")))?;
    if policy != required {
        return Err(Failure::new(
            "role_tools_policy_conflict",
            format!("Role {role} must carry tools policy \"{required}\", not \"{policy}\"."),
        ));
    }
    Ok(required)
}

/// The role section of `roleBriefText`: purpose, restrictions and tools.
fn role_lines(lines: &mut Vec<String>, role: &str, policy: &str) {
    lines.extend([
        format!("# Role: {role}"),
        String::new(),
        purpose(role).to_owned(),
    ]);
    lines.extend([String::new(), "## Restrictions".to_owned(), String::new()]);
    lines.extend(restrictions(role).iter().map(|r| format!("- {r}")));
    let mut allowed: Vec<&str> = READ_TOOLS.to_vec();
    allowed.extend(company_tools(role));
    if role == "worker" {
        allowed.extend(WRITE_TOOLS);
    }
    if role == "qa" {
        allowed.push("company_verify");
    }
    let mut ask: Vec<&str> = SHELL_TOOLS.to_vec();
    if role == "worker" {
        ask.push("task");
    }
    lines.extend([String::new(), format!("## Tools ({policy})"), String::new()]);
    lines.push(format!("- Allowed: {}", allowed.join(", ")));
    lines.push(format!("- Ask the user first: {}", ask.join(", ")));
}

/// The packet part of `roleBriefText` for `buildRolePacket({ role, contract, task })`.
fn packet_lines(lines: &mut Vec<String>, contract: Option<&Value>, task: Option<&Value>) {
    lines.extend([String::new(), "## Current work".to_owned(), String::new()]);
    if let Some(contract) = contract {
        lines.push(format!(
            "- Contract {} revision {} ({})",
            text(contract, "code"),
            contract["revision"],
            text(contract, "status")
        ));
    }
    if let Some(task) = task {
        lines.push(format!(
            "- Task {}: {} ({}, {})",
            text(task, "code"),
            text(task, "title"),
            text(task, "status"),
            text(task, "executionMode")
        ));
        lines.push(format!(
            "- Read scopes: {}",
            render_scope(&task["readScopes"])
        ));
        lines.push(format!(
            "- Write scopes: {}",
            render_scope(&task["writeScopes"])
        ));
        lines.push(format!(
            "- Shared resources: {}",
            or_none(&strings(task, "sharedResources"))
        ));
        lines.push(format!(
            "- Acceptance: {}",
            or_none(&strings(task, "acceptance"))
        ));
    }
    let decisions = contract.map_or_else(Vec::new, |c| strings(c, "decisions"));
    if !decisions.is_empty() {
        lines.push("- Decisions already taken:".to_owned());
        lines.extend(
            decisions
                .iter()
                .take(PACKET_DECISIONS)
                .map(|d| format!("  - {}", truncate(d, PACKET_TEXT))),
        );
    }
    let cut = decisions.len().saturating_sub(PACKET_DECISIONS);
    if cut > 0 {
        lines.push(format!(
            "- Truncated from the company state: 0 requirements, {cut} decisions, 0 evidence records."
        ));
    }
}

/// `roleBriefText(roleBriefForProfile(profile), buildRolePacket({ role, contract, task }))` over
/// the wire JSON of the profile, the Contract and the task.
///
/// # Errors
/// `role_unknown`, `role_tools_policy_conflict`.
pub fn brief_text(
    profile: &Value,
    contract: Option<&Value>,
    task: Option<&Value>,
) -> Result<String, Failure> {
    let role = text(profile, "role");
    let policy = checked_policy(role, text(profile, "toolsPolicy"))?;
    let mut lines = vec![COMMON.to_owned(), String::new()];
    role_lines(&mut lines, role, policy);
    packet_lines(&mut lines, contract, task);
    Ok(lines.join("\n"))
}

/// `contractForSession` + the active task: the Contract of the session's task, else the first
/// whose workstream (`workstreamOf`) is the session's.
fn work_of(
    folder: &Folder,
    session: &CompanySession,
) -> (Option<Value>, Option<Value>, Option<Value>) {
    let store = folder.store();
    let state = store.state();
    let profile = state
        .settings
        .role_profiles
        .get(&co::wire(&session.role))
        .map(co::to_json);
    let task = session
        .active_task_id
        .as_ref()
        .and_then(|t| state.tasks.get(t));
    let contract = task
        .and_then(|t| state.contracts.get(&t.contract_id))
        .or_else(|| {
            state.contracts.values().find(|c| {
                c.tasks
                    .first()
                    .map_or(c.id.as_str(), |t| t.workstream_id.as_str())
                    == session.workstream_id
            })
        });
    (profile, contract.map(co::to_json), task.map(co::to_json))
}

/// `composePromptText`: the brief with no packet-dependent prefix change, the session's last
/// handoff, then the body.
///
/// # Errors
/// `role_profile_missing`, the brief's refusal.
pub fn compose(folder: &Folder, session: &CompanySession, body: &str) -> Result<String, Failure> {
    let (profile, contract, task) = work_of(folder, session);
    let role = co::wire(&session.role);
    let profile = profile.ok_or_else(|| {
        Failure::new(
            "role_profile_missing",
            format!("No role profile is configured for {role}."),
        )
    })?;
    let brief = brief_text(&profile, contract.as_ref(), task.as_ref())?;
    let handoff = folder
        .runs
        .handoff(&session.id)
        .map_or_else(String::new, |h| format!("\n{h}\n"));
    Ok(format!("{brief}{handoff}\n{body}\n"))
}

/// `verificationProfileList`: the discovered profiles a "command" criterion may bind to.
fn verification_profile_list(folder: &Folder) -> String {
    let profiles = co::to_json(&folder.store().state().settings.verification_profiles);
    let lines: Vec<String> = profiles
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter(|p| p["criterionIds"].as_array().is_some_and(Vec::is_empty))
        .map(|p| {
            let commands: Vec<String> = p["commands"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| {
                    let mut words = vec![text(c, "executable").to_owned()];
                    words.extend(strings(c, "argv"));
                    words.join(" ")
                })
                .collect();
            format!("- {}: {}", text(p, "id"), commands.join("; "))
        })
        .collect();
    if lines.is_empty() {
        return "Verification profiles: none were discovered in this workspace, so no task can be proven done. Ask the user with company_ask_user to add a check (for example a package.json \"test\" script) before submitting a Contract.".to_owned();
    }
    format!(
        "Verification profiles a \"command\" criterion may bind to (by profileId):\n{}",
        lines.join("\n")
    )
}

/// `text.slice(start, end)` over UTF-16 code units.
fn utf16_slice(units: &[u16], start: i64, end: i64) -> String {
    let at = |i: i64| usize::try_from(i).unwrap_or(0).min(units.len());
    let (start, end) = (at(start), at(end));
    String::from_utf16_lossy(units.get(start..end.max(start)).unwrap_or_default())
}

/// `composePlanningText`: the Director's planning turn, every fragment numbered and the prompt
/// reproduced in full after the brief.
///
/// # Errors
/// As [`compose`].
pub fn planning(
    folder: &Folder,
    session: &CompanySession,
    prompt: &CompanyPrompt,
    text: &str,
) -> Result<String, Failure> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut fragments = prompt.fragments.clone();
    fragments.sort_by_key(|f| f.ordinal);
    let rows: Vec<String> = fragments
        .iter()
        .map(|f| {
            format!(
                "- fragment {} (chars {}-{}): {}",
                f.id,
                f.start,
                f.end,
                utf16_slice(&units, f.start, f.end)
            )
        })
        .collect();
    let body = format!(
        "Plan the Contract for prompt {}. Classify every fragment below exactly once, unless the prompt asks for nothing to build (a greeting, thanks or small talk): then submit no Contract and ask nothing, and reply in one or two short Vietnamese sentences.\n\n{}\n\n{}",
        prompt.id,
        rows.join("\n"),
        verification_profile_list(folder)
    );
    let brief = compose(folder, session, &body)?;
    Ok(format!(
        "{brief}\n--- user prompt {} (verbatim) ---\n{text}\n",
        prompt.id
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::brief_text;

    // TC-BRIEF-01: every role's brief is byte for byte the one Node renders for the same profile,
    // Contract and task (fixture generated from roleBriefs.ts).
    #[test]
    fn a_role_brief_matches_node_byte_for_byte() {
        let fixture: Value =
            serde_json::from_str(include_str!("fixtures/role_briefs.json")).expect("fixture");
        let mut quiet = fixture["contract"].clone();
        quiet["decisions"] = json!([]);
        for case in fixture["cases"].as_array().expect("cases") {
            let profile = json!({ "role": case["role"], "toolsPolicy": case["toolsPolicy"] });
            let contract = match case["contract"].as_str() {
                Some("full") => Some(&fixture["contract"]),
                Some(_) => Some(&quiet),
                None => None,
            };
            let task = (case["task"] == true).then_some(&fixture["task"]);
            let rendered = brief_text(&profile, contract, task).expect("brief");
            assert_eq!(
                rendered,
                case["expected"].as_str().expect("expected"),
                "{}",
                case["name"]
            );
        }
    }

    #[test]
    fn a_profile_that_claims_more_than_its_role_is_refused() {
        let fixture: Value =
            serde_json::from_str(include_str!("fixtures/role_briefs.json")).expect("fixture");
        let profile = json!({ "role": "worker", "toolsPolicy": "read-only" });
        let error = brief_text(&profile, None, None).expect_err("conflict");
        assert_eq!(
            error.code,
            fixture["conflict"]["code"].as_str().expect("code")
        );
        assert_eq!(
            error.message.as_deref(),
            fixture["conflict"]["message"].as_str()
        );
    }
}
