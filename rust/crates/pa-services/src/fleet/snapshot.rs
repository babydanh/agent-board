//! `fleetSnapshot.ts`, `askWatch.ts` and `promptWatch.ts`: the board's view of the hub's
//! answer, the file overlaps between lanes, and the cached peeks that mark cloud sessions.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use serde_json::{Map, Value, json};

use super::cloud::CloudControl;
use super::consts::{
    ASK_CACHE, ASK_MIN_IDLE_S, HUB_TASK_LIMIT, PROMPT_CACHE, STALE_AFTER_MS, is_lavish_key,
    is_session, is_task_slug,
};
use crate::library::jsre::locale_compare;

const ENGINES: [&str; 6] = ["omp", "claude", "agy", "codex", "pi", "thinkrail"];
const LOCAL_REPORTER_PREFIX: &str = "local-";

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn items(value: &Value, key: &str) -> Vec<Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

pub(crate) fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub(crate) fn number(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

/// JS `${n}` for a JSON number.
fn num_str(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e21 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

/// A JSON number as JS writes it: whole numbers without a fraction.
pub(crate) fn js_num(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < 9_007_199_254_740_992.0 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "whole and within the safe integer range"
        )]
        return Value::from(value as i64);
    }
    Value::from(value)
}

/// `agentEngineForKind`.
pub(crate) fn engine_for_kind(kind: Option<&str>) -> Option<&'static str> {
    let normalized = kind?.to_lowercase();
    if normalized == "main" || normalized == "sub" {
        return Some("omp");
    }
    let word = normalized
        .split(|c: char| !c.is_ascii_lowercase() && !c.is_ascii_digit())
        .next()
        .unwrap_or_default();
    ENGINES
        .into_iter()
        .find(|engine| *engine == normalized || *engine == word)
}

/// `agentEngineForCommand`.
pub(crate) fn engine_for_command(command: Option<&str>) -> Option<&'static str> {
    let name = command?
        .trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let name = name
        .strip_suffix(".cmd")
        .or_else(|| name.strip_suffix(".exe"))
        .unwrap_or(&name);
    ENGINES.into_iter().find(|engine| *engine == name)
}

/// `splitLocalReporters`: `local-…` machines count for overlaps only.
pub(crate) fn split_local_reporters(response: &Value) -> (Value, Vec<Value>) {
    let (reporters, cloud): (Vec<Value>, Vec<Value>) = items(response, "machines")
        .into_iter()
        .partition(|machine| text(machine, "agent_id").starts_with(LOCAL_REPORTER_PREFIX));
    let mut cloud_response = response.clone();
    cloud_response["machines"] = Value::Array(cloud);
    (cloud_response, reporters)
}

fn state_of(received_at: f64, now: f64) -> &'static str {
    if now - received_at > STALE_AFTER_MS {
        "stale"
    } else {
        "online"
    }
}

fn repository_name(path: &str) -> String {
    let slashed = path.trim().replace('\\', "/");
    let trimmed = slashed.trim_end_matches('/');
    let parts: Vec<&str> = trimmed.split('/').filter(|part| !part.is_empty()).collect();
    let parent = parts
        .len()
        .checked_sub(2)
        .and_then(|at| parts.get(at))
        .copied();
    if parent.is_some_and(|parent| parent.to_lowercase() == ".worktrees") && parts.len() >= 3 {
        return parts[parts.len() - 3].to_owned();
    }
    if let Some(parent) = parent.filter(|parent| parent.to_lowercase().ends_with(".worktrees")) {
        return parent[..parent.len() - ".worktrees".len()].to_owned();
    }
    let name = parts.last().copied().unwrap_or_default();
    if name.to_lowercase().ends_with(".worktrees") {
        name[..name.len() - ".worktrees".len()].to_owned()
    } else {
        name.to_owned()
    }
}

pub(crate) fn hub_repo_name(repo: &Value) -> String {
    match repo.get("repo").and_then(Value::as_str) {
        Some(name) if !name.is_empty() => name.to_owned(),
        _ => repository_name(text(repo, "path")),
    }
}

fn repo_identity(repo: &Value) -> String {
    match repo.get("github_repo").and_then(Value::as_str) {
        Some(identity) if !identity.is_empty() => identity.to_lowercase(),
        _ => hub_repo_name(repo).to_lowercase(),
    }
}

fn normalize_relative(path: &str) -> String {
    let mut out = path.trim().replace('\\', "/");
    while out.contains("//") {
        out = out.replace("//", "/");
    }
    let mut rest = out.as_str();
    while let Some(stripped) = rest.strip_prefix("./") {
        rest = stripped;
    }
    rest.to_owned()
}

type Ranges = Vec<(f64, f64)>;

fn ranges_of(value: Option<&Value>) -> Ranges {
    value.and_then(Value::as_array).map_or_default(|list| {
        list.iter()
            .filter_map(|pair| Some((pair.get(0)?.as_f64()?, pair.get(1)?.as_f64()?)))
            .collect()
    })
}

fn intersect(a: &Ranges, b: &Ranges) -> bool {
    a.iter()
        .any(|(s1, e1)| b.iter().any(|(s2, e2)| s1 <= e2 && s2 <= e1))
}

#[expect(clippy::float_cmp, reason = "JS ===, as formatRanges")]
fn format_ranges(ranges: &Ranges) -> String {
    ranges
        .iter()
        .map(|(s, e)| {
            if s == e {
                num_str(*s)
            } else {
                format!("{}–{}", num_str(*s), num_str(*e))
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

struct Entry {
    repo: String,
    identity: String,
    path: String,
    /// Machine and its line ranges (`None`: the file only), in first-touch order.
    touches: Vec<(String, Option<Ranges>)>,
    aliases: HashSet<String>,
    bases: HashMap<String, HashSet<String>>,
    local: bool,
}

/// Entries by key, in insertion order (a JS `Map`).
#[derive(Default)]
struct Entries {
    order: Vec<String>,
    by_key: HashMap<String, Entry>,
}

impl Entries {
    fn get_or_insert(&mut self, key: &str, make: impl FnOnce() -> Entry) -> &mut Entry {
        if !self.by_key.contains_key(key) {
            self.order.push(key.to_owned());
        }
        self.by_key.entry(key.to_owned()).or_insert_with(make)
    }
}

fn overlap_key(identity: &str, file: &str) -> String {
    format!("{}\u{0}{}", identity.to_lowercase(), file.to_lowercase())
}

fn lane_machine(lane: &str) -> String {
    lane.split('/').next().unwrap_or(lane).to_owned()
}

fn touch(
    entries: &mut Entries,
    repo: &Value,
    name: &str,
    file: &str,
    machine: &str,
    ranges: Option<Ranges>,
) {
    let path = normalize_relative(file);
    if path.is_empty() {
        return;
    }
    let identity = repo_identity(repo);
    let key = overlap_key(&identity, &path);
    let entry = entries.get_or_insert(&key, || Entry {
        repo: name.to_owned(),
        identity: identity.clone(),
        path: path.clone(),
        touches: Vec::new(),
        aliases: HashSet::new(),
        bases: HashMap::new(),
        local: false,
    });
    entry.aliases.insert(name.to_lowercase());
    if let Some(base) = repo
        .get("origin_main")
        .and_then(Value::as_str)
        .filter(|base| !base.is_empty())
    {
        entry
            .bases
            .entry(machine.to_owned())
            .or_default()
            .insert(base.to_owned());
    }
    match entry.touches.iter_mut().find(|(known, _)| known == machine) {
        Some((_, previous)) => {
            *previous = match (previous.take(), ranges) {
                (None, next) | (next, None) => next,
                (Some(mut before), Some(after)) => {
                    before.extend(after);
                    Some(before)
                }
            };
        }
        None => entry.touches.push((machine.to_owned(), ranges)),
    }
}

/// `computeFleetOverlaps`.
#[expect(
    clippy::too_many_lines,
    reason = "a line-for-line port of computeFleetOverlaps"
)]
pub(crate) fn compute_overlaps(
    machines: &[Value],
    local_repos: &[(String, Vec<String>)],
    now: f64,
) -> Vec<Value> {
    let mut entries = Entries::default();
    for machine in machines {
        let id = text(machine, "agent_id");
        for repo in items(machine, "repos") {
            let name = hub_repo_name(&repo);
            if name.is_empty() {
                continue;
            }
            for change in items(&repo, "changes") {
                touch(
                    &mut entries,
                    &repo,
                    &name,
                    text(&change, "path"),
                    id,
                    Some(ranges_of(change.get("ranges"))),
                );
            }
            for file in items(&repo, "dirty_files") {
                touch(
                    &mut entries,
                    &repo,
                    &name,
                    file.as_str().unwrap_or_default(),
                    id,
                    None,
                );
            }
        }
    }
    let mut exact: HashMap<String, Vec<Value>> = HashMap::new();
    let mut unchecked: Vec<(String, [String; 2])> = Vec::new();
    for machine in machines {
        if state_of(number(machine, "received_at"), now) != "online" {
            continue;
        }
        for verdict in items(machine, "verdicts") {
            let identity = text(&verdict, "repo").to_lowercase();
            if text(&verdict, "file").is_empty() {
                unchecked.push((
                    identity,
                    [
                        lane_machine(text(&verdict, "a")),
                        lane_machine(text(&verdict, "b")),
                    ],
                ));
                continue;
            }
            let path = normalize_relative(text(&verdict, "file"));
            if path.is_empty() {
                continue;
            }
            let key = overlap_key(&identity, &path);
            let conflict = text(&verdict, "status") == "conflict";
            exact.entry(key.clone()).or_default().push(verdict);
            if conflict && !entries.by_key.contains_key(&key) {
                let repo = repository_name(&identity);
                entries.get_or_insert(&key, || Entry {
                    repo,
                    identity: identity.clone(),
                    path,
                    touches: Vec::new(),
                    aliases: HashSet::new(),
                    bases: HashMap::new(),
                    local: false,
                });
            }
        }
    }
    for (repo, dirty) in local_repos {
        let alias = repository_name(repo).to_lowercase();
        if alias.is_empty() {
            continue;
        }
        for file in dirty {
            let path = normalize_relative(file).to_lowercase();
            for entry in entries.by_key.values_mut() {
                if entry.path.to_lowercase() == path && entry.aliases.contains(&alias) {
                    entry.local = true;
                }
            }
        }
    }
    let mut warnings = Vec::new();
    for key in &entries.order {
        let Some(entry) = entries.by_key.get(key) else {
            continue;
        };
        let touches = &entry.touches;
        let mut clashing: HashSet<&str> = HashSet::new();
        let mut line_level = true;
        for (i, (machine_a, ranges_a)) in touches.iter().enumerate() {
            for (machine_b, ranges_b) in &touches[i + 1..] {
                if let (Some(a), Some(b)) = (ranges_a, ranges_b)
                    && !intersect(a, b)
                {
                    continue;
                }
                if ranges_a.is_none() || ranges_b.is_none() {
                    line_level = false;
                }
                clashing.insert(machine_a);
                clashing.insert(machine_b);
            }
        }
        let with_local = entry.local && !touches.is_empty();
        let pairs = exact.get(key).cloned().unwrap_or_default();
        let conflicts: Vec<&Value> = pairs
            .iter()
            .filter(|pair| text(pair, "status") == "conflict")
            .collect();
        if clashing.is_empty() && !with_local && conflicts.is_empty() {
            continue;
        }
        let involved: Vec<&(String, Option<Ranges>)> = if clashing.is_empty() {
            touches.iter().collect()
        } else {
            touches
                .iter()
                .filter(|(machine, _)| clashing.contains(machine.as_str()))
                .collect()
        };
        let bases: HashSet<&String> = involved
            .iter()
            .flat_map(|(machine, _)| entry.bases.get(machine).into_iter().flatten())
            .collect();
        let base_differs = bases.len() > 1;
        let mut machines_of: Vec<String> = involved
            .iter()
            .map(|(machine, _)| machine.clone())
            .collect();
        for pair in &conflicts {
            machines_of.push(lane_machine(text(pair, "a")));
            machines_of.push(lane_machine(text(pair, "b")));
        }
        machines_of.sort();
        machines_of.dedup();
        let verdict = if !conflicts.is_empty() {
            Some("conflict")
        } else if !pairs.is_empty() {
            Some("auto")
        } else if unchecked.iter().any(|(identity, lanes)| {
            *identity == entry.identity && lanes.iter().all(|name| machines_of.contains(name))
        }) {
            Some("incomplete")
        } else {
            None
        };
        let pair_ranges = |pair: &Value| ranges_of(pair.get("ranges"));
        let mut detail: Vec<String> = involved
            .iter()
            .filter_map(|(machine, ranges)| {
                ranges
                    .as_ref()
                    .map(|ranges| format!("{machine}: dòng {}", format_ranges(ranges)))
            })
            .collect();
        for pair in &conflicts {
            let ranges = pair_ranges(pair);
            let lines = if ranges.is_empty() {
                String::new()
            } else {
                format!(" dòng {}", format_ranges(&ranges))
            };
            detail.push(format!(
                "git: {} ↔ {} xung đột{lines}",
                lane_machine(text(pair, "a")),
                lane_machine(text(pair, "b"))
            ));
        }
        if verdict == Some("auto") {
            detail.push("git: tự gộp được".to_owned());
        }
        let line = (!clashing.is_empty() && line_level && !base_differs)
            || conflicts.iter().any(|pair| !pair_ranges(pair).is_empty());
        let mut warning = json!({
            "repo": entry.repo, "path": entry.path, "machines": machines_of, "local": entry.local,
            "level": if line { "line" } else { "file" }, "detail": detail.join(" · "),
        });
        if base_differs {
            warning["baseDiffers"] = Value::Bool(true);
        }
        if let Some(verdict) = verdict {
            warning["verdict"] = Value::from(verdict);
        }
        warnings.push(warning);
    }
    warnings.sort_by(|a, b| {
        locale_compare(text(a, "repo"), text(b, "repo"))
            .then_with(|| locale_compare(text(a, "path"), text(b, "path")))
    });
    warnings
}

fn unique(values: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    values
        .into_iter()
        .filter(|value| !value.is_empty() && seen.insert(value.clone()))
        .collect()
}

fn tmux_session(session: &Value) -> Option<Value> {
    let name = session
        .get("name")?
        .as_str()
        .filter(|name| is_session(name))?;
    let engine = engine_for_kind(session.get("engine").and_then(Value::as_str))
        .or_else(|| engine_for_command(session.get("command").and_then(Value::as_str)));
    let idle = session
        .get("idle_seconds")
        .and_then(Value::as_f64)
        .filter(|idle| idle.is_finite())
        .map_or(0.0, |idle| idle.floor().max(0.0));
    let mut out = json!({ "name": name, "attached": session.get("attached") == Some(&Value::Bool(true)), "idleSeconds": js_num(idle) });
    if let Some(engine) = engine {
        out["engine"] = Value::from(engine);
    }
    for key in ["command", "branch", "cwd"] {
        if let Some(value) = session
            .get(key)
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
        {
            out[key] = Value::from(value);
        }
    }
    Some(out)
}

#[expect(
    clippy::too_many_lines,
    reason = "one machine card, field for field as buildFleetSnapshot"
)]
fn machine_card(machine: &Value, now: f64, expected_skill: Option<&str>) -> Value {
    let sessions = items(machine, "sessions");
    let tmux = items(machine, "tmux");
    let viec = machine.get("viec").and_then(Value::as_array);
    let active_tasks: Vec<&Value> = viec
        .into_iter()
        .flatten()
        .filter(|task| text(task, "status") == "dang-lam")
        .collect();
    let active_branches = unique(
        sessions
            .iter()
            .map(|session| text(session, "branch").to_owned())
            .chain(
                tmux.iter()
                    .map(|session| text(session, "branch").to_owned()),
            )
            .chain(
                active_tasks
                    .iter()
                    .map(|task| text(task, "branch").to_owned()),
            ),
    );
    let active_paths: Vec<String> = sessions
        .iter()
        .map(|session| text(session, "cwd").to_owned())
        .chain(tmux.iter().map(|session| text(session, "cwd").to_owned()))
        .filter(|path| !path.is_empty())
        .collect();
    let mut engines: Vec<String> = sessions
        .iter()
        .map(|session| text(session, "engine").to_owned())
        .collect();
    engines.sort();
    engines.dedup();
    let repos: Vec<Value> = items(machine, "repos").iter().map(|repo| {
        let mut card = json!({
            "path": repo.get("path").cloned().unwrap_or(Value::Null), "name": hub_repo_name(repo),
            "branch": repo.get("branch").cloned().unwrap_or(Value::Null),
            "ahead": repo.get("ahead").cloned().unwrap_or(Value::Null), "behind": repo.get("behind").cloned().unwrap_or(Value::Null),
            "dirtyCount": items(repo, "dirty_files").len(),
        });
        for key in ["merged", "staged"] {
            if let Some(flag) = repo.get(key).filter(|flag| flag.is_boolean()) {
                card[key] = flag.clone();
            }
        }
        card
    }).collect();
    let received = number(machine, "received_at");
    let mut card = Map::new();
    card.insert(
        "agentId".into(),
        machine.get("agent_id").cloned().unwrap_or(Value::Null),
    );
    card.insert(
        "receivedAt".into(),
        machine.get("received_at").cloned().unwrap_or(Value::Null),
    );
    card.insert("state".into(), Value::from(state_of(received, now)));
    card.insert("sessionCount".into(), Value::from(sessions.len()));
    card.insert("engines".into(), json!(engines));
    card.insert("repos".into(), Value::Array(repos));
    if let Some(disk) = machine.get("disk_free_gb").filter(|disk| disk.is_number()) {
        card.insert("diskFreeGb".into(), disk.clone());
    }
    let skill = machine
        .get("skill_version")
        .and_then(Value::as_str)
        .filter(|skill| !skill.is_empty());
    if let Some(skill) = skill {
        card.insert("skillVersion".into(), Value::from(skill));
        if let Some(expected) = expected_skill {
            card.insert("skillStale".into(), Value::Bool(skill != expected));
        }
    }
    if let Some(viec) = viec.filter(|viec| viec.len() < HUB_TASK_LIMIT) {
        let slugs: Vec<&str> = viec
            .iter()
            .map(|task| text(task, "slug"))
            .filter(|slug| is_task_slug(slug))
            .collect();
        card.insert("taskSlugs".into(), json!(slugs));
    }
    let lavish: Vec<Value> = items(machine, "lavish")
        .iter()
        .filter_map(|session| {
            let key = session
                .get("key")?
                .as_str()
                .filter(|key| is_lavish_key(key))?;
            let file = session.get("file")?.as_str()?;
            Some(json!({ "key": key, "file": file }))
        })
        .collect();
    card.insert("lavishSessions".into(), Value::Array(lavish));
    card.insert(
        "tmuxSessions".into(),
        Value::Array(tmux.iter().filter_map(tmux_session).collect()),
    );
    if let Some(guard) = machine
        .get("guard")
        .filter(|guard| crate::library::jsre::truthy(guard))
    {
        card.insert("guard".into(), guard.clone());
    }
    if !active_branches.is_empty() {
        card.insert("activeBranches".into(), json!(active_branches));
    }
    if !active_paths.is_empty() {
        card.insert("activePaths".into(), json!(active_paths));
    }
    let slugs: Vec<&str> = active_tasks.iter().map(|task| text(task, "slug")).collect();
    if !slugs.is_empty() {
        card.insert("activeTaskSlugs".into(), json!(slugs));
    }
    Value::Object(card)
}

/// `buildFleetSnapshot`.
pub(crate) fn build_snapshot(
    request_id: &str,
    response: &Value,
    local_view: Option<&Value>,
    local_guard: Option<&Value>,
    expected_skill: Option<&str>,
    reporters: &[Value],
) -> Value {
    let now = number(response, "now");
    let open: Vec<Value> = local_view
        .map_or_default(|view| items(view, "sessions"))
        .into_iter()
        .filter(|session| session.get("open") == Some(&Value::Bool(true)))
        .collect();
    let local_branches = unique(
        open.iter()
            .map(|session| text(session, "branch").to_owned()),
    );
    let local_paths: Vec<String> = open
        .iter()
        .map(|session| text(session, "cwd").to_owned())
        .filter(|cwd| !cwd.is_empty())
        .collect();
    let local_repos: Vec<(String, Vec<String>)> = local_view
        .map_or_default(|view| items(view, "repos"))
        .iter()
        .flat_map(|repo| {
            let name = text(repo, "repo").to_owned();
            items(repo, "worktrees").into_iter().map(move |worktree| {
                (
                    name.clone(),
                    items(&worktree, "dirtyFiles")
                        .iter()
                        .map(|file| text(file, "path").to_owned())
                        .collect(),
                )
            })
        })
        .collect();
    let machines = items(response, "machines");
    let mut all = machines.clone();
    all.extend_from_slice(reporters);
    let mut snapshot = json!({
        "type": "fleetSnapshot", "requestId": request_id,
        "machines": machines.iter().map(|machine| machine_card(machine, now, expected_skill)).collect::<Vec<_>>(),
        "overlaps": compute_overlaps(&all, &local_repos, now),
    });
    if let Some(guard) = local_guard {
        snapshot["localGuard"] = guard.clone();
    }
    if !local_branches.is_empty() {
        snapshot["localActiveBranches"] = json!(local_branches);
    }
    if !local_paths.is_empty() {
        snapshot["localActivePaths"] = json!(local_paths);
    }
    snapshot
}

/// One machine's cached peek: its answer, when it came, and whether one runs.
struct Cached<T> {
    at: Option<Instant>,
    value: T,
    running: bool,
}

/// One watch's cache: per machine, per tmux session.
type PerMachine<T> = Mutex<HashMap<String, Cached<BTreeMap<String, T>>>>;

/// `createAskWatch` and `createPromptWatch`: per Rust host process, keyed by machine.
#[derive(Default)]
pub(crate) struct Watches {
    asking: PerMachine<String>,
    prompts: PerMachine<Vec<String>>,
}

fn sessions_mut(machine: &mut Value) -> Option<&mut Vec<Value>> {
    machine
        .get_mut("tmuxSessions")
        .and_then(Value::as_array_mut)
}

impl Watches {
    fn refresh_asking(
        self: &Arc<Self>,
        cloud: &Arc<CloudControl>,
        machine: &str,
        sessions: Vec<String>,
    ) {
        let mut cache = lock(&self.asking);
        let entry = cache.entry(machine.to_owned()).or_insert(Cached {
            at: None,
            value: BTreeMap::new(),
            running: false,
        });
        if entry.running || entry.at.is_some_and(|at| at.elapsed() <= ASK_CACHE) {
            return;
        }
        entry.running = true;
        let (watches, cloud, name) = (Arc::clone(self), Arc::clone(cloud), machine.to_owned());
        tokio::spawn(async move {
            let asking = cloud.peek_asking(&name, &sessions).await;
            if let Some(entry) = lock(&watches.asking).get_mut(&name) {
                (entry.value, entry.at, entry.running) = (asking, Some(Instant::now()), false);
            }
        });
    }

    fn refresh_prompts(self: &Arc<Self>, cloud: &Arc<CloudControl>, machine: &str) {
        let mut cache = lock(&self.prompts);
        let entry = cache.entry(machine.to_owned()).or_insert(Cached {
            at: None,
            value: BTreeMap::new(),
            running: false,
        });
        if entry.running || entry.at.is_some_and(|at| at.elapsed() <= PROMPT_CACHE) {
            return;
        }
        entry.running = true;
        let (watches, cloud, name) = (Arc::clone(self), Arc::clone(cloud), machine.to_owned());
        tokio::spawn(async move {
            let prompts = cloud.peek_prompts(&name).await;
            if let Some(entry) = lock(&watches.prompts).get_mut(&name) {
                if let Ok(prompts) = prompts {
                    entry.value = prompts;
                }
                (entry.at, entry.running) = (Some(Instant::now()), false);
            }
        });
    }

    /// `askWatch.annotate` then `promptWatch.annotate`: never waits for a peek.
    pub(crate) fn annotate(self: &Arc<Self>, cloud: &Arc<CloudControl>, snapshot: &mut Value) {
        let Some(machines) = snapshot.get_mut("machines").and_then(Value::as_array_mut) else {
            return;
        };
        for machine in machines.iter_mut() {
            let id = text(machine, "agentId").to_owned();
            let online = text(machine, "state") == "online";
            let candidates: Vec<String> = items(machine, "tmuxSessions")
                .iter()
                .filter(|session| {
                    online
                        && number(session, "idleSeconds") >= ASK_MIN_IDLE_S
                        && matches!(
                            session.get("engine").and_then(Value::as_str),
                            None | Some("claude")
                        )
                })
                .map(|session| text(session, "name").to_owned())
                .collect();
            if !candidates.is_empty() {
                self.refresh_asking(cloud, &id, candidates.clone());
                let asking = lock(&self.asking)
                    .get(&id)
                    .map_or_default(|entry| entry.value.clone());
                for session in sessions_mut(machine).into_iter().flatten() {
                    let name = text(session, "name").to_owned();
                    if let Some(question) = asking.get(&name).filter(|_| candidates.contains(&name))
                    {
                        session["asking"] = Value::Bool(true);
                        session["question"] = Value::from(question.as_str());
                    }
                }
            }
            if !online || items(machine, "tmuxSessions").is_empty() {
                continue;
            }
            self.refresh_prompts(cloud, &id);
            let prompts = lock(&self.prompts)
                .get(&id)
                .map_or_default(|entry| entry.value.clone());
            for session in sessions_mut(machine).into_iter().flatten() {
                if let Some(recent) = prompts
                    .get(text(session, "name"))
                    .filter(|recent| !recent.is_empty())
                {
                    session["recentRequests"] = json!(recent);
                }
            }
        }
    }
}
