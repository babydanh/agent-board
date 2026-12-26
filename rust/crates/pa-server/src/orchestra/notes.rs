//! A conductor's notebook for the user: read it, set it right, throw it away.

use std::sync::Arc;

use pa_orchestra::contract::notes::{Named, Notes, Write};
use serde_json::Value;

use super::feature::{Answer, Context, Feature, Request, Spec, Task, UNKNOWN_COMMAND, data};

pub(super) const SPEC: Spec = Spec {
    name: "notes",
    build: Some(build),
};

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Book {
        context: Arc::clone(context),
    })
}

struct Book {
    context: Arc<Context>,
}

impl Book {
    fn answer(&self, request: &Request) -> Answer {
        let service = &self.context.service;
        match request.name.as_str() {
            "notes.read" => {
                let Named { id } = request.params()?;
                let text = service.read_notes(&id)?;
                data(Notes { text })
            }
            "notes.write" => {
                let Write { id, text } = request.params()?;
                service.write_notes(&id, &text).map(|()| Value::Null)
            }
            _ => Err(UNKNOWN_COMMAND.to_owned()),
        }
    }
}

impl Feature for Book {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move { self.answer(&request) })
    }
}
