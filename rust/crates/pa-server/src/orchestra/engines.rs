//! F3: the programs that can conduct. A conductor's engine is chosen when it is created.

use std::ffi::OsStr;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use pa_orchestra::contract::engines::{EngineInfo, Engines};
use pa_orchestra::wire::Engine;
use tokio::process::Command;

use super::feature::{Answer, Context, Feature, Request, Spec, Task, UNKNOWN_COMMAND, data};
use super::omp;

pub(super) const SPEC: Spec = Spec {
    name: "engines",
    build: Some(build),
};

const VERSION_TIMEOUT: Duration = Duration::from_secs(10);
/// `CREATE_NO_WINDOW` process creation flag (Win32).
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const NO_CLAUDE: &str = "Chưa cài Claude Code";
const NO_OMP: &str = "Chưa cài omp";
const OMP_SHARES: &str = "Việc song song dùng chung thư mục dự án";

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Programs {
        context: Arc::clone(context),
    })
}

struct Programs {
    context: Arc<Context>,
}

impl Programs {
    async fn list(&self) -> Engines {
        let config = &self.context.config;
        let version = version(&config.claude).await;
        let omp = omp::command(config).is_some();
        let claude = EngineInfo {
            id: Engine::Claude,
            name: "Claude Code".to_owned(),
            installed: version.is_some(),
            note: version.is_none().then(|| NO_CLAUDE.to_owned()),
            version,
        };
        let omp = EngineInfo {
            id: Engine::Omp,
            name: "omp".to_owned(),
            installed: omp,
            version: None,
            note: Some(if omp { OMP_SHARES } else { NO_OMP }.to_owned()),
        };
        Engines {
            engines: vec![claude, omp],
        }
    }
}

/// The first word `program --version` prints; `None` when it does not run.
async fn version(program: &OsStr) -> Option<String> {
    let mut command = Command::new(program);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let run = tokio::time::timeout(VERSION_TIMEOUT, command.output()).await;
    let out = run.ok()?.ok().filter(|out| out.status.success())?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.split_whitespace().next().map(str::to_owned)
}

impl Feature for Programs {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move {
            match request.name.as_str() {
                "engines.list" => data(self.list().await),
                _ => Err(UNKNOWN_COMMAND.to_owned()),
            }
        })
    }
}
