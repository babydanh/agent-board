//! The bridge endpoint: a named pipe on Windows (every instance with an owner-only DACL, remote
//! clients rejected, as Node's net server is bound to the local machine), an owner-only unix
//! socket inside the namespace elsewhere.

use tokio::io::{AsyncRead, AsyncWrite};

/// One accepted connection.
pub(crate) trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

/// A boxed accepted connection.
pub(crate) type BoxStream = Box<dyn Stream>;

pub(crate) use platform::Listener;

#[cfg(windows)]
mod platform {
    use std::io;

    use pa_rpc::security::create_instance;
    use tokio::net::windows::named_pipe::NamedPipeServer;

    use super::BoxStream;

    /// Accepts clients on a pipe this process created first.
    pub(crate) struct Listener {
        name: String,
        next: Option<NamedPipeServer>,
    }

    impl Listener {
        /// Binds the pipe name; fails when another process holds it.
        pub(crate) fn bind(endpoint: &str) -> io::Result<Self> {
            let next = Some(create_instance(endpoint, true)?);
            Ok(Self {
                name: endpoint.to_owned(),
                next,
            })
        }

        /// Waits for the next client; a new instance exists before this one is handed over,
        /// so the name never becomes free for another process.
        pub(crate) async fn accept(&mut self) -> io::Result<BoxStream> {
            let pipe = match self.next.take() {
                Some(pipe) => pipe,
                None => create_instance(&self.name, false)?,
            };
            if let Err(error) = pipe.connect().await {
                self.next = Some(create_instance(&self.name, false).unwrap_or(pipe));
                return Err(error);
            }
            self.next = create_instance(&self.name, false).ok();
            Ok(Box::new(pipe))
        }
    }
}

#[cfg(unix)]
mod platform {
    use std::fs::{self, Permissions};
    use std::io;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    use tokio::net::UnixListener;

    use super::BoxStream;

    /// Accepts clients on a socket file only its owner may reach.
    pub(crate) struct Listener {
        inner: UnixListener,
    }

    impl Listener {
        /// Binds the socket file and restricts it to its owner (best effort, as Node's
        /// restrictToOwner: a namespace already restricted needs no second lock).
        pub(crate) fn bind(endpoint: &str) -> io::Result<Self> {
            let path = PathBuf::from(endpoint);
            let inner = UnixListener::bind(&path)?;
            let _ = fs::set_permissions(&path, Permissions::from_mode(0o600));
            Ok(Self { inner })
        }

        pub(crate) async fn accept(&mut self) -> io::Result<BoxStream> {
            let (stream, _) = self.inner.accept().await?;
            Ok(Box::new(stream))
        }
    }
}
