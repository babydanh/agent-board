//! F4: the accounts a conductor can use. Names and states only.

use std::sync::Arc;

use pa_orchestra::contract::accounts::{Accounts, Choose, List};
use serde_json::Value;

use super::feature::{Answer, Context, Feature, Request, Spec, Task, UNKNOWN_COMMAND, data};

pub(super) const SPEC: Spec = Spec {
    name: "accounts",
    build: Some(build),
};

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Choices {
        context: Arc::clone(context),
    })
}

struct Choices {
    context: Arc<Context>,
}

impl Choices {
    fn answer(&self, request: &Request) -> Answer {
        let service = &self.context.service;
        match request.name.as_str() {
            "accounts.list" => {
                let List { engine } = request.params()?;
                data(Accounts {
                    accounts: service.accounts(engine),
                })
            }
            "accounts.choose" => {
                let Choose { id, account } = request.params()?;
                service.choose_account(&id, account.as_deref())?;
                Ok(Value::Null)
            }
            _ => Err(UNKNOWN_COMMAND.to_owned()),
        }
    }
}

impl Feature for Choices {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move { self.answer(&request) })
    }
}
