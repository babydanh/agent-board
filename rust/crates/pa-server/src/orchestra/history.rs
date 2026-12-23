//! F7: search over what the conductors said and did, and over the activity ledger. Read-only; what
//! looks like a secret is hidden before it is searched, so it cannot be probed for.

mod older;
mod search;

use std::sync::Arc;

use pa_orchestra::contract::history::{HitKind, Read, Search};
use pa_orchestra::contract::{PastKind, PastLine};
use pa_orchestra::wire::{ChatBody, Orchestra};

use super::feature::{Answer, Context, Feature, Request, Spec, Task, UNKNOWN_COMMAND, data};
use super::sessions::claude;
use super::shared::paging::{page, page_back};

pub(super) const SPEC: Spec = Spec {
    name: "history",
    build: Some(build),
};

const HITS_PER_PAGE: usize = 30;
const MAX_HITS: usize = 300;
const MIN_QUERY_CHARS: usize = 2;
const MAX_QUERY_CHARS: usize = 200;

const BAD_QUERY: &str = "Gõ từ 2 đến 200 ký tự";
const GONE: &str = "Không còn cuộc trò chuyện này";

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(History {
        context: Arc::clone(context),
    })
}

struct History {
    context: Arc<Context>,
}

impl History {
    async fn search(&self, wanted: Search) -> Answer {
        let query = wanted.query.trim();
        if !(MIN_QUERY_CHARS..=MAX_QUERY_CHARS).contains(&query.chars().count()) {
            return Err(BAD_QUERY.to_owned());
        }
        let needle = search::fold(query);
        let takes = |kind| wanted.kind.is_none_or(|wanted| wanted == kind);
        let mut hits = search::conductors(&self.context.service.orchestras(), &needle);
        hits.retain(|hit| takes(hit.kind));
        if takes(HitKind::Session) {
            let claude_home = self.context.config.claude_home.clone();
            let orchestras = self.context.service.orchestras();
            let needle = needle.clone();
            let older = move || older::search(&claude_home, &orchestras, &needle);
            hits.extend(tokio::task::spawn_blocking(older).await.unwrap_or_default());
        }
        if takes(HitKind::Activity) {
            hits.extend(search::activity(self.context.config.home.clone(), &needle).await);
        }
        // Newest first; what has no time comes last.
        hits.sort_by_key(|hit| std::cmp::Reverse(hit.at));
        hits.truncate(MAX_HITS);
        data(page(hits, wanted.after.as_deref(), HITS_PER_PAGE))
    }

    async fn read(&self, wanted: Read) -> Answer {
        let lines = match wanted.hit_id.split_once(':') {
            Some(("c", id)) => lines(&self.context.service.orchestra(id).ok_or(GONE)?),
            Some(("s", id)) => self.session(id.to_owned()).await?,
            _ => return Err(GONE.to_owned()),
        };
        data(page_back(lines, wanted.after.as_deref()))
    }

    async fn session(&self, id: String) -> Result<Vec<PastLine>, String> {
        let claude_home = self.context.config.claude_home.clone();
        let orchestras = self.context.service.orchestras();
        let read = move || {
            let file = older::file(&claude_home, &orchestras, &id)?;
            Some(claude::conversation(&file))
        };
        let lines = tokio::task::spawn_blocking(read).await;
        Ok(lines.map_err(|error| error.to_string())?.ok_or(GONE)?)
    }
}

/// A conductor's chat as past lines; a job shows as what was started.
fn lines(orchestra: &Orchestra) -> Vec<PastLine> {
    let title = |id: &str| orchestra.jobs.iter().find(|job| job.id == id);
    let line = |at, kind, text: &str| PastLine {
        at: Some(at),
        kind,
        text: text.to_owned(),
    };
    orchestra
        .chat
        .iter()
        .filter_map(|item| match &item.body {
            ChatBody::User { text } => Some(line(item.at, PastKind::User, text)),
            ChatBody::Text { text } | ChatBody::Error { text } => {
                Some(line(item.at, PastKind::Text, text))
            }
            ChatBody::Job { job_id } => {
                title(job_id).map(|job| line(item.at, PastKind::Tool, &job.title))
            }
        })
        .collect()
}

impl Feature for History {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move {
            match request.name.as_str() {
                "history.search" => self.search(request.params()?).await,
                "history.read" => self.read(request.params()?).await,
                _ => Err(UNKNOWN_COMMAND.to_owned()),
            }
        })
    }
}
