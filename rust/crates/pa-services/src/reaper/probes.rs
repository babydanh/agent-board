//! The reaper's boundaries on this machine (`browserReaperProbes.ts`): the OMP
//! runs, the loopback `DevTools` fetch and the read-only process-tree memory read.
//! Programs run by argv, never through a shell.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::Duration;

use pa_rpc::{Hub, RpcError};
use serde_json::{Value, json};

use super::parse::{
    LOOPBACK_HOST, parse_json, parse_ps_process_rows, parse_windows_process_rows,
    tree_working_set_bytes,
};
use crate::usage::runner::{OmpCommand, RunResult, run};

/// A boundary call in flight; it may borrow its arguments.
pub(super) type Pending<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Everything a check reaches outside the reaper. Production: [`HostProbes`];
/// the tracker's tests script it.
pub(super) trait Probes: Send + Sync {
    /// Node's answer to `reaper.resolveCommand`.
    fn command(&self) -> Pending<'_, Result<Value, RpcError>>;
    /// `runOmp`: `command argv` in `cwd` (the workspace when `None`).
    fn omp<'a>(
        &'a self,
        command: &'a OmpCommand,
        argv: &'a [String],
        cwd: Option<&'a str>,
    ) -> Pending<'a, RunResult>;
    /// The loopback `DevTools` target list on `port`.
    fn page_list(&self, port: u16) -> Pending<'_, Result<Value, String>>;
    /// The working-set bytes of the process tree under `pid`.
    fn tree_memory<'a>(&'a self, pid: i64, cwd: &'a str) -> Pending<'a, f64>;
}

/// This machine: Node over `hub`, the real omp, `DevTools` and process listing.
pub(super) struct HostProbes {
    pub(super) hub: Hub,
    /// The memory read's program on Windows (`Settings::powershell`).
    pub(super) powershell: PathBuf,
}

/// Longest wait for Node's answer to `reaper.resolveCommand`.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);

impl Probes for HostProbes {
    fn command(&self) -> Pending<'_, Result<Value, RpcError>> {
        Box::pin(
            self.hub
                .call("reaper.resolveCommand", json!([]), COMMAND_TIMEOUT),
        )
    }

    fn omp<'a>(
        &'a self,
        command: &'a OmpCommand,
        argv: &'a [String],
        cwd: Option<&'a str>,
    ) -> Pending<'a, RunResult> {
        Box::pin(run_omp(command, argv, cwd))
    }

    fn page_list(&self, port: u16) -> Pending<'_, Result<Value, String>> {
        Box::pin(fetch_page_list(port))
    }

    fn tree_memory<'a>(&'a self, pid: i64, cwd: &'a str) -> Pending<'a, f64> {
        Box::pin(tree_memory_bytes(&self.powershell, pid, cwd))
    }
}

/// `BROWSER_REAPER_OMP_TIMEOUT_MS`.
const OMP_TIMEOUT: Duration = Duration::from_secs(30);
/// `BROWSER_REAPER_PROBE_TIMEOUT_MS`.
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
/// `BROWSER_REAPER_MEMORY_TIMEOUT_MS`.
const MEMORY_TIMEOUT: Duration = Duration::from_secs(15);
/// Largest `DevTools` body read; a target list is a few KiB.
const MAX_DEVTOOLS_BYTES: usize = 8 * 1024 * 1024;
const WINDOWS_PROCESS_QUERY: &str = "Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,WorkingSetSize | ConvertTo-Json -Compress";

/// `runOmp`: `command argv` in `cwd` (the workspace when `None`).
async fn run_omp(command: &OmpCommand, argv: &[String], cwd: Option<&str>) -> RunResult {
    let mut full = command.args.clone();
    full.extend_from_slice(argv);
    run(
        &command.file,
        &full,
        cwd.unwrap_or(&command.cwd),
        OMP_TIMEOUT,
    )
    .await
}

/// `fetchLoopbackJson`: GET of `http://127.0.0.1:<port>/json/list`, parsed.
///
/// # Errors
/// The connection, a non-2xx status, a body that is not JSON, or the deadline.
async fn fetch_page_list(port: u16) -> Result<Value, String> {
    crate::voice::install_ring_provider();
    // A 3xx is an answer, never followed (CWE-918): Node's http.get does not follow either.
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(PROBE_TIMEOUT)
        .build()
        .map_err(|error| error.to_string())?;
    let url = format!("http://{LOOPBACK_HOST}:{port}/json/list");
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    let status = response.status();
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
        if body.len() + chunk.len() > MAX_DEVTOOLS_BYTES {
            return Err("DevTools answered more than 8 MiB".to_owned());
        }
        body.extend_from_slice(&chunk);
    }
    if !status.is_success() {
        return Err(format!("DevTools answered HTTP {}", status.as_u16()));
    }
    parse_json(&String::from_utf8_lossy(&body))
}

/// `readProcessTreeMemoryBytes`: one process listing, then the tree sum; 0 when
/// the listing is unavailable, so a failed read only under-reports what a reap frees.
/// `powershell` is the system one (`Settings::powershell`), never a PATH lookup;
/// elsewhere `ps` is found on PATH, as Node finds it.
async fn tree_memory_bytes(powershell: &Path, pid: i64, cwd: &str) -> f64 {
    let (program, argv): (String, Vec<String>) = if cfg!(windows) {
        (
            powershell.to_string_lossy().into_owned(),
            [
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                WINDOWS_PROCESS_QUERY,
            ]
            .map(str::to_owned)
            .to_vec(),
        )
    } else {
        (
            "ps".to_owned(),
            ["-A", "-o", "pid=", "-o", "ppid=", "-o", "rss="]
                .map(str::to_owned)
                .to_vec(),
        )
    };
    let outcome = run(&program, &argv, cwd, MEMORY_TIMEOUT).await;
    if outcome.exit_code != Some(0) || outcome.timed_out {
        return 0.0;
    }
    let rows = if cfg!(windows) {
        parse_windows_process_rows(&outcome.stdout)
    } else {
        parse_ps_process_rows(&outcome.stdout)
    };
    #[expect(clippy::cast_precision_loss, reason = "a pid is far below 2^53")]
    let root = pid as f64;
    tree_working_set_bytes(&rows, root)
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    /// A loopback server that answers every request with `response`; returns its port.
    async fn answer_with(response: String) -> u16 {
        let listener = TcpListener::bind((LOOPBACK_HOST, 0))
            .await
            .expect("a loopback port");
        let port = listener.local_addr().expect("its address").port();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = [0_u8; 4096];
                let _ = socket.read(&mut request).await;
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        port
    }

    fn ok_json(body: &str) -> String {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    #[tokio::test]
    async fn page_list_should_parse_a_loopback_answer() {
        let port = answer_with(ok_json("[]")).await;
        assert_eq!(fetch_page_list(port).await, Ok(Value::Array(Vec::new())));
    }

    #[tokio::test]
    async fn page_list_should_refuse_a_redirect_as_node_http_get_does() {
        let target = answer_with(ok_json("[]")).await;
        let port = answer_with(format!(
            "HTTP/1.1 302 Found\r\nLocation: http://{LOOPBACK_HOST}:{target}/json/list\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        ))
        .await;
        assert_eq!(
            fetch_page_list(port).await,
            Err("DevTools answered HTTP 302".to_owned())
        );
    }
}
