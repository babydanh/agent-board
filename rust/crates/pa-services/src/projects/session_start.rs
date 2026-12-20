//! Port of `newSession.ts` + `projectSessionWorktree.ts`: a session started from a Project
//! folder, repo or checkout, in that checkout or in a new task-named worktree off `origin/main`.

use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::ledger::process::RunResult;

use super::error::ProjectError;
use super::paths;
use super::replies::text;
use super::runner::{LiveAgent, Runner, SessionPorts};
use super::slug::{agent_name, task_slug};
use super::text::js_trim;
use super::tree::TreeNode;

const GIT_TIMEOUT: Duration = Duration::from_secs(120);
const CLAUDE_START_ARGS: [&str; 1] = ["--dangerously-skip-permissions"];

/// `ProjectSessionProgressMessage['stage']`.
pub(crate) type Report<'a> = &'a (dyn Fn(&'static str) + Send + Sync);

/// The engines `AGENT_ENGINES` launches in herdr tabs and as wrapped CLIs.
const HERDR_ENGINES: [&str; 2] = ["claude", "agy"];
const WRAPPER_ENGINES: [&str; 3] = ["codex", "pi", "thinkrail"];

/// What one start reads: the request's fields.
struct Request<'a> {
    node_id: Option<&'a str>,
    engine: Option<&'a str>,
    shared: bool,
    worktree: Option<&'a str>,
    task: &'a str,
    prompt: &'a str,
}

fn first<'a>(nodes: &'a [TreeNode], id: &str) -> Option<&'a TreeNode> {
    nodes.iter().find(|node| node.text("id") == Some(id))
}

/// `ancestor`: the nearest node of `kind` at or above `node`, by the first node of each parent id.
fn ancestor<'a>(nodes: &'a [TreeNode], node: &'a TreeNode, kind: &str) -> Option<&'a TreeNode> {
    let mut current = node;
    for _ in 0..=nodes.len() {
        if current.text("kind") == Some(kind) {
            return Some(current);
        }
        current = first(nodes, current.text("parentId")?)?;
    }
    None
}

fn find_folder<'a>(
    nodes: &'a [TreeNode],
    node: &'a TreeNode,
) -> Result<&'a TreeNode, ProjectError> {
    if node.text("kind") == Some("folder") {
        return node
            .text("path")
            .map(|_| node)
            .ok_or_else(|| ProjectError::user("Không tìm thấy đường dẫn thư mục Project."));
    }
    ancestor(nodes, node, "folder")
        .filter(|folder| folder.text("path").is_some())
        .ok_or_else(|| ProjectError::user("Không tìm thấy thư mục Project."))
}

/// The main checkouts of `Project_QuanLyGiaiDau`, which no session may share.
fn is_protected_main_repo(checkout: &str) -> bool {
    let normalized = paths::resolve(checkout).replace('\\', "/").to_lowercase();
    let Some((parent, last)) = normalized.rsplit_once('/') else {
        return false;
    };
    let protected = [
        "/duancanhan/project_quanlygiaidau",
        "/duancanhan/project_quanlygiaiđau",
    ]
    .iter()
    .any(|suffix| parent.ends_with(suffix));
    protected && !last.is_empty() && !normalized.contains("/.worktrees/")
}

/// `isInsideRepo`: `checkout` is `repo` or under it (slashes and case folded).
pub(crate) fn is_inside_repo(checkout: &str, repo: &str) -> bool {
    let key = |path: &str| path.replace('\\', "/").trim_end_matches('/').to_lowercase();
    let (path, root) = (key(checkout), key(repo));
    path == root || path.starts_with(&format!("{root}/"))
}

/// Where the session runs and what it is: its repo (or folder) path and shared checkout.
struct Place {
    folder_id: String,
    folder_path: String,
    repo_path: String,
    shared_checkout: Option<String>,
}

fn place(nodes: &[TreeNode], request: &Request<'_>) -> Result<Place, ProjectError> {
    let node = request
        .node_id
        .and_then(|id| first(nodes, id))
        .ok_or_else(|| ProjectError::user("Không tìm thấy thư mục hoặc repo đã chọn."))?;
    let folder = find_folder(nodes, node)?;
    let folder_id = folder.text("id").unwrap_or_default();
    let folder_path = folder.text("path").unwrap_or_default();
    let repos: Vec<&TreeNode> = nodes
        .iter()
        .filter(|c| c.text("kind") == Some("repository") && c.text("parentId") == Some(folder_id))
        .collect();
    let repo = ancestor(nodes, node, "repository");
    let selected = repo.or(if repos.len() == 1 {
        Some(repos[0])
    } else {
        None
    });
    if selected.is_none() && repos.len() > 1 {
        return Err(ProjectError::user(
            "Thư mục có nhiều repo. Hãy chọn repo cần mở phiên.",
        ));
    }
    // A folder that is not a git repo still hosts a plain omp chat, run right in the folder.
    if selected.is_none() {
        if request.engine != Some("omp") {
            return Err(ProjectError::user(
                "Thư mục này không phải repo git: các CLI ngoài omp cần repo. Hãy chọn OMP.",
            ));
        }
        if !request.shared {
            return Err(ProjectError::user(
                "Thư mục này không phải repo git nên không tạo được worktree. Hãy chọn \"Dùng chung thư mục này\".",
            ));
        }
    }
    let repo_path = match selected {
        None => folder_path,
        Some(repo) => repo
            .text("path")
            .ok_or_else(|| ProjectError::user("Đường dẫn repo không hợp lệ."))?,
    };
    let shared_checkout = if node.text("kind") == Some("checkout") {
        node.text("path")
    } else {
        Some(repo_path)
    };
    Ok(Place {
        folder_id: folder_id.to_owned(),
        folder_path: folder_path.to_owned(),
        repo_path: repo_path.to_owned(),
        shared_checkout: shared_checkout.map(str::to_owned),
    })
}

/// The request's task name, checked before the tree is read.
pub(crate) fn task_name(msg: &Value) -> Result<&str, ProjectError> {
    let task =
        text(msg, "taskName").ok_or_else(|| ProjectError::plain("taskName is not a string"))?;
    if js_trim(task).is_empty() {
        return Err(ProjectError::user("Hãy nhập tên việc."));
    }
    Ok(task)
}

/// `startProjectSession`: the reply without its request id.
pub(crate) async fn start_session(
    msg: &Value,
    nodes: &[TreeNode],
    runner: &dyn Runner,
    ports: &dyn SessionPorts,
    report: Report<'_>,
) -> Result<Value, ProjectError> {
    let task = task_name(msg)?;
    let request = Request {
        node_id: text(msg, "nodeId"),
        engine: text(msg, "engine"),
        shared: text(msg, "worktree") == Some("shared"),
        worktree: text(msg, "worktree"),
        task,
        prompt: text(msg, "initialPrompt").unwrap_or_default(),
    };
    let place = place(nodes, &request)?;
    if request.shared
        && place
            .shared_checkout
            .as_deref()
            .is_some_and(is_protected_main_repo)
    {
        return Err(ProjectError::user(
            "Không thể dùng chung thư mục chính của Project_QuanLyGiaiDau. Hãy tạo worktree riêng.",
        ));
    }
    let name = request
        .engine
        .filter(|engine| *engine != "omp")
        .map(|engine| agent_name(engine, task));
    let home = if request.shared {
        place.shared_checkout.clone()
    } else {
        Some(format!("{}.worktrees", place.repo_path))
    };
    let same = |agent: Option<LiveAgent>| same_session(agent, home.as_deref(), request.shared);
    if let Some(running) = name
        .as_deref()
        .and_then(|name| same(ports.find_agent(name)))
    {
        return Ok(opened(&running.pane_id, &running.cwd));
    }
    if request.worktree == Some("separate") {
        report("worktree");
    }
    let checkout = match (request.shared, place.shared_checkout.as_deref()) {
        (true, Some(shared)) => shared.to_owned(),
        (true, None) => return Err(ProjectError::user("Đường dẫn checkout không hợp lệ.")),
        (false, _) => create_worktree(runner, &place.repo_path, task).await?,
    };
    if request.worktree == Some("separate") {
        run_prepare(runner, ports, &place.folder_id, &checkout, report).await?;
    }
    report("launch");
    let launched = launch(
        ports,
        &request,
        &place.folder_path,
        &checkout,
        name.as_deref(),
    )
    .await;
    match launched {
        Ok(session_id) => Ok(opened(&session_id, &checkout)),
        Err(message) => {
            let taken = name.is_some() && message.contains("agent_name_taken");
            // Two starts of one session raced past the check above: the other one won, open it.
            if let Some(winner) = name
                .as_deref()
                .filter(|_| taken)
                .and_then(|name| same(ports.find_agent(name)))
            {
                return Ok(opened(&winner.pane_id, &winner.cwd));
            }
            if taken {
                return Err(ProjectError::User(format!(
                    "Tên phiên {} đang được một agent ở thư mục khác dùng. Hãy đặt \"Tên việc\" khác trong Tuỳ chọn thêm.",
                    name.unwrap_or_default()
                )));
            }
            Err(ProjectError::User(message))
        }
    }
}

/// A live agent under the session's name, running where this start would run: the same start
/// asked twice (the dialog reopened while the first start was on its way).
fn same_session(agent: Option<LiveAgent>, home: Option<&str>, shared: bool) -> Option<LiveAgent> {
    let agent = agent?;
    let home = home?;
    let inside = is_inside_repo(&agent.cwd, home) && (!shared || is_inside_repo(home, &agent.cwd));
    inside.then_some(agent)
}

fn opened(session_id: &str, checkout: &str) -> Value {
    json!({ "type": "projectSessionStartResult", "ok": true, "sessionId": session_id, "checkout": checkout })
}

/// The folder's effective `worktreePrepare`, run in the new worktree; a failure stops the start.
async fn run_prepare(
    runner: &dyn Runner,
    ports: &dyn SessionPorts,
    folder_id: &str,
    checkout: &str,
    report: Report<'_>,
) -> Result<(), ProjectError> {
    let Some(script) = ports.prepare_script(folder_id).await? else {
        return Ok(());
    };
    report("setup");
    let (argv, timeout) = prepare_argv(&script);
    let (code, stderr) = if argv.is_empty() {
        (1, "Lệnh chuẩn bị worktree đang trống.".to_owned())
    } else {
        let result = runner.run(&argv, checkout, timeout).await;
        (result.code.unwrap_or(1), result.stderr)
    };
    if code == 0 {
        return Ok(());
    }
    let detail = match js_trim(&stderr) {
        "" => format!("mã {code}"),
        text => text.to_owned(),
    };
    Err(ProjectError::User(format!(
        "Script chuẩn bị worktree thất bại: {detail}"
    )))
}

/// A checked `worktreePrepare`'s argv and timeout.
pub(crate) fn prepare_argv(script: &Value) -> (Vec<String>, Duration) {
    let argv = script
        .get("argv")
        .and_then(Value::as_array)
        .map_or_default(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        });
    let millis = script
        .get("timeoutMs")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked: 1 s to 10 min"
    )]
    let timeout = Duration::from_millis(millis.max(0.0) as u64);
    (argv, timeout)
}

/// Opens the session: a board chat for omp, a herdr tab otherwise; the error's text on failure.
async fn launch(
    ports: &dyn SessionPorts,
    request: &Request<'_>,
    folder: &str,
    checkout: &str,
    name: Option<&str>,
) -> Result<String, String> {
    let engine = request.engine.unwrap_or_default();
    let name = name.map_or_else(|| agent_name(engine, request.task), str::to_owned);
    let mut input = Map::new();
    input.insert("cwd".to_owned(), json!(checkout));
    if engine == "omp" {
        return ports
            .open_chat(folder, checkout, request.prompt)
            .await
            .map_err(|error| error.to_string());
    }
    let prompt = js_trim(request.prompt);
    if WRAPPER_ENGINES.contains(&engine) {
        input.insert("name".to_owned(), json!(name));
        input.insert("command".to_owned(), json!(cli_command(engine)));
        if !prompt.is_empty() {
            input.insert("prompt".to_owned(), json!(prompt));
        }
        return ports.start_cli(Value::Object(input)).await;
    }
    if !HERDR_ENGINES.contains(&engine) {
        return Err("Không hỗ trợ CLI đã chọn.".to_owned());
    }
    input.insert("kind".to_owned(), json!(engine));
    input.insert("name".to_owned(), json!(name));
    if engine == "claude" {
        input.insert("args".to_owned(), json!(CLAUDE_START_ARGS));
    }
    if !prompt.is_empty() {
        input.insert("prompt".to_owned(), json!(prompt));
    }
    ports.start_agent(Value::Object(input)).await
}

/// `path.join(os.homedir(), '.local', 'bin', kind + '.cmd')`.
fn cli_command(engine: &str) -> String {
    let home = std::env::home_dir().unwrap_or_default();
    home.join(".local")
        .join("bin")
        .join(format!("{engine}.cmd"))
        .to_string_lossy()
        .into_owned()
}

async fn run_git(runner: &dyn Runner, args: &[&str], cwd: &str) -> RunResult {
    let mut command = vec!["git".to_owned()];
    command.extend(args.iter().map(|arg| (*arg).to_owned()));
    runner.run(&command, cwd, GIT_TIMEOUT).await
}

fn failure_text(result: &RunResult) -> String {
    match (js_trim(&result.stderr), js_trim(&result.stdout)) {
        ("", "") => format!("mã {}", result.code.unwrap_or(1)),
        ("", stdout) => stdout.to_owned(),
        (stderr, _) => stderr.to_owned(),
    }
}

async fn exists(path: &str) -> bool {
    tokio::fs::metadata(path).await.is_ok()
}

async fn branch_exists(runner: &dyn Runner, repo: &str, branch: &str) -> bool {
    let reference = format!("refs/heads/{branch}");
    let result = run_git(
        runner,
        &["show-ref", "--verify", "--quiet", &reference],
        repo,
    )
    .await;
    result.code == Some(0)
}

/// `createProjectSessionWorktree`: a task-named worktree off the latest `origin/main`, beside the
/// repo in `<repo>.worktrees`; the main checkout is never touched. Its path.
pub(crate) async fn create_worktree(
    runner: &dyn Runner,
    repo: &str,
    task: &str,
) -> Result<String, ProjectError> {
    let folder = paths::join(
        &paths::dirname(repo),
        &format!("{}.worktrees", paths::basename(repo)),
    );
    tokio::fs::create_dir_all(&folder).await?;
    let fetched = run_git(runner, &["fetch", "origin"], repo).await;
    if fetched.code != Some(0) {
        let reason = failure_text(&fetched);
        return Err(ProjectError::User(format!(
            "Không tải được origin/main: {reason}"
        )));
    }
    let slug = task_slug(task);
    for suffix in 1..10_000 {
        let name = if suffix == 1 {
            slug.clone()
        } else {
            format!("{slug}-{suffix}")
        };
        let checkout = paths::join(&folder, &name);
        let branch = format!("project/{name}");
        if exists(&checkout).await || branch_exists(runner, repo, &branch).await {
            continue;
        }
        let args = ["worktree", "add", "-b", &branch, &checkout, "origin/main"];
        let added = run_git(runner, &args, repo).await;
        if added.code == Some(0) {
            return Ok(checkout);
        }
        let failed = || {
            ProjectError::User(format!(
                "Không tạo được worktree: {}",
                worktree_failure(&added)
            ))
        };
        if exists(&checkout).await || !branch_exists(runner, repo, &branch).await {
            return Err(failed());
        }
    }
    Err(ProjectError::user(
        "Không tìm được tên worktree chưa bị trùng.",
    ))
}

/// `added.stderr.trim() || added.stdout.trim()`.
fn worktree_failure(result: &RunResult) -> String {
    match js_trim(&result.stderr) {
        "" => js_trim(&result.stdout).to_owned(),
        stderr => stderr.to_owned(),
    }
}
