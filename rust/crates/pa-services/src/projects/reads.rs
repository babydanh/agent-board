//! The projects slice's read state: the store, the tree caches, transcript
//! facts and the tree build sockets share.
//!
//! Scope: one `ProjectReads` per host process (a field of the slice's state,
//! never a static), so every socket refreshing within 3 s gets the same build
//! (`TREE_REUSE_MS` of handler.ts). Nothing here is per socket.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::OnceCell;

use crate::ledger::text::now_ms;

use super::error::ProjectError;
use super::progress::SessionFacts;
use super::store::{ProjectStore, ProjectStoreOptions};
use super::tree::{TreeCaches, TreeRequest, TreeSnapshot, TreeSource, build_tree};

/// A tree build runs git across every checkout; sockets refreshing together share one.
const TREE_REUSE_MS: i64 = 3_000;

type SharedTree = Arc<OnceCell<Arc<TreeSnapshot>>>;

/// The last full build and when it started.
struct RecentBuild {
    at: i64,
    tree: SharedTree,
}

/// What the projects slice reads, held once per host process.
pub(crate) struct ProjectReads {
    pub(crate) store: ProjectStore,
    pub(crate) caches: TreeCaches,
    pub(crate) facts: SessionFacts,
    recent: Mutex<Option<RecentBuild>>,
}

impl ProjectReads {
    /// The store, config and Claude transcripts under `home`.
    pub(crate) fn new(home: &Path) -> Self {
        Self::from_parts(
            ProjectStore::new(ProjectStoreOptions::for_home(home)),
            SessionFacts::new(home),
        )
    }

    pub(crate) fn from_parts(store: ProjectStore, facts: SessionFacts) -> Self {
        Self {
            store,
            caches: TreeCaches::default(),
            facts,
            recent: Mutex::new(None),
        }
    }

    fn recent(&self) -> std::sync::MutexGuard<'_, Option<RecentBuild>> {
        self.recent.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The full tree, shared with any build started in the last 3 s; a failed build is not kept.
    pub(crate) async fn tree(
        &self,
        source: &dyn TreeSource,
        request: &TreeRequest,
    ) -> Result<Arc<TreeSnapshot>, ProjectError> {
        let shared = {
            let mut recent = self.recent();
            let now = now_ms();
            match recent.as_ref() {
                Some(build) if now - build.at < TREE_REUSE_MS => Arc::clone(&build.tree),
                _ => {
                    let tree = SharedTree::default();
                    *recent = Some(RecentBuild {
                        at: now,
                        tree: Arc::clone(&tree),
                    });
                    tree
                }
            }
        };
        let built = shared
            .get_or_try_init(|| async {
                build_tree(&self.store, &self.caches, source, request)
                    .await
                    .map(Arc::new)
            })
            .await;
        match built {
            Ok(tree) => Ok(Arc::clone(tree)),
            Err(error) => {
                let mut recent = self.recent();
                if recent
                    .as_ref()
                    .is_some_and(|build| Arc::ptr_eq(&build.tree, &shared))
                {
                    *recent = None;
                }
                Err(error)
            }
        }
    }

    /// Folders and their sessions only, no git: sent first when the full build is slow.
    pub(crate) async fn quick_tree(
        &self,
        source: &dyn TreeSource,
        request: &TreeRequest,
    ) -> Result<TreeSnapshot, ProjectError> {
        let quick = TreeRequest {
            sessions_only: true,
            ..request.clone()
        };
        build_tree(&self.store, &self.caches, source, &quick).await
    }

    /// After a change the user made: the next tree is built again and its changes recounted.
    pub(crate) fn forget(&self) {
        *self.recent() = None;
        self.caches.forget_change_counts();
    }
}
