//! The disk sources of the agent catalog and the repo scan (`agentCatalog.ts`, `folderRepos.ts`):
//! the rules live in pa-domain, which is IO-free; these read the real disk for them.

use std::path::Path;

use pa_domain::company::work_items::catalog::{AgentFileSource, RepoScanSource};
use pa_domain::company::work_items::js::{node_join, node_normalize};

/// Reads agent files from the real disk. A missing or unreadable directory lists as empty.
#[derive(Debug, Clone, Copy, Default)]
pub struct FsAgentFileSource;

impl AgentFileSource for FsAgentFileSource {
    fn list_markdown(&self, dir: &str) -> Result<Vec<String>, String> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Ok(Vec::new());
        };
        // Node's `endsWith('.md')` is case-sensitive too.
        #[expect(
            clippy::case_sensitive_file_extension_comparisons,
            reason = "parity with Node's endsWith('.md')"
        )]
        let files = entries
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_type()
                    .is_ok_and(|kind| kind.is_file() || kind.is_symlink())
            })
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".md"))
            .map(|name| node_join(&[dir, &name]))
            .collect();
        Ok(files)
    }

    fn read(&self, file: &str) -> Result<String, String> {
        std::fs::read(file)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .map_err(|error| error.to_string())
    }
}

/// Scans the real disk. Symbolic-linked directories are not followed.
#[derive(Debug, Clone, Copy, Default)]
pub struct FsRepoScanSource;

impl RepoScanSource for FsRepoScanSource {
    fn list_directories(&self, dir: &str) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| node_join(&[dir, &entry.file_name().to_string_lossy()]))
            .collect()
    }

    fn has_git_entry(&self, dir: &str) -> bool {
        Path::new(&node_join(&[dir, ".git"])).exists()
    }

    fn canonical(&self, candidate: &str) -> String {
        match std::fs::canonicalize(candidate) {
            Ok(real) => strip_verbatim(&real.to_string_lossy()),
            Err(_) => node_normalize(candidate),
        }
    }
}

/// Drops the `\\\\?\\` prefix Windows `canonicalize` adds, so the path reads as Node's `realpath`.
fn strip_verbatim(path: &str) -> String {
    if let Some(unc) = path.strip_prefix("\\\\?\\UNC\\") {
        return format!("\\\\{unc}");
    }
    path.strip_prefix("\\\\?\\").unwrap_or(path).to_owned()
}

#[cfg(test)]
mod tests {
    use pa_domain::company::work_items::catalog::{
        AgentCatalogOptions, find_agent, list_folder_repos, load_agent_catalog,
    };

    use super::*;

    fn agent_text(lines: &[&str]) -> String {
        let mut all = vec!["---"];
        all.extend_from_slice(lines);
        all.extend_from_slice(&["---", "Body text."]);
        all.join("\n")
    }

    // The std::fs sources read a real directory the way Node's do.
    #[test]
    fn fs_sources_should_read_a_real_tree() {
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
}
