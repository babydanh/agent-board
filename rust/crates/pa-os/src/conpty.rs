//! `ConPTY` for the PTY host on Windows.
//!
//! portable-pty creates its pseudo console with `PSEUDOCONSOLE_INHERIT_CURSOR`,
//! `RESIZE_QUIRK` and `WIN32_INPUT_MODE` hardcoded. The first makes conhost
//! send `ESC[6n` and hold back all output until a terminal answers, which a
//! headless host (or a board with no viewer attached) never does; the last
//! turns on win32-input-mode sequences xterm.js does not speak. node-pty, which
//! the board's clients were written against, creates it with no flags, so the
//! host does the same here. The command line, PATH lookup and the "File not
//! found" error follow node-pty's `windowsPtyAgent`/`conpty.cc`.

use std::ffi::{OsStr, c_void};
use std::fs::File;
use std::io::{self, Read, Write};
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::Arc;

use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION,
    ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

use crate::job::KillOnCloseJob;
use crate::pty::SpawnSpec;

/// A child started on a fresh pseudo console.
pub(crate) struct Spawned {
    /// The child's real process id (lineage checks rely on it).
    pub pid: u32,
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
    pub pty: Pty,
    pub child: Child,
    /// The kill-on-close job the child started in (`SpawnSpec::contain`).
    pub job: Option<KillOnCloseJob>,
}

/// The pseudo console; dropping it closes it, which ends the output pipe.
pub(crate) struct Pty(HPCON);

// SAFETY: an HPCON is a plain kernel handle value, usable from any thread; the
// session serializes resize and close behind a mutex.
#[expect(unsafe_code, reason = "HPCON is a thread-agnostic handle")]
unsafe impl Send for Pty {}

impl Pty {
    #[expect(unsafe_code, reason = "Win32 pseudo console creation")]
    fn new(cols: u16, rows: u16, input: &OwnedHandle, output: &OwnedHandle) -> io::Result<Self> {
        let mut hpc: HPCON = 0;
        // SAFETY: both pipe handles are open for the duration of the call and
        // `hpc` is a valid out-pointer; flags 0 as in node-pty.
        let hr = unsafe {
            CreatePseudoConsole(
                coord(cols, rows),
                input.as_raw_handle(),
                output.as_raw_handle(),
                0,
                &raw mut hpc,
            )
        };
        if hr != 0 {
            return Err(io::Error::other(format!(
                "CreatePseudoConsole failed: HRESULT {hr:#x}"
            )));
        }
        Ok(Self(hpc))
    }

    /// Resizes the pseudo console.
    #[expect(unsafe_code, reason = "Win32 pseudo console resize")]
    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        // SAFETY: `self.0` is an open pseudo console until `drop`.
        let hr = unsafe { ResizePseudoConsole(self.0, coord(cols, rows)) };
        if hr != 0 {
            return Err(io::Error::other(format!(
                "ResizePseudoConsole failed: HRESULT {hr:#x}"
            )));
        }
        Ok(())
    }
}

impl Drop for Pty {
    #[expect(unsafe_code, reason = "Win32 pseudo console close")]
    fn drop(&mut self) {
        // SAFETY: `self.0` came from CreatePseudoConsole and is closed only here.
        unsafe { ClosePseudoConsole(self.0) };
    }
}

fn coord(cols: u16, rows: u16) -> COORD {
    COORD {
        X: i16::try_from(cols).unwrap_or(i16::MAX),
        Y: i16::try_from(rows).unwrap_or(i16::MAX),
    }
}

/// The started process.
pub(crate) struct Child(Arc<OwnedHandle>);

impl Child {
    /// A handle that can kill the child while another thread waits on it.
    pub fn killer(&self) -> Killer {
        Killer(Arc::clone(&self.0))
    }

    /// Blocks until the child exits and returns its exit code.
    #[expect(unsafe_code, reason = "Win32 process wait")]
    pub fn wait(self) -> io::Result<u32> {
        let handle = self.0.as_raw_handle();
        // SAFETY: `handle` is an open process handle owned by `self.0`.
        if unsafe { WaitForSingleObject(handle, INFINITE) } != WAIT_OBJECT_0 {
            return Err(io::Error::last_os_error());
        }
        let mut code = 0u32;
        // SAFETY: as above; `code` is a valid out-pointer.
        if unsafe { GetExitCodeProcess(handle, &raw mut code) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(code)
    }
}

/// Kills the child (`TerminateProcess`, exit code 1).
pub(crate) struct Killer(Arc<OwnedHandle>);

impl Killer {
    /// Kills the child; a child that already exited is left alone.
    #[expect(unsafe_code, reason = "Win32 process termination")]
    pub fn kill(&self) {
        // SAFETY: the handle stays open while `self` holds the Arc.
        let _ = unsafe { TerminateProcess(self.0.as_raw_handle(), 1) };
    }
}

/// Starts `spec` on a new pseudo console of `spec.cols` x `spec.rows`.
pub(crate) fn spawn(spec: &SpawnSpec) -> io::Result<Spawned> {
    let program = resolve_program(&spec.file).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("File not found: {}", spec.file),
        )
    })?;
    let (pty_input, input) = pipe()?;
    let (output, pty_output) = pipe()?;
    let pty = Pty::new(spec.cols, spec.rows, &pty_input, &pty_output)?;
    let (pid, process, thread) = create_process(spec, &program, &pty)?;
    let job = if spec.contain {
        Some(contain(&process, &thread)?)
    } else {
        None
    };
    // The pseudo console holds its own copies; ours must go, or the reader
    // never sees EOF once the console closes.
    drop((pty_input, pty_output, thread));
    Ok(Spawned {
        pid,
        reader: Box::new(File::from(output)),
        writer: Box::new(File::from(input)),
        pty,
        child: Child(Arc::new(process)),
        job,
    })
}

/// Puts the child, started suspended, into a fresh kill-on-close job and only then lets it
/// run, so nothing it starts is born outside the job. On any failure the child is killed.
#[expect(unsafe_code, reason = "Win32 thread resume and process termination")]
fn contain(process: &OwnedHandle, thread: &OwnedHandle) -> io::Result<KillOnCloseJob> {
    let kill = |error: io::Error| {
        // SAFETY: `process` is an open process handle for the call.
        let _ = unsafe { TerminateProcess(process.as_raw_handle(), 1) };
        error
    };
    let job = KillOnCloseJob::new()
        .and_then(|job| job.assign(process).map(|()| job))
        .map_err(|error| kill(io::Error::other(format!("job assignment failed: {error}"))))?;
    // SAFETY: `thread` is the child's primary thread, open for the call.
    if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
        return Err(kill(io::Error::last_os_error()));
    }
    Ok(job)
}

/// The executable node-pty would start: the file as given when it exists,
/// else the first PATH entry holding exactly that name.
fn resolve_program(file: &str) -> Option<PathBuf> {
    let path = Path::new(file);
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    if file.contains(['/', '\\']) {
        return None;
    }
    let dirs = std::env::var_os("PATH")?;
    std::env::split_paths(&dirs)
        .map(|dir| dir.join(file))
        .find(|candidate| candidate.is_file())
}

#[expect(unsafe_code, reason = "Win32 anonymous pipe")]
fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (null_mut(), null_mut());
    // SAFETY: valid out-pointers; null attributes make the handles non-inheritable.
    if unsafe { CreatePipe(&raw mut read, &raw mut write, null(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreatePipe succeeded, so both are fresh handles nothing else owns.
    Ok(unsafe {
        (
            OwnedHandle::from_raw_handle(read),
            OwnedHandle::from_raw_handle(write),
        )
    })
}

#[expect(unsafe_code, reason = "Win32 process creation on a pseudo console")]
fn create_process(
    spec: &SpawnSpec,
    program: &Path,
    pty: &Pty,
) -> io::Result<(u32, OwnedHandle, OwnedHandle)> {
    let application = wide(program.as_os_str())?;
    let mut command_line = wide(OsStr::new(&command_line(&spec.file, &spec.args)))?;
    let mut environment = environment_block(spec)?;
    let cwd = wide(OsStr::new(&spec.cwd))?;
    let mut attributes = AttributeList::with_pseudo_console(pty.0)?;

    // SAFETY: STARTUPINFOEXW is a plain C struct; all-zero is its empty value.
    let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
    startup.StartupInfo.cb = u32::try_from(size_of::<STARTUPINFOEXW>()).unwrap_or(u32::MAX);
    // The host's own stdio are pipes to the server; without this the child can
    // inherit them instead of the pseudo console (the fix portable-pty uses too).
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
    startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
    startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
    startup.lpAttributeList = attributes.as_ptr();
    // SAFETY: PROCESS_INFORMATION is a plain C struct; all-zero is its empty value.
    let mut info: PROCESS_INFORMATION = unsafe { zeroed() };

    // SAFETY: every string is NUL-terminated and outlives the call, the
    // command line buffer is mutable as CreateProcessW requires, the
    // environment block is double-NUL-terminated UTF-16 (flagged as such), and
    // the attribute list was initialized with the pseudo console.
    let created = unsafe {
        CreateProcessW(
            application.as_ptr(),
            command_line.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT
                | CREATE_UNICODE_ENVIRONMENT
                | if spec.contain { CREATE_SUSPENDED } else { 0 },
            environment.as_mut_ptr().cast::<c_void>(),
            cwd.as_ptr(),
            &raw const startup.StartupInfo,
            &raw mut info,
        )
    };
    if created == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreateProcessW succeeded and handed us both handles to own.
    let (process, thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(info.hProcess),
            OwnedHandle::from_raw_handle(info.hThread),
        )
    };
    Ok((info.dwProcessId, process, thread))
}

/// A one-entry `PROC_THREAD_ATTRIBUTE_LIST` naming the pseudo console.
struct AttributeList(Vec<usize>);

impl AttributeList {
    #[expect(unsafe_code, reason = "Win32 attribute list")]
    fn with_pseudo_console(hpc: HPCON) -> io::Result<Self> {
        let mut size = 0usize;
        // SAFETY: a null list with a valid size pointer only asks for the size.
        let _ = unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &raw mut size) };
        // usize words keep the buffer pointer-aligned; it never moves once filled.
        let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list: LPPROC_THREAD_ATTRIBUTE_LIST = buffer.as_mut_ptr().cast();
        // SAFETY: `buffer` holds at least `size` bytes.
        if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &raw mut size) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let attributes = Self(buffer);
        // SAFETY: the list is initialized; for this attribute the value is the
        // HPCON itself (not a pointer to it), as the ConPTY documentation says.
        let updated = unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                hpc as *const c_void,
                size_of::<HPCON>(),
                null_mut(),
                null(),
            )
        };
        if updated == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(attributes)
    }

    fn as_ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_mut_ptr().cast()
    }
}

impl Drop for AttributeList {
    #[expect(unsafe_code, reason = "Win32 attribute list")]
    fn drop(&mut self) {
        // SAFETY: only an initialized list is ever wrapped in `Self`.
        unsafe { DeleteProcThreadAttributeList(self.as_ptr()) };
    }
}

/// NUL-terminated UTF-16; an embedded NUL would cut the string short, so it is refused.
fn wide(value: &OsStr) -> io::Result<Vec<u16>> {
    let mut out: Vec<u16> = value.encode_wide().collect();
    if out.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "argument contains a NUL character",
        ));
    }
    out.push(0);
    Ok(out)
}

/// `key=value\0` per variable, then a final `\0`.
fn environment_block(spec: &SpawnSpec) -> io::Result<Vec<u16>> {
    let mut block = Vec::new();
    for (key, value) in &spec.env {
        block.extend(wide(OsStr::new(&format!("{key}={value}")))?);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

/// node-pty's `argsToCommandLine`: MSVCRT quoting, and an argument already
/// wrapped in quotes on both ends is not quoted again.
pub(crate) fn command_line(file: &str, args: &[String]) -> String {
    let mut out = String::new();
    for (index, arg) in std::iter::once(file)
        .chain(args.iter().map(String::as_str))
        .enumerate()
    {
        if index > 0 {
            out.push(' ');
        }
        push_argument(&mut out, arg);
    }
    out
}

fn push_argument(out: &mut String, arg: &str) {
    let opens = arg.starts_with('"');
    let closes = arg.ends_with('"');
    let lopsided = opens != closes;
    let unquoted = !opens && !closes;
    let quote = arg.is_empty()
        || (arg.contains([' ', '\t']) && arg.chars().count() > 1 && (lopsided || unquoted));
    if quote {
        out.push('"');
    }
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(backslashes));
                backslashes = 0;
                out.push(c);
            }
        }
    }
    if quote {
        out.push_str(&"\\".repeat(backslashes * 2));
        out.push('"');
    } else {
        out.push_str(&"\\".repeat(backslashes));
    }
}

#[cfg(test)]
mod tests {
    use super::{command_line, resolve_program};

    fn line(args: &[&str]) -> String {
        command_line(
            "asdf",
            &args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>(),
        )
    }

    #[test]
    fn command_line_should_match_node_pty_quoting() {
        let cases = [
            (vec![], "asdf"),
            (vec![""], r#"asdf """#),
            (vec!["foo bar"], r#"asdf "foo bar""#),
            (vec![r#""foo bar""#], r#"asdf \"foo bar\""#),
            (vec![r"C:\foo\"], r"asdf C:\foo\"),
            (vec![r"C:\foo bar\"], r#"asdf "C:\foo bar\\""#),
            (vec![r#""foo"#], r#"asdf \"foo"#),
            (vec![r#""foo bar"#], r#"asdf "\"foo bar""#),
            (vec!["a\tb", "c"], "asdf \"a\tb\" c"),
        ];
        for (args, expected) in cases {
            assert_eq!(line(&args), expected, "{args:?}");
        }
    }

    #[test]
    fn resolve_program_should_refuse_a_missing_file() {
        assert_eq!(resolve_program(r"C:\definitely\not\here.exe"), None);
    }

    #[test]
    fn resolve_program_should_search_path_for_a_bare_name() {
        let found = resolve_program("cmd.exe").unwrap_or_default();

        assert!(
            found.ends_with("cmd.exe") && found.is_absolute(),
            "{found:?}"
        );
    }
}
