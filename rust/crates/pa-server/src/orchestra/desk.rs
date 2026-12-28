//! The desk: everything that waits for the user, answered in one place.

use std::sync::Arc;
use std::time::Duration;

use pa_orchestra::contract::desk::{Answer as Given, Back, Later};
use serde_json::Value;

use super::feature::{Answer, Context, Feature, Push, Request, Spec, Task, UNKNOWN_COMMAND};

/// Every line of every worker is a change: looked through once for all of this long.
const GATHER: Duration = Duration::from_millis(100);

pub(super) const SPEC: Spec = Spec {
    name: "desk",
    build: Some(build),
};

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Desk {
        context: Arc::clone(context),
    })
}

struct Desk {
    context: Arc<Context>,
}

impl Feature for Desk {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move {
            let service = &self.context.service;
            match request.name.as_str() {
                "desk.answer" => {
                    let Given { id, values } = request.params()?;
                    service.answer_desk(&id, values).await?;
                }
                "desk.back" => {
                    let Back { id, text } = request.params()?;
                    service.ask_back(&id, &text).await?;
                }
                "desk.later" => {
                    let Later { id, on } = request.params()?;
                    service.put_off(&id, on)?;
                }
                _ => return Err(UNKNOWN_COMMAND.to_owned()),
            }
            Ok(Value::Null)
        })
    }

    fn open(self: Arc<Self>, _: Request, push: Push) -> Task<Result<(), String>> {
        Box::pin(async move {
            let service = &self.context.service;
            let mut changes = service.changes();
            let mut last = None;
            loop {
                let now = service.desk();
                if last.as_ref() != Some(&now) {
                    push.send(&now).await?;
                    last = Some(now);
                }
                if changes.changed().await.is_err() {
                    return Ok(());
                }
                tokio::time::sleep(GATHER).await;
            }
        })
    }
}
