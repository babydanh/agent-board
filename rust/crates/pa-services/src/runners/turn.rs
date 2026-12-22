//! The squad's leader and judge turns: omp print mode, Claude Code and agy (ports of the process
//! parts of `squadRunner.ts`, `claudeTurnRunner.ts` and `agyTurnRunner.ts`; what each outcome means
//! is `pa-domain`'s).

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pa_domain::company::claude::cli as claude_cli;
use pa_domain::company::leader::omp::{self, LeaderError, LiveReader, Phase};
use pa_domain::company::leader::turn::{
    SPAWN_ENOENT, TURN_TIMEOUT_MS, TurnOutcome, agy_turn_args, agy_turn_text, claude_turn_text,
};
use pa_rpc::{Hub, RpcError};
use serde_json::{Value, json};

use super::RunnersSettings;
use super::exec::{Cancel, Done, Exec, exec};
use super::wire::Turn;

/// The class Node rebuilds into its `SquadLeaderError`.
const ERROR_CLASS: &str = "SquadLeaderError";
/// Who an omp turn is for when Node names nobody.
const LEADER_LABEL: &str = "Đội trưởng";
/// Largest stdout an omp turn may print before its process is stopped.
const OMP_STDOUT_MAX_BYTES: usize = 8 * 1024 * 1024;
/// Largest stdout a Claude Code or agy turn may print before its process is stopped.
const TURN_STDOUT_MAX_BYTES: usize = 4 * 1024 * 1024;
/// Stderr kept from one turn; the rest is dropped.
const TURN_STDERR_MAX_BYTES: usize = 64 * 1024;

/// Runs one turn to its answer.
pub(super) async fn run_turn(
    hub: Hub,
    settings: Arc<RunnersSettings>,
    turn: Turn,
    cancel: Arc<Cancel>,
) -> Result<Value, RpcError> {
    let timeout = Duration::from_millis(turn.timeout_ms.unwrap_or(TURN_TIMEOUT_MS));
    let text = match turn.kind.as_str() {
        "omp" => omp_turn(&hub, &settings, &turn, timeout, &cancel).await?,
        "claude" => claude_turn(&settings, &turn, timeout, &cancel).await,
        "agy" => agy_turn(&settings, &turn, timeout, &cancel).await,
        other => {
            return Err(RpcError::InvalidParams(format!(
                "unknown turn kind {other}"
            )));
        }
    };
    match text {
        Ok(text) => Ok(json!({ "text": text })),
        Err(LeaderError(message)) => Err(RpcError::service(ERROR_CLASS, None, message)),
    }
}

fn missing(field: &str) -> RpcError {
    RpcError::InvalidParams(format!("a turn takes {field}"))
}

fn outcome(done: &Done) -> TurnOutcome {
    TurnOutcome {
        exit_code: done.exit_code,
        stdout: done.stdout.clone(),
        stderr: done.stderr.clone(),
        timed_out: done.timed_out,
        spawn_error: done.spawn_error.as_ref().map(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                SPAWN_ENOENT.to_owned()
            } else {
                error.to_string()
            }
        }),
    }
}

async fn claude_turn(
    settings: &RunnersSettings,
    turn: &Turn,
    timeout: Duration,
    cancel: &Cancel,
) -> Result<String, LeaderError> {
    let (Some(model), Some(schema), Some(label)) = (&turn.model, &turn.schema, &turn.label) else {
        return Err(LeaderError(
            "Claude Code turn: model, schema and label are required.".to_owned(),
        ));
    };
    let done = exec(
        Exec {
            program: settings.claude.clone(),
            args: claude_cli::turn_args(model, schema),
            cwd: PathBuf::from(&turn.cwd),
            stdin: Some(turn.prompt.clone()),
            timeout,
            stdout_cap: TURN_STDOUT_MAX_BYTES,
            stderr_cap: TURN_STDERR_MAX_BYTES,
        },
        cancel,
        None,
    )
    .await;
    claude_turn_text(&outcome(&done), label, cancel.is_cancelled())
}

async fn agy_turn(
    settings: &RunnersSettings,
    turn: &Turn,
    timeout: Duration,
    cancel: &Cancel,
) -> Result<String, LeaderError> {
    let (Some(schema), Some(label)) = (&turn.schema, &turn.label) else {
        return Err(LeaderError(
            "agy turn: schema and label are required.".to_owned(),
        ));
    };
    let done = exec(
        Exec {
            program: settings.agy.clone(),
            args: agy_turn_args(schema),
            cwd: PathBuf::from(&turn.cwd),
            stdin: Some(turn.prompt.clone()),
            timeout,
            stdout_cap: TURN_STDOUT_MAX_BYTES,
            stderr_cap: TURN_STDERR_MAX_BYTES,
        },
        cancel,
        None,
    )
    .await;
    agy_turn_text(&outcome(&done), label, cancel.is_cancelled())
}

/// An omp turn: the prompt in a private temp file, the process run without a shell and stdin closed.
async fn omp_turn(
    hub: &Hub,
    settings: &RunnersSettings,
    turn: &Turn,
    timeout: Duration,
    cancel: &Cancel,
) -> Result<Result<String, LeaderError>, RpcError> {
    let (Some(command), Some(model)) = (&turn.command, &turn.model) else {
        return Err(missing("command and model"));
    };
    let who = turn.label.as_deref().unwrap_or(LEADER_LABEL);
    let dir = make_prompt_dir(&settings.temp_dir, &turn.prompt)
        .map_err(|error| RpcError::service("Error", None, error.to_string()))?;
    let prompt_path = dir.0.join("prompt.md");
    let args = omp::leader_args(
        &command.args,
        model,
        turn.thinking.as_deref(),
        &prompt_path.to_string_lossy(),
    );
    let spec = Exec {
        program: OsString::from(&command.file),
        args: args.clone(),
        cwd: PathBuf::from(&turn.cwd),
        stdin: None,
        timeout,
        stdout_cap: OMP_STDOUT_MAX_BYTES,
        stderr_cap: TURN_STDERR_MAX_BYTES,
    };
    let started = Instant::now();
    let id = turn.id.clone();
    let live_hub = hub.clone();
    let mut reader = LiveReader::new();
    let mut listener = move |chunk: &str| {
        let now_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
        if let Some(live) = reader.on_chunk(chunk, now_ms) {
            live_hub.notify(
                "runners.turnLive",
                &json!({ "id": id, "live": live_json(&live) }),
            );
        }
    };
    let on_stdout: Option<&mut (dyn FnMut(&str) + Send)> =
        if turn.live { Some(&mut listener) } else { None };
    let done = exec(spec, cancel, on_stdout).await;
    drop(dir);
    Ok(omp_result(
        &done,
        &command.file,
        &args,
        who,
        cancel.is_cancelled(),
    ))
}

fn omp_result(
    done: &Done,
    file: &str,
    args: &[String],
    who: &str,
    aborted: bool,
) -> Result<String, LeaderError> {
    if aborted {
        return Err(omp::process_error(false, true, "", "", who));
    }
    if done.timed_out || done.overflow {
        return Err(omp::process_error(true, false, "", "", who));
    }
    if let Some(error) = &done.spawn_error {
        let message = if error.kind() == std::io::ErrorKind::NotFound {
            format!("spawn {file} ENOENT")
        } else {
            error.to_string()
        };
        return Err(omp::process_error(false, false, "", &message, who));
    }
    if done.exit_code != Some(0) {
        let message = format!("Command failed: {file} {}\n{}", args.join(" "), done.stderr);
        return Err(omp::process_error(
            false,
            false,
            &done.stderr,
            &message,
            who,
        ));
    }
    omp::leader_text_from_output(&done.stdout, who)
}

fn live_json(live: &omp::Live) -> Value {
    let phase = match live.phase {
        Phase::Thinking => "thinking",
        Phase::Writing => "writing",
    };
    match &live.text {
        Some(text) => json!({ "phase": phase, "chars": live.chars, "text": text }),
        None => json!({ "phase": phase, "chars": live.chars }),
    }
}

/// A turn's prompt directory, removed when dropped, so whatever ends the turn (its answer, an error,
/// its task going away) removes it: the prompt may hold anything the user typed.
struct PromptDir(PathBuf);

impl Drop for PromptDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A new `squad-leader-*` directory with the prompt in `prompt.md` (readable by this user only on POSIX).
fn make_prompt_dir(temp_dir: &Path, prompt: &str) -> std::io::Result<PromptDir> {
    let random = super::exec::random_name(12);
    let dir = temp_dir.join(format!("squad-leader-{random}"));
    std::fs::create_dir(&dir)?;
    let dir = PromptDir(dir);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let written = options
        .open(dir.0.join("prompt.md"))
        .and_then(|mut file| file.write_all(prompt.as_bytes()));
    written.map(|()| dir)
}
