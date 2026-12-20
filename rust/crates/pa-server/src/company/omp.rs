//! The installed OMP as the Rust board finds and runs it: `resolveNativeLaunch`
//! on the real machine, and the catalog read (`ompModelsCatalog.ts`).
//!
//! Scope: stateless; each read resolves the command again (Node caches the
//! catalog for its TTL; this port does not, see the 3.10 report).

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use pa_domain::company::native_launch::{
    LaunchHost, LaunchInput, RunnerCommand, resolve_native_launch,
};
use serde_json::{Value, json};

use crate::company::error::Failure;

/// `COMPANY_MODEL_CATALOG_TIMEOUT_MS`.
const CATALOG_TIMEOUT: Duration = Duration::from_secs(30);

/// [`LaunchHost`] over this machine.
#[derive(Debug, Clone, Copy, Default)]
pub struct OsLaunchHost;

impl LaunchHost for OsLaunchHost {
    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }
    fn read(&self, path: &Path) -> Option<Vec<u8>> {
        std::fs::read(path).ok()
    }
    fn env(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }
    fn exec_path(&self) -> PathBuf {
        std::env::current_exe().unwrap_or_default()
    }
    fn resolve_package_manifest(&self, dist_dir: &Path, package: &str) -> Option<PathBuf> {
        // Node's resolution from <dist>/noop.js: node_modules of each ancestor.
        dist_dir
            .ancestors()
            .map(|dir| dir.join("node_modules").join(package).join("package.json"))
            .find(|manifest| manifest.is_file())
    }
}

/// The OMP command the company runs: `resolveNativeLaunch(..).command`.
///
/// # Errors
/// The first missing prerequisite, with Node's code and message.
pub fn omp_command(dist_dir: &Path) -> Result<RunnerCommand, Failure> {
    let input = LaunchInput {
        runner_command: None,
        extension_path: None,
        helper_path: None,
        dist_dir: dist_dir.to_path_buf(),
    };
    resolve_native_launch(&OsLaunchHost, input)
        .map(|resolution| resolution.command)
        .map_err(|error| Failure::new(error.code, error.message))
}

/// The `{file, args, cwd}` the usage and reaper slices ask for.
///
/// # Errors
/// As [`omp_command`].
pub fn usage_command(dist_dir: &Path, cwd: &str) -> Result<Value, Failure> {
    let command = omp_command(dist_dir)?;
    Ok(json!({ "file": command.file, "args": command.args, "cwd": cwd }))
}

/// `COMPANY_MODEL_ROLES_TIMEOUT_MS`.
const MODEL_ROLES_TIMEOUT: Duration = Duration::from_secs(15);

/// `readCompanyModelRoles`: the host OMP's model roles, else the documented fallback with
/// Node's diagnostic.
pub async fn model_roles(
    dist_dir: &Path,
    cwd: &str,
) -> pa_domain::company::state::CompanyModelResolution {
    use pa_domain::company::state::{
        ModelSource, parse_host_model_roles_payload, resolve_company_model_roles,
    };
    let fallback = |diagnostic: &str| {
        let mut resolution = resolve_company_model_roles(None);
        resolution.diagnostic = Some(diagnostic.to_owned());
        resolution
    };
    let Ok(command) = omp_command(dist_dir) else {
        return fallback("the OMP command could not be started to read the host model roles");
    };
    if command.file.trim().is_empty() {
        return fallback("the OMP command has no executable to read model roles with");
    }
    let mut args = command.args.clone();
    args.extend(["config", "get", "modelRoles", "--json"].map(str::to_owned));
    let ran = match run(&command.file, &args, cwd, MODEL_ROLES_TIMEOUT).await {
        Ok(Some(ran)) => ran,
        Ok(None) => return fallback("the host OMP did not report its model roles in time"),
        Err(_) => {
            return fallback("the OMP command could not be started to read the host model roles");
        }
    };
    let roles = parse_host_model_roles_payload(&String::from_utf8_lossy(&ran.stdout));
    let mut resolution = resolve_company_model_roles(Some(&roles));
    if resolution.source != ModelSource::Fallback {
        return resolution;
    }
    match ran.code {
        None => {
            return fallback("the OMP command could not be started to read the host model roles");
        }
        Some(code) if code != 0 => {
            return fallback("the host OMP has no readable modelRoles configuration");
        }
        Some(_) => {}
    }
    resolution.diagnostic =
        Some("the host OMP reported no usable plan/advisor/task/default model roles".to_owned());
    resolution
}

/// One finished run: exit code (None when killed by a signal) and stdout.
struct Ran {
    code: Option<i32>,
    stdout: Vec<u8>,
}

/// Runs `file args` (argv only, no shell) in `cwd` with a deadline; None when it timed out.
async fn run(
    file: &str,
    args: &[String],
    cwd: &str,
    deadline: Duration,
) -> std::io::Result<Option<Ran>> {
    let mut command = tokio::process::Command::new(file);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW, as execFile's windowsHide
    let child = command.spawn()?;
    match tokio::time::timeout(deadline, child.wait_with_output()).await {
        Ok(output) => output.map(|o| {
            Some(Ran {
                code: o.status.code(),
                stdout: o.stdout,
            })
        }),
        Err(_) => Ok(None),
    }
}

fn unavailable(reason: &str) -> Failure {
    Failure::new(
        "model_catalog_unavailable",
        format!("The model catalog could not be read: {reason}."),
    )
}

fn strings(value: &Value) -> Option<Vec<Value>> {
    let items = value.as_array()?;
    items.iter().all(Value::is_string).then(|| items.clone())
}

/// `parseRow` + `buildCompanyModelCatalog` for one row.
fn catalog_entry(row: &Value) -> Result<Value, Failure> {
    let malformed = || unavailable("the installed OMP listed a model this build cannot read");
    let provider = row
        .get("provider")
        .and_then(Value::as_str)
        .ok_or_else(malformed)?;
    let id = row
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(malformed)?;
    let selector = row
        .get("selector")
        .and_then(Value::as_str)
        .ok_or_else(malformed)?;
    let input = row.get("input").and_then(strings).ok_or_else(malformed)?;
    let thinking = match row.get("thinking") {
        Some(Value::Null) => Vec::new(),
        Some(levels) => strings(levels).ok_or_else(malformed)?,
        None => return Err(malformed()),
    };
    Ok(json!({
        "id": selector,
        "provider": provider,
        "model": id,
        "thinking": thinking,
        "acceptsImages": input.contains(&json!("image")),
        "credentialsConfigured": true,
    }))
}

/// `parseOmpModelsPayload` + `buildCompanyModelCatalog`.
///
/// # Errors
/// `model_catalog_unavailable` for anything but a well-formed list.
pub fn parse_catalog(stdout: &[u8]) -> Result<Vec<Value>, Failure> {
    let no_list = || unavailable("the installed OMP printed no JSON model list");
    let payload: Value = serde_json::from_slice(stdout).map_err(|_| no_list())?;
    let models = payload
        .get("models")
        .and_then(Value::as_array)
        .ok_or_else(no_list)?;
    models.iter().map(catalog_entry).collect()
}

/// `readOmpModelsCatalog` through the installed OMP, run in `cwd`.
///
/// # Errors
/// `model_catalog_unavailable` with Node's reason.
pub async fn model_catalog(dist_dir: &Path, cwd: &str) -> Result<Vec<Value>, Failure> {
    let command = omp_command(dist_dir)?;
    if command.file.trim().is_empty() {
        return Err(unavailable(
            "the OMP command has no executable to list models with",
        ));
    }
    let mut args = command.args.clone();
    args.extend(["models".to_owned(), "--json".to_owned()]);
    let ran = run(&command.file, &args, cwd, CATALOG_TIMEOUT)
        .await
        .map_err(|_| unavailable("the installed OMP could not be asked for its models"))?
        .ok_or_else(|| unavailable("the installed OMP did not list its models in time"))?;
    match ran.code {
        None => Err(unavailable("the installed OMP could not be started")),
        Some(0) => parse_catalog(&ran.stdout),
        Some(_) => Err(unavailable(
            "the installed OMP exited without listing its models",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_catalog_row_becomes_a_board_entry() {
        let stdout = br#"{"models":[{"provider":"p","id":"m","selector":"p/m","input":["text","image"],"thinking":null}]}"#;
        assert_eq!(
            parse_catalog(stdout).expect("parsed"),
            vec![
                json!({ "id": "p/m", "provider": "p", "model": "m", "thinking": [], "acceptsImages": true, "credentialsConfigured": true })
            ]
        );
        assert_eq!(
            parse_catalog(b"nope").expect_err("no json").code,
            "model_catalog_unavailable"
        );
        assert!(parse_catalog(br#"{"models":[{"provider":"p"}]}"#).is_err());
    }
}
