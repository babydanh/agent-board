//! Local endpoints: a named pipe on Windows (first instance, owner-only DACL,
//! remote clients rejected), a 0600 unix socket in a 0700 directory elsewhere.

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
    /// When the OS random source fails, or (unix) the home directory is unknown.
    pub fn fresh() -> io::Result<Self> {
        let name = format!("{}-{}", std::process::id(), random_hex(NAME_RANDOM_BYTES)?);
        platform::fresh(&name).map(Self)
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
mod platform {
    use std::io;
    use std::time::Duration;

    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer};

    use super::RpcStream;

    /// `ERROR_PIPE_BUSY`: every instance is taken while the server creates the next one.
    const ERROR_PIPE_BUSY: i32 = 231;
    const BUSY_RETRIES: u32 = 100;
    const BUSY_RETRY_DELAY: Duration = Duration::from_millis(20);

    #[expect(
        clippy::unnecessary_wraps,
        reason = "same signature as the unix version, which can fail"
    )]
    pub(super) fn fresh(name: &str) -> io::Result<String> {
        Ok(format!(r"\\.\pipe\pixel-agents-rpc-{name}"))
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
        next: NamedPipeServer,
    }

    impl Listener {
        pub(crate) fn bind(endpoint: &super::Endpoint) -> io::Result<Self> {
            let name = endpoint.as_str().to_owned();
            let next = security::create_instance(&name, true)?;
            Ok(Self { name, next })
        }

        pub(crate) async fn accept(&mut self) -> io::Result<RpcStream> {
            self.next.connect().await?;
            let fresh = security::create_instance(&self.name, false)?;
            let connected = std::mem::replace(&mut self.next, fresh);
            Ok(Box::new(connected))
        }
    }

    mod security {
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
        #[expect(
            unsafe_code,
            reason = "named pipe creation with a raw security descriptor"
        )]
        pub(super) fn create_instance(name: &str, first: bool) -> io::Result<NamedPipeServer> {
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
        #[expect(unsafe_code, reason = "reads the process token through Win32")]
        fn current_user_sid() -> io::Result<String> {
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
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    use std::path::{Path, PathBuf};

    use tokio::net::{UnixListener, UnixStream};

    use super::RpcStream;

    const DIR_MODE: u32 = 0o700;
    const SOCKET_MODE: u32 = 0o600;

    pub(super) fn fresh(name: &str) -> io::Result<String> {
        let home = std::env::var_os("HOME").ok_or_else(|| io::Error::other("HOME is not set"))?;
        let path = Path::new(&home)
            .join(".pixel-agents")
            .join("rpc")
            .join(format!("{name}.sock"));
        path.into_os_string()
            .into_string()
            .map_err(|_| io::Error::other("socket path is not UTF-8"))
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
                DirBuilder::new()
                    .recursive(true)
                    .mode(DIR_MODE)
                    .create(dir)?;
                // An older directory may have looser bits; the 0700 directory is
                // what closes the window between bind and chmod below.
                fs::set_permissions(dir, Permissions::from_mode(DIR_MODE))?;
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
