//! A correction of the user's becomes a rule or a skill of the project, once they agreed to it.

use std::sync::Arc;

use pa_orchestra::contract::habit::{Ask, Keep, Named};
use serde_json::Value;

use super::feature::{Answer, Context, Feature, Request, Spec, Task, UNKNOWN_COMMAND};

pub(super) const SPEC: Spec = Spec {
    name: "habit",
    build: Some(build),
};

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Habits {
        context: Arc::clone(context),
    })
}

struct Habits {
    context: Arc<Context>,
}

impl Habits {
    fn answer(&self, request: &Request) -> Answer {
        let service = &self.context.service;
        let done = match request.name.as_str() {
            "habit.ask" => {
                let Ask { id, words } = request.params()?;
                service.ask_habit(&id, &words)
            }
            "habit.keep" => {
                let Keep { id, text, replace } = request.params()?;
                service.keep_habit(&id, &text, replace)
            }
            "habit.drop" => {
                let Named { id } = request.params()?;
                service.drop_habit(&id)
            }
            _ => Err(UNKNOWN_COMMAND.to_owned()),
        };
        done.map(|()| Value::Null)
    }
}

impl Feature for Habits {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move { self.answer(&request) })
    }
}
