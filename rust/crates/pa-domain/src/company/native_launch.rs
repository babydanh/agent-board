//! Native omp launch: the prerequisites a real OMP run needs (task 3.2, port-only
//! of `server/src/company/companyNativeLaunch.ts`; the Rust company uses it
//! from task 3.10).
//!
//! Everything here resolves a PATH and refuses rather than substitutes, as Node does:
//! no shell wrapper (a `.cmd`/`.bat`/`.ps1` target is refused, a JavaScript entry
//! is handed to Bun), no credential reads, no installation. The domain does no I/O:
//! the machine is read through [`LaunchHost`], which the host implements over the
//! real filesystem, environment and Node-style package resolution.

use std::path::{Component, MAIN_SEPARATOR, Path, PathBuf};

/// The bundled OMP bridge extension (`constants.ts`).
pub const COMPANY_OMP_BRIDGE_FILENAME: &str = "company-omp-bridge.mjs";
/// The bundled PTY helper (`constants.ts`).
pub const COMPANY_PTY_HOST_FILENAME: &str = "company-pty-host.js";

/// Windows shell wrappers, which are never a safe process to supervise.
const SHELL_WRAPPER_EXTENSIONS: [&str; 3] = ["cmd", "bat", "ps1"];
/// Extensions that mean "run this with a JavaScript runtime", not "execute it".
const SCRIPT_EXTENSIONS: [&str; 3] = ["js", "mjs", "cjs"];
/// The published name of the native runtime; its CLI shim is a Bun script.
const OMP_PACKAGE: &str = "@oh-my-pi/pi-coding-agent";
/// The command name the published package maps in its `bin` field.
const OMP_COMMAND: &str = "omp";
/// The executable name of Bun on this platform.
const BUN_EXECUTABLE: &str = if cfg!(windows) { "bun.exe" } else { "bun" };
/// `path.delimiter`.
const PATH_DELIMITER: char = if cfg!(windows) { ';' } else { ':' };

/// What resolution reads from the machine.
pub trait LaunchHost {
    /// `fs.statSync(path).isFile()`, false on any error.
    fn is_file(&self, path: &Path) -> bool;
    /// The bytes of a file, None when it cannot be read.
    fn read(&self, path: &Path) -> Option<Vec<u8>>;
    /// An environment variable as `process.env` holds it (a set empty value is `Some("")`).
    fn env(&self, name: &str) -> Option<String>;
    /// `process.execPath` of the runtime that resolves.
    fn exec_path(&self) -> PathBuf;
    /// `createRequire(<dist>/noop.js).resolve('<package>/package.json')`, None when it throws.
    fn resolve_package_manifest(&self, dist_dir: &Path, package: &str) -> Option<PathBuf>;
}

/// `OmpRunnerCommand`: a native executable and its trusted arguments, never a shell command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerCommand {
    /// The executable.
    pub file: String,
    /// Executable or module arguments, excluding OMP session flags.
    pub args: Vec<String>,
}

/// `NativeLaunchInput`; `dist_dir` is the directory `dist/` lives in.
#[derive(Debug, Clone, Default)]
pub struct LaunchInput {
    /// Explicit override; validated, never re-resolved.
    pub runner_command: Option<RunnerCommand>,
    /// Explicit override for the bundled OMP bridge extension.
    pub extension_path: Option<String>,
    /// Explicit override for the bundled PTY helper; without one `PIXEL_AGENTS_PTY_HOST` names it.
    pub helper_path: Option<String>,
    /// Directory `dist/` lives in.
    pub dist_dir: PathBuf,
}

/// `NativeLaunchResolution`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchResolution {
    /// The command that starts omp.
    pub command: RunnerCommand,
    /// The bridge extension omp loads.
    pub extension_path: String,
    /// The PTY helper that hosts omp.
    pub helper_path: String,
}

/// The `CompanyError` Node throws: a code and its sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchError {
    /// `omp_executable_unavailable`, `omp_extension_missing` or `pty_helper_missing`.
    pub code: &'static str,
    /// Node's message, byte for byte.
    pub message: String,
}

/// True for an extension a shell would have to run.
fn is_shell_wrapper(target: &str) -> bool {
    has_extension(target, &SHELL_WRAPPER_EXTENSIONS)
}

/// True when the file must be handed to a JavaScript runtime, not executed.
fn is_script_entry(target: &str) -> bool {
    has_extension(target, &SCRIPT_EXTENSIONS)
}

/// `path.extname(target).toLowerCase()` is one of `extensions`.
fn has_extension(target: &str, extensions: &[&str]) -> bool {
    Path::new(target).extension().is_some_and(|extension| {
        extensions.contains(&extension.to_string_lossy().to_lowercase().as_str())
    })
}

/// `path.normalize` without touching the disk: `.` dropped, `..` folded.
fn normalize(path: &Path) -> PathBuf {
    let mut parts: Vec<Component<'_>> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match parts.last() {
                Some(Component::Normal(_)) => {
                    parts.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => parts.push(component),
            },
            _ => parts.push(component),
        }
    }
    if parts.is_empty() {
        return PathBuf::from(".");
    }
    parts.iter().collect()
}

/// `path.join`.
fn join(base: &Path, tail: &str) -> PathBuf {
    normalize(&base.join(tail))
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A set, non-empty environment variable (JavaScript truthiness).
fn set_env(host: &dyn LaunchHost, name: &str) -> Option<String> {
    host.env(name).filter(|value| !value.is_empty())
}

/// The JavaScript runtime that executes the native entry point: `BUN`, beside this runtime,
/// then every PATH directory, as an absolute path whenever one exists (node-pty on Windows
/// does not search PATH); a bare `bun` is passed through, never substituted.
fn bun_runtime(host: &dyn LaunchHost) -> String {
    if let Some(configured) = set_env(host, "BUN").filter(|bun| host.is_file(Path::new(bun))) {
        return configured;
    }
    let exec_path = host.exec_path();
    let exec_dir = exec_path.parent().unwrap_or(Path::new("."));
    let path_var = host
        .env("PATH")
        .or_else(|| host.env("Path"))
        .unwrap_or_default();
    let path_dirs = path_var
        .split(PATH_DELIMITER)
        .filter(|dir| !dir.trim().is_empty());
    let dirs = [exec_dir.to_path_buf(), join(exec_dir, "..")]
        .into_iter()
        .chain(path_dirs.map(PathBuf::from));
    for dir in dirs {
        let candidate = join(&dir, BUN_EXECUTABLE);
        if host.is_file(&candidate) {
            return text(&candidate);
        }
    }
    "bun".to_owned()
}

/// Every package root that could name the OMP entry point, in precedence order.
fn candidate_package_roots(host: &dyn LaunchHost, dist_dir: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(manifest) = host.resolve_package_manifest(dist_dir, OMP_PACKAGE) {
        roots.push(
            manifest
                .parent()
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf),
        );
    }
    let exec_path = host.exec_path();
    let exec_dir = exec_path.parent().unwrap_or(Path::new("."));
    roots.push(join(&join(exec_dir, "node_modules"), OMP_PACKAGE));
    roots.push(join(
        &join(&join(exec_dir, ".."), "node_modules"),
        OMP_PACKAGE,
    ));
    if let Some(app_data) = set_env(host, "APPDATA") {
        roots.push(join(
            &join(&join(Path::new(&app_data), "npm"), "node_modules"),
            OMP_PACKAGE,
        ));
    }
    roots
}

/// The file a package's `bin` field names (a string, or a map keyed by `omp` or the
/// package name), resolved against the package root; None when it names none.
fn bin_entry(host: &dyn LaunchHost, package_root: &Path) -> Option<String> {
    let bytes = host.read(&package_root.join("package.json"))?;
    let manifest: serde_json::Value =
        serde_json::from_str(&String::from_utf8_lossy(&bytes)).ok()?;
    let named = match manifest.get("bin")? {
        serde_json::Value::String(bin) => bin,
        serde_json::Value::Object(map) => [OMP_COMMAND, OMP_PACKAGE]
            .iter()
            .find_map(|key| map.get(*key)?.as_str())?,
        _ => return None,
    };
    // path.resolve: an absolute name replaces the root (Path::join does the same).
    Some(text(&normalize(&package_root.join(named))))
}

/// The real OMP entry point: a native binary as-is, a JavaScript entry with Bun.
fn resolve_installed_command(
    host: &dyn LaunchHost,
    dist_dir: &Path,
) -> Result<RunnerCommand, LaunchError> {
    let candidates = match set_env(host, "OMP_CLI_ENTRY") {
        Some(explicit) => vec![explicit],
        None => candidate_package_roots(host, dist_dir)
            .iter()
            .filter_map(|root| bin_entry(host, root))
            .collect(),
    };
    for candidate in candidates {
        if !host.is_file(Path::new(&candidate)) || is_shell_wrapper(&candidate) {
            continue;
        }
        if is_script_entry(&candidate) {
            return Ok(RunnerCommand {
                file: bun_runtime(host),
                args: vec![candidate],
            });
        }
        return Ok(RunnerCommand {
            file: candidate,
            args: Vec::new(),
        });
    }
    Err(LaunchError {
        code: "omp_executable_unavailable",
        message: "No installed OMP executable could be resolved. Point the Company runtime at one explicitly, or install OMP; nothing is installed or substituted on its behalf.".to_owned(),
    })
}

/// A bundled artifact: the override when readable, else the file in `dist`, else `hint`.
fn resolve_bundled(
    host: &dyn LaunchHost,
    override_path: Option<String>,
    bundled: &Path,
    code: &'static str,
    hint: String,
) -> Result<String, LaunchError> {
    if let Some(path) = override_path {
        if !host.is_file(Path::new(&path)) {
            return Err(LaunchError {
                code,
                message: format!("{path} is not a readable file."),
            });
        }
        return Ok(path);
    }
    if host.is_file(bundled) {
        return Ok(text(bundled));
    }
    Err(LaunchError {
        code,
        message: hint,
    })
}

/// The checks every command passes, given or found, so an override cannot smuggle a shell
/// wrapper past them.
fn check_command(host: &dyn LaunchHost, command: &RunnerCommand) -> Result<(), LaunchError> {
    let unavailable = |message: String| {
        Err(LaunchError {
            code: "omp_executable_unavailable",
            message,
        })
    };
    let file = &command.file;
    // String.prototype.trim also strips U+FEFF, which char::is_whitespace does not.
    if file
        .trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
        .is_empty()
    {
        return unavailable("The OMP command has no executable.".to_owned());
    }
    if is_shell_wrapper(file) {
        return unavailable(format!(
            "{file} is a shell wrapper. Run the real executable or the JavaScript entry point directly so the supervised process is the one that was started."
        ));
    }
    if file.contains(MAIN_SEPARATOR) && !host.is_file(Path::new(file)) {
        return unavailable(format!("{file} is not a readable executable."));
    }
    Ok(())
}

/// Only the OMP command, for a host that needs neither the bridge extension nor the PTY helper.
///
/// # Errors
/// As [`resolve_native_launch`] for the command.
pub fn resolve_omp_command(
    host: &dyn LaunchHost,
    dist_dir: &Path,
) -> Result<RunnerCommand, LaunchError> {
    let command = resolve_installed_command(host, dist_dir)?;
    check_command(host, &command)?;
    Ok(command)
}

/// Resolves every prerequisite, or explains precisely which one is missing.
///
/// # Errors
/// The first missing prerequisite, with Node's code and message.
pub fn resolve_native_launch(
    host: &dyn LaunchHost,
    input: LaunchInput,
) -> Result<LaunchResolution, LaunchError> {
    let dist_dir = input.dist_dir.as_path();
    let command = match input.runner_command {
        Some(command) => command,
        None => resolve_installed_command(host, dist_dir)?,
    };
    check_command(host, &command)?;
    let extension = join(dist_dir, COMPANY_OMP_BRIDGE_FILENAME);
    let extension_path = resolve_bundled(
        host,
        input.extension_path,
        &extension,
        "omp_extension_missing",
        format!(
            "The OMP bridge extension was not found at {}. Build it, or pass an explicit extension path.",
            text(&extension)
        ),
    )?;
    let helper = join(dist_dir, COMPANY_PTY_HOST_FILENAME);
    let helper_path = resolve_bundled(
        host,
        input
            .helper_path
            .or_else(|| set_env(host, "PIXEL_AGENTS_PTY_HOST")),
        &helper,
        "pty_helper_missing",
        format!(
            "The PTY helper was not found at {}. Build it, or pass an explicit helper path.",
            text(&helper)
        ),
    )?;
    Ok(LaunchResolution {
        command,
        extension_path,
        helper_path,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::*;

    /// An in-memory machine: files with contents, environment, `execPath`, package resolution.
    #[derive(Default)]
    struct FakeHost {
        files: HashMap<PathBuf, Vec<u8>>,
        env: HashMap<String, String>,
        exec: PathBuf,
        manifest: Option<PathBuf>,
        directories: HashSet<PathBuf>,
    }

    impl FakeHost {
        fn file(&mut self, path: &Path, contents: &str) {
            self.files
                .insert(path.to_path_buf(), contents.as_bytes().to_vec());
        }
        fn set(&mut self, name: &str, value: &str) {
            self.env.insert(name.to_owned(), value.to_owned());
        }
    }

    impl LaunchHost for FakeHost {
        fn is_file(&self, path: &Path) -> bool {
            self.files.contains_key(path) && !self.directories.contains(path)
        }
        fn read(&self, path: &Path) -> Option<Vec<u8>> {
            self.files.get(path).cloned()
        }
        fn env(&self, name: &str) -> Option<String> {
            self.env.get(name).cloned()
        }
        fn exec_path(&self) -> PathBuf {
            self.exec.clone()
        }
        fn resolve_package_manifest(&self, _dist_dir: &Path, _package: &str) -> Option<PathBuf> {
            self.manifest.clone()
        }
    }

    fn root() -> PathBuf {
        PathBuf::from(if cfg!(windows) { r"C:\root" } else { "/root" })
    }

    fn at(parts: &[&str]) -> PathBuf {
        parts.iter().fold(root(), |path, part| path.join(part))
    }

    fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    /// A machine with an npm global install of OMP under `<root>/npm` (`APPDATA` = root), as
    /// `companyNativeLaunch.test.ts` lays it out; returns the host and the entry point.
    fn install_omp(bin: &str) -> (FakeHost, PathBuf) {
        let mut host = FakeHost {
            exec: at(&["node", "node.exe"]),
            ..FakeHost::default()
        };
        host.set("APPDATA", &text(&root()));
        let package = at(&["npm", "node_modules", "@oh-my-pi", "pi-coding-agent"]);
        host.file(&package.join("package.json"), &format!("{{\"bin\":{bin}}}"));
        let entry = package.join("dist").join("cli.js");
        host.file(&entry, "#!/usr/bin/env bun\n");
        (host, entry)
    }

    /// `resolve()` of the TS test: explicit extension and helper, OMP resolved.
    fn resolve(host: &FakeHost) -> Result<LaunchResolution, LaunchError> {
        resolve_native_launch(
            host,
            LaunchInput {
                extension_path: Some(text(&at(&["extension.mjs"]))),
                helper_path: Some(text(&at(&["helper.js"]))),
                dist_dir: root(),
                ..LaunchInput::default()
            },
        )
    }

    fn with_bundles(mut host: FakeHost) -> FakeHost {
        host.file(&at(&["extension.mjs"]), "");
        host.file(&at(&["helper.js"]), "");
        host
    }

    #[test]
    fn finds_the_published_omp_command_and_runs_it_with_bun_found_on_path() {
        let (mut host, entry) = install_omp(r#"{"omp":"dist/cli.js"}"#);
        let bun = at(&["bin", BUN_EXECUTABLE]);
        host.file(&bun, "");
        host.set("PATH", &text(&at(&["bin"])));
        let host = with_bundles(host);

        // node-pty does not search PATH on Windows, so a bare `bun` cannot start.
        let command = resolve(&host).map(|resolution| resolution.command);
        assert_eq!(
            command,
            Ok(RunnerCommand {
                file: text(&bun),
                args: vec![text(&entry)]
            })
        );
    }

    #[test]
    fn still_accepts_a_bin_map_keyed_by_the_package_name() {
        let (host, entry) = install_omp(r#"{"@oh-my-pi/pi-coding-agent":"dist/cli.js"}"#);
        let host = with_bundles(host);

        let args = resolve(&host).map(|resolution| resolution.command.args);
        assert_eq!(args, Ok(vec![text(&entry)]));
    }

    #[test]
    fn refuses_a_bin_map_that_names_neither_command() {
        let (host, _) = install_omp(r#"{"other":"dist/cli.js"}"#);
        let host = with_bundles(host);

        assert_eq!(
            resolve(&host),
            Err(LaunchError {
                code: "omp_executable_unavailable",
                message: "No installed OMP executable could be resolved. Point the Company runtime at one explicitly, or install OMP; nothing is installed or substituted on its behalf.".to_owned(),
            })
        );
    }

    #[test]
    fn runs_a_native_entry_point_directly() {
        let (mut host, _) = install_omp(r#""bin/omp""#);
        let native = at(&[
            "npm",
            "node_modules",
            "@oh-my-pi",
            "pi-coding-agent",
            "bin",
            "omp",
        ]);
        host.file(&native, "");
        let host = with_bundles(host);

        let command = resolve(&host).map(|resolution| resolution.command);
        assert_eq!(
            command,
            Ok(RunnerCommand {
                file: text(&native),
                args: Vec::new()
            })
        );
    }

    #[test]
    fn skips_a_shell_wrapper_named_by_the_package() {
        let (mut host, _) = install_omp(r#""bin/omp.CMD""#);
        host.file(
            &at(&[
                "npm",
                "node_modules",
                "@oh-my-pi",
                "pi-coding-agent",
                "bin",
                "omp.CMD",
            ]),
            "",
        );
        let host = with_bundles(host);

        assert_eq!(
            resolve(&host).map_err(|error| error.code),
            Err("omp_executable_unavailable")
        );
    }

    #[test]
    fn prefers_the_package_resolvable_from_dist_and_runs_bun_from_the_environment() {
        let (mut host, _) = install_omp(r#"{"omp":"dist/cli.js"}"#);
        let local = at(&["dist", "node_modules", "pkg"]);
        host.file(&local.join("package.json"), r#"{"bin":"./main.mjs"}"#);
        host.file(&local.join("main.mjs"), "");
        host.manifest = Some(local.join("package.json"));
        let bun = at(&["tools", "bun-custom"]);
        host.file(&bun, "");
        host.set("BUN", &text(&bun));
        let host = with_bundles(host);

        let command = resolve(&host).map(|resolution| resolution.command);
        assert_eq!(
            command,
            Ok(RunnerCommand {
                file: text(&bun),
                args: vec![text(&local.join("main.mjs"))]
            })
        );
    }

    #[test]
    fn omp_cli_entry_replaces_every_package_root() {
        let (mut host, _) = install_omp(r#"{"omp":"dist/cli.js"}"#);
        let entry = at(&["custom", "omp-native"]);
        host.file(&entry, "");
        host.set("OMP_CLI_ENTRY", &text(&entry));
        let host = with_bundles(host);

        let command = resolve(&host).map(|resolution| resolution.command);
        assert_eq!(
            command,
            Ok(RunnerCommand {
                file: text(&entry),
                args: Vec::new()
            })
        );
    }

    #[test]
    fn finds_bun_beside_the_parent_of_the_runtime_with_a_normalized_path() {
        let (mut host, entry) = install_omp(r#"{"omp":"dist/cli.js"}"#);
        host.exec = at(&["node", "bin", "node.exe"]);
        let bun = at(&["node", BUN_EXECUTABLE]);
        host.file(&bun, "");
        let host = with_bundles(host);

        let command = resolve(&host).map(|resolution| resolution.command);
        assert_eq!(
            command,
            Ok(RunnerCommand {
                file: text(&bun),
                args: vec![text(&entry)]
            })
        );
    }

    #[test]
    fn passes_a_bare_bun_through_when_none_is_found() {
        let (host, entry) = install_omp(r#"{"omp":"dist/cli.js"}"#);
        let host = with_bundles(host);

        let command = resolve(&host).map(|resolution| resolution.command);
        assert_eq!(
            command,
            Ok(RunnerCommand {
                file: "bun".to_owned(),
                args: vec![text(&entry)]
            })
        );
    }

    #[test]
    fn refuses_a_shell_wrapper_passed_explicitly() {
        let host = with_bundles(FakeHost::default());
        let wrapper = text(&at(&["omp.cmd"]));
        let resolved = resolve_native_launch(
            &host,
            LaunchInput {
                runner_command: Some(RunnerCommand {
                    file: wrapper.clone(),
                    args: Vec::new(),
                }),
                extension_path: Some(text(&at(&["extension.mjs"]))),
                helper_path: Some(text(&at(&["helper.js"]))),
                dist_dir: root(),
            },
        );

        assert_eq!(
            resolved,
            Err(LaunchError {
                code: "omp_executable_unavailable",
                message: format!(
                    "{wrapper} is a shell wrapper. Run the real executable or the JavaScript entry point directly so the supervised process is the one that was started."
                ),
            })
        );
    }

    #[test]
    fn refuses_an_explicit_command_that_is_blank_or_unreadable() {
        let host = with_bundles(FakeHost::default());
        let run = |file: &str| {
            resolve_native_launch(
                &host,
                LaunchInput {
                    runner_command: Some(RunnerCommand {
                        file: file.to_owned(),
                        args: Vec::new(),
                    }),
                    dist_dir: root(),
                    ..LaunchInput::default()
                },
            )
            .map_err(|error| error.message)
        };
        let missing = text(&at(&["missing.exe"]));

        assert_eq!(
            run(" \u{feff}\t"),
            Err("The OMP command has no executable.".to_owned())
        );
        assert_eq!(
            run(&missing),
            Err(format!("{missing} is not a readable executable."))
        );
    }

    #[test]
    fn explains_a_missing_bundled_extension() {
        let host = FakeHost::default();
        let resolved = resolve_native_launch(
            &host,
            LaunchInput {
                runner_command: Some(RunnerCommand {
                    file: "node".to_owned(),
                    args: Vec::new(),
                }),
                dist_dir: root(),
                ..LaunchInput::default()
            },
        );
        let bundled = text(&root().join(COMPANY_OMP_BRIDGE_FILENAME));

        assert_eq!(
            resolved,
            Err(LaunchError {
                code: "omp_extension_missing",
                message: format!(
                    "The OMP bridge extension was not found at {bundled}. Build it, or pass an explicit extension path."
                ),
            })
        );
    }

    /// The PTY helper cases of the TS test: a runner command given, the extension explicit.
    fn resolve_helper(host: &FakeHost, helper_path: Option<String>) -> Result<String, LaunchError> {
        resolve_native_launch(
            host,
            LaunchInput {
                runner_command: Some(RunnerCommand {
                    file: "node".to_owned(),
                    args: Vec::new(),
                }),
                extension_path: Some(text(&at(&["extension.mjs"]))),
                helper_path,
                dist_dir: root(),
            },
        )
        .map(|resolution| resolution.helper_path)
    }

    #[test]
    fn uses_the_pty_host_named_by_pixel_agents_pty_host() {
        let mut host = with_bundles(FakeHost::default());
        let pty_host = at(&["company-pty-host.exe"]);
        host.file(&pty_host, "");
        host.set("PIXEL_AGENTS_PTY_HOST", &text(&pty_host));

        assert_eq!(resolve_helper(&host, None), Ok(text(&pty_host)));
    }

    #[test]
    fn refuses_a_pixel_agents_pty_host_that_is_not_a_readable_file() {
        let mut host = with_bundles(FakeHost::default());
        let missing = text(&at(&["missing.exe"]));
        host.set("PIXEL_AGENTS_PTY_HOST", &missing);

        assert_eq!(
            resolve_helper(&host, None),
            Err(LaunchError {
                code: "pty_helper_missing",
                message: format!("{missing} is not a readable file."),
            })
        );
    }

    #[test]
    fn keeps_an_explicit_helper_path_ahead_of_the_environment() {
        let mut host = with_bundles(FakeHost::default());
        host.set("PIXEL_AGENTS_PTY_HOST", &text(&at(&["missing.exe"])));

        assert_eq!(
            resolve_helper(&host, Some(text(&at(&["helper.js"])))),
            Ok(text(&at(&["helper.js"])))
        );
    }

    #[test]
    fn uses_the_bundled_helper_when_the_environment_is_empty() {
        let mut host = with_bundles(FakeHost::default());
        host.set("PIXEL_AGENTS_PTY_HOST", "");
        let bundled = root().join(COMPANY_PTY_HOST_FILENAME);
        host.file(&bundled, "");

        assert_eq!(resolve_helper(&host, None), Ok(text(&bundled)));
    }
}
