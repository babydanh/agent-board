//! Which tool servers a conductor starts. Names only.

use std::path::PathBuf;
use std::sync::Arc;

use pa_orchestra::contract::tools::{Choose, List, Servers};
use pa_orchestra::tools::server_names;
use serde_json::Value;

use super::feature::{Answer, Context, Feature, Request, Spec, Task, UNKNOWN_COMMAND, data};

pub(super) const SPEC: Spec = Spec {
    name: "tools",
    build: Some(build),
};
const NO_CONDUCTOR: &str = "Không có nhạc trưởng này";
const USER_FILE: &str = ".claude.json";

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Tools {
        context: Arc::clone(context),
    })
}

struct Tools {
    context: Arc<Context>,
}

impl Tools {
    /// The `.claude.json` of the account a conductor uses.
    fn user_file(&self, id: &str) -> PathBuf {
        let folder = self.context.service.account_folder(id);
        let named = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
        let folder = folder.or(named);
        folder
            .unwrap_or_else(|| self.context.config.home.clone())
            .join(USER_FILE)
    }

    async fn servers(&self, id: &str) -> Result<Servers, String> {
        let orchestra = self.context.service.orchestra(id).ok_or(NO_CONDUCTOR)?;
        let user = self.user_file(id);
        let read = move || server_names(&user, &orchestra.folder);
        let servers = tokio::task::spawn_blocking(read).await;
        Ok(Servers {
            servers: servers.map_err(|error| error.to_string())?,
        })
    }

    async fn answer(&self, request: &Request) -> Answer {
        match request.name.as_str() {
            "tools.list" => {
                let List { id } = request.params()?;
                data(self.servers(&id).await?)
            }
            "tools.choose" => {
                let Choose { id, tools } = request.params()?;
                self.context.service.choose_tools(&id, tools)?;
                Ok(Value::Null)
            }
            _ => Err(UNKNOWN_COMMAND.to_owned()),
        }
    }
}

impl Feature for Tools {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move { self.answer(&request).await })
    }
}
