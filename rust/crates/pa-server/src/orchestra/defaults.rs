//! What a new session starts from, and the app's own switches. The conductors' service keeps them:
//! it is what makes the sessions.

use std::sync::Arc;

use serde_json::Value;

use super::feature::{Answer, Context, Feature, Request, Spec, Task, UNKNOWN_COMMAND, data};

pub(super) const SPEC: Spec = Spec {
    name: "defaults",
    build: Some(build),
};

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Defaults {
        context: Arc::clone(context),
    })
}

struct Defaults {
    context: Arc<Context>,
}

impl Defaults {
    async fn answer(&self, request: Request) -> Answer {
        let service = &self.context.service;
        match request.name.as_str() {
            "defaults.read" => data(service.defaults()),
            "defaults.write" => {
                let chosen = request.params()?;
                service.set_defaults(chosen).await.map(|()| Value::Null)
            }
            _ => Err(UNKNOWN_COMMAND.to_owned()),
        }
    }
}

impl Feature for Defaults {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move { self.answer(request).await })
    }
}
