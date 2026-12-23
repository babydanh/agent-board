//! F11: a read-only link to one conductor, for whoever holds it.
//!
//! The link has a listener, a router and a token of its own: the app's token runs commands as the
//! user and never goes near it. What a viewer gets is [`view`]; whatever a viewer sends is refused.
//! A link ends by hand, at its time, with its conductor and with the app.

mod capped;
mod links;
mod listener;
mod view;

use std::sync::Arc;
use std::time::Duration;

use pa_orchestra::contract::share::{Named, Start};

use super::feature::{Answer, Context, Feature, Push, Request, Spec, Task, UNKNOWN_COMMAND, data};
use links::Links;

pub(super) const SPEC: Spec = Spec {
    name: "share",
    build: Some(build),
};

/// A link lives from a minute to seven days.
const MAX_MINUTES: u32 = 7 * 24 * 60;

const BAD_TIME: &str = "Link sống từ 1 phút đến 7 ngày";
const NO_CONDUCTOR: &str = "Không thấy nhạc trưởng này";

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Share {
        context: Arc::clone(context),
        links: Arc::default(),
    })
}

struct Share {
    context: Arc<Context>,
    links: Arc<Links>,
}

impl Share {
    fn start(&self, wanted: &Start) -> Answer {
        if !(1..=MAX_MINUTES).contains(&wanted.minutes) {
            return Err(BAD_TIME.to_owned());
        }
        self.context
            .service
            .orchestra(&wanted.id)
            .ok_or(NO_CONDUCTOR)?;
        let lasts = Duration::from_secs(u64::from(wanted.minutes) * 60);
        self.open_link(&wanted.id, lasts)?;
        data(self.links.state_of(&wanted.id))
    }

    fn open_link(&self, id: &str, lasts: Duration) -> Result<(), String> {
        let config = &self.context.config;
        let folders = (config.static_dir.as_path(), config.home.as_path());
        listener::open(&self.links, &self.context.service, folders, id, lasts)
    }
}

impl Feature for Share {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move {
            match request.name.as_str() {
                "share.start" => self.start(&request.params()?),
                "share.end" => {
                    let named: Named = request.params()?;
                    self.links.end(&named.id);
                    Ok(serde_json::Value::Null)
                }
                _ => Err(UNKNOWN_COMMAND.to_owned()),
            }
        })
    }

    fn open(self: Arc<Self>, request: Request, push: Push) -> Task<Result<(), String>> {
        Box::pin(async move {
            let named: Named = request.params()?;
            let mut changed = self.links.changed();
            let mut last = None;
            loop {
                let state = self.links.state_of(&named.id);
                if last.as_ref() != Some(&state) {
                    push.send(&state).await?;
                    last = Some(state);
                }
                // Never an error: `self` holds the sender.
                let _ = changed.changed().await;
            }
        })
    }

    fn busy(&self) -> bool {
        self.links.any()
    }

    fn shutdown(self: Arc<Self>) -> Task<()> {
        Box::pin(async move { self.links.close().await })
    }
}

#[cfg(test)]
#[path = "share/tests.rs"]
mod tests;
