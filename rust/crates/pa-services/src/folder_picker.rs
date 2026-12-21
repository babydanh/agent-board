//! Folder picker: Windows' own folder dialog, opened on the board's machine
//! (port of `server/src/company/folderPicker.ts`). The board's page runs in a
//! browser, which never hands a folder's real path back, so the host runs
//! PowerShell's `FolderBrowserDialog` and answers with the path the user chose.
//!
//! The programs, argv, script and title are the Node picker's, byte for byte
//! (the conformance suite `server/__tests__/conformance/folderPicker.test.ts`
//! compares them). Rust returns the raw path (empty on cancel) and keeps the
//! one-dialog-at-a-time flag; Node checks and canonicalizes the path
//! (`resolveFolderPath`, design §5.8.9).

use std::io;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pa_rpc::{BoxFuture, RpcError, Service};
use serde_json::Value;
use tokio::process::Command;

/// RPC prefix and `PIXEL_AGENTS_RUST_SERVICES` token of this service.
pub const NAME: &str = "folderPicker";

/// How long a dialog may stay open before it is closed and read as cancelled.
pub const PICK_TIMEOUT: Duration = Duration::from_mins(15);

/// PowerShell 7 shows the current Explorer-style dialog; Windows PowerShell,
/// always present, is the fallback and shows the older tree dialog.
pub const PICK_PROGRAMS: [&str; 2] = ["pwsh", "powershell.exe"];

/// The flags before the script, as in `folderPicker.ts` `PICK_ARGS`.
const PICK_FLAGS: [&str; 6] = [
    "-NoProfile",
    "-NonInteractive",
    "-STA",
    "-ExecutionPolicy",
    "Bypass",
    "-Command",
];

/// The variable the script reads its title from, so no value is spliced into it.
const TITLE_ENV: &str = "PIXEL_AGENTS_PICK_TITLE";
const PICK_TITLE: &str = "Chọn thư mục cho Agent Board";

/// The dialog script of `folderPicker.ts` (`PICK_SCRIPT`), unchanged: see
/// there for why each step exists. Prints the chosen path, nothing on cancel.
const PICK_SCRIPT: &str = r#"$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName System.Windows.Forms
[Windows.Forms.Application]::EnableVisualStyles()
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class PickerWindow {
  [StructLayout(LayoutKind.Sequential)] struct Rect { public int Left, Top, Right, Bottom; }
  [StructLayout(LayoutKind.Sequential)] struct MonitorInfo { public int Size; public Rect Monitor; public Rect Work; public uint Flags; }
  [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr window, uint command);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, IntPtr processId);
  [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
  [DllImport("user32.dll")] static extern bool AttachThreadInput(uint from, uint to, bool attach);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int cx, int cy, uint flags);
  [DllImport("user32.dll")] static extern bool BringWindowToTop(IntPtr window);
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
  [DllImport("user32.dll")] static extern IntPtr MonitorFromWindow(IntPtr window, uint flags);
  [DllImport("user32.dll")] static extern bool GetMonitorInfo(IntPtr monitor, ref MonitorInfo info);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Rect rect);
  static IntPtr browser;
  public static void RememberBrowser() { browser = GetForegroundWindow(); }
  // Centres `window` on the browser monitor (MONITOR_DEFAULTTONEAREST = 2) and makes it top-most:
  // HWND_TOPMOST (-1), SWP_NOSIZE|SWP_SHOWWINDOW (0x41); without a browser it stays put (0x43 adds SWP_NOMOVE).
  public static void Place(IntPtr window) {
    Rect box; MonitorInfo info = new MonitorInfo(); info.Size = Marshal.SizeOf(info);
    if (browser == IntPtr.Zero || !GetWindowRect(window, out box) || !GetMonitorInfo(MonitorFromWindow(browser, 2), ref info)) { SetWindowPos(window, new IntPtr(-1), 0, 0, 0, 0, 0x43); return; }
    int x = info.Work.Left + (info.Work.Right - info.Work.Left - (box.Right - box.Left)) / 2;
    int y = info.Work.Top + (info.Work.Bottom - info.Work.Top - (box.Bottom - box.Top)) / 2;
    SetWindowPos(window, new IntPtr(-1), x, y, 0, 0, 0x41);
  }
  // GW_ENABLEDPOPUP (6) is the dialog once it is up.
  public static bool Raise(IntPtr owner) {
    IntPtr dialog = GetWindow(owner, 6);
    if (dialog == IntPtr.Zero || dialog == owner) return false;
    uint foreground = GetWindowThreadProcessId(GetForegroundWindow(), IntPtr.Zero);
    uint self = GetCurrentThreadId();
    bool attached = foreground != 0 && foreground != self && AttachThreadInput(self, foreground, true);
    Place(dialog);
    BringWindowToTop(dialog);
    SetForegroundWindow(dialog);
    if (attached) AttachThreadInput(self, foreground, false);
    return true;
  }
}
'@
[PickerWindow]::RememberBrowser()
$owner = New-Object Windows.Forms.Form
$owner.TopMost = $true; $owner.ShowInTaskbar = $false; $owner.FormBorderStyle = 'None'; $owner.Width = 1; $owner.Height = 1
$owner.Show(); [PickerWindow]::Place($owner.Handle); $owner.Activate()
$raise = New-Object Windows.Forms.Timer
$raise.Interval = 100
$raise.Add_Tick({ if ([PickerWindow]::Raise($owner.Handle)) { $raise.Stop() } })
$raise.Start()
$dialog = New-Object Windows.Forms.FolderBrowserDialog
$dialog.Description = $env:PIXEL_AGENTS_PICK_TITLE
$dialog.ShowNewFolderButton = $true
if ($dialog.PSObject.Properties['UseDescriptionForTitle']) { $dialog.UseDescriptionForTitle = $true }
$result = $dialog.ShowDialog($owner)
$owner.Close()
if ($result -eq [Windows.Forms.DialogResult]::OK) { [Console]::Out.Write($dialog.SelectedPath) }
[Console]::Out.Flush()
[Environment]::Exit(0)"#;

/// `CREATE_NO_WINDOW` process creation flag (Win32).
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The error class Node rebuilds these refusals into.
const ERROR_CLASS: &str = "CompanyError";

/// Why a pick was refused; the messages are shown to the user as they stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PickError {
    /// Not on Windows.
    #[error("Hộp chọn thư mục chỉ có khi board chạy trên Windows. Hãy dán đường dẫn thư mục.")]
    Unsupported,
    /// A dialog is already open.
    #[error("Hộp chọn thư mục đang mở. Chọn xong hoặc đóng nó trước.")]
    Busy,
    /// No dialog program could run, or it failed.
    #[error("Không mở được hộp chọn thư mục của Windows.")]
    Failed,
}

impl PickError {
    /// The `CompanyError` code Node's client commands answer with.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Unsupported => "folder_pick_unsupported",
            Self::Busy => "folder_pick_busy",
            Self::Failed => "folder_pick_failed",
        }
    }
}

impl From<PickError> for RpcError {
    fn from(error: PickError) -> Self {
        RpcError::service(ERROR_CLASS, Some(error.code()), error.to_string())
    }
}

/// What running one dialog program gave back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogRun {
    /// The program is not installed.
    Missing,
    /// The program ran; `ok` is false when it failed.
    Ran {
        /// Exit status was success (or the dialog was closed at the timeout).
        ok: bool,
        /// What it printed: the chosen path, or nothing on cancel.
        stdout: String,
    },
}

/// Runs one dialog program. Production spawns it ([`ProcessLauncher`]);
/// tests pass fakes.
pub trait DialogLauncher: Send + Sync + 'static {
    /// Runs `program` with the dialog's argv and title until it exits.
    fn launch(&self, program: &'static str) -> BoxFuture<DialogRun>;
}

/// Spawns the dialog program with its argv (no shell) and no console window.
#[derive(Debug, Clone, Copy)]
pub struct ProcessLauncher {
    timeout: Duration,
}

impl Default for ProcessLauncher {
    fn default() -> Self {
        Self {
            timeout: PICK_TIMEOUT,
        }
    }
}

impl DialogLauncher for ProcessLauncher {
    fn launch(&self, program: &'static str) -> BoxFuture<DialogRun> {
        Box::pin(run_dialog(dialog_command(program), self.timeout))
    }
}

/// The dialog command for `program`: argv only, the title through the environment.
#[must_use]
pub fn dialog_command(program: &str) -> Command {
    let mut command = Command::new(program);
    command
        .args(PICK_FLAGS)
        .arg(PICK_SCRIPT)
        .env(TITLE_ENV, PICK_TITLE);
    // The console stays hidden; the dialog itself shows.
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// Runs `command` to its end, or kills it after `timeout` and reads that as a cancel.
pub async fn run_dialog(mut command: Command, timeout: Duration) -> DialogRun {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // A dialog left open past the timeout is killed when its future is dropped.
        .kill_on_drop(true);
    let child = match command.spawn() {
        Ok(child) => child,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return DialogRun::Missing,
        Err(_) => return failed_run(),
    };
    match tokio::time::timeout(timeout, child.wait_with_output()).await {
        // Closed at the timeout: that reads as a cancel, with nothing printed.
        Err(_) => DialogRun::Ran {
            ok: true,
            stdout: String::new(),
        },
        Ok(Err(_)) => failed_run(),
        Ok(Ok(output)) => DialogRun::Ran {
            ok: output.status.success(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        },
    }
}

fn failed_run() -> DialogRun {
    DialogRun::Ran {
        ok: false,
        stdout: String::new(),
    }
}

/// Holds the one-dialog-at-a-time flag; dropping it (also when the caller
/// goes away mid-dialog) frees the slot.
struct BusyGuard(Arc<AtomicBool>);

impl BusyGuard {
    fn take(flag: &Arc<AtomicBool>) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| Self(Arc::clone(flag)))
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// `String.prototype.trim` of the Node picker: whitespace and a BOM.
fn trim_output(stdout: &str) -> String {
    stdout
        .trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
        .to_owned()
}

/// The folder picker service. Clones share the launcher and the busy flag.
pub struct FolderPicker<L = ProcessLauncher> {
    launcher: Arc<L>,
    supported: bool,
    busy: Arc<AtomicBool>,
}

impl<L> Clone for FolderPicker<L> {
    fn clone(&self) -> Self {
        Self {
            launcher: Arc::clone(&self.launcher),
            supported: self.supported,
            busy: Arc::clone(&self.busy),
        }
    }
}

impl FolderPicker {
    /// The production picker: real processes, supported on Windows only.
    #[must_use]
    pub fn new() -> Self {
        Self::with_launcher(ProcessLauncher::default(), cfg!(windows))
    }
}

impl Default for FolderPicker {
    fn default() -> Self {
        Self::new()
    }
}

impl<L: DialogLauncher> FolderPicker<L> {
    /// A picker over `launcher`; `supported` is false off Windows.
    pub fn with_launcher(launcher: L, supported: bool) -> Self {
        Self {
            launcher: Arc::new(launcher),
            supported,
            busy: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Opens the dialog and waits for the user: the raw path chosen (trimmed),
    /// or an empty string when the dialog was cancelled or closed.
    ///
    /// # Errors
    /// [`PickError::Unsupported`] off Windows, [`PickError::Busy`] while
    /// another dialog is open, [`PickError::Failed`] when no program ran.
    pub async fn pick(&self) -> Result<String, PickError> {
        if !self.supported {
            return Err(PickError::Unsupported);
        }
        let _busy = BusyGuard::take(&self.busy).ok_or(PickError::Busy)?;
        for program in PICK_PROGRAMS {
            match self.launcher.launch(program).await {
                DialogRun::Missing => {}
                DialogRun::Ran { ok: false, .. } => return Err(PickError::Failed),
                DialogRun::Ran { ok: true, stdout } => return Ok(trim_output(&stdout)),
            }
        }
        Err(PickError::Failed)
    }
}

impl<L: DialogLauncher> Service for FolderPicker<L> {
    fn call(&self, method: &str, _params: Value) -> BoxFuture<Result<Value, RpcError>> {
        if method != "pickFolder" {
            let missing = RpcError::MethodNotFound(method.to_owned());
            return Box::pin(async move { Err(missing) });
        }
        let picker = self.clone();
        Box::pin(async move { Ok(Value::String(picker.pick().await?)) })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use tokio::sync::Notify;

    use super::*;

    /// Answers each program from a fixed table and records the programs run;
    /// with `hold`, every launch waits for it first.
    struct FakeLauncher {
        answers: Vec<(&'static str, DialogRun)>,
        runs: Mutex<Vec<&'static str>>,
        hold: Option<Arc<Notify>>,
    }

    impl FakeLauncher {
        fn new(answers: Vec<(&'static str, DialogRun)>) -> Self {
            Self {
                answers,
                runs: Mutex::new(Vec::new()),
                hold: None,
            }
        }
    }

    impl DialogLauncher for Arc<FakeLauncher> {
        fn launch(&self, program: &'static str) -> BoxFuture<DialogRun> {
            self.runs.lock().unwrap().push(program);
            let answer = self
                .answers
                .iter()
                .find(|(name, _)| *name == program)
                .map_or(DialogRun::Missing, |(_, run)| run.clone());
            let hold = self.hold.clone();
            Box::pin(async move {
                if let Some(hold) = hold {
                    hold.notified().await;
                }
                answer
            })
        }
    }

    fn ran(stdout: &str) -> DialogRun {
        DialogRun::Ran {
            ok: true,
            stdout: stdout.to_owned(),
        }
    }

    fn failed() -> DialogRun {
        DialogRun::Ran {
            ok: false,
            stdout: String::new(),
        }
    }

    fn picker(
        answers: Vec<(&'static str, DialogRun)>,
    ) -> (FolderPicker<Arc<FakeLauncher>>, Arc<FakeLauncher>) {
        let launcher = Arc::new(FakeLauncher::new(answers));
        (
            FolderPicker::with_launcher(Arc::clone(&launcher), true),
            launcher,
        )
    }

    #[tokio::test]
    async fn pick_should_return_the_trimmed_path_pwsh_printed() {
        let (picker, _) = picker(vec![("pwsh", ran("V:\\Duancanhan\\Moi\r\n"))]);
        assert_eq!(picker.pick().await, Ok("V:\\Duancanhan\\Moi".to_owned()));
    }

    #[tokio::test]
    async fn pick_should_return_empty_when_the_dialog_is_cancelled() {
        let (picker, _) = picker(vec![("pwsh", ran(""))]);
        assert_eq!(picker.pick().await, Ok(String::new()));
    }

    #[tokio::test]
    async fn pick_should_fall_back_to_windows_powershell_when_pwsh_is_missing() {
        let (picker, launcher) = picker(vec![("powershell.exe", ran("C:\\w"))]);
        let chosen = picker.pick().await;
        assert_eq!(
            (chosen, launcher.runs.lock().unwrap().clone()),
            (Ok("C:\\w".to_owned()), vec!["pwsh", "powershell.exe"])
        );
    }

    #[tokio::test]
    async fn pick_should_fail_when_no_program_is_installed() {
        let (picker, _) = picker(Vec::new());
        assert_eq!(picker.pick().await, Err(PickError::Failed));
    }

    #[tokio::test]
    async fn pick_should_fail_without_fallback_when_pwsh_fails() {
        let (picker, launcher) = picker(vec![("pwsh", failed()), ("powershell.exe", ran("C:\\w"))]);
        let chosen = picker.pick().await;
        assert_eq!(
            (chosen, launcher.runs.lock().unwrap().clone()),
            (Err(PickError::Failed), vec!["pwsh"])
        );
    }

    #[tokio::test]
    async fn pick_should_refuse_off_windows_without_running_anything() {
        let launcher = Arc::new(FakeLauncher::new(vec![("pwsh", ran("C:\\w"))]));
        let picker = FolderPicker::with_launcher(Arc::clone(&launcher), false);
        let chosen = picker.pick().await;
        assert_eq!(
            (chosen, launcher.runs.lock().unwrap().len()),
            (Err(PickError::Unsupported), 0)
        );
    }

    #[tokio::test]
    async fn pick_should_refuse_a_second_dialog_while_one_is_open() {
        let hold = Arc::new(Notify::new());
        let mut fake = FakeLauncher::new(vec![("pwsh", ran("C:\\w"))]);
        fake.hold = Some(Arc::clone(&hold));
        let picker = FolderPicker::with_launcher(Arc::new(fake), true);
        let first = tokio::spawn({
            let picker = picker.clone();
            async move { picker.pick().await }
        });
        tokio::time::timeout(Duration::from_secs(5), async {
            while !picker.busy.load(Ordering::SeqCst) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the first dialog never opened");
        let second = picker.pick().await;
        hold.notify_one();
        assert_eq!(
            (second, first.await.unwrap()),
            (Err(PickError::Busy), Ok("C:\\w".to_owned()))
        );
    }

    #[tokio::test]
    async fn pick_should_free_the_dialog_slot_when_the_caller_goes_away() {
        let hold = Arc::new(Notify::new());
        let mut fake = FakeLauncher::new(vec![("pwsh", ran(""))]);
        fake.hold = Some(Arc::clone(&hold));
        let picker = FolderPicker::with_launcher(Arc::new(fake), true);
        let abandoned = tokio::time::timeout(Duration::from_millis(20), picker.pick()).await;
        assert_eq!(
            (abandoned.is_err(), picker.busy.load(Ordering::SeqCst)),
            (true, false)
        );
    }

    #[test]
    fn pick_errors_should_carry_the_node_codes() {
        let codes =
            [PickError::Unsupported, PickError::Busy, PickError::Failed].map(PickError::code);
        assert_eq!(
            codes,
            [
                "folder_pick_unsupported",
                "folder_pick_busy",
                "folder_pick_failed"
            ]
        );
    }

    #[test]
    fn pick_error_should_become_a_company_error_on_the_wire() {
        assert_eq!(
            RpcError::from(PickError::Busy),
            RpcError::service(
                "CompanyError",
                Some("folder_pick_busy"),
                "Hộp chọn thư mục đang mở. Chọn xong hoặc đóng nó trước."
            )
        );
    }

    #[tokio::test]
    async fn service_should_answer_pick_folder_with_the_raw_path() {
        let (picker, _) = picker(vec![("pwsh", ran("C:\\w\n"))]);
        let reply = picker.call("pickFolder", Value::Array(Vec::new())).await;
        assert_eq!(reply, Ok(Value::String("C:\\w".to_owned())));
    }

    #[tokio::test]
    async fn service_should_refuse_an_unknown_method() {
        let (picker, _) = picker(Vec::new());
        let reply = picker.call("resolveFolderPath", Value::Null).await;
        assert_eq!(
            reply,
            Err(RpcError::MethodNotFound("resolveFolderPath".to_owned()))
        );
    }

    #[test]
    fn dialog_command_should_pass_the_script_as_one_argument_after_the_flags() {
        let command = dialog_command("pwsh");
        let args: Vec<_> = command
            .as_std()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let mut expected: Vec<String> = PICK_FLAGS.iter().map(|flag| (*flag).to_owned()).collect();
        expected.push(PICK_SCRIPT.to_owned());
        assert_eq!(
            (
                command
                    .as_std()
                    .get_program()
                    .to_string_lossy()
                    .into_owned(),
                args
            ),
            ("pwsh".to_owned(), expected)
        );
    }

    #[test]
    fn dialog_command_should_pass_the_title_through_the_environment() {
        let command = dialog_command("pwsh");
        let title = command
            .as_std()
            .get_envs()
            .find(|(key, _)| *key == TITLE_ENV)
            .and_then(|(_, value)| value.map(|value| value.to_string_lossy().into_owned()));
        assert_eq!(title.as_deref(), Some(PICK_TITLE));
    }

    #[test]
    fn pick_script_should_print_the_chosen_path_only_on_ok() {
        assert!(PICK_SCRIPT.contains(
            "if ($result -eq [Windows.Forms.DialogResult]::OK) { [Console]::Out.Write($dialog.SelectedPath) }"
        ));
    }

    /// A shell command line for the `run_dialog` tests (argv, no user input).
    fn shell(line: &str) -> Command {
        let mut command = if cfg!(windows) {
            Command::new("cmd")
        } else {
            Command::new("sh")
        };
        command
            .arg(if cfg!(windows) { "/C" } else { "-c" })
            .arg(line);
        command
    }

    #[tokio::test]
    async fn run_dialog_should_report_a_missing_program() {
        let run = run_dialog(
            Command::new("pa-no-such-dialog-program"),
            Duration::from_secs(5),
        )
        .await;
        assert_eq!(run, DialogRun::Missing);
    }

    #[tokio::test]
    async fn run_dialog_should_capture_stdout_of_a_successful_run() {
        // sh drops an unquoted backslash, so print the path quoted there.
        let line = if cfg!(windows) {
            "echo C:\\w"
        } else {
            "printf '%s\\n' 'C:\\w'"
        };
        let run = run_dialog(shell(line), Duration::from_secs(5)).await;
        assert!(
            matches!(run, DialogRun::Ran { ok: true, ref stdout } if stdout.trim() == "C:\\w"),
            "{run:?}"
        );
    }

    #[tokio::test]
    async fn run_dialog_should_report_a_failed_run() {
        let run = run_dialog(shell("exit 3"), Duration::from_secs(5)).await;
        assert!(matches!(run, DialogRun::Ran { ok: false, .. }), "{run:?}");
    }

    #[tokio::test]
    async fn run_dialog_should_read_a_timeout_as_a_cancel() {
        // Started directly (no shell), so the kill closes the pipes it holds.
        let mut command = if cfg!(windows) {
            Command::new("ping")
        } else {
            Command::new("sleep")
        };
        if cfg!(windows) {
            command.args(["-n", "30", "127.0.0.1"]);
        } else {
            command.arg("30");
        }
        let run = run_dialog(command, Duration::from_millis(200)).await;
        assert_eq!(run, ran(""));
    }
}
