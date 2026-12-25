//! F3: the programs that can conduct. A conductor's engine is chosen when it is created.

use std::ffi::OsStr;
use std::process::{Output, Stdio};
use std::sync::Arc;
use std::time::Duration;

use pa_domain::company::claude::cli::{AUTH_ARGS, AuthState, parse_auth_status};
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
const SIGN_IN: &str = "Chưa đăng nhập: mở trang Terminal, gõ claude auth login, rồi mở lại app";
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
        let claude = claude(&config.claude).await;
        let omp = omp::command(config).is_some();
        let omp = EngineInfo {
            id: Engine::Omp,
            name: "omp".to_owned(),
            installed: omp,
            version: None,
            signed_out: false,
            signed_in: false,
            note: Some(if omp { OMP_SHARES } else { NO_OMP }.to_owned()),
        };
        Engines {
            engines: vec![claude, omp],
        }
    }
}

/// Claude Code as it stands on this computer: there or not, signed in or not.
async fn claude(program: &OsStr) -> EngineInfo {
    let version = version(program).await;
    let auth = match version {
        Some(_) => auth(program).await,
        None => None,
    };
    let signed_out = auth == Some(AuthState::SignedOut);
    let note = match &version {
        None => Some(NO_CLAUDE),
        Some(_) => signed_out.then_some(SIGN_IN),
    };
    EngineInfo {
        id: Engine::Claude,
        name: "Claude Code".to_owned(),
        installed: version.is_some(),
        signed_out,
        signed_in: auth == Some(AuthState::SignedIn),
        note: note.map(str::to_owned),
        version,
    }
}

/// What `claude auth status` says. Only `loggedIn` and `authMethod` of the answer are read;
/// nothing of it is kept, and an answer that cannot be read accuses no one.
async fn auth(program: &OsStr) -> Option<AuthState> {
    let out = run(program, &AUTH_ARGS).await?;
    let text = String::from_utf8_lossy(&out.stdout);
    Some(parse_auth_status(out.status.code(), &text))
}

/// The first word `program --version` prints; `None` when it does not run.
async fn version(program: &OsStr) -> Option<String> {
    let out = run(program, &["--version"]).await?;
    let out = Some(out).filter(|out| out.status.success())?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.split_whitespace().next().map(str::to_owned)
}

/// What `program` answers to `args`, without a shell; `None` when it does not run in time.
async fn run(program: &OsStr, args: &[&str]) -> Option<Output> {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let run = tokio::time::timeout(VERSION_TIMEOUT, command.output()).await;
    run.ok()?.ok()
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

#[cfg(all(test, unix))]
#[expect(clippy::unwrap_used, reason = "a test stops at the first surprise")]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// A `claude` that answers `--version`, and `auth status` with what it is given.
    fn program(dir: &std::path::Path, answer: &str) -> std::path::PathBuf {
        let file = dir.join("claude");
        let script = format!(
            "#!/bin/sh\n[ \"$1\" = --version ] && {{ echo 2.1.0; exit 0; }}\necho '{answer}'\n"
        );
        std::fs::write(&file, script).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        file
    }

    #[tokio::test]
    async fn a_claude_that_is_not_signed_in_says_so_and_what_to_do() {
        let dir = std::env::temp_dir().join(format!("pa-engines-{}", std::process::id()));
        for (name, answer, out) in [
            ("out", r#"{"loggedIn":false}"#, true),
            ("in", r#"{"loggedIn":true,"authMethod":"claude.ai"}"#, false),
            ("odd", "not json", false),
        ] {
            let folder = dir.join(name);
            std::fs::create_dir_all(&folder).unwrap();
            let seen = claude(program(&folder, answer).as_os_str()).await;
            assert_eq!((seen.installed, seen.signed_out), (true, out), "{name}");
            assert_eq!(seen.note.is_some(), out, "{name}");
            // An answer that cannot be read says neither.
            assert_eq!(seen.signed_in, name == "in", "{name}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
