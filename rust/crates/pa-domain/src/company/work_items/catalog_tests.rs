//! Ports `server/__tests__/agentCatalog.test.ts` and `server/__tests__/folderRepos.test.ts`, on the
//! same in-memory trees the Node tests use; one extra test reads a real temp directory with `std::fs`.

use std::collections::HashMap;

use pa_protocol::messages::{OmpAgentInfo, OmpAgentInfoSource};

use super::catalog::{
    AgentCatalogOptions, AgentFileSource, FsAgentFileSource, FsRepoScanSource, ParsedAgentFile,
    RepoScanSource, agent_is_read_only, bundled_agents, find_agent, is_valid_agent_name,
    list_folder_repos, load_agent_catalog, parse_agent_file,
};
use super::js::{node_dirname, node_join};

fn sep() -> &'static str {
    if cfg!(windows) { "\\" } else { "/" }
}

fn folder() -> String {
    node_join(&[sep(), "work", "folder"])
}
fn repo_app() -> String {
    node_join(&[&folder(), "app"])
}
fn repo_lib() -> String {
    node_join(&[&folder(), "lib"])
}
fn home() -> String {
    node_join(&[sep(), "home", "dev"])
}
fn folder_agents() -> String {
    node_join(&[&folder(), ".omp", "agents"])
}
fn app_agents() -> String {
    node_join(&[&repo_app(), ".omp", "agents"])
}
fn lib_agents() -> String {
    node_join(&[&repo_lib(), ".omp", "agents"])
}
fn user_agents() -> String {
    node_join(&[&home(), ".omp", "agent", "agents"])
}

fn agent_text(lines: &[&str]) -> String {
    let mut all = vec!["---"];
    all.extend_from_slice(lines);
    all.extend_from_slice(&["---", "Body text."]);
    all.join("\n")
}

/// An in-memory agent file source: `None` is a file that is listed but cannot be read.
struct Tree {
    entries: Vec<(String, Option<String>)>,
    unlistable: Option<String>,
}

impl AgentFileSource for Tree {
    fn list_markdown(&self, dir: &str) -> Result<Vec<String>, String> {
        if self.unlistable.as_deref() == Some(dir) {
            return Err("EPERM".to_owned());
        }
        Ok(self
            .entries
            .iter()
            .filter(|(file, _)| node_dirname(file) == dir)
            .map(|(file, _)| file.clone())
            .collect())
    }

    fn read(&self, file: &str) -> Result<String, String> {
        match self.entries.iter().find(|(name, _)| name == file) {
            Some((_, Some(text))) => Ok(text.clone()),
            _ => Err(format!("EACCES: {file}")),
        }
    }
}

fn tree(entries: Vec<(String, Option<String>)>) -> Tree {
    Tree {
        entries,
        unlistable: None,
    }
}

fn file(dir: &str, name: &str, lines: &[&str]) -> (String, Option<String>) {
    (node_join(&[dir, name]), Some(agent_text(lines)))
}

fn catalog(repos: Vec<String>, files: &dyn AgentFileSource) -> Vec<OmpAgentInfo> {
    load_agent_catalog(
        &AgentCatalogOptions {
            home_dir: home(),
            folder_root: folder(),
            repos,
        },
        files,
    )
}

fn info(
    name: &str,
    description: &str,
    read_only: bool,
    source: OmpAgentInfoSource,
) -> OmpAgentInfo {
    OmpAgentInfo {
        name: name.to_owned(),
        description: description.to_owned(),
        read_only,
        source,
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "matches the Option the parser returns"
)]
fn tools(values: &[&str]) -> Option<Vec<String>> {
    Some(values.iter().map(|v| (*v).to_owned()).collect())
}

// agentCatalog.test.ts > parseAgentFile > reads name and description, stripping one pair of matching quotes
#[test]
fn parse_reads_name_and_description_without_quotes() {
    let parsed = parse_agent_file(&agent_text(&[
        "name: 'reviewer'",
        "description: \"Code review: quality, security\"",
    ]));
    assert_eq!(parsed.name.as_deref(), Some("reviewer"));
    assert_eq!(parsed.description, "Code review: quality, security");
    assert_eq!(parsed.tools, None);
}

// ... > reads an inline comma list of tools
#[test]
fn parse_reads_an_inline_tool_list() {
    assert_eq!(
        parse_agent_file(&agent_text(&[
            "description: Reader",
            "tools: read, find, grep"
        ]))
        .tools,
        tools(&["read", "find", "grep"])
    );
}

// ... > reads a YAML block list of tools and stops at the next top-level key
#[test]
fn parse_reads_a_block_tool_list() {
    let parsed = parse_agent_file(&agent_text(&[
        "tools:",
        "  - read",
        "- \"bash\"",
        "model: @slow",
    ]));
    assert_eq!(parsed.tools, tools(&["read", "bash"]));
}

// ... > leaves name undefined when the frontmatter has none
#[test]
fn parse_leaves_name_unset_without_one() {
    let parsed = parse_agent_file(&agent_text(&["description: Plain helper"]));
    assert_eq!(parsed.name, None);
    assert_eq!(parsed.description, "Plain helper");
}

// ... > ignores nested keys, which are not top-level
#[test]
fn parse_ignores_nested_keys() {
    let parsed = parse_agent_file(&agent_text(&[
        "output:",
        "  properties:",
        "    name: nested",
        "description: top",
    ]));
    assert_eq!(parsed.name, None);
    assert_eq!(parsed.description, "top");
}

// ... > returns no name and an empty description without frontmatter
#[test]
fn parse_returns_nothing_without_frontmatter() {
    assert_eq!(
        parse_agent_file("name: loose\nBody only."),
        ParsedAgentFile::default()
    );
}

// ... > treats an unclosed frontmatter block as absent
#[test]
fn parse_treats_an_unclosed_block_as_absent() {
    assert_eq!(
        parse_agent_file("---\nname: open\ndescription: never closed"),
        ParsedAgentFile::default()
    );
}

// agentCatalog.test.ts > isValidAgentName > accepts names that start with a letter or digit and use letters, digits, - and _
#[test]
fn valid_names_are_accepted() {
    for name in [
        "task",
        "security-reviewer",
        "Agent_2",
        "9lives",
        &"a".repeat(64),
    ] {
        assert!(is_valid_agent_name(name), "{name}");
    }
}

// ... > rejects empty, punctuated, leading-punctuation, and over-long names
#[test]
fn invalid_names_are_rejected() {
    for name in [
        "",
        "-lead",
        "_lead",
        "has space",
        "dot.name",
        "a/b",
        &"a".repeat(65),
    ] {
        assert!(!is_valid_agent_name(name), "{name}");
    }
}

// agentCatalog.test.ts > agentIsReadOnly > treats scout, reviewer and security-reviewer as read-only whatever their tools
#[test]
fn known_read_only_names_are_read_only() {
    assert!(agent_is_read_only(
        "scout",
        tools(&["read", "bash"]).as_deref()
    ));
    assert!(agent_is_read_only("reviewer", None));
    assert!(agent_is_read_only(
        "security-reviewer",
        tools(&["edit"]).as_deref()
    ));
}

// ... > treats an agent whose tools include none of edit, write, bash as read-only
#[test]
fn tools_without_mutation_are_read_only() {
    assert!(agent_is_read_only(
        "lookup",
        tools(&["read", "grep", "lsp"]).as_deref()
    ));
}

// ... > treats an agent whose tools include edit, write or bash as not read-only
#[test]
fn mutating_tools_are_not_read_only() {
    assert!(!agent_is_read_only(
        "builder",
        tools(&["read", "bash"]).as_deref()
    ));
    assert!(!agent_is_read_only("editor", tools(&["edit"]).as_deref()));
    assert!(!agent_is_read_only(
        "writer",
        tools(&["write", "grep"]).as_deref()
    ));
}

// ... > treats an agent that declares no tools as not read-only
#[test]
fn no_tools_is_not_read_only() {
    assert!(!agent_is_read_only("plain", None));
}

// agentCatalog.test.ts > BUNDLED_AGENTS > lists the five bundled agents with their read-only flags
#[test]
fn bundled_agents_are_the_five_with_their_flags() {
    let listed: Vec<(String, bool, OmpAgentInfoSource)> = bundled_agents()
        .into_iter()
        .map(|a| (a.name, a.read_only, a.source))
        .collect();
    let bundled = OmpAgentInfoSource::Bundled;
    assert_eq!(
        listed,
        [
            ("task".to_owned(), false, bundled),
            ("scout".to_owned(), true, bundled),
            ("reviewer".to_owned(), true, bundled),
            ("security-reviewer".to_owned(), true, bundled),
            ("sonic".to_owned(), false, bundled),
        ]
    );
}

fn names(catalog: &[OmpAgentInfo]) -> Vec<&str> {
    catalog.iter().map(|agent| agent.name.as_str()).collect()
}

// agentCatalog.test.ts > loadAgentCatalog > returns the bundled agents sorted by name when no agent files exist
#[test]
fn catalog_is_the_sorted_bundled_agents_without_files() {
    let loaded = catalog(vec![], &tree(vec![]));
    assert_eq!(
        names(&loaded),
        ["reviewer", "scout", "security-reviewer", "sonic", "task"]
    );
    assert!(
        loaded
            .iter()
            .all(|agent| agent.source == OmpAgentInfoSource::Bundled)
    );
}

// ... > ranks folder root over repo over user over bundled
#[test]
fn catalog_ranks_folder_over_repo_over_user_over_bundled() {
    let files = tree(vec![
        file(&folder_agents(), "helper.md", &["description: root helper"]),
        file(&app_agents(), "helper.md", &["description: app helper"]),
        file(&app_agents(), "app-only.md", &["description: app only"]),
        file(&user_agents(), "helper.md", &["description: user helper"]),
        file(&user_agents(), "task.md", &["description: user task"]),
    ]);
    let loaded = catalog(vec![repo_app()], &files);
    assert_eq!(
        find_agent(&loaded, "helper"),
        Some(&info(
            "helper",
            "root helper",
            false,
            OmpAgentInfoSource::Project
        ))
    );
    assert_eq!(
        find_agent(&loaded, "app-only"),
        Some(&info(
            "app-only",
            "app only",
            false,
            OmpAgentInfoSource::Project
        ))
    );
    assert_eq!(
        find_agent(&loaded, "task"),
        Some(&info("task", "user task", false, OmpAgentInfoSource::User))
    );
    assert_eq!(
        find_agent(&loaded, "sonic").map(|a| a.source),
        Some(OmpAgentInfoSource::Bundled)
    );
}

// ... > includes agents from every repo, and the first repo in the given order wins
#[test]
fn catalog_includes_every_repo_and_the_first_wins() {
    let files = tree(vec![
        file(&app_agents(), "shared.md", &["description: from app"]),
        file(&lib_agents(), "shared.md", &["description: from lib"]),
        file(&lib_agents(), "lib-only.md", &["description: lib only"]),
    ]);
    let app_first = catalog(vec![repo_app(), repo_lib()], &files);
    assert_eq!(
        find_agent(&app_first, "shared").map(|a| (a.description.as_str(), a.source)),
        Some(("from app", OmpAgentInfoSource::Project))
    );
    assert_eq!(
        find_agent(&app_first, "lib-only").map(|a| (a.description.as_str(), a.source)),
        Some(("lib only", OmpAgentInfoSource::Project))
    );
    let lib_first = catalog(vec![repo_lib(), repo_app()], &files);
    assert_eq!(
        find_agent(&lib_first, "shared").map(|a| a.description.as_str()),
        Some("from lib")
    );
}

// ... > applies the read-only rule to project and user agents
#[test]
fn catalog_applies_the_read_only_rule() {
    let files = tree(vec![
        file(
            &user_agents(),
            "lookup.md",
            &["description: Lookup", "tools: read, grep"],
        ),
        file(
            &user_agents(),
            "writer.md",
            &["description: Writer", "tools:", "  - read", "  - edit"],
        ),
        file(
            &folder_agents(),
            "builder.md",
            &["description: Builder", "tools: read, bash"],
        ),
        file(
            &folder_agents(),
            "scout.md",
            &["description: Custom scout", "tools: read, bash"],
        ),
    ]);
    let loaded = catalog(vec![], &files);
    let flags = |name: &str| find_agent(&loaded, name).map(|a| (a.read_only, a.source));
    assert_eq!(flags("lookup"), Some((true, OmpAgentInfoSource::User)));
    assert_eq!(flags("writer"), Some((false, OmpAgentInfoSource::User)));
    assert_eq!(flags("builder"), Some((false, OmpAgentInfoSource::Project)));
    assert_eq!(flags("scout"), Some((true, OmpAgentInfoSource::Project)));
}

// ... > reads files in name order within a layer, and names come from frontmatter
#[test]
fn catalog_reads_files_in_name_order_and_names_from_frontmatter() {
    let files = tree(vec![
        file(
            &folder_agents(),
            "b-second.md",
            &["name: dup", "description: from b"],
        ),
        file(
            &folder_agents(),
            "a-first.md",
            &["name: dup", "description: from a"],
        ),
        file(
            &folder_agents(),
            "file-name.md",
            &["name: renamed", "description: renamed agent"],
        ),
    ]);
    let loaded = catalog(vec![], &files);
    assert_eq!(
        find_agent(&loaded, "dup").map(|a| a.description.as_str()),
        Some("from a")
    );
    assert_eq!(
        find_agent(&loaded, "renamed").map(|a| (a.description.as_str(), a.source)),
        Some(("renamed agent", OmpAgentInfoSource::Project))
    );
    assert_eq!(find_agent(&loaded, "file-name"), None);
}

// ... > skips agents whose name is invalid
#[test]
fn catalog_skips_invalid_names() {
    let files = tree(vec![
        file(&folder_agents(), "bad name.md", &["description: spaced"]),
        file(
            &folder_agents(),
            "leading.md",
            &["name: \"-leading\"", "description: dash"],
        ),
        file(&folder_agents(), "good_1.md", &["description: fine"]),
    ]);
    assert_eq!(
        names(&catalog(vec![], &files)),
        [
            "good_1",
            "reviewer",
            "scout",
            "security-reviewer",
            "sonic",
            "task"
        ]
    );
}

// ... > skips unreadable files and missing directories without throwing
#[test]
fn catalog_skips_unreadable_files() {
    let files = tree(vec![
        (node_join(&[&folder_agents(), "helper.md"]), None),
        file(&folder_agents(), "ok.md", &["description: ok agent"]),
        file(&user_agents(), "helper.md", &["description: user helper"]),
    ]);
    let loaded = catalog(vec![repo_app()], &files);
    assert_eq!(
        find_agent(&loaded, "helper").map(|a| (a.description.as_str(), a.source)),
        Some(("user helper", OmpAgentInfoSource::User))
    );
    assert_eq!(
        find_agent(&loaded, "ok").map(|a| a.source),
        Some(OmpAgentInfoSource::Project)
    );
}

// ... > loads the other layers when one directory cannot be listed
#[test]
fn catalog_loads_the_other_layers_when_one_cannot_be_listed() {
    let files = Tree {
        entries: vec![file(
            &user_agents(),
            "helper.md",
            &["description: user helper"],
        )],
        unlistable: Some(folder_agents()),
    };
    assert_eq!(
        find_agent(&catalog(vec![], &files), "helper").map(|a| a.source),
        Some(OmpAgentInfoSource::User)
    );
}

// agentCatalog.test.ts > findAgent > finds an agent by exact name
#[test]
fn find_agent_by_exact_name() {
    let bundled = bundled_agents();
    assert_eq!(
        find_agent(&bundled, "sonic").map(|a| (a.name.as_str(), a.read_only)),
        Some(("sonic", false))
    );
}

// ... > returns undefined for an unknown name or one with different case
#[test]
fn find_agent_misses_unknown_or_differently_cased_names() {
    let bundled = bundled_agents();
    assert_eq!(find_agent(&bundled, "missing"), None);
    assert_eq!(find_agent(&bundled, "Task"), None);
}

/// An in-memory directory tree for the repo scan.
#[expect(
    clippy::struct_field_names,
    reason = "the directories of an in-memory tree"
)]
struct Dirs {
    dirs: Vec<String>,
    repos: Vec<String>,
    aliases: HashMap<String, String>,
}

impl RepoScanSource for Dirs {
    fn list_directories(&self, dir: &str) -> Vec<String> {
        self.dirs
            .iter()
            .filter(|child| *child != dir && node_dirname(child) == dir)
            .cloned()
            .collect()
    }
    fn has_git_entry(&self, dir: &str) -> bool {
        self.repos.iter().any(|repo| repo == dir)
    }
    fn canonical(&self, candidate: &str) -> String {
        self.aliases
            .get(candidate)
            .cloned()
            .unwrap_or_else(|| candidate.to_owned())
    }
}

fn root() -> String {
    node_join(&[sep(), "work", "folder"])
}

fn at(parts: &[&str]) -> String {
    let root = root();
    let mut all = vec![root.as_str()];
    all.extend_from_slice(parts);
    node_join(&all)
}

fn dirs(dirs: Vec<String>, repos: Vec<String>) -> Dirs {
    Dirs {
        dirs,
        repos,
        aliases: HashMap::new(),
    }
}

// folderRepos.test.ts > listFolderRepos > includes the folder root when it is a repo, along with a repo nested inside it
#[test]
fn repos_include_the_root_and_a_nested_repo() {
    let source = dirs(vec![root(), at(&["app"])], vec![root(), at(&["app"])]);
    assert_eq!(
        list_folder_repos(&root(), &source, None),
        [root(), at(&["app"])]
    );
}

// ... > finds repos nested in plain directories and ignores the plain directories
#[test]
fn repos_are_found_under_plain_directories() {
    let source = dirs(
        vec![root(), at(&["apps"]), at(&["apps", "web"]), at(&["notes"])],
        vec![at(&["apps", "web"])],
    );
    assert_eq!(
        list_folder_repos(&root(), &source, None),
        [at(&["apps", "web"])]
    );
}

// ... > finds linked worktrees under .worktrees of a repo
#[test]
fn repos_include_linked_worktrees() {
    let source = dirs(
        vec![
            root(),
            at(&["app"]),
            at(&["app", ".worktrees"]),
            at(&["app", ".worktrees", "feat-login"]),
        ],
        vec![at(&["app"]), at(&["app", ".worktrees", "feat-login"])],
    );
    assert_eq!(
        list_folder_repos(&root(), &source, None),
        [at(&["app"]), at(&["app", ".worktrees", "feat-login"])]
    );
}

// ... > skips node_modules and dot-directories other than .worktrees
#[test]
fn repos_skip_node_modules_and_dot_directories() {
    let source = dirs(
        vec![
            root(),
            at(&["node_modules"]),
            at(&["node_modules", "pkg"]),
            at(&[".cache"]),
            at(&[".cache", "repo"]),
            at(&[".hidden"]),
            at(&[".hidden", "repo"]),
        ],
        vec![
            at(&["node_modules", "pkg"]),
            at(&[".cache", "repo"]),
            at(&[".hidden", "repo"]),
        ],
    );
    assert_eq!(list_folder_repos(&root(), &source, None).len(), 0);
}

// ... > descends at most maxDepth levels below the folder root
#[test]
fn repos_descend_at_most_max_depth() {
    let source = dirs(
        vec![
            root(),
            at(&["a"]),
            at(&["a", "b"]),
            at(&["a", "b", "c"]),
            at(&["a", "b", "c", "d"]),
        ],
        vec![at(&["a", "b", "c"]), at(&["a", "b", "c", "d"])],
    );
    assert_eq!(
        list_folder_repos(&root(), &source, None),
        [at(&["a", "b", "c"])]
    );
    assert_eq!(
        list_folder_repos(&root(), &source, Some(4)),
        [at(&["a", "b", "c"]), at(&["a", "b", "c", "d"])]
    );
}

// ... > lists each canonical path once
#[test]
fn repos_list_each_canonical_path_once() {
    let mut source = dirs(
        vec![root(), at(&["app"]), at(&["link"])],
        vec![at(&["app"]), at(&["link"])],
    );
    source.aliases.insert(at(&["link"]), at(&["app"]));
    assert_eq!(list_folder_repos(&root(), &source, None), [at(&["app"])]);
}

// ... > sorts the result ascending
#[test]
fn repos_are_sorted_ascending() {
    let source = dirs(
        vec![root(), at(&["zeta"]), at(&["alpha"]), at(&["mid"])],
        vec![at(&["zeta"]), at(&["alpha"]), at(&["mid"])],
    );
    assert_eq!(
        list_folder_repos(&root(), &source, None),
        [at(&["alpha"]), at(&["mid"]), at(&["zeta"])]
    );
}

// ... > caps the result at 200 paths
#[test]
fn repos_are_capped_at_200() {
    let names: Vec<String> = (0..205).map(|i| format!("repo-{i:03}")).collect();
    let mut all = vec![root()];
    all.extend(names.iter().map(|name| at(&[name])));
    let source = dirs(all.clone(), all[1..].to_vec());
    let repos = list_folder_repos(&root(), &source, None);
    assert_eq!(repos.len(), 200);
    assert_eq!(repos[0], at(&["repo-000"]));
    assert_eq!(repos[199], at(&["repo-199"]));
}

// ... > returns an empty list when the tree holds no repo
#[test]
fn repos_are_empty_without_a_repo() {
    assert_eq!(
        list_folder_repos(&root(), &dirs(vec![root(), at(&["docs"])], vec![]), None).len(),
        0
    );
}

// Extra (no Node test): the std::fs sources read a real directory the way Node's do.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "builds a real temp tree for the std::fs sources"
)]
fn fs_sources_read_a_real_tree() {
    let base = std::env::temp_dir().join(format!("pa-work-items-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let agents = base.join(".omp").join("agents");
    std::fs::create_dir_all(&agents).unwrap();
    std::fs::write(
        agents.join("helper.md"),
        agent_text(&["description: disk helper"]),
    )
    .unwrap();
    std::fs::write(agents.join("notes.txt"), "x").unwrap();
    std::fs::create_dir_all(base.join("app").join(".git")).unwrap();
    std::fs::create_dir_all(base.join("node_modules").join("pkg").join(".git")).unwrap();
    let root = base.to_string_lossy().into_owned();

    let loaded = load_agent_catalog(
        &AgentCatalogOptions {
            home_dir: node_join(&[&root, "nohome"]),
            folder_root: root.clone(),
            repos: vec![],
        },
        &FsAgentFileSource,
    );
    assert_eq!(
        find_agent(&loaded, "helper").map(|a| a.description.as_str()),
        Some("disk helper")
    );
    let repos = list_folder_repos(&root, &FsRepoScanSource, None);
    assert_eq!(repos.len(), 1);
    assert!(repos[0].ends_with("app"));
    assert!(!repos[0].starts_with("\\\\?\\"));
    std::fs::remove_dir_all(&base).unwrap();
}
