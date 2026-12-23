//! A listener that holds only so many connections; the next one waits for a place.

use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::serve::Listener;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{Instant, Sleep};

pub(super) struct Capped {
    listener: TcpListener,
    places: Arc<Semaphore>,
    quiet: Duration,
}

impl Capped {
    /// Closes a connection that was written nothing for `quiet`.
    pub(super) fn new(listener: TcpListener, places: usize, quiet: Duration) -> Self {
        Self {
            listener,
            quiet,
            places: Arc::new(Semaphore::new(places)),
        }
    }
}

pub(super) struct Held {
    stream: TcpStream,
    /// Given back when the connection is dropped.
    _place: Option<OwnedSemaphorePermit>,
    quiet: Duration,
    end: Pin<Box<Sleep>>,
}

impl Held {
    /// `done`, or an error once the connection has been quiet for too long.
    fn in_time<T>(
        &mut self,
        cx: &mut Context<'_>,
        done: Poll<io::Result<T>>,
    ) -> Poll<io::Result<T>> {
        if done.is_pending() && self.end.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Err(io::ErrorKind::TimedOut.into()));
        }
        done
    }
}

impl Listener for Capped {
    type Io = Held;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Held, SocketAddr) {
        // Never an error: the semaphore is not closed.
        let place = Arc::clone(&self.places).acquire_owned().await.ok();
        // `TcpListener`'s own accept of axum: it waits out the errors of a full system.
        let (stream, from) = Listener::accept(&mut self.listener).await;
        let held = Held {
            stream,
            _place: place,
            quiet: self.quiet,
            end: Box::pin(tokio::time::sleep(self.quiet)),
        };
        (held, from)
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }
}

impl AsyncRead for Held {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let read = Pin::new(&mut self.stream).poll_read(cx, buf);
        self.in_time(cx, read)
    }
}

impl AsyncWrite for Held {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let written = Pin::new(&mut self.stream).poll_write(cx, buf);
        if matches!(written, Poll::Ready(Ok(_))) {
            let end = Instant::now() + self.quiet;
            self.end.as_mut().reset(end);
        }
        self.in_time(cx, written)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::body::{Body, Bytes};
    use axum::routing::get;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const QUIET: Duration = Duration::from_millis(300);
    const WAIT: Duration = Duration::from_secs(10);

    /// A link with one place; `/slow` says a word three times within the limit, for longer than it.
    async fn link() -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let slow = || async {
            let words = futures_util::stream::unfold(0, |count| async move {
                tokio::time::sleep(QUIET / 2).await;
                (count < 4).then(|| (Ok::<_, io::Error>(Bytes::from("word")), count + 1))
            });
            Body::from_stream(words)
        };
        let router = Router::new()
            .route("/", get(|| async { "page" }))
            .route("/slow", get(slow));
        let served = axum::serve(Capped::new(listener, 1, QUIET), router);
        tokio::spawn(served.into_future());
        at
    }

    async fn read(stream: &mut TcpStream) -> String {
        let mut answer = Vec::new();
        let read = tokio::time::timeout(WAIT, stream.read_to_end(&mut answer));
        read.await.expect("closed in time").unwrap();
        String::from_utf8(answer).unwrap()
    }

    async fn ask(at: SocketAddr, request: &str) -> TcpStream {
        let mut stream = TcpStream::connect(at).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        stream
    }

    #[tokio::test]
    async fn a_connection_that_never_finishes_its_request_gives_its_place_back() {
        let at = link().await;
        let _idle = ask(at, "GET / HTTP/1.1\r\nHost: x\r\n").await;
        let mut next = ask(at, "GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
        assert!(read(&mut next).await.ends_with("page"));
    }

    #[tokio::test]
    async fn a_connection_without_a_further_request_is_closed() {
        let at = link().await;
        let mut kept = ask(at, "GET / HTTP/1.1\r\nHost: x\r\n\r\n").await;
        assert!(read(&mut kept).await.ends_with("page"));
    }

    #[tokio::test]
    async fn a_connection_that_is_written_to_stays() {
        let at = link().await;
        let mut slow = ask(
            at,
            "GET /slow HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert_eq!(read(&mut slow).await.matches("word").count(), 4);
    }
}
