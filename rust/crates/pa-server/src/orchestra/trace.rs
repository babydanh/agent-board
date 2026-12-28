//! What every conductor and worker ran, for the user: the list a page at a time, and one output whole.

use std::sync::Arc;

use pa_orchestra::contract::trace::Read;

use super::feature::{Answer, Context, Feature, Request, Spec, Task, UNKNOWN_COMMAND, data};

pub(super) const SPEC: Spec = Spec {
    name: "trace",
    build: Some(build),
};

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Trace {
        context: Arc::clone(context),
    })
}

struct Trace {
    context: Arc<Context>,
}

impl Feature for Trace {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move {
            let service = &self.context.service;
            match request.name.as_str() {
                "trace.list" => data(service.trace_list(request.params()?).await?),
                "trace.read" => {
                    let Read { id } = request.params()?;
                    data(service.trace_read(&id).await?)
                }
                _ => Err(UNKNOWN_COMMAND.to_owned()),
            }
        })
    }
}
