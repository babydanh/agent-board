//! TC-HOST-01..03 and TC-BROKER-02: the owner's fan-out and dispatcher (`workspaceCompanyHost.ts`).

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::company::broker;

fn board(text: &str) -> Value {
    json!({ "type": "companyStateChanged", "text": text })
}

fn terminal(seq: u64) -> Value {
    json!({ "type": "terminalData", "sessionId": "s", "runEpoch": 1, "seq": seq, "data": "eA==" })
}

fn drained(events: &mut OwnerEvents, lease: &str) -> Value {
    events.drain(lease, "c", DRAIN_LIMIT).expect("drain")
}

/// TC-HOST-01: bounded subscribers and buffers; board-wide frames to all, terminal frames to
/// the session's viewer only; a drain or a leave by another client is refused.
#[test]
fn the_fanout_is_bounded_and_viewer_scoped() {
    let mut events = OwnerEvents::default();
    for i in 0..MAX_SUBSCRIBERS {
        events.subscribe(&format!("l{i}"), "c").expect("subscribe");
    }
    assert_eq!(
        events.subscribe("l-extra", "c").expect_err("full"),
        "company_subscriber_limit"
    );
    events.subscribe("l0", "c").expect("the same lease again");
    events.publish(&board("one"));
    let first = drained(&mut events, "l1");
    assert_eq!(
        first,
        json!({ "messages": [board("one")], "dropped": 0, "pending": false })
    );
    // A terminal frame nobody claimed goes to nobody.
    events.publish(&terminal(1));
    assert_eq!(drained(&mut events, "l1")["messages"], json!([]));
    events.claim_remote("l1", "s:1").expect("claim");
    events.publish(&terminal(2));
    assert_eq!(drained(&mut events, "l1")["messages"], json!([terminal(2)]));
    // l2 still holds the board-wide frame, and never the terminal one.
    assert_eq!(
        drained(&mut events, "l2")["messages"],
        json!([board("one")])
    );
    // The owner's own surface takes the session: no follower gets its frames.
    events.claim_local("s:1");
    assert!(events.is_locally_viewed("s:1"));
    events.publish(&terminal(3));
    assert_eq!(drained(&mut events, "l1")["messages"], json!([]));
    // Too big for one broker answer: dropped and counted.
    events.publish(&json!({ "type": "x", "big": "a".repeat(MAX_MESSAGE_BYTES) }));
    assert_eq!(drained(&mut events, "l3")["dropped"], 1);
    // Past the message bound the oldest go first, counted.
    for i in 0..(MAX_PENDING_MESSAGES + 10) {
        events.publish(&board(&i.to_string()));
    }
    let page = events.drain("l4", "c", 1_000).expect("drain");
    assert_eq!(page["messages"].as_array().map(Vec::len), Some(DRAIN_LIMIT));
    assert_eq!(page["messages"][0], board("10"));
    // "one", 0..=9 and the oversized frame.
    assert_eq!(page["dropped"], 12);
    assert_eq!(page["pending"], true);
    assert_eq!(
        events.drain("l4", "other", 1).expect_err("not its lease"),
        "company_privileged_required"
    );
    assert_eq!(
        events.drain("nope", "c", 1).expect_err("unknown"),
        "company_drain_lease_unknown"
    );
    assert_eq!(
        events
            .unsubscribe("l4", "other")
            .expect_err("not its lease"),
        "company_privileged_required"
    );
    events.unsubscribe("l4", "c").expect("leave");
    assert!(!events.has("l4"));
    events
        .unsubscribe("l4", "c")
        .expect("leaving twice is no error");
}

/// TC-HOST-01: a control lease binds to the claim that waits for it, and only that lease
/// releases it; a subscriber views at most 10 sessions.
#[test]
fn a_control_lease_belongs_to_its_claim() {
    let mut events = OwnerEvents::default();
    assert_eq!(
        events.claim_remote("l", "s:1").expect_err("unknown"),
        "company_drain_lease_unknown"
    );
    events.subscribe("l", "c").expect("subscribe");
    let claim = events.claim_remote("l", "s:1").expect("claim");
    events.bind_control_lease("s:1", claim, Some("l"), "lease-a");
    assert!(events.controls("s:1", "lease-a"));
    assert!(!events.controls("s:1", "lease-b"));
    events.release("s:1", "lease-b");
    assert!(
        events.controls("s:1", "lease-a"),
        "a stale lease releases nothing"
    );
    events.release("s:1", "lease-a");
    assert!(!events.controls("s:1", "lease-a"));
    for i in 0..MAX_RETAINED_SESSIONS {
        events.claim_remote("l", &format!("s{i}:1")).expect("claim");
    }
    assert_eq!(
        events.claim_remote("l", "s-extra:1").expect_err("too many"),
        "company_command_invalid"
    );
}

struct Fixture {
    folder: Arc<Folder>,
    home: PathBuf,
    dist: PathBuf,
    host: Host,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("pa-host-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let workspace = root.join("work");
        std::fs::create_dir_all(&workspace).expect("workspace");
        let home = root.join("home");
        let folder = Folder::open(&home, &workspace.to_string_lossy()).expect("open");
        Self {
            folder: Arc::new(folder),
            home,
            dist: root.join("dist"),
            host: Host::default(),
        }
    }

    async fn ask(&self, command: &str, body: Value) -> Result<Value, Code> {
        let mut params =
            json!({ "privileged": true, "executionAllowed": true, "clientId": "follower-1" });
        for (key, value) in body.as_object().cloned().unwrap_or_default() {
            params[key] = value;
        }
        self.ask_raw(command, &params).await
    }

    async fn ask_raw(&self, command: &str, params: &Value) -> Result<Value, Code> {
        let env = Env {
            dist_dir: &self.dist,
            home: &self.home,
        };
        self.host.answer(&self.folder, env, command, params).await
    }
}

const UNKNOWN_SESSION: &str = "0b9c7a52-5b35-4b52-9d1c-2f6a4c3a8e11";

/// TC-HOST-02: Node's checks in Node's order: the command, the privilege proof, the
/// execution consent of a mutation, then the bounded body.
#[tokio::test]
async fn the_dispatcher_refuses_like_node() {
    let f = Fixture::new("refuse");
    let refused = |r: Result<Value, Code>| r.expect_err("refused");
    assert_eq!(
        refused(f.ask("company.nope", json!({})).await),
        "company_command_unknown"
    );
    assert_eq!(
        refused(
            f.ask_raw("company.snapshot", &json!({ "clientId": "c" }))
                .await
        ),
        "company_privileged_required"
    );
    let long_client = json!({ "privileged": true, "clientId": "c".repeat(129) });
    assert_eq!(
        refused(f.ask_raw("company.snapshot", &long_client).await),
        "company_privileged_required"
    );
    let no_consent =
        json!({ "privileged": true, "clientId": "c", "id": UNKNOWN_SESSION, "name": "x" });
    assert_eq!(
        refused(f.ask_raw("company.session.rename", &no_consent).await),
        "company_execution_forbidden"
    );
    f.ask("company.events.subscribe", json!({ "leaseId": "lease-1" }))
        .await
        .expect("subscribe");
    assert_eq!(
        refused(
            f.ask(
                "company.events.drain",
                json!({ "leaseId": "lease-1", "limit": 0 })
            )
            .await
        ),
        "company_drain_limit_invalid"
    );
    // No run is live: the attach is refused as Node's gateway refuses it, and its claim is dropped.
    assert_eq!(
        refused(
            f.ask(
                "terminal.attach",
                json!({ "sessionId": "s", "runEpoch": 1, "leaseId": "lease-1" })
            )
            .await
        ),
        "company_terminal_session_not_live"
    );
    f.host.dispose();
    assert_eq!(
        refused(f.ask("company.snapshot", json!({})).await),
        "company_owner_unavailable"
    );
}

fn body_cases() -> Vec<(&'static str, Value, &'static str)> {
    vec![
        (
            "company.snapshot",
            json!({ "includeDiagnostics": "yes" }),
            "company_command_invalid",
        ),
        (
            "company.session.rename",
            json!({ "id": UNKNOWN_SESSION, "name": "n".repeat(61) }),
            "company_command_invalid",
        ),
        (
            "company.session.control",
            json!({ "id": "s", "action": "explode", "runEpoch": 1 }),
            "company_command_invalid",
        ),
        (
            "company.session.control",
            json!({ "id": "s", "action": "kill", "runEpoch": -1 }),
            "company_command_invalid",
        ),
        (
            "company.session.control",
            json!({ "id": "s", "action": "kill", "runEpoch": 1.5 }),
            "company_command_invalid",
        ),
        (
            "company.prompt.submit",
            json!({ "input": { "text": "", "requestId": "r", "delivery": "prompt" } }),
            "company_command_invalid",
        ),
        (
            "company.prompt.submit",
            json!({ "input": { "text": "hi", "requestId": "r", "delivery": "shout" } }),
            "company_command_invalid",
        ),
        (
            "company.question.answer",
            json!({ "input": { "requestId": "r", "questionId": "q", "runEpoch": 1, "answers": {}, "decision": "maybe" } }),
            "company_command_invalid",
        ),
        (
            "company.contract.decide",
            json!({ "id": "k", "revision": 1, "decision": "shrug" }),
            "company_command_invalid",
        ),
        (
            "company.chat.new",
            json!({ "role": "boss" }),
            "company_role_invalid",
        ),
        (
            "company.chat.new",
            json!({ "workstreamKey": "chat-1" }),
            "company_command_invalid",
        ),
        (
            "company.settings.update",
            json!({ "roleProfiles": { "worker": [] } }),
            "company_command_invalid",
        ),
        (
            "company.events.drain",
            json!({ "leaseId": "nope", "limit": 1 }),
            "company_drain_lease_unknown",
        ),
        (
            "terminal.write",
            json!({ "sessionId": "s", "runEpoch": 1, "data": "x", "leaseId": "l" }),
            "company_terminal_lease_denied",
        ),
        (
            "terminal.resize",
            json!({ "sessionId": "s", "runEpoch": 1, "leaseId": "l" }),
            "company_terminal_lease_denied",
        ),
        (
            "terminal.detach",
            json!({ "sessionId": "s", "runEpoch": 1, "leaseId": "l" }),
            "company_terminal_lease_denied",
        ),
        (
            "terminal.attach",
            json!({ "sessionId": "s", "runEpoch": 1, "leaseId": "nope" }),
            "company_drain_lease_unknown",
        ),
        (
            "terminal.attach",
            json!({ "sessionId": "s", "runEpoch": 1, "cols": 0, "leaseId": "nope" }),
            "company_command_invalid",
        ),
    ]
}

/// TC-HOST-02: each command's body is bounded as Node bounds it.
#[tokio::test]
async fn the_dispatcher_bounds_each_body() {
    let f = Fixture::new("bodies");
    let refused = |r: Result<Value, Code>| r.expect_err("refused");
    for (command, body, expected) in body_cases() {
        assert_eq!(
            refused(f.ask(command, body.clone()).await),
            expected,
            "{command} {body}"
        );
    }
}

/// TC-HOST-03: the commands run on the folder; a refusal keeps its code with the prefix;
/// published frames reach a subscriber's drain.
#[tokio::test]
async fn the_commands_reach_the_folder() {
    let f = Fixture::new("reach");
    let snapshot = f
        .ask("company.snapshot", json!({}))
        .await
        .expect("snapshot");
    assert_eq!(snapshot, json!({ "snapshot": f.folder.snapshot() }));
    let with = f
        .ask("company.snapshot", json!({ "includeDiagnostics": true }))
        .await
        .expect("snapshot");
    assert_eq!(with["snapshot"], f.folder.snapshot());
    let renamed = f
        .ask(
            "company.session.rename",
            json!({ "id": UNKNOWN_SESSION, "name": "x" }),
        )
        .await
        .expect_err("unknown session");
    assert_eq!(renamed, "company_session_not_found");
    let listed = f
        .ask("company.omp.sessions", json!({}))
        .await
        .expect("list");
    assert_eq!(listed, json!({ "folder": f.folder.path, "sessions": [] }));
    assert_eq!(
        f.ask(
            "company.session.parkSquad",
            json!({ "id": UNKNOWN_SESSION })
        )
        .await
        .expect("an unknown session does not park"),
        json!({ "parked": false })
    );
    let subscribed = f
        .ask("company.events.subscribe", json!({ "leaseId": "lease-1" }))
        .await
        .expect("subscribe");
    assert_eq!(subscribed, json!({ "subscribed": true }));
    f.host.publish(&board("changed"));
    let page = f
        .ask(
            "company.events.drain",
            json!({ "leaseId": "lease-1", "limit": 32 }),
        )
        .await
        .expect("drain");
    assert_eq!(
        page,
        json!({ "messages": [board("changed")], "dropped": 0, "pending": false })
    );
    let left = f
        .ask(
            "company.events.unsubscribe",
            json!({ "leaseId": "lease-1" }),
        )
        .await
        .expect("leave");
    assert_eq!(left, Value::Null);
}

/// TC-BROKER-02 (Rust↔Rust): a follower's request crosses the real pipe to the owner's
/// dispatcher and its folder; a refusal's code crosses with it.
#[tokio::test]
async fn a_follower_request_crosses_the_pipe_to_the_folder() {
    let f = Arc::new(Fixture::new("pipe"));
    let nonce = crate::discovery::random_uuid().expect("nonce");
    let endpoint = broker::endpoint_for(&std::env::temp_dir(), &nonce).expect("endpoint");
    let owner = Arc::clone(&f);
    let handler: broker::Handler = Arc::new(move |command: String, params: Value| {
        let owner = Arc::clone(&owner);
        Box::pin(async move { owner.ask_raw(&command, &params).await })
    });
    let server = broker::BrokerServer::serve(&endpoint, &nonce, handler).expect("serve");
    let proof = json!({ "privileged": true, "executionAllowed": true, "clientId": "follower-1" });
    let wait = broker::REQUEST_TIMEOUT;
    let value = broker::request(
        server.endpoint(),
        &nonce,
        "company.snapshot",
        Some(proof.clone()),
        wait,
    )
    .await
    .expect("snapshot");
    assert_eq!(value["snapshot"], f.folder.snapshot());
    let mut rename = proof;
    rename["id"] = json!(UNKNOWN_SESSION);
    rename["name"] = json!("x");
    let refused = broker::request(
        server.endpoint(),
        &nonce,
        "company.session.rename",
        Some(rename),
        wait,
    )
    .await
    .expect_err("unknown session");
    assert_eq!(refused.code, "company_session_not_found");
}

/// TC-HOST-04: a follower's viewer attaches to a live run's PTY through the owner: the claim and
/// the control lease are the owner's; only that lease writes, resizes and detaches; the
/// session's frames go to that viewer alone.
#[tokio::test]
async fn a_remote_viewer_controls_a_live_terminal() {
    let (folder, control) = crate::company::gateway::tests::live_folder("host-remote");
    let session = "0b9c7a52-5b35-4b52-9d1c-2f6a4c3a8e11";
    let (home, dist) = (std::env::temp_dir(), std::env::temp_dir());
    let host = &folder.host;
    let ask = |command: &'static str, body: Value| {
        let mut params =
            json!({ "privileged": true, "executionAllowed": true, "clientId": "follower-1" });
        for (key, value) in body.as_object().cloned().unwrap_or_default() {
            params[key] = value;
        }
        let (folder, home, dist) = (Arc::clone(&folder), home.clone(), dist.clone());
        async move {
            let env = Env {
                dist_dir: &dist,
                home: &home,
            };
            folder.host.answer(&folder, env, command, &params).await
        }
    };
    ask("company.events.subscribe", json!({ "leaseId": "sub-1" }))
        .await
        .expect("subscribe");
    let attached = ask(
        "terminal.attach",
        json!({ "sessionId": session, "runEpoch": 2, "leaseId": "sub-1" }),
    )
    .await
    .expect("attach");
    let lease = attached["leaseId"].as_str().expect("lease").to_owned();
    assert_eq!(
        (attached["cols"].clone(), attached["rows"].clone()),
        (json!(120.0), json!(32.0))
    );
    assert_eq!(attached["replay"]["seq"], 7);
    assert!(attached["replay"]["data"].is_string());
    let write = json!({ "sessionId": session, "runEpoch": 2, "data": "ls", "leaseId": lease });
    assert_eq!(
        ask("terminal.write", write.clone()).await.expect("write"),
        Value::Null
    );
    let resize =
        json!({ "sessionId": session, "runEpoch": 2, "cols": 80, "rows": 20, "leaseId": lease });
    assert_eq!(
        ask("terminal.resize", resize).await.expect("resize"),
        Value::Null
    );
    assert!(
        control
            .calls
            .lock()
            .expect("calls")
            .contains(&format!("write {session}:2 ls"))
    );
    host.publish(&json!({ "type": "terminalData", "sessionId": session, "runEpoch": 2, "seq": 8, "data": "eA==" }));
    let page = ask(
        "company.events.drain",
        json!({ "leaseId": "sub-1", "limit": 32 }),
    )
    .await
    .expect("drain");
    assert_eq!(page["messages"][0]["seq"], 8);
    let detach = json!({ "sessionId": session, "runEpoch": 2, "leaseId": lease });
    assert_eq!(
        ask("terminal.detach", detach).await.expect("detach"),
        Value::Null
    );
    assert!(!folder.terminal.has_viewer(session, 2.0));
    assert_eq!(
        ask("terminal.write", write).await.expect_err("released"),
        "company_terminal_lease_denied"
    );
}

/// TC-HOST-06 (review P3, then P2): a session's claim follows the gateway's grants. An attach
/// granted its lease holds the claim even when another attach claimed the session meanwhile, in
/// whichever order the two were granted; a failed attach gives the claim back only while it is
/// still the one it took, so it never erases another viewer's claim.
#[test]
fn an_attach_acts_only_on_its_own_claim() {
    let mut events = OwnerEvents::default();
    events.subscribe("l", "c").expect("subscribe");
    // The owner's surface claims, a follower claims after it, and the follower is granted first.
    let local = events.claim_local("s:1");
    let remote = events.claim_remote("l", "s:1").expect("follower takes it");
    events.bind_control_lease("s:1", remote, Some("l"), "lease-remote");
    assert!(events.controls("s:1", "lease-remote"));
    assert!(!events.is_locally_viewed("s:1"));
    // The owner's grant comes last: its lease controls the PTY, so the claim is the owner's.
    events.bind_control_lease("s:1", local, None, "lease-local");
    assert!(events.controls("s:1", "lease-local"));
    assert!(events.is_locally_viewed("s:1"));
    events.publish(&terminal(1));
    assert_eq!(
        drained(&mut events, "l")["messages"],
        json!([]),
        "the follower stops getting the frames"
    );
    events.release("s:1", "lease-remote");
    assert!(
        events.controls("s:1", "lease-local"),
        "the superseded lease releases nothing"
    );
    events.release("s:1", "lease-local");
    assert!(
        !events.is_locally_viewed("s:1"),
        "the controller's detach releases the claim"
    );
    // A failed attach drops only its own claim.
    let remote = events.claim_remote("l", "s:2").expect("claim");
    let local = events.claim_local("s:2");
    events.abandon("s:2", remote);
    assert!(
        events.is_locally_viewed("s:2"),
        "the owner's claim stays when the follower's attach fails"
    );
    events.abandon("s:2", local);
    assert!(!events.is_locally_viewed("s:2"));
}

/// TC-HOST-07 (review P2/P3 of the re-claim): a follower at its retained-session bound still
/// takes back a session it already counts when its grant comes last, and another viewer's
/// bookkeeping is untouched when a re-claim is refused; a grant that lands after the run's claim
/// was dropped (the run ended) claims nothing.
#[test]
fn a_late_grant_reclaims_only_what_it_may() {
    let mut events = OwnerEvents::default();
    events.subscribe("a", "c").expect("subscribe a");
    events.subscribe("b", "c").expect("subscribe b");
    let mut tokens = Vec::new();
    for i in 0..MAX_RETAINED_SESSIONS {
        tokens.push(events.claim_remote("a", &format!("s{i}:1")).expect("claim"));
    }
    // B claims a session A counts while A's attach of it waits; A is granted last.
    let b = events.claim_remote("b", "s0:1").expect("b claims");
    events.bind_control_lease("s0:1", b, Some("b"), "lease-b");
    events.bind_control_lease("s0:1", tokens[0], Some("a"), "lease-a");
    assert!(events.controls("s0:1", "lease-a"), "A's grant came last");
    events.publish(
        &json!({ "type": "terminalData", "sessionId": "s0", "runEpoch": 1, "seq": 1, "data": "" }),
    );
    assert_eq!(drained(&mut events, "b")["messages"], json!([]));
    assert_eq!(
        drained(&mut events, "a")["messages"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    // A grant for a follower that left changes nothing.
    let b = events.claim_remote("b", "t:1").expect("b claims t");
    events.bind_control_lease("t:1", b, Some("b"), "lease-b");
    events.bind_control_lease("t:1", 0, Some("gone"), "lease-gone");
    assert!(events.controls("t:1", "lease-b"), "B keeps its claim");
    // The run ended and dropped its claim before the grant landed: nothing is claimed again.
    let local = events.claim_local("u:1");
    events.drop_claim("u:1");
    events.bind_control_lease("u:1", local, None, "lease-u");
    assert!(!events.is_locally_viewed("u:1"));
    assert!(!events.controls("u:1", "lease-u"));
}

/// TC-HOST-05 (security P1): a terminal frame goes to the session's one viewer: the owner's own
/// sockets while its surface holds the session, the followers' fan-out once a follower took it;
/// board frames go to both.
#[test]
fn a_terminal_frame_goes_to_its_one_viewer() {
    let host = Host::default();
    let data = terminal(1);
    assert_eq!(host.route(&board("x")), (true, true));
    assert_eq!(
        host.route(&data),
        (false, true),
        "no viewer: the fan-out drops it"
    );
    host.claim_local("s", 1.0);
    assert_eq!(host.route(&data), (true, false));
    {
        let mut events = lock(&host.events);
        events.subscribe("l", "c").expect("subscribe");
        events.claim_remote("l", "s:1").expect("follower takes it");
    }
    assert_eq!(
        host.route(&data),
        (false, true),
        "the owner's sockets stop getting it"
    );
    assert_eq!(
        host.route(&json!({ "type": "terminalData", "data": "" })),
        (false, false)
    );
}
