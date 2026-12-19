//! Client end of a local stream socket: a named pipe on Windows, a unix socket
//! elsewhere. herdr listens on one (`pa-services` herdr link), and every
//! request opens its own connection, as herdr's own client does.

use std::io;

use tokio::io::{AsyncRead, AsyncWrite};

/// A connected local stream.
pub trait PipeStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> PipeStream for T {}

/// Prefix of a Windows pipe name; herdr's Windows pipe is its socket path behind it.
pub const WINDOWS_PIPE_PREFIX: &str = r"\\.\pipe\";

/// Connects to `endpoint`: a pipe name on Windows, a socket path elsewhere.
///
/// # Errors
/// When nothing listens there, access is denied, or every pipe instance stays busy.
pub async fn connect(endpoint: &str) -> io::Result<Box<dyn PipeStream>> {
    platform::connect(endpoint).await
}

#[cfg(windows)]
mod platform {
    use std::io;
    use std::time::Duration;

    use tokio::net::windows::named_pipe::ClientOptions;

    use super::PipeStream;

    /// `ERROR_PIPE_BUSY`: every instance is taken while the server creates the next one.
    const ERROR_PIPE_BUSY: i32 = 231;
    const BUSY_RETRIES: u32 = 100;
    const BUSY_RETRY_DELAY: Duration = Duration::from_millis(20);

    pub(super) async fn connect(name: &str) -> io::Result<Box<dyn PipeStream>> {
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
}

#[cfg(unix)]
mod platform {
    use std::io;

    use tokio::net::UnixStream;

    use super::PipeStream;

    pub(super) async fn connect(path: &str) -> io::Result<Box<dyn PipeStream>> {
        Ok(Box::new(UnixStream::connect(path).await?))
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::connect;

    #[tokio::test]
    async fn connect_should_fail_when_nothing_listens() {
        let endpoint = if cfg!(windows) {
            format!(r"\\.\pipe\pa-os-pipe-missing-{}", std::process::id())
        } else {
            format!("/tmp/pa-os-pipe-missing-{}.sock", std::process::id())
        };
        assert!(connect(&endpoint).await.is_err());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn connect_should_reach_a_listening_pipe() {
        use tokio::net::windows::named_pipe::ServerOptions;

        let name = format!(r"\\.\pipe\pa-os-pipe-test-{}", std::process::id());
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&name)
            .expect("create the test pipe");
        let serve = tokio::spawn(async move {
            let mut server = server;
            server.connect().await.expect("accept the client");
            server.write_all(b"pong\n").await.expect("write the reply");
        });
        let mut client = connect(&name).await.expect("connect to the pipe");
        let mut reply = String::new();
        client
            .read_to_string(&mut reply)
            .await
            .expect("read the reply");
        serve.await.expect("server task");
        assert_eq!(reply, "pong\n");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn connect_should_reach_a_listening_socket() {
        let path =
            std::env::temp_dir().join(format!("pa-os-pipe-test-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = tokio::net::UnixListener::bind(&path).expect("bind the test socket");
        let serve = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept the client");
            stream.write_all(b"pong\n").await.expect("write the reply");
        });
        let mut client = connect(path.to_str().expect("utf-8 path"))
            .await
            .expect("connect to the socket");
        let mut reply = String::new();
        client
            .read_to_string(&mut reply)
            .await
            .expect("read the reply");
        serve.await.expect("server task");
        let _ = std::fs::remove_file(&path);
        assert_eq!(reply, "pong\n");
    }
}
