//! Host behaviour against a raw client speaking the extension's protocol.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use super::{BoxFuture, BridgeConfig, Delivery, OmpBridge, RpcHandler, RpcOutcome};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn endpoint() -> String {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let tag = format!("{}-{n}", std::process::id());
    if cfg!(windows) {
        format!(r"\\.\pipe\pa-os-omp-bridge-test-{tag}")
    } else {
        std::env::temp_dir()
            .join(format!("pa-os-omp-bridge-{tag}.sock"))
            .to_string_lossy()
            .into_owned()
    }
}

/// Answers every request with a fixed outcome after a delay.
struct Fixed(RpcOutcome, Duration);

impl RpcHandler for Fixed {
    fn call(&self, _request: String) -> BoxFuture<RpcOutcome> {
        let (outcome, delay) = (self.0.clone(), self.1);
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            outcome
        })
    }
}

fn config(endpoint: &str) -> BridgeConfig {
    BridgeConfig {
        session_id: "s1".to_owned(),
        run_epoch: 7,
        role: "worker".to_owned(),
        endpoint: endpoint.to_owned(),
        nonce: "n".repeat(64),
        rpc_timeout: Duration::from_millis(200),
        handshake_timeout: Duration::from_secs(5),
    }
}

type Client = (
    BufReader<tokio::io::ReadHalf<super::listener::BoxStream>>,
    tokio::io::WriteHalf<super::listener::BoxStream>,
);

#[cfg_attr(
    windows,
    expect(
        clippy::unused_async,
        reason = "the unix client connects asynchronously"
    )
)]
async fn connect(endpoint: &str) -> Client {
    #[cfg(windows)]
    let stream: super::listener::BoxStream = Box::new(
        tokio::net::windows::named_pipe::ClientOptions::new()
            .open(endpoint)
            .expect("pipe opens"),
    );
    #[cfg(unix)]
    let stream: super::listener::BoxStream = Box::new(
        tokio::net::UnixStream::connect(endpoint)
            .await
            .expect("socket connects"),
    );
    let (read, write) = tokio::io::split(stream);
    (BufReader::new(read), write)
}

async fn send(client: &mut Client, line: &str) {
    client
        .1
        .write_all(format!("{line}\n").as_bytes())
        .await
        .expect("write");
}

async fn next_line(client: &mut Client) -> String {
    let mut line = String::new();
    let read = tokio::time::timeout(Duration::from_secs(5), client.0.read_line(&mut line)).await;
    assert!(matches!(read, Ok(Ok(_))), "a line arrives");
    line
}

async fn next_delivery(rx: &mut mpsc::Receiver<Delivery>) -> Option<Delivery> {
    tokio::time::timeout(Duration::from_secs(5), rx.recv())
        .await
        .ok()
        .flatten()
}

fn hello(nonce: &str, epoch: &str) -> String {
    format!(r#"{{"v":1,"t":"hello","sessionId":"s1","runEpoch":{epoch},"nonce":"{nonce}"}}"#)
}

fn bound(handler: Fixed) -> (OmpBridge, mpsc::Receiver<Delivery>, String) {
    let endpoint = endpoint();
    let (tx, rx) = mpsc::channel(16);
    let bridge = OmpBridge::bind(config(&endpoint), Arc::new(handler), tx).expect("binds");
    (bridge, rx, endpoint)
}

fn quiet() -> Fixed {
    Fixed(RpcOutcome::Answered("null".to_owned()), Duration::ZERO)
}

#[tokio::test]
async fn an_authenticated_hello_is_acked_in_node_bytes_and_reports_ready() {
    let (bridge, mut rx, endpoint) = bound(quiet());
    let mut client = connect(&endpoint).await;
    send(&mut client, &hello(&"n".repeat(64), "7.0")).await;
    assert_eq!(
        next_line(&mut client).await,
        "{\"v\":1,\"t\":\"ack\",\"sessionId\":\"s1\",\"runEpoch\":7}\n"
    );
    assert_eq!(next_delivery(&mut rx).await, Some(Delivery::Ready));
    bridge.dispose();
}

#[tokio::test]
async fn a_wrong_nonce_is_refused_and_the_channel_dropped() {
    let (bridge, mut rx, endpoint) = bound(quiet());
    let mut client = connect(&endpoint).await;
    send(&mut client, &hello("wrong", "7")).await;
    let codes = [next_delivery(&mut rx).await, next_delivery(&mut rx).await];
    let codes: Vec<bool> = codes
        .iter()
        .zip(["omp_bridge_bad_handshake", "omp_bridge_disconnected"])
        .map(|(item, code)| matches!(item, Some(Delivery::Event(text)) if text.contains(code)))
        .collect();
    assert_eq!(codes, vec![true, true]);
    bridge.dispose();
}

#[tokio::test]
async fn an_unanswered_call_is_answered_with_the_timeout_code() {
    let (bridge, mut rx, endpoint) = bound(Fixed(RpcOutcome::Failed, Duration::from_secs(5)));
    let mut client = connect(&endpoint).await;
    send(&mut client, &hello(&"n".repeat(64), "7")).await;
    next_line(&mut client).await;
    next_delivery(&mut rx).await;
    let rpc = r#"{"v":1,"t":"rpc","id":"r1","method":"authorize_tool","params":{"sessionId":"s1","runEpoch":7,"toolCallId":"c","toolName":"read","input":{"b":1,"a":2}}}"#;
    send(&mut client, rpc).await;
    let answer = next_line(&mut client).await;
    assert_eq!(
        answer,
        "{\"v\":1,\"t\":\"rpc_result\",\"id\":\"r1\",\"ok\":false,\"error\":{\"code\":\"omp_bridge_rpc_timeout\",\"message\":\"the host did not answer a correlated call in time\"}}\n"
    );
    bridge.dispose();
}

#[tokio::test]
async fn an_event_reaches_the_owner_exactly_as_the_extension_wrote_it() {
    let (bridge, mut rx, endpoint) = bound(quiet());
    let mut client = connect(&endpoint).await;
    send(&mut client, &hello(&"n".repeat(64), "7")).await;
    next_line(&mut client).await;
    next_delivery(&mut rx).await;
    send(
        &mut client,
        r#"{"v":1,"t":"event","event":{"k":"text","z":1.0,"a":"x"}}"#,
    )
    .await;
    let event = next_delivery(&mut rx).await;
    assert_eq!(
        event,
        Some(Delivery::Event(
            r#"{"k":"text","z":1.0,"a":"x"}"#.to_owned()
        ))
    );
    bridge.dispose();
}

#[tokio::test]
async fn a_second_client_is_refused_while_the_first_holds_the_channel() {
    let (bridge, mut rx, endpoint) = bound(quiet());
    let _first = connect(&endpoint).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let _second = connect(&endpoint).await;
    let refused = next_delivery(&mut rx).await;
    assert!(
        matches!(refused, Some(Delivery::Event(text)) if text.contains("omp_bridge_duplicate_client"))
    );
    bridge.dispose();
}

#[tokio::test]
async fn dispose_answers_calls_in_flight_and_closes_the_owner_channel() {
    let (bridge, mut rx, endpoint) = bound(Fixed(RpcOutcome::Failed, Duration::from_secs(5)));
    let mut client = connect(&endpoint).await;
    send(&mut client, &hello(&"n".repeat(64), "7")).await;
    next_line(&mut client).await;
    next_delivery(&mut rx).await;
    let rpc = r#"{"v":1,"t":"rpc","id":"r9","method":"authorize_subagent","params":{"sessionId":"s1","runEpoch":7,"agent":"a","invocationKind":"task","patterns":[]}}"#;
    send(&mut client, rpc).await;
    while bridge.pending_rpcs() == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    bridge.dispose();
    assert!(
        next_line(&mut client)
            .await
            .contains("\"id\":\"r9\",\"ok\":false,\"error\":{\"code\":\"omp_bridge_disconnected\"")
    );
    assert_eq!(next_delivery(&mut rx).await, None);
}

#[tokio::test]
async fn an_rpc_nested_past_serde_depth_is_answered_with_a_code_not_left_waiting() {
    let (bridge, mut rx, endpoint) = bound(quiet());
    let mut client = connect(&endpoint).await;
    send(&mut client, &hello(&"n".repeat(64), "7")).await;
    next_line(&mut client).await;
    next_delivery(&mut rx).await;
    // JSON.parse takes this; serde_json stops at 128 levels.
    let deep = format!("{}1{}", "[".repeat(200), "]".repeat(200));
    let rpc = format!(
        r#"{{"v":1,"t":"rpc","id":"r5","method":"authorize_tool","params":{{"sessionId":"s1","runEpoch":7,"toolCallId":"c","toolName":"read","input":{{"deep":{deep}}}}}}}"#
    );
    send(&mut client, &rpc).await;
    assert_eq!(
        next_line(&mut client).await,
        "{\"v\":1,\"t\":\"rpc_result\",\"id\":\"r5\",\"ok\":false,\"error\":{\"code\":\"omp_bridge_rpc_failed\",\"message\":\"the host failed a correlated call\"}}\n"
    );
    bridge.dispose();
}

/// The DACL of the pipe instance a client handle is connected to, as SDDL.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "reads a pipe's security descriptor through Win32"
)]
fn dacl(pipe: &tokio::net::windows::named_pipe::NamedPipeClient) -> String {
    use std::os::windows::io::AsRawHandle;
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
        SE_KERNEL_OBJECT,
    };
    use windows_sys::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};

    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: the handle stays open for the call; the descriptor it allocates is freed below.
    let status = unsafe {
        GetSecurityInfo(
            pipe.as_raw_handle(),
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            &raw mut descriptor,
        )
    };
    assert_eq!(status, 0, "GetSecurityInfo failed");
    let mut text: *mut u16 = null_mut();
    let mut len = 0_u32;
    // SAFETY: `descriptor` is valid; `text` receives a LocalAlloc'd string of `len` units.
    let converted = unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor,
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &raw mut text,
            &raw mut len,
        )
    };
    assert_ne!(converted, 0, "the descriptor converts to SDDL");
    // SAFETY: `len` units were written at `text`; both allocations are freed exactly once.
    let sddl = String::from_utf16_lossy(unsafe {
        std::slice::from_raw_parts(text, usize::try_from(len).unwrap_or_default())
    });
    unsafe {
        LocalFree(text.cast());
        LocalFree(descriptor);
    }
    sddl.trim_end_matches('\0').to_owned()
}

/// Whether the DACL is protected, and the SID of each of its entries.
#[cfg(windows)]
fn trustees(sddl: &str) -> (bool, Vec<String>) {
    let sids = sddl
        .split('(')
        .skip(1)
        .filter_map(|ace| ace.trim_end_matches(')').rsplit(';').next())
        .map(canonical_sid)
        .collect();
    (sddl.starts_with("D:P"), sids)
}

/// SDDL prints well-known SIDs as aliases (the built-in Administrator, RID 500,
/// as `LA`, which is who CI runners run as); this turns a trustee back into
/// its `S-1-...` form so it compares with the user's SID.
#[cfg(windows)]
#[expect(unsafe_code, reason = "SID string conversion through Win32")]
fn canonical_sid(trustee: &str) -> String {
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSidToSidW,
    };
    use windows_sys::Win32::Security::PSID;

    let wide: Vec<u16> = trustee.encode_utf16().chain(Some(0)).collect();
    let mut sid: PSID = null_mut();
    // SAFETY: `wide` is NUL-terminated; `sid` receives a LocalAlloc'd SID freed below.
    assert_ne!(
        unsafe { ConvertStringSidToSidW(wide.as_ptr(), &raw mut sid) },
        0,
        "{trustee} is a SID string"
    );
    let mut text: *mut u16 = null_mut();
    // SAFETY: `sid` is valid; `text` receives a LocalAlloc'd NUL-terminated string.
    let converted = unsafe { ConvertSidToStringSidW(sid, &raw mut text) };
    assert_ne!(converted, 0, "the SID converts back to a string");
    // SAFETY: `text` is NUL-terminated; both allocations are freed exactly once.
    unsafe {
        let len = (0..256).take_while(|&i| *text.add(i) != 0).count();
        let canonical = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        LocalFree(sid);
        canonical
    }
}

/// The built-in Administrator (CI runners) reads as `LA` in SDDL, not as its SID.
#[cfg(windows)]
#[test]
fn an_sddl_alias_reads_as_its_sid() {
    let (protected, sids) = trustees("D:P(A;;GA;;;LA)");
    assert!(protected);
    assert!(
        sids[0].starts_with("S-1-5-21-") && sids[0].ends_with("-500"),
        "{sids:?}"
    );
}

#[cfg(windows)]
#[tokio::test]
async fn every_pipe_instance_grants_the_current_user_only() {
    use tokio::net::windows::named_pipe::ClientOptions;

    let endpoint = endpoint();
    let mut listener = super::listener::Listener::bind(&endpoint).expect("binds");
    let first = ClientOptions::new().open(&endpoint).expect("first client");
    let _accepted = listener.accept().await.expect("accepts");
    // The instance created after the first was handed over.
    let second = ClientOptions::new().open(&endpoint).expect("second client");
    let sid = pa_rpc::security::current_user_sid().expect("the user's sid");
    let expected = (true, vec![sid]);
    assert_eq!(
        [trustees(&dacl(&first)), trustees(&dacl(&second))],
        [expected.clone(), expected]
    );
}
