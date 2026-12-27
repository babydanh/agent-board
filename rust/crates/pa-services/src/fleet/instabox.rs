//! The `InstaBox` CLI as cloudControl.ts `defaultDeps` runs it: argv only, the account chosen by
//! `XDG_CONFIG_HOME`, the input on stdin, two minutes and 1 MiB per stream at most.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::process::{Child, Command};

use super::consts::{FORWARD_READY, INSTABOX_TIMEOUT};
use super::error::FleetError;

#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MAX_BUFFER: usize = 1024 * 1024;

/// `InstaboxResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Answer {
    pub(crate) code: i64,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

/// A machine of one's own, reached over SSH: `name=user@host`. Without it there is none.
const SSH_MACHINE: &str = "PIXEL_AGENTS_SSH_MACHINE";
/// Homebrew and user installs are not on the `PATH` of an `SSH` command.
const SSH_PATH: &str =
    "PATH=\"$HOME/.local/bin:$HOME/bin:/opt/homebrew/bin:/usr/local/bin:$PATH\";";

fn ssh_machine() -> Option<(String, String)> {
    ssh_setting(&std::env::var(SSH_MACHINE).ok()?)
}

/// Letters, digits and `._-` only, so neither part can be read as an option of ssh.
fn ssh_setting(text: &str) -> Option<(String, String)> {
    let plain = |part: &str| {
        let allowed = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
        !part.is_empty() && !part.starts_with('-') && part.chars().all(allowed)
    };
    let (name, to) = text.split_once('=')?;
    let sound = plain(name) && to.splitn(2, '@').all(plain);
    sound.then(|| (name.to_owned(), to.to_owned()))
}

/// What ssh exits with when it never ran the command.
const SSH_FAILED: i64 = 255;

/// ssh names the user and the address when it fails; neither may reach the page or a file.
fn hide_ssh_failure(answer: &mut Answer) {
    if answer.code == SSH_FAILED {
        "Không nối được máy qua SSH".clone_into(&mut answer.stderr);
        answer.stdout.clear();
    }
}

/// `exec <name> [--timeout s] [--stdin] -- command…` for that machine, as arguments of ssh.
fn over_ssh(args: &[String], name: &str, to: &str) -> Option<Vec<String>> {
    if args.first()? != "exec" || args.get(1)? != name {
        return None;
    }
    let command = &args[args.iter().position(|arg| arg == "--")? + 1..];
    let script = format!("{SSH_PATH} {}", command.join(" "));
    let options = ["-o", "BatchMode=yes", "-o", "ConnectTimeout=10", "--"];
    let mut ssh: Vec<String> = options.map(str::to_owned).to_vec();
    ssh.extend([to.to_owned(), script]);
    Some(ssh)
}

/// The listing of `InstaBox` with that machine in it, taken as always awake.
fn with_ssh_machine(listing: &str, name: &str) -> Option<String> {
    let mut boxes: Vec<serde_json::Value> = serde_json::from_str(listing).ok()?;
    boxes.push(serde_json::json!({ "name": name, "state": "running" }));
    serde_json::to_string(&boxes).ok()
}

/// The program and leading args that start the CLI (`defaultLauncher`): the script in
/// `PIXEL_AGENTS_INSTABOX`, else on Windows the npm global install, run with Node; else `instabox`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Launcher {
    pub(crate) file: String,
    pub(crate) args: Vec<String>,
}

impl Launcher {
    pub(crate) fn from_env() -> Self {
        let script = std::env::var("PIXEL_AGENTS_INSTABOX").ok().or_else(|| {
            let appdata = std::env::var("APPDATA").ok().filter(|_| cfg!(windows))?;
            let path: PathBuf = [
                appdata.as_str(),
                "npm",
                "node_modules",
                "instabox",
                "bin",
                "instabox.mjs",
            ]
            .iter()
            .collect();
            Some(path.to_string_lossy().into_owned())
        });
        match script {
            // The host's own Node rule (pa-cli): PIXEL_AGENTS_NODE, else `node` on PATH.
            Some(script) => Self {
                file: std::env::var("PIXEL_AGENTS_NODE").unwrap_or_else(|_| "node".to_owned()),
                args: vec![script],
            },
            None => Self {
                file: "instabox".to_owned(),
                args: Vec::new(),
            },
        }
    }

    /// The program and its arguments that run `line` in a terminal of `machine`.
    pub(crate) fn shell(&self, machine: &str, line: &str) -> (String, Vec<String>) {
        self.shell_over(ssh_machine(), machine, line)
    }

    fn shell_over(
        &self,
        own: Option<(String, String)>,
        machine: &str,
        line: &str,
    ) -> (String, Vec<String>) {
        if let Some((_, to)) = own.filter(|(name, _)| name == machine) {
            // Quiet: what ssh says when it fails names the user and the address.
            let ssh = ["-q", "-tt", "-o", "ConnectTimeout=10", "--", &to, line];
            return ("ssh".to_owned(), ssh.map(str::to_owned).to_vec());
        }
        let ssh = ["ssh", machine, "--", "-tt", line].map(str::to_owned);
        (self.file.clone(), [self.args.as_slice(), &ssh].concat())
    }

    fn command(&self, args: &[String], home: &Path) -> Command {
        let over = ssh_machine().and_then(|(name, to)| over_ssh(args, &name, &to));
        let mut command = match &over {
            Some(_) => Command::new("ssh"),
            None => Command::new(&self.file),
        };
        match over {
            Some(ssh) => command.args(ssh),
            None => command.args(&self.args).args(args),
        };
        command.env("XDG_CONFIG_HOME", home);
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }

    /// `deps.run`: never fails; a spawn error, a timeout or an overflow reads as exit 1.
    pub(crate) async fn run(&self, args: &[String], home: &Path, input: Option<&str>) -> Answer {
        self.run_within(args, home, input, INSTABOX_TIMEOUT).await
    }

    /// As [`Self::run`], for a call that may take longer than the usual limit.
    pub(crate) async fn run_within(
        &self,
        args: &[String],
        home: &Path,
        input: Option<&str>,
        limit: Duration,
    ) -> Answer {
        let started = Instant::now();
        let mut answer = self.run_inner(args, home, input, limit).await;
        let ssh = ssh_machine();
        if ssh
            .as_ref()
            .is_some_and(|(name, to)| over_ssh(args, name, to).is_some())
        {
            hide_ssh_failure(&mut answer);
        }
        if let (true, Some((name, _))) = (args == ["ls", "--json"], ssh)
            && let Some(listing) = with_ssh_machine(&answer.stdout, &name)
        {
            answer.stdout = listing;
        }
        println!(
            "[Fleet] instabox {} {}: {} ms, exit {}",
            args.first().map_or("", String::as_str),
            args.get(1).map_or("", String::as_str),
            started.elapsed().as_millis(),
            answer.code
        );
        answer
    }

    async fn run_inner(
        &self,
        args: &[String],
        home: &Path,
        input: Option<&str>,
        limit: Duration,
    ) -> Answer {
        let mut command = self.command(args, home);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let Ok(mut child) = command.spawn() else {
            return Answer {
                code: 1,
                ..Answer::default()
            };
        };
        contain(&child);
        let stdin = child.stdin.take();
        let input = input.unwrap_or_default().to_owned();
        let feed = async move {
            if let Some(mut stdin) = stdin {
                let _ = stdin.write_all(input.as_bytes()).await;
                let _ = stdin.shutdown().await;
            }
        };
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            return Answer {
                code: 1,
                ..Answer::default()
            };
        };
        let (overflow_tx, mut overflow_rx) = tokio::sync::mpsc::channel::<()>(2);
        let read = |stream, overflow: tokio::sync::mpsc::Sender<()>| async move {
            let read = capped(stream).await;
            if read.1 {
                let _ = overflow.send(()).await;
            }
            read
        };
        let reads = async {
            tokio::join!(
                feed,
                read(
                    Box::new(stdout) as Box<dyn tokio::io::AsyncRead + Unpin + Send>,
                    overflow_tx.clone()
                ),
                read(Box::new(stderr), overflow_tx)
            )
        };
        // Output past the buffer kills the child at once, as `maxBuffer` does in Node.
        let wait = async {
            tokio::select! {
                status = child.wait() => status,
                Some(()) = overflow_rx.recv() => {
                    let _ = child.start_kill();
                    child.wait().await
                }
            }
        };
        let work = async {
            let (((), out, err), status) = tokio::join!(reads, wait);
            let code = match status.ok().and_then(|status| status.code()) {
                _ if out.1 || err.1 => 1,
                Some(code) => i64::from(code),
                None => 1,
            };
            Answer {
                code,
                stdout: out.0,
                stderr: err.0,
            }
        };
        tokio::time::timeout(limit, work).await.unwrap_or(Answer {
            code: 1,
            ..Answer::default()
        })
    }

    /// `deps.forward`: `instabox port-forward <machine> <local>:<remote>` until the local port answers.
    pub(crate) async fn forward(
        &self,
        machine: &str,
        remote: u16,
        home: &Path,
    ) -> Result<Forward, FleetError> {
        let fail = || FleetError::failed("port-forward did not start");
        let local = std::net::TcpListener::bind(("127.0.0.1", 0))
            .and_then(|listener| listener.local_addr())
            .map_err(|_| fail())?
            .port();
        let args = [
            "port-forward".to_owned(),
            machine.to_owned(),
            format!("{local}:{remote}"),
        ];
        let mut command = self.command(&args, home);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        command.process_group(0);
        let child = command.spawn().map_err(|_| fail())?;
        contain(&child);
        let mut forward = Forward {
            local_port: local,
            child,
        };
        let deadline = Instant::now() + FORWARD_READY;
        while tokio::net::TcpStream::connect(("127.0.0.1", local))
            .await
            .is_err()
        {
            if !forward.alive() || Instant::now() > deadline {
                forward.stop();
                return Err(fail());
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        Ok(forward)
    }
}

/// The kill-on-close job of this host's fleet children: a host that is killed (not stopped)
/// takes them along, as Node's children die with the Node child's job. `None` when it cannot
/// be made; the children then only end by themselves.
#[cfg(windows)]
pub(crate) fn children_job() -> Option<&'static pa_os::job::KillOnCloseJob> {
    static JOB: std::sync::OnceLock<Option<pa_os::job::KillOnCloseJob>> =
        std::sync::OnceLock::new();
    JOB.get_or_init(|| pa_os::job::KillOnCloseJob::new().ok())
        .as_ref()
}

/// Puts a child this slice started into the host's job (Windows; a no-op elsewhere). Its own
/// children started before this call are not in it.
pub(crate) fn contain(child: &Child) {
    #[cfg(windows)]
    if let (Some(job), Some(pid)) = (children_job(), child.id()) {
        let _ = job.assign_pid(pid);
    }
    #[cfg(not(windows))]
    let _ = child;
}

/// `PortForward`: the CLI spawns ssh itself, so stopping ends the whole tree.
pub(crate) struct Forward {
    pub(crate) local_port: u16,
    child: Child,
}

impl Forward {
    pub(crate) fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Ends the tree. The kill command runs and is waited for on its own thread: `stop` is
    /// called from a generation's close and from async code, neither of which may block.
    pub(crate) fn stop(&mut self) {
        if !self.alive() {
            return;
        }
        let Some(pid) = self.child.id() else { return };
        #[cfg(windows)]
        std::thread::spawn(move || {
            let mut kill = std::process::Command::new("taskkill");
            std::os::windows::process::CommandExt::creation_flags(&mut kill, CREATE_NO_WINDOW);
            let _ = kill
                .args(["/pid", &pid.to_string(), "/T", "/F"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        });
        #[cfg(unix)]
        std::thread::spawn(move || {
            let kill = |args: &[&str]| {
                std::process::Command::new("kill")
                    .args(args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|status| status.success())
            };
            // The group first, as Node's `process.kill(-pid)`; the child alone when that fails.
            if !kill(&["-TERM", &format!("-{pid}")]) {
                kill(&["-KILL", &pid.to_string()]);
            }
        });
    }
}

impl Drop for Forward {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Reads one stream up to the 1 MiB `maxBuffer`; `true` once past it.
async fn capped(stream: impl tokio::io::AsyncRead + Unpin) -> (String, bool) {
    let mut bytes = Vec::new();
    let _ = stream
        .take((MAX_BUFFER + 1) as u64)
        .read_to_end(&mut bytes)
        .await;
    let over = bytes.len() > MAX_BUFFER;
    bytes.truncate(MAX_BUFFER);
    (String::from_utf8_lossy(&bytes).into_owned(), over)
}

/// `listConfigHomes`: ~/.config, then every folder in ~/.config-instabox.
pub(crate) async fn config_homes(home: &Path) -> Vec<PathBuf> {
    let mut homes = vec![home.join(".config")];
    let extra = home.join(".config-instabox");
    if let Ok(mut entries) = tokio::fs::read_dir(&extra).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            if entry.file_type().await.is_ok_and(|kind| kind.is_dir()) {
                homes.push(extra.join(entry.file_name()));
            }
        }
    }
    homes
}

#[cfg(test)]
mod ssh_tests {
    use super::*;

    fn args(line: &[&str]) -> Vec<String> {
        line.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn the_setting_takes_no_option_or_shell_character() {
        let good = ssh_setting("mac=danh@mac-mini.local");
        assert_eq!(
            good,
            Some(("mac".to_owned(), "danh@mac-mini.local".to_owned()))
        );
        for bad in [
            "",
            "mac",
            "mac=-oProxyCommand=x",
            "-m=host",
            "mac=a@b@c",
            "mac=a;b",
            "mac=",
        ] {
            assert_eq!(ssh_setting(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_failed_ssh_call_does_not_name_the_address() {
        let mut answer = Answer {
            code: 255,
            stderr: "danh@10.0.0.9: Permission denied".to_owned(),
            ..Answer::default()
        };
        hide_ssh_failure(&mut answer);
        assert!(!answer.stderr.contains("10.0.0.9"), "{}", answer.stderr);
    }

    #[test]
    fn a_shell_on_that_machine_is_ssh_itself_and_says_no_address_when_it_fails() {
        let launcher = Launcher {
            file: "instabox".to_owned(),
            args: Vec::new(),
        };
        let mac = Some(("mac".to_owned(), "danh@host".to_owned()));
        let (file, args) = launcher.shell_over(mac.clone(), "mac", "cd /w");
        assert_eq!(file, "ssh");
        assert!(args.contains(&"-q".to_owned()), "{args:?}");
        assert_eq!(args[args.len() - 3..], ["--", "danh@host", "cd /w"]);
        let (file, args) = launcher.shell_over(mac, "danh3", "cd /w");
        assert_eq!(file, "instabox");
        assert_eq!(args, ["ssh", "danh3", "--", "-tt", "cd /w"]);
    }

    #[test]
    fn only_a_command_for_that_machine_goes_over_ssh() {
        let line = args(&[
            "exec",
            "mac",
            "--timeout",
            "30",
            "--stdin",
            "--",
            "cloud-giao",
            "web",
        ]);
        let ssh = over_ssh(&line, "mac", "danh@host").unwrap_or_default();
        assert_eq!(
            ssh[..6],
            args(&[
                "-o",
                "BatchMode=yes",
                "-o",
                "ConnectTimeout=10",
                "--",
                "danh@host"
            ])
        );
        assert!(ssh[6].ends_with(" cloud-giao web"), "{}", ssh[6]);
        assert_eq!(
            over_ssh(&args(&["exec", "danh3", "--", "ls"]), "mac", "h"),
            None
        );
        assert_eq!(over_ssh(&args(&["start", "mac"]), "mac", "h"), None);
        let listed = with_ssh_machine("[]", "mac").unwrap_or_default();
        assert_eq!(listed, r#"[{"name":"mac","state":"running"}]"#);
    }
}
