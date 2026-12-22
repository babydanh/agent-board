//! `buildProjectTreeSnapshot`: Projects, groups, folders, repos, checkouts,
//! changed files and sessions, with the change counts rolled up to every parent.

use std::collections::{HashMap, HashSet};

use pa_protocol::messages::LedgerOverlapScan;

use crate::ledger::git::{RepoScan, WorktreeState};
use crate::ledger::text::now_ms;
use crate::projects::error::ProjectError;
use crate::projects::paths;
use crate::projects::store::{ProjectNode, ProjectStore};

use super::node::{NodeValue, TreeNode, TreeSnapshot};
use super::repos::{
    CHANGED_FILES_CONCURRENCY, FileChangeCount, main_repos, map_limit, overlap_for_checkout,
    place_worktrees,
};
use super::rows::{SessionSnapshot, board_session_snapshot};
use super::{
    Fut, HerdrProjectSession, TitledRow, TreeCaches, TreeRequest, TreeSource, annotate_rows,
    herdr_session_snapshot, ledger_session_snapshot, link_herdr_panes, push_sessions,
    with_dead_processes_ended, with_pane_facts, with_progress, with_recently_ended,
};

/// What rolls up from a node to its parents (`NodeAggregate`).
#[derive(Debug, Clone, Default)]
struct Aggregate {
    additions: i64,
    deletions: i64,
    overlap: bool,
    /// Insertion-ordered, without repeats.
    overlapping_worktrees: Vec<String>,
    pending_work: bool,
}

/// One build's inputs and output.
struct Build<'a> {
    source: &'a dyn TreeSource,
    caches: &'a TreeCaches,
    request: &'a TreeRequest,
    ledger_rows: &'a [TitledRow],
    herdr: &'a [HerdrProjectSession],
    /// The quick tree's linked-worktree cwds placed at their main repo; `None` in the full tree.
    placed: Option<&'a HashMap<String, String>>,
    overlap_scans: &'a [LedgerOverlapScan],
    pending_checkouts: &'a HashSet<String>,
    aggregates: HashMap<String, Aggregate>,
    nodes: Vec<TreeNode>,
}

/// Builds the tree for the store's Projects.
pub(crate) async fn build_tree(
    store: &ProjectStore,
    caches: &TreeCaches,
    source: &dyn TreeSource,
    request: &TreeRequest,
) -> Result<TreeSnapshot, ProjectError> {
    let state = store.load().await?;
    let now = now_ms();
    let panes = request.herdr_sessions.clone();
    let rows = with_recently_ended(
        with_dead_processes_ended(source.session_rows(), |pid, row| source.is_alive(pid, row)),
        &panes,
        now,
    );
    let (rows, panes) = link_herdr_panes(annotate_rows(rows, source, now), panes);
    let ledger_rows = with_progress(rows, source).await;
    let pending_checkouts: HashSet<String> = source
        .pending_rows()
        .iter()
        .map(|row| paths::canonical_key(&row.checkout))
        .collect();
    let overlap_scans = if request.sessions_only {
        Vec::new()
    } else {
        source.overlap_scans().await
    };
    let herdr = with_pane_facts(panes, source).await;
    let placed = if request.sessions_only {
        let cwds: Vec<String> = ledger_rows
            .iter()
            .filter_map(|row| row.row.cwd.clone())
            .chain(request.agents.iter().map(|agent| agent.project_dir.clone()))
            .chain(herdr.iter().map(|pane| pane.cwd.clone()))
            .collect();
        Some(place_worktrees(&cwds, caches).await)
    } else {
        None
    };
    let mut build = Build {
        source,
        caches,
        request,
        ledger_rows: &ledger_rows,
        herdr: &herdr,
        placed: placed.as_ref(),
        overlap_scans: &overlap_scans,
        pending_checkouts: &pending_checkouts,
        aggregates: HashMap::new(),
        nodes: Vec::new(),
    };
    for project in &state.projects {
        build.nodes.push(
            TreeNode::default()
                .with_text("id", project.id.clone())
                .with_text("kind", "project")
                .with_text("name", project.name.clone())
                .with_text("color", project.color.clone()),
        );
        build.append_nodes(&project.children, &project.id).await;
    }
    let Build {
        mut nodes,
        mut aggregates,
        ..
    } = build;
    apply_aggregates(&mut nodes, &mut aggregates);
    attach_session_changes(&mut nodes, &ledger_rows);
    Ok(TreeSnapshot { nodes })
}

impl Build<'_> {
    fn append_nodes<'b>(&'b mut self, nodes: &'b [ProjectNode], parent_id: &'b str) -> Fut<'b, ()> {
        Box::pin(async move {
            for node in nodes {
                match node {
                    ProjectNode::Group { id, name, children } => {
                        self.nodes.push(
                            TreeNode::default()
                                .with_text("id", id.clone())
                                .with_text("parentId", parent_id)
                                .with_text("kind", "group")
                                .with_text("name", name.clone()),
                        );
                        self.append_nodes(children, id).await;
                    }
                    ProjectNode::Folder { id, path, name } => {
                        self.append_folder(id, path, name, parent_id).await;
                    }
                }
            }
        })
    }

    async fn append_folder(&mut self, id: &str, path: &str, name: &str, parent_id: &str) {
        self.nodes.push(
            TreeNode::default()
                .with_text("id", id)
                .with_text("parentId", parent_id)
                .with_text("kind", "folder")
                .with_text("name", name)
                .with_text("path", path),
        );
        if self.request.sessions_only {
            let sessions = self.sessions_for_checkout(path, &[], self.placed);
            push_sessions(&mut self.nodes, id, sessions);
            return;
        }
        let (source, caches) = (self.source, self.caches);
        let listed = caches.repo_list(source, path).await;
        let repos = main_repos(&listed).await;
        let scans = map_limit(&repos, CHANGED_FILES_CONCURRENCY, |repo| {
            source.read_repo(repo)
        })
        .await;
        // Sessions in the folder but in no checkout (a plain folder, a non-repo subfolder) belong to the folder.
        let checkout_paths: Vec<String> = scans
            .iter()
            .filter_map(|scan| match scan {
                RepoScan::Repo { worktrees } => {
                    Some(worktrees.iter().map(|worktree| worktree.path.clone()))
                }
                RepoScan::NotRepo => None,
            })
            .flatten()
            .collect();
        let sessions = self.sessions_for_checkout(path, &checkout_paths, None);
        push_sessions(&mut self.nodes, id, sessions);
        for (repo, scan) in repos.iter().zip(&scans) {
            let RepoScan::Repo { worktrees } = scan else {
                continue;
            };
            let main = worktrees.iter().find(|worktree| worktree.is_main);
            if main
                .is_none_or(|main| paths::canonical_key(&main.path) != paths::canonical_key(repo))
            {
                continue;
            }
            self.append_repo(repo, id, worktrees).await;
        }
    }

    async fn append_repo(&mut self, repo: &str, folder_id: &str, worktrees: &[WorktreeState]) {
        self.nodes.push(
            TreeNode::default()
                .with_text("id", repo)
                .with_text("parentId", folder_id)
                .with_text("kind", "repository")
                .with_text("name", paths::basename(repo))
                .with_text("path", repo),
        );
        self.aggregates
            .insert(aggregate_key("repository", repo), Aggregate::default());
        let (source, caches) = (self.source, self.caches);
        // A clean checkout has nothing to count: skip its two git calls.
        let changes = map_limit(
            worktrees,
            CHANGED_FILES_CONCURRENCY,
            |worktree| -> Fut<'_, Vec<FileChangeCount>> {
                if worktree.dirty_count > 0 {
                    Box::pin(caches.changed_files(source, &worktree.path))
                } else {
                    Box::pin(async { Vec::new() })
                }
            },
        )
        .await;
        for (worktree, files) in worktrees.iter().zip(changes) {
            self.append_checkout(repo, worktree, files);
            let nested: Vec<String> = worktrees
                .iter()
                .map(|other| other.path.clone())
                .filter(|other| {
                    paths::canonical_key(other) != paths::canonical_key(&worktree.path)
                        && paths::path_contains(&worktree.path, other)
                })
                .collect();
            let sessions = self.sessions_for_checkout(&worktree.path, &nested, None);
            push_sessions(&mut self.nodes, &worktree.path, sessions);
        }
    }

    fn append_checkout(
        &mut self,
        repo: &str,
        worktree: &WorktreeState,
        files: Vec<FileChangeCount>,
    ) {
        let overlap = overlap_for_checkout(&worktree.path, self.overlap_scans);
        let node = TreeNode::default()
            .with_text("id", worktree.path.clone())
            .with_text("parentId", repo)
            .with_text("kind", "checkout")
            .with_text("name", worktree.name.clone())
            .with_text("path", worktree.path.clone())
            .with_some("branch", worktree.branch.as_ref())
            .with("dirty", NodeValue::Flag(worktree.dirty_count > 0))
            .with("ahead", NodeValue::Number(worktree.ahead))
            .with("behind", NodeValue::Number(worktree.behind));
        self.nodes.push(node);
        self.aggregates.insert(
            worktree.path.clone(),
            Aggregate {
                overlap: !overlap.worktrees.is_empty(),
                overlapping_worktrees: overlap.worktrees.clone(),
                pending_work: self
                    .pending_checkouts
                    .contains(&paths::canonical_key(&worktree.path)),
                ..Aggregate::default()
            },
        );
        for file in files {
            let file_id = format!("file:{}:{}", worktree.path, file.path);
            let file_overlap = overlap
                .files
                .contains(&paths::to_posix_separators(&file.path));
            self.nodes.push(
                TreeNode::default()
                    .with_text("id", file_id.clone())
                    .with_text("parentId", worktree.path.clone())
                    .with_text("kind", "file-agg")
                    .with_text("name", paths::basename(&file.path))
                    .with_text("path", paths::resolve_from(&worktree.path, &file.path))
                    .with("overlap", NodeValue::Flag(file_overlap)),
            );
            let overlapping_worktrees = if file_overlap {
                overlap.worktrees.clone()
            } else {
                Vec::new()
            };
            self.aggregates.insert(
                file_id,
                Aggregate {
                    additions: file.additions,
                    deletions: file.deletions,
                    overlap: file_overlap,
                    overlapping_worktrees,
                    pending_work: false,
                },
            );
        }
    }

    /// `sessionsForCheckout`: sessions working in `checkout` but in none of `nested`.
    fn sessions_for_checkout(
        &self,
        checkout: &str,
        nested: &[String],
        placed: Option<&HashMap<String, String>>,
    ) -> Vec<SessionSnapshot> {
        let owns = |cwd: &str| {
            let at = placed
                .and_then(|placed| placed.get(&paths::canonical_key(cwd)))
                .map_or(cwd, String::as_str);
            paths::path_contains(checkout, at)
                && !nested.iter().any(|inner| paths::path_contains(inner, cwd))
        };
        let ledger = self.ledger_rows.iter().filter_map(|row| {
            row.row
                .cwd
                .as_deref()
                .filter(|cwd| owns(cwd))
                .map(|cwd| ledger_session_snapshot(row, cwd))
        });
        let agents = self
            .request
            .agents
            .iter()
            .filter(|agent| owns(&agent.project_dir))
            .map(board_session_snapshot);
        let panes = self
            .herdr
            .iter()
            .filter(|pane| owns(&pane.cwd))
            .map(herdr_session_snapshot);
        ledger.chain(agents).chain(panes).collect()
    }
}

/// `aggregateKey`: a repository and its main checkout share an id (the repo path, whenever the
/// folder's spelling is git's: always on unix), so the repository's counts live under their own
/// key; a checkout's parent is always its repository.
fn aggregate_key(kind: &str, id: &str) -> String {
    if kind == "repository" {
        format!("repository:{id}")
    } else {
        id.to_owned()
    }
}

/// `applyAggregates`: from the last node up, each node's counts and flags, added into its parent's.
fn apply_aggregates(nodes: &mut [TreeNode], aggregates: &mut HashMap<String, Aggregate>) {
    for node in nodes.iter_mut().rev() {
        let kind = node.text("kind").unwrap_or_default().to_owned();
        let id = aggregate_key(&kind, node.text("id").unwrap_or_default());
        let aggregate = aggregates.get(&id).cloned().unwrap_or_default();
        if let Some(parent_id) = node.text("parentId") {
            let parent_key = if kind == "checkout" {
                aggregate_key("repository", parent_id)
            } else {
                parent_id.to_owned()
            };
            let parent = aggregates.entry(parent_key).or_default();
            parent.additions += aggregate.additions;
            parent.deletions += aggregate.deletions;
            parent.overlap |= aggregate.overlap;
            parent.pending_work |= aggregate.pending_work;
            for worktree in &aggregate.overlapping_worktrees {
                if !parent.overlapping_worktrees.contains(worktree) {
                    parent.overlapping_worktrees.push(worktree.clone());
                }
            }
        }
        node.set("additions", NodeValue::Number(aggregate.additions));
        node.set("deletions", NodeValue::Number(aggregate.deletions));
        node.set("overlap", NodeValue::Flag(aggregate.overlap));
        node.set("pendingWork", NodeValue::Flag(aggregate.pending_work));
        if !aggregate.overlapping_worktrees.is_empty() {
            node.set(
                "overlappingWorktrees",
                NodeValue::Texts(aggregate.overlapping_worktrees.clone()),
            );
        }
        aggregates.insert(id, aggregate);
    }
}

/// `attachSessionChanges`: a session's own lines are the changed files it edited, summed.
fn attach_session_changes(nodes: &mut [TreeNode], rows: &[TitledRow]) {
    let files_of: HashMap<&str, &HashSet<String>> = rows
        .iter()
        .filter_map(|row| {
            row.edit_files
                .as_ref()
                .map(|files| (row.row.session_id.as_str(), files))
        })
        .collect();
    if files_of.is_empty() {
        return;
    }
    let changed: Vec<(String, i64, i64)> = nodes
        .iter()
        .filter(|node| node.text("kind") == Some("file-agg"))
        .filter_map(|node| {
            let path = node.text("path")?;
            Some((
                crate::ledger::text::path_key(path),
                node.number("additions").unwrap_or(0),
                node.number("deletions").unwrap_or(0),
            ))
        })
        .collect();
    for node in nodes
        .iter_mut()
        .filter(|node| node.text("kind") == Some("session"))
    {
        let Some(files) = node.text("sessionId").and_then(|id| files_of.get(id)) else {
            continue;
        };
        let (additions, deletions) = changed
            .iter()
            .filter(|(key, ..)| files.contains(key))
            .fold((0, 0), |(additions, deletions), (_, add, del)| {
                (additions + add, deletions + del)
            });
        node.set("additions", NodeValue::Number(additions));
        node.set("deletions", NodeValue::Number(deletions));
    }
}
