//! F8: cloud machines, and a conductor's work given to one. Reading never wakes a machine; nothing
//! leaves this computer before the user said yes to a plan.

mod bases;
pub(super) mod cloud;
mod homes;
mod parts;
#[cfg(test)]
mod parts_tests;
pub(super) mod plans;
mod ready;
mod rest;
mod route;
#[cfg(test)]
pub(super) mod tests;
mod tidy;

use std::sync::Arc;
use std::time::Duration;

use pa_orchestra::contract::machines::{Give, Open, PlanWork};
use pa_orchestra::wire::Orchestra;
use serde_json::Value;

use self::cloud::{Cloud, Service};
use super::feature::{Answer, Context, Feature, Push, Request, Spec, Task, UNKNOWN_COMMAND, data};

pub(super) const SPEC: Spec = Spec {
    name: "machines",
    build: Some(build),
};

/// How often an open view asks again.
const EVERY: Duration = Duration::from_secs(20);
const NO_CONDUCTOR: &str = "Không thấy nhạc trưởng này";

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Machines {
        context: Arc::clone(context),
        cloud: Cloud::new(Box::new(Service::default())),
    })
}

struct Machines {
    context: Arc<Context>,
    cloud: Cloud,
}

impl Machines {
    fn orchestra(&self, id: &str) -> Result<Orchestra, String> {
        let found = self.context.service.orchestra(id);
        found.ok_or_else(|| NO_CONDUCTOR.to_owned())
    }

    async fn answer(&self, request: Request) -> Answer {
        match request.name.as_str() {
            "machines.plan" => {
                let PlanWork { id, machine, text } = request.params()?;
                let orchestra = self.orchestra(&id)?;
                // What the user forbids goes with the work, wherever it runs.
                let rules = self.context.service.rules_of(&orchestra.id);
                let text = plans::forbidding(rules, &text);
                data(self.cloud.plan(&orchestra, &machine, &text).await?)
            }
            "machines.give" => {
                let Give { plan_id } = request.params()?;
                let id = self.cloud.owner(&plan_id)?;
                self.cloud.give(&self.orchestra(&id)?, &plan_id).await?;
                Ok(Value::Null)
            }
            _ => Err(UNKNOWN_COMMAND.to_owned()),
        }
    }

    async fn feed(&self, request: Request, push: Push) -> Result<(), String> {
        let work = match request.name.as_str() {
            "machines" => None,
            "machines.work" => Some(request.params::<Open>()?.id),
            _ => return Err(UNKNOWN_COMMAND.to_owned()),
        };
        let mut shown = None;
        loop {
            let now = match &work {
                None => data(self.cloud.machines().await)?,
                Some(id) => data(self.cloud.work(id).await)?,
            };
            if shown.as_ref() != Some(&now) {
                push.send(&now).await?;
                shown = Some(now);
            }
            tokio::time::sleep(EVERY).await;
        }
    }
}

impl Feature for Machines {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move { self.answer(request).await })
    }

    fn open(self: Arc<Self>, request: Request, push: Push) -> Task<Result<(), String>> {
        Box::pin(async move { self.feed(request, push).await })
    }

    /// A page that opens again must find the work it gave.
    fn busy(&self) -> bool {
        self.cloud.busy()
    }
}
