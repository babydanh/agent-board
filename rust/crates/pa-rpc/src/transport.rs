//! Local endpoints: a named pipe on Windows (first instance, owner-only DACL,
//! remote clients rejected), a 0600 unix socket in a 0700 directory elsewhere
//! (`$XDG_RUNTIME_DIR/pixel-agents` or `/tmp/pa-<uid>`, short enough for `sun_path`).

use std::io;

use tokio::io::{AsyncRead, AsyncWrite};

use crate::handshake::random_hex;

/// Bytes of randomness in an endpoint name, so names cannot be guessed ahead.
const NAME_RANDOM_BYTES: usize = 8;

/// A bidirectional byte stream.
pub trait AsyncStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncStream for T {}

/// The connection type both ends use.
pub type RpcStream = Box<dyn AsyncStream>;

/// Where the RPC server listens: a pipe name or a socket path. Its string form
/// is what the host passes to Node in `PIXEL_AGENTS_RPC`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint(String);

impl Endpoint {
    /// Wraps an endpoint received from the parent.
    #[must_use]
    pub fn new(value: String) -> Self {
        Self(value)
    }

    /// The pipe name or socket path.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// A new random endpoint for this launch.
    ///
    /// # Errors
    /// When the OS random source fails.
    pub fn fresh() -> io::Result<Self> {
        let name = format!("{}-{}", std::process::id(), random_hex(NAME_RANDOM_BYTES)?);
        Ok(Self(platform::fresh(&name)))
    }

    /// Opens a client connection.
    ///
    /// # Errors
    /// When nothing listens at the endpoint or access is denied.
    pub async fn connect(&self) -> io::Result<RpcStream> {
        platform::connect(&self.0).await
    }
}

pub(crate) use platform::Listener;
#[cfg(windows)]
pub use platform::security;
#[cfg(unix)]
pub use platform::user_socket_dir;

/// Unix socket placement, kept platform-free so its bounds are tested everywhere.
#[cfg(any(unix, test))]
mod socket_path {
    /// Longest socket path every unix accepts: `sun_path` is 104 bytes on
    /// macOS (108 on Linux), NUL included.
    pub(crate) const MAX_SOCKET_PATH: usize = 103;

    /// `$XDG_RUNTIME_DIR/pixel-agents/<name>.sock`, or `/tmp/pa-<uid>/<name>.sock`
    /// when the runtime dir is unset or would make the path too long.
    pub(crate) fn socket_path(runtime_dir: Option<&str>, uid: u32, name: &str) -> String {
        runtime_dir
            .filter(|dir| !dir.is_empty())
            .map(|dir| format!("{}/pixel-agents/{name}.sock", dir.trim_end_matches('/')))
            .filter(|path| path.len() <= MAX_SOCKET_PATH)
            .unwrap_or_else(|| format!("/tmp/pa-{uid}/{name}.sock"))
    }
}

#[cfg(windows)]
mod platform {
    use std::io;
    use std::time::Duration;

    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer};

    use super::RpcStream;

    /// `ERROR_PIPE_BUSY`: every instance is taken while the server creates the next one.
    const ERROR_PIPE_BUSY: i32 = 231;
    const BUSY_RETRIES: u32 = 100;
    const BUSY_RETRY_DELAY: Duration = Duration::from_millis(20);

    pub(super) fn fresh(name: &str) -> String {
        format!(r"\\.\pipe\pixel-agents-rpc-{name}")
    }

    pub(super) async fn connect(name: &str) -> io::Result<RpcStream> {
        let mut attempt = 0;
        loop {
            match ClientOptions::new().open(name) {
                Ok(client) => return Ok(Box::new(client)),
                Err(error)
                    if error.raw_os_error() == Some(ERROR_PIPE_BUSY) && attempt < BUSY_RETRIES =>
                {
                    attempt += 1;
                    tokio::time::sleep(BUSY_RETRY_DELAY).await;
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// Accepts connections on a pipe this process created first.
    pub(crate) struct Listener {
        name: String,
        /// The instance the next client connects to; `None` only after creating
        /// one failed (the next accept retries).
        next: Option<NamedPipeServer>,
    }

    impl Listener {
        pub(crate) fn bind(endpoint: &super::Endpoint) -> io::Result<Self> {
            let name = endpoint.as_str().to_owned();
            let next = Some(security::create_instance(&name, true)?);
            Ok(Self { name, next })
        }

        /// Every new instance is created before the old one is dropped or handed
        /// over, so the name is never free for another process to take.
        pub(crate) async fn accept(&mut self) -> io::Result<RpcStream> {
            let pipe = match self.next.take() {
                Some(pipe) => pipe,
                None => security::create_instance(&self.name, false)?,
            };
            if let Err(error) = pipe.connect().await {
                // E.g. ERROR_NO_DATA: a client came and went, and this instance
                // stays unusable. Replace it; keep it only if no new one can be made.
                self.next = Some(security::create_instance(&self.name, false).unwrap_or(pipe));
                return Err(error);
            }
            self.next = security::create_instance(&self.name, false).ok();
            Ok(Box::new(pipe))
        }
    }

    /// Owner-only pipe instances, shared with the board's other pipe servers (the ompBridge
    /// endpoint in `pa-os`) so this unsafe code exists once.
    pub mod security {
        use std::io;
        use std::ptr::null_mut;

        use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
        use windows_sys::Win32::Security::Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION_1,
        };
        use windows_sys::Win32::Security::{
            GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
            TOKEN_USER, TokenUser,
        };
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

        /// Creates one pipe instance whose DACL grants access to the current user only.
        ///
        /// # Errors
        /// When the descriptor cannot be built or the pipe cannot be created.
        #[expect(
            unsafe_code,
            reason = "named pipe creation with a raw security descriptor"
        )]
        pub fn create_instance(name: &str, first: bool) -> io::Result<NamedPipeServer> {
            let descriptor = OwnerOnly::new()?;
            let mut attributes = SECURITY_ATTRIBUTES {
                nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>())
                    .map_err(io::Error::other)?,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: 0,
            };
            let mut options = ServerOptions::new();
            options
                .first_pipe_instance(first)
                .reject_remote_clients(true);
            // SAFETY: `attributes` is a valid SECURITY_ATTRIBUTES whose descriptor
            // (owned by `descriptor`) lives until after this call; the kernel copies it.
            unsafe {
                options.create_with_security_attributes_raw(name, (&raw mut attributes).cast())
            }
        }

        /// A self-relative security descriptor from `LocalAlloc`, freed on drop.
        struct OwnerOnly(PSECURITY_DESCRIPTOR);

        impl OwnerOnly {
            #[expect(unsafe_code, reason = "SDDL conversion through Win32")]
            fn new() -> io::Result<Self> {
                // Protected DACL (P), one ACE: generic all (GA) for the current user's SID.
                let sddl = format!("D:P(A;;GA;;;{})", current_user_sid()?);
                let wide: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
                let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
                // SAFETY: `wide` is NUL-terminated and outlives the call; `descriptor`
                // receives a LocalAlloc'd pointer that Drop frees exactly once.
                let ok = unsafe {
                    ConvertStringSecurityDescriptorToSecurityDescriptorW(
                        wide.as_ptr(),
                        SDDL_REVISION_1,
                        &raw mut descriptor,
                        null_mut(),
                    )
                };
                if ok == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Self(descriptor))
            }
        }

        impl Drop for OwnerOnly {
            #[expect(unsafe_code, reason = "frees the LocalAlloc'd descriptor")]
            fn drop(&mut self) {
                // SAFETY: the pointer came from ConvertStringSecurityDescriptorToSecurityDescriptorW
                // and is freed only here.
                unsafe { LocalFree(self.0) };
            }
        }

        /// Upper bound on a string SID's length (real ones stay under 190 characters).
        const MAX_SID_CHARS: usize = 256;

        /// Closes a process token handle on drop.
        struct Token(HANDLE);

        impl Drop for Token {
            #[expect(unsafe_code, reason = "closes the token handle")]
            fn drop(&mut self) {
                // SAFETY: the handle came from OpenProcessToken and is closed only here.
                unsafe { CloseHandle(self.0) };
            }
        }

        /// The current user's SID as a string, e.g. `S-1-5-21-...`.
        ///
        /// # Errors
        /// When the process token cannot be read.
        #[expect(unsafe_code, reason = "reads the process token through Win32")]
        pub fn current_user_sid() -> io::Result<String> {
            let mut handle: HANDLE = null_mut();
            // SAFETY: GetCurrentProcess returns a pseudo handle; `handle` receives a real one.
            if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut handle) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let token = Token(handle);
            let mut needed = 0_u32;
            // SAFETY: a size query with a null buffer; it only writes `needed`.
            unsafe { GetTokenInformation(token.0, TokenUser, null_mut(), 0, &raw mut needed) };
            // u64 elements keep the buffer aligned for TOKEN_USER.
            let mut buffer = vec![
                0_u64;
                usize::try_from(needed)
                    .map_err(io::Error::other)?
                    .div_ceil(8)
            ];
            // SAFETY: `buffer` holds at least `needed` writable bytes.
            if unsafe {
                GetTokenInformation(
                    token.0,
                    TokenUser,
                    buffer.as_mut_ptr().cast(),
                    needed,
                    &raw mut needed,
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: GetTokenInformation(TokenUser) filled `buffer` with an aligned TOKEN_USER.
            let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
            let mut text: *mut u16 = null_mut();
            // SAFETY: `sid` points into `buffer`, alive here; `text` receives a LocalAlloc'd string.
            if unsafe { ConvertSidToStringSidW(sid, &raw mut text) } == 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: `text` is a NUL-terminated UTF-16 string from ConvertSidToStringSidW.
            let len = (0..MAX_SID_CHARS)
                .take_while(|&i| unsafe { *text.add(i) } != 0)
                .count();
            // SAFETY: `len` u16 values were just read from `text`.
            let sid = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) });
            // SAFETY: `text` was allocated by ConvertSidToStringSidW and is freed once.
            unsafe { LocalFree(text.cast()) };
            Ok(sid)
        }
    }
}

#[cfg(unix)]
mod platform {
    use std::fs::{self, DirBuilder, Permissions};
    use std::io;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    use std::path::{Path, PathBuf};

    use tokio::net::{UnixListener, UnixStream};

    use super::RpcStream;

    const DIR_MODE: u32 = 0o700;
    const SOCKET_MODE: u32 = 0o600;

    pub(super) fn fresh(name: &str) -> String {
        let runtime_dir = std::env::var("XDG_RUNTIME_DIR").ok();
        super::socket_path::socket_path(runtime_dir.as_deref(), current_uid(), name)
    }

    fn current_uid() -> u32 {
        #[expect(unsafe_code, reason = "getuid has no preconditions")]
        // SAFETY: getuid only reads the calling process's real user id.
        unsafe {
            libc::getuid()
        }
    }

    /// `/tmp/pa-<uid>`, created 0700 and checked as [`private_dir`] does: a per-user directory
    /// short enough for `sun_path` that every process of the user derives the same way.
    ///
    /// # Errors
    /// The directory cannot be created, is a link, or belongs to another user.
    pub fn user_socket_dir() -> io::Result<PathBuf> {
        let dir = PathBuf::from(format!("/tmp/pa-{}", current_uid()));
        private_dir(&dir)?;
        Ok(dir)
    }

    /// Creates `dir` 0700, refusing one that is a symlink or belongs to someone
    /// else (`/tmp/pa-<uid>` could be planted by another user).
    fn private_dir(dir: &Path) -> io::Result<()> {
        DirBuilder::new()
            .recursive(true)
            .mode(DIR_MODE)
            .create(dir)?;
        let meta = fs::symlink_metadata(dir)?;
        if !meta.is_dir() || meta.uid() != current_uid() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{} is not a directory of the current user", dir.display()),
            ));
        }
        // An older directory may have looser bits; the 0700 directory is
        // what closes the window between bind and chmod below.
        fs::set_permissions(dir, Permissions::from_mode(DIR_MODE))
    }

    pub(super) async fn connect(path: &str) -> io::Result<RpcStream> {
        Ok(Box::new(UnixStream::connect(path).await?))
    }

    /// Accepts connections on a socket only the current user can reach; the
    /// file is removed on drop.
    pub(crate) struct Listener {
        inner: UnixListener,
        path: PathBuf,
    }

    impl Listener {
        pub(crate) fn bind(endpoint: &super::Endpoint) -> io::Result<Self> {
            let path = PathBuf::from(endpoint.as_str());
            if let Some(dir) = path.parent() {
                private_dir(dir)?;
            }
            let inner = UnixListener::bind(&path)?;
            fs::set_permissions(&path, Permissions::from_mode(SOCKET_MODE))?;
            Ok(Self { inner, path })
        }

        pub(crate) async fn accept(&mut self) -> io::Result<RpcStream> {
            let (stream, _) = self.inner.accept().await?;
            Ok(Box::new(stream))
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            // Best effort: a stale socket file only blocks reuse of this random name.
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::socket_path::{MAX_SOCKET_PATH, socket_path};

    #[test]
    fn socket_goes_under_the_runtime_dir() {
        assert_eq!(
            socket_path(Some("/run/user/1000"), 1000, "42-ab"),
            "/run/user/1000/pixel-agents/42-ab.sock"
        );
    }

    #[test]
    fn socket_falls_back_to_a_per_user_tmp_dir() {
        assert_eq!(socket_path(None, 501, "42-ab"), "/tmp/pa-501/42-ab.sock");
    }

    #[test]
    fn a_runtime_dir_too_long_for_sun_path_falls_back_to_tmp() {
        let long = format!("/{}", "d".repeat(120));
        assert_eq!(
            socket_path(Some(&long), 501, "42-ab"),
            "/tmp/pa-501/42-ab.sock"
        );
    }

    #[test]
    fn the_longest_fresh_name_fits_sun_path() {
        // `Endpoint::fresh` names are `<pid>-<16 hex>`; pid and uid at their widest.
        let name = format!("{}-{}", u32::MAX, "f".repeat(16));
        assert!(socket_path(None, u32::MAX, &name).len() <= MAX_SOCKET_PATH);
    }
}
