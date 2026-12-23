//! F9: what "/" offers in the message box: the skills and prompts of Claude Code, of the user and
//! of the conductor's project. Read on each request; nothing is written or run.

mod scan;

use std::path::PathBuf;
use std::sync::Arc;

use pa_orchestra::contract::library::{Item, List, Read, Text};

use super::feature::{Answer, Context, Feature, Request, Spec, Task, UNKNOWN_COMMAND, data};
use super::shared::paging::page;

pub(super) const SPEC: Spec = Spec {
    name: "library",
    build: Some(build),
};

const PER_PAGE: usize = 50;
/// Longest text `library.read` shows.
const READ_BYTES: usize = 64 * 1024;
const GONE: &str = "Không còn mục này";

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Library {
        context: Arc::clone(context),
    })
}

struct Library {
    context: Arc<Context>,
}

impl Library {
    /// The entries of the user and, with a conductor, of its project.
    async fn scan(&self, id: Option<&str>) -> Result<Vec<scan::Entry>, String> {
        let Context { config, service } = &*self.context;
        // The folder the conductor's program reads: that of its account, when it has one.
        let account = id.and_then(|id| Some((scan::account_tag(id), service.account_folder(id)?)));
        let user = account.unwrap_or_else(|| ("user".to_owned(), config.claude_home.clone()));
        let conductor = id.and_then(|id| service.orchestra(id));
        let project = conductor.map(|o| (o.id, PathBuf::from(o.folder)));
        let scanned = tokio::task::spawn_blocking(move || scan::entries(user, project));
        scanned.await.map_err(|error| error.to_string())
    }

    async fn list(&self, wanted: List) -> Answer {
        let query = wanted.query.unwrap_or_default().to_lowercase();
        let has = |text: &str| text.to_lowercase().contains(&query);
        let items: Vec<Item> = self
            .scan(wanted.id.as_deref())
            .await?
            .into_iter()
            .map(|entry| entry.item)
            .filter(|item| has(&item.name) || has(&item.description))
            .collect();
        data(page(items, wanted.after.as_deref(), PER_PAGE))
    }

    async fn read(&self, wanted: Read) -> Answer {
        // The page names an item, never a path: it is looked up again among what is offered.
        let id = scan::conductor_of(&wanted.item_id);
        let entries = self.scan(id).await?;
        let entry = entries
            .into_iter()
            .find(|entry| entry.item.item_id == wanted.item_id);
        let path = entry.ok_or(GONE)?.path;
        let read = tokio::task::spawn_blocking(move || scan::head(&path, READ_BYTES));
        let (text, truncated) = read.await.map_err(|error| error.to_string())?.ok_or(GONE)?;
        data(Text { text, truncated })
    }
}

impl Feature for Library {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move {
            match request.name.as_str() {
                "library.list" => self.list(request.params()?).await,
                "library.read" => self.read(request.params()?).await,
                _ => Err(UNKNOWN_COMMAND.to_owned()),
            }
        })
    }
}
