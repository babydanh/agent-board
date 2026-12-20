#![expect(
    clippy::disallowed_methods,
    reason = "tests set up real workspace folders and a real junction through std::fs / std::process"
)]

use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use pa_protocol::messages::{AcceptanceCriterion, AcceptanceCriterionKind, VerificationProfile};

use super::*;
use crate::company::engine::evaluate_verification;
use crate::company::store::std_fs::StdFs;
use crate::company::store::tests::TempHome;

const NODE: &str = if cfg!(windows) {
    r"C:\Program Files\nodejs\node.exe"
} else {
    "/usr/bin/node"
};

struct Ids(usize);

impl IdSource for Ids {
    fn next_id(&mut self) -> String {
        self.0 += 1;
        format!("00000000-0000-4000-8000-{:012}", self.0)
    }
}

/// The company store, counting writes and optionally failing them ("disk full").
struct Artifacts {
    store: CompanyStore<StdFs, Ids>,
    writes: usize,
    fail: bool,
}

impl VerificationArtifactStore for Artifacts {
    fn write_artifact(
        &mut self,
        content: &[u8],
        content_type: &str,
    ) -> Result<String, CompanyError> {
        self.writes += 1;
        if self.fail {
            return Err(CompanyError::new("company_store_io", "disk full"));
        }
        self.store.write_artifact(content, content_type)
    }
}

type Behaviour = Box<dyn FnMut(&ProcessSpec) -> Result<ProcessResult, String>>;

/// A process host that records every spec and answers from a script.
struct FakeProcess {
    specs: Vec<ProcessSpec>,
    behaviour: Behaviour,
    cancelled: bool,
}

impl VerificationProcess for FakeProcess {
    fn cancelled(&self) -> bool {
        self.cancelled
    }
    fn run(&mut self, spec: &ProcessSpec) -> Result<ProcessResult, String> {
        self.specs.push(spec.clone());
        (self.behaviour)(spec)
    }
}

fn result(
    spec: &ProcessSpec,
    exit_code: Option<i64>,
    stdout: &[u8],
    stderr: &[u8],
) -> ProcessResult {
    let mut out = OutputCapture::new(spec.capture_limit);
    let mut err = OutputCapture::new(spec.capture_limit);
    out.push(stdout);
    err.push(stderr);
    ProcessResult {
        started_at: "2026-12-20T00:00:00.000Z".to_owned(),
        ended_at: "2026-12-20T00:00:01.000Z".to_owned(),
        exit_code,
        signal: None,
        spawn_error: None,
        timed_out: false,
        aborted: false,
        stdout: out,
        stderr: err,
    }
}

/// Exits 0 for `-e process.exit(0)`, 1 for `process.exit(1)`, 7 for `process.exit(7)`.
fn exit_from_argv(spec: &ProcessSpec) -> ProcessResult {
    let script = spec.argv.get(1).cloned().unwrap_or_default();
    let code = if script.contains("process.exit(1)") {
        1
    } else if script.contains("process.exit(7)") {
        7
    } else {
        0
    };
    result(spec, Some(code), b"", b"")
}

struct Harness {
    home: TempHome,
    workspace: PathBuf,
    pkg: PathBuf,
    outside: PathBuf,
    artifacts: Artifacts,
    process: FakeProcess,
    ids: Ids,
    max_timeout_seconds: Option<i64>,
    max_capture_bytes: Option<usize>,
}

impl Harness {
    fn new() -> Self {
        let home = TempHome::new("verify");
        let workspace = home.0.join("workspace");
        let pkg = workspace.join("pkg");
        let outside = home.0.join("outside");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let store = CompanyStore::open(StdFs, Ids(0), &home.0, &home.workspace(), None).unwrap();
        Self {
            home,
            workspace,
            pkg,
            outside,
            artifacts: Artifacts {
                store,
                writes: 0,
                fail: false,
            },
            process: FakeProcess {
                specs: Vec::new(),
                behaviour: Box::new(|spec| Ok(exit_from_argv(spec))),
                cancelled: false,
            },
            ids: Ids(0),
            max_timeout_seconds: None,
            max_capture_bytes: None,
        }
    }

    fn answer(
        &mut self,
        behaviour: impl FnMut(&ProcessSpec) -> Result<ProcessResult, String> + 'static,
    ) {
        self.process.behaviour = Box::new(behaviour);
    }

    fn context<'a>(&'a mut self, check: Option<PrerequisiteCheck<'a>>) -> VerificationContext<'a> {
        VerificationContext {
            workspace_root: &self.workspace,
            fs: &StdFs,
            store: &mut self.artifacts,
            process: &mut self.process,
            ids: &mut self.ids,
            max_timeout_seconds: self.max_timeout_seconds,
            max_capture_bytes: self.max_capture_bytes,
            check_prerequisite: check,
        }
    }

    fn command(&self, id: &str, argv: &[&str]) -> VerificationCommand {
        VerificationCommand {
            id: id.to_owned(),
            executable: NODE.to_owned(),
            argv: argv.iter().map(|arg| (*arg).to_owned()).collect(),
            cwd: self.pkg.to_string_lossy().into_owned(),
            timeout_seconds: 30,
        }
    }

    fn pass(&self, id: &str) -> VerificationCommand {
        self.command(id, &["-e", "process.exit(0)"])
    }

    fn run(
        &mut self,
        command: &VerificationCommand,
    ) -> Result<VerificationCommandOutcome, VerificationError> {
        let criteria = ["criterion-1".to_owned()];
        let approved = ApprovedVerificationRun {
            command,
            criterion_ids: &criteria,
            prerequisites: &[],
        };
        run_verification_command(approved, &mut self.context(None))
    }

    fn run_bare(
        &mut self,
        command: &VerificationCommand,
        prerequisites: &[String],
    ) -> Result<VerificationCommandOutcome, VerificationError> {
        let approved = ApprovedVerificationRun {
            command,
            criterion_ids: &[],
            prerequisites,
        };
        run_verification_command(approved, &mut self.context(None))
    }

    fn artifact_text(&self, id: Option<&String>) -> String {
        let page = self
            .artifacts
            .store
            .read_artifact(id.unwrap(), 0.0, 1024.0 * 1024.0)
            .unwrap();
        String::from_utf8(BASE64.decode(page.data_base64).unwrap()).unwrap()
    }
}

fn profile(id: &str, commands: Vec<VerificationCommand>) -> VerificationProfile {
    VerificationProfile {
        id: id.to_owned(),
        criterion_ids: Vec::new(),
        commands,
        prerequisites: Vec::new(),
        output_scopes: Vec::new(),
    }
}

fn criterion(id: &str) -> AcceptanceCriterion {
    AcceptanceCriterion {
        id: id.to_owned(),
        requirement_ids: vec!["r1".to_owned()],
        description: "tests pass".to_owned(),
        kind: AcceptanceCriterionKind::Command,
        required: true,
    }
}

fn verdict_for(
    command_id: &str,
    evidence: &VerificationEvidence,
) -> crate::company::engine::VerificationVerdict {
    let required = criterion("criterion-1");
    let commands = BTreeMap::from([("criterion-1".to_owned(), vec![command_id.to_owned()])]);
    evaluate_verification(&[&required], &commands, &[evidence])
}

fn canonical(path: &Path) -> PathBuf {
    StdFs.canonicalize(path).unwrap()
}

// Node: "records a passing command with its argv, cwd and output preserved"
#[test]
fn records_a_passing_command_with_its_argv_cwd_and_output_preserved() {
    let mut harness = Harness::new();
    harness.answer(|spec| {
        let stdout = format!(
            "args={}\ncwd={}\n",
            spec.argv[2..].join("|"),
            spec.cwd.display()
        );
        Ok(result(spec, Some(0), stdout.as_bytes(), b"one warning"))
    });
    let approved = harness.command("cmd-pass", &["-e", "print", "alpha", "beta"]);
    let outcome = harness.run(&approved).unwrap();
    let evidence = &outcome.evidence;
    assert_eq!(outcome.status, VerificationStatus::Passed);
    assert_eq!(
        (evidence.exit_code, evidence.signal.as_deref()),
        (Some(0), None)
    );
    assert_eq!(evidence.command, approved);
    assert_eq!(evidence.criterion_ids, ["criterion-1"]);
    assert_eq!(evidence.prerequisites, None);
    let stdout = harness.artifact_text(evidence.stdout_artifact_id.as_ref());
    assert!(stdout.contains("args=alpha|beta"), "{stdout}");
    assert!(
        stdout.contains(&canonical(&harness.pkg).display().to_string()),
        "{stdout}"
    );
    assert_eq!(
        harness.artifact_text(evidence.stderr_artifact_id.as_ref()),
        "one warning"
    );
    assert_eq!(
        (evidence.started_at.as_str(), evidence.ended_at.as_str()),
        ("2026-12-20T00:00:00.000Z", "2026-12-20T00:00:01.000Z")
    );
    assert_eq!(outcome.reason, "Command exited 0.");
    // The spec is the approved tuple: the toolchain named by absolute path, cwd canonical.
    let spec = &harness.process.specs[0];
    assert_eq!(
        (spec.executable.as_str(), spec.cwd.clone()),
        (NODE, canonical(&harness.pkg))
    );
    assert_eq!(
        (spec.timeout_ms, spec.capture_limit),
        (30_000, COMPANY_VERIFICATION_MAX_CAPTURE_BYTES)
    );
}

// Node: "produces evidence the shared verdict helper accepts as passing"
#[test]
fn produces_evidence_the_shared_verdict_helper_accepts_as_passing() {
    let mut harness = Harness::new();
    let outcome = harness.run(&harness.pass("cmd-verdict")).unwrap();
    assert!(verdict_for("cmd-verdict", &outcome.evidence).passed);
}

// Node: "passes argv literally, without a shell interpreting it"
#[test]
fn passes_argv_literally_without_a_shell_interpreting_it() {
    let mut harness = Harness::new();
    let injected = "alpha && echo pwned > pwned.txt; $(whoami) | tee x";
    harness.answer(|spec| Ok(result(spec, Some(0), spec.argv[2].as_bytes(), b"")));
    let approved = harness.command(
        "cmd-no-shell",
        &["-e", "process.stdout.write(process.argv[1])", injected],
    );
    let outcome = harness.run(&approved).unwrap();
    assert_eq!(outcome.status, VerificationStatus::Passed);
    assert_eq!(
        harness.artifact_text(outcome.evidence.stdout_artifact_id.as_ref()),
        injected
    );
    // The host gets the argv untouched, one element per argument, and no shell to run it in.
    assert_eq!(harness.process.specs[0].argv, approved.argv);
    assert!(!harness.pkg.join("pwned.txt").exists());
}

// Node: "treats a nonzero exit as a failure and keeps its stderr"
#[test]
fn treats_a_nonzero_exit_as_a_failure_and_keeps_its_stderr() {
    let mut harness = Harness::new();
    harness.answer(|spec| Ok(result(spec, Some(7), b"", b"2 tests failed")));
    let outcome = harness
        .run(&harness.command("cmd-fail", &["-e", "process.exit(7);"]))
        .unwrap();
    assert_eq!(
        (outcome.status, outcome.evidence.exit_code),
        (VerificationStatus::Failed, Some(7))
    );
    assert_eq!(
        harness.artifact_text(outcome.evidence.stderr_artifact_id.as_ref()),
        "2 tests failed"
    );
    assert_eq!(outcome.reason, "Command cmd-fail exited 7 instead of 0.");
    let verdict = verdict_for("cmd-fail", &outcome.evidence);
    assert!(!verdict.passed);
    assert!(verdict.issues.join(" ").contains("criterion-1"));
}

// Node: "records a timeout as a failure with no exit code, never as a pass"
#[test]
fn records_a_timeout_as_a_failure_with_no_exit_code() {
    let mut harness = Harness::new();
    harness.answer(|spec| {
        Ok(ProcessResult {
            signal: Some("SIGKILL".to_owned()),
            timed_out: true,
            ..result(spec, None, b"", b"")
        })
    });
    let approved = VerificationCommand {
        timeout_seconds: 1,
        ..harness.command("cmd-hang", &["-e", "setInterval(() => {}, 50);"])
    };
    let outcome = harness.run(&approved).unwrap();
    assert_eq!(outcome.status, VerificationStatus::Failed);
    assert_eq!(outcome.effective_timeout_seconds, 1);
    assert_eq!(harness.process.specs[0].timeout_ms, 1000);
    assert_eq!(outcome.evidence.exit_code, None);
    assert_eq!(outcome.evidence.signal.as_deref(), Some("SIGKILL"));
    assert!(outcome.reason.contains("timeout"), "{}", outcome.reason);
    let verdict = verdict_for("cmd-hang", &outcome.evidence);
    assert!(!verdict.passed);
    assert!(verdict.issues.join(" ").contains("no exit code"));
}

#[test]
fn reports_a_signal_and_a_cancellation_in_node_words() {
    let mut harness = Harness::new();
    harness.answer(|spec| {
        Ok(ProcessResult {
            signal: Some("SIGTERM".to_owned()),
            ..result(spec, None, b"", b"")
        })
    });
    let outcome = harness.run(&harness.pass("cmd-sig")).unwrap();
    assert_eq!(
        outcome.reason,
        "Command cmd-sig was terminated by signal SIGTERM; a signal is not a pass."
    );
    harness.answer(|spec| {
        Ok(ProcessResult {
            aborted: true,
            ..result(spec, None, b"", b"")
        })
    });
    let outcome = harness.run(&harness.pass("cmd-abort")).unwrap();
    assert_eq!(
        (outcome.status, outcome.reason.as_str()),
        (
            VerificationStatus::Failed,
            "Command cmd-abort was cancelled before it finished."
        )
    );
    // A run cancelled before it starts spawns nothing.
    harness.process.cancelled = true;
    let error = harness.run(&harness.pass("cmd-late")).unwrap_err();
    assert_eq!(
        (error.error.code, error.command_id.as_str()),
        ("verification_cancelled", "cmd-late")
    );
    assert_eq!(harness.process.specs.len(), 2);
}

// Node: "refuses a working directory outside the workspace and starts nothing"
#[test]
fn refuses_a_working_directory_outside_the_workspace_and_starts_nothing() {
    let mut harness = Harness::new();
    let approved = VerificationCommand {
        cwd: harness.outside.to_string_lossy().into_owned(),
        ..harness.pass("cmd-escape")
    };
    let error = harness.run_bare(&approved, &[]).unwrap_err();
    assert_eq!(
        (error.error.code, error.command_id.as_str()),
        ("verification_cwd_outside_workspace", "cmd-escape")
    );
    assert_eq!(
        (harness.artifacts.writes, harness.process.specs.len()),
        (0, 0)
    );
}

// Node: "refuses a working directory that escapes through a junction"
#[test]
fn refuses_a_working_directory_that_escapes_through_a_junction() {
    let mut harness = Harness::new();
    let link = harness.workspace.join("linked");
    link_dir(&link, &harness.outside);
    let approved = VerificationCommand {
        cwd: link.to_string_lossy().into_owned(),
        ..harness.pass("cmd-junction")
    };
    let error = harness.run_bare(&approved, &[]).unwrap_err();
    assert_eq!(error.error.code, "verification_cwd_outside_workspace");
    assert_eq!(
        (harness.artifacts.writes, harness.process.specs.len()),
        (0, 0)
    );
}

#[cfg(unix)]
fn link_dir(link: &Path, target: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

/// A junction needs no elevation on Windows (Node uses the same).
#[cfg(windows)]
fn link_dir(link: &Path, target: &Path) {
    let output = std::process::Command::new("cmd")
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(link)
        .arg(target)
        .output()
        .unwrap();
    assert!(output.status.success(), "mklink /J failed: {output:?}");
}

// Node: "refuses a workspace-relative executable that climbs out of the workspace"
#[test]
fn refuses_a_workspace_relative_executable_that_climbs_out() {
    let mut harness = Harness::new();
    let climbing = Path::new("..").join("outside").join("run.sh");
    let approved = VerificationCommand {
        executable: climbing.to_string_lossy().into_owned(),
        ..harness.pass("cmd-exec-escape")
    };
    let error = harness.run_bare(&approved, &[]).unwrap_err();
    assert_eq!(
        error.error.code,
        "verification_executable_outside_workspace"
    );
    assert_eq!(
        (harness.artifacts.writes, harness.process.specs.len()),
        (0, 0)
    );
}

#[test]
fn resolves_a_workspace_relative_executable_and_keeps_a_bare_name() {
    let mut harness = Harness::new();
    let local = VerificationCommand {
        executable: "./node_modules/.bin/jest".to_owned(),
        ..harness.pass("cmd-local")
    };
    harness.run(&local).unwrap();
    let bare = VerificationCommand {
        executable: "npm".to_owned(),
        ..harness.pass("cmd-bare")
    };
    harness.run(&bare).unwrap();
    let expected = canonical(&harness.workspace)
        .join("node_modules")
        .join(".bin")
        .join("jest");
    assert_eq!(
        PathBuf::from(&harness.process.specs[0].executable),
        expected
    );
    assert_eq!(harness.process.specs[1].executable, "npm");
}

// Node: "accepts an absolute system toolchain, which lives outside the workspace by design"
#[test]
fn accepts_an_absolute_system_toolchain() {
    let harness = Harness::new();
    let validation = validate_verification_profile(
        &StdFs,
        &profile("p-node", vec![harness.pass("cmd-node")]),
        &harness.workspace,
    );
    assert!(Path::new(NODE).has_root());
    assert_eq!(
        validation,
        VerificationProfileValidation {
            valid: true,
            issues: Vec::new()
        }
    );
}

// Node: "reports an unstartable command as blocked, not as a code failure"
#[test]
fn reports_an_unstartable_command_as_blocked() {
    let mut harness = Harness::new();
    harness.answer(|spec| {
        Ok(ProcessResult {
            spawn_error: Some("ENOENT".to_owned()),
            ..result(spec, None, b"", b"")
        })
    });
    let approved = VerificationCommand {
        executable: "definitely-not-a-real-binary-xyz".to_owned(),
        ..harness.pass("cmd-missing")
    };
    let outcome = harness.run(&approved).unwrap();
    assert_eq!(
        (outcome.status, outcome.evidence.exit_code),
        (VerificationStatus::Blocked, None)
    );
    assert_eq!(
        outcome.reason,
        "Command cmd-missing could not be started (ENOENT)."
    );
    // A spawn that throws outright is an error naming the executable, as Node.
    harness.answer(|_| Err("spawn EINVAL".to_owned()));
    let error = harness.run(&approved).unwrap_err();
    assert_eq!(
        (error.error.code, error.command_id.as_str()),
        (
            "verification_spawn_failed",
            "definitely-not-a-real-binary-xyz"
        )
    );
    assert_eq!(
        error.error.message,
        "Could not start definitely-not-a-real-binary-xyz: spawn EINVAL"
    );
}

// Node: "returns no evidence at all when the output artifacts cannot be stored"
#[test]
fn returns_no_evidence_when_the_output_artifacts_cannot_be_stored() {
    let mut harness = Harness::new();
    harness.artifacts.fail = true;
    let error = harness
        .run_bare(&harness.pass("cmd-artifact"), &[])
        .unwrap_err();
    assert_eq!(
        (error.error.code, error.command_id.as_str(), error.exit_code),
        (
            "verification_artifact_write_failed",
            "cmd-artifact",
            Some(0)
        )
    );
    assert_eq!(
        error.error.message,
        "Command cmd-artifact finished (exit 0) but its output could not be stored, so no evidence was recorded."
    );
    // Storage fails fast: the second write is not even attempted.
    assert_eq!(harness.artifacts.writes, 1);
}

// Node: "blocks before running anything when a prerequisite is unmet"
#[test]
fn blocks_before_running_anything_when_a_prerequisite_is_unmet() {
    let mut harness = Harness::new();
    let approved = VerificationProfile {
        prerequisites: vec!["DATABASE_URL is set".to_owned()],
        ..profile("profile-db", vec![harness.pass("cmd-needs-db")])
    };
    let check = |prerequisite: &str| {
        (prerequisite == "DATABASE_URL is set").then(|| "environment variable is empty".to_owned())
    };
    let outcome =
        run_verification_profile(&approved, &mut harness.context(Some(&check)), true).unwrap();
    assert_eq!(
        (outcome.status, outcome.evidence.len()),
        (VerificationStatus::Blocked, 0)
    );
    assert_eq!(
        outcome.reason,
        "Unmet prerequisites: DATABASE_URL is set (environment variable is empty). No command was started."
    );
    assert_eq!(
        (harness.artifacts.writes, harness.process.specs.len()),
        (0, 0)
    );
}

// Node: "blocks without running anything when a declared prerequisite cannot be checked"
#[test]
fn blocks_without_running_anything_when_a_prerequisite_cannot_be_checked() {
    let mut harness = Harness::new();
    let approved = VerificationProfile {
        prerequisites: vec!["PostgreSQL is reachable".to_owned()],
        ..profile("profile-uncheckable", vec![harness.pass("cmd-uncheckable")])
    };
    let outcome = run_verification_profile(&approved, &mut harness.context(None), true).unwrap();
    assert_eq!(outcome.status, VerificationStatus::Blocked);
    assert!(outcome.evidence.is_empty() && outcome.truncated_command_ids.is_empty());
    assert!(outcome.reason.contains("PostgreSQL is reachable"));
    assert!(outcome.reason.contains("No command was started"));
    assert_eq!(
        outcome.unverified_prerequisites,
        ["PostgreSQL is reachable"]
    );
    assert_eq!(
        (harness.artifacts.writes, harness.process.specs.len()),
        (0, 0)
    );
}

// Node: "refuses a single approved command whose declared prerequisite is uncheckable"
#[test]
fn refuses_a_single_command_whose_prerequisite_is_uncheckable() {
    let mut harness = Harness::new();
    let error = harness
        .run_bare(
            &harness.pass("cmd-single"),
            &["Redis is reachable".to_owned()],
        )
        .unwrap_err();
    assert_eq!(error.error.code, "verification_prerequisites_uncheckable");
    assert_eq!(
        (harness.artifacts.writes, harness.process.specs.len()),
        (0, 0)
    );
}

#[test]
fn a_single_command_checks_its_prerequisites_and_an_empty_reason_means_met() {
    let mut harness = Harness::new();
    let command = harness.pass("cmd-checked");
    let prerequisites = ["Redis is reachable".to_owned(), "Disk is free".to_owned()];
    let calls = Cell::new(0);
    let met = |_: &str| {
        calls.set(calls.get() + 1);
        Some(String::new())
    };
    let approved = ApprovedVerificationRun {
        command: &command,
        criterion_ids: &[],
        prerequisites: &prerequisites,
    };
    let outcome = run_verification_command(approved, &mut harness.context(Some(&met))).unwrap();
    assert_eq!(
        (outcome.status, calls.get()),
        (VerificationStatus::Passed, 2)
    );
    assert_eq!(
        outcome.evidence.prerequisites.as_deref(),
        Some(&prerequisites[..])
    );
    let unmet = |_: &str| Some("down".to_owned());
    let error = run_verification_command(approved, &mut harness.context(Some(&unmet))).unwrap_err();
    assert_eq!(error.error.code, "verification_prerequisite_unmet");
    assert_eq!(
        error.error.message,
        "Command cmd-checked is blocked by prerequisite \"Redis is reachable\": down"
    );
}

// Node: "runs only the profile's own commands and stops at the first failure"
#[test]
fn runs_only_the_profiles_own_commands_and_stops_at_the_first_failure() {
    let mut harness = Harness::new();
    let approved = profile(
        "profile-order",
        vec![
            harness.command("cmd-1", &["-e", "process.exit(1)"]),
            harness.pass("cmd-2"),
        ],
    );
    let outcome = run_verification_profile(&approved, &mut harness.context(None), true).unwrap();
    assert_eq!(outcome.status, VerificationStatus::Failed);
    let ran: Vec<&str> = outcome
        .evidence
        .iter()
        .map(|entry| entry.command.id.as_str())
        .collect();
    assert_eq!(ran, ["cmd-1"]);
    assert_eq!(harness.process.specs.len(), 1);
    assert_eq!(outcome.reason, "Command cmd-1 exited 1 instead of 0.");
}

// Node: "runs every command when asked to keep going after a failure"
#[test]
fn runs_every_command_when_asked_to_keep_going_after_a_failure() {
    let mut harness = Harness::new();
    let approved = profile(
        "profile-continue",
        vec![
            harness.command("cmd-1", &["-e", "process.exit(1)"]),
            harness.pass("cmd-2"),
        ],
    );
    let outcome = run_verification_profile(&approved, &mut harness.context(None), false).unwrap();
    assert_eq!(outcome.status, VerificationStatus::Failed);
    let ran: Vec<&str> = outcome
        .evidence
        .iter()
        .map(|entry| entry.command.id.as_str())
        .collect();
    assert_eq!(ran, ["cmd-1", "cmd-2"]);
    assert_eq!(harness.process.specs.len(), 2);
}

#[test]
fn a_passing_profile_says_how_many_commands_exited_0() {
    let mut harness = Harness::new();
    let approved = VerificationProfile {
        criterion_ids: vec!["criterion-1".to_owned()],
        ..profile(
            "profile-ok",
            vec![harness.pass("cmd-1"), harness.pass("cmd-2")],
        )
    };
    let outcome = run_verification_profile(&approved, &mut harness.context(None), true).unwrap();
    assert_eq!(outcome.status, VerificationStatus::Passed);
    assert_eq!(outcome.reason, "All 2 verification command(s) exited 0.");
    assert_eq!(outcome.evidence[1].criterion_ids, ["criterion-1"]);
    assert_ne!(outcome.evidence[0].id, outcome.evidence[1].id);
}

// Node: "bounds captured output and records that it was truncated"
#[test]
fn bounds_captured_output_and_records_that_it_was_truncated() {
    let mut harness = Harness::new();
    harness.max_capture_bytes = Some(4096);
    harness.answer(|spec| Ok(result(spec, Some(0), &vec![b'x'; 200_000], b"")));
    let approved = profile("profile-chatty", vec![harness.pass("cmd-chatty")]);
    let outcome = run_verification_profile(&approved, &mut harness.context(None), true).unwrap();
    assert_eq!(outcome.status, VerificationStatus::Passed);
    assert_eq!(outcome.truncated_command_ids, ["cmd-chatty"]);
    assert_eq!(
        harness
            .artifact_text(outcome.evidence[0].stdout_artifact_id.as_ref())
            .len(),
        4096
    );
}

#[test]
fn capture_keeps_the_prefix_drains_the_rest_and_has_a_1024_byte_floor() {
    let mut capture = OutputCapture::new(5);
    capture.push(b"abc");
    capture.push(b"defg");
    capture.push(b"hi");
    assert_eq!((capture.bytes(), capture.dropped()), (&b"abcde"[..], 4));
    let mut harness = Harness::new();
    harness.max_capture_bytes = Some(10);
    harness.run(&harness.pass("cmd-floor")).unwrap();
    assert_eq!(harness.process.specs[0].capture_limit, 1024);
}

// Node: "clamps an absurd declared timeout instead of running unbounded"
#[test]
fn clamps_an_absurd_declared_timeout_instead_of_running_unbounded() {
    let mut harness = Harness::new();
    harness.max_timeout_seconds = Some(30);
    let approved = VerificationCommand {
        timeout_seconds: 1_000_000_000,
        ..harness.pass("cmd-long")
    };
    assert_eq!(
        harness.run(&approved).unwrap().effective_timeout_seconds,
        30
    );
}

#[test]
fn a_missing_or_non_positive_timeout_falls_back_to_the_default() {
    let mut harness = Harness::new();
    let approved = VerificationCommand {
        timeout_seconds: 0,
        ..harness.pass("cmd-default")
    };
    assert_eq!(
        harness.run(&approved).unwrap().effective_timeout_seconds,
        COMPANY_VERIFICATION_DEFAULT_TIMEOUT_SECONDS
    );
    harness.max_timeout_seconds = Some(-5);
    assert_eq!(harness.run(&approved).unwrap().effective_timeout_seconds, 1);
}

// Node: "rejects a profile with no commands, repeated ids, or an escaping output scope"
#[test]
fn rejects_a_profile_with_no_commands_repeated_ids_or_an_escaping_output_scope() {
    let harness = Harness::new();
    let base = harness.pass("cmd-a");
    let validate = |profile: &VerificationProfile| {
        validate_verification_profile(&StdFs, profile, &harness.workspace)
    };
    let empty = validate(&profile("p-empty", Vec::new()));
    assert_eq!(
        (empty.valid, empty.issues),
        (
            false,
            vec!["Profile p-empty declares no commands.".to_owned()]
        )
    );
    let duplicate = validate(&profile("p-dup", vec![base.clone(), base.clone()]));
    assert!(!duplicate.valid);
    assert!(
        duplicate
            .issues
            .join(" ")
            .contains("repeats command id cmd-a")
    );
    let escaping = validate(&VerificationProfile {
        output_scopes: vec!["../escape".to_owned()],
        ..profile("p-scope", vec![base.clone()])
    });
    assert!(!escaping.valid);
    assert_eq!(
        escaping.issues,
        ["Profile p-scope writes output outside the workspace: ../escape"]
    );
    let too_many = validate(&profile(
        "p-many",
        vec![base; COMPANY_VERIFICATION_MAX_COMMANDS + 1],
    ));
    assert_eq!(
        too_many.issues[0],
        "Profile p-many declares 33 commands, above the 32 limit."
    );
}

#[test]
fn reports_blank_ids_executables_and_cwds_in_node_order() {
    let harness = Harness::new();
    let blank = VerificationCommand {
        id: " ".to_owned(),
        executable: String::new(),
        cwd: "\t".to_owned(),
        ..harness.pass("x")
    };
    let climbing = VerificationCommand {
        executable: "../tool".to_owned(),
        ..harness.pass("cmd-up")
    };
    let validation = validate_verification_profile(
        &StdFs,
        &profile("p-blank", vec![blank, climbing]),
        &harness.workspace,
    );
    assert_eq!(
        validation.issues,
        [
            "A verification command has no id.",
            "Command   declares no executable.",
            "Command   runs outside the workspace: \t",
            "Command cmd-up resolves outside the workspace: ../tool",
        ]
    );
}

// Node: "refuses to start a profile whose command is malformed"
#[test]
fn refuses_to_start_a_profile_whose_command_is_malformed() {
    let mut harness = Harness::new();
    let bad = VerificationCommand {
        cwd: harness.outside.to_string_lossy().into_owned(),
        ..harness.pass("cmd-bad")
    };
    let approved = profile("p-bad-cwd", vec![bad]);
    let error = run_verification_profile(&approved, &mut harness.context(None), true).unwrap_err();
    assert_eq!(
        (error.error.code, error.command_id.as_str()),
        ("verification_profile_invalid", "p-bad-cwd")
    );
    assert_eq!(harness.process.specs.len(), 0);
    let _ = &harness.home;
}
