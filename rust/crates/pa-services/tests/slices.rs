//! Registration of the P3 slices (task 3.0b) and the TC-RPC-13 audit of the
//! P2 services whose synchronous parts now run in the reader.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use pa_rpc::{BoxFuture, Endpoint, Registry, RpcClient, RpcError, RpcServer, Secret, Service};
use pa_services::herdr::HerdrSettings;
use serde_json::{Value, json};

const QUICK: Duration = Duration::from_secs(2);

async fn serve(registry: Registry, node: Registry) -> (RpcServer, RpcClient) {
    let endpoint = Endpoint::fresh().unwrap();
    let secret = Secret::generate().unwrap();
    let server = RpcServer::serve(&endpoint, secret.clone(), registry).unwrap();
    let client = RpcClient::connect(&endpoint, secret, node).await.unwrap();
    (server, client)
}

#[tokio::test]
async fn register_slices_serves_folder_state_for_every_list() {
    let (registry, _hooks) = pa_services::register_slices(Registry::new(), "");
    let (_server, client) = serve(registry, Registry::new()).await;
    let dir = std::env::temp_dir().join(format!("pa-slices-none-{}", std::process::id()));
    let state = client
        .call(
            "slices.folderState",
            json!({ "namespaceDir": dir.to_string_lossy() }),
            QUICK,
        )
        .await;
    assert_eq!(state, Ok(json!("none")));
}

#[tokio::test]
async fn a_listed_placeholder_slice_serves_nothing_yet() {
    // workItems is served since task 3.7 and squad since task 3.8; projects is still a placeholder.
    let (registry, _hooks) = pa_services::register_slices(Registry::new(), "projects");
    let (_server, client) = serve(registry, Registry::new()).await;
    let error = client
        .call("projects.snapshot", Value::Null, QUICK)
        .await
        .unwrap_err();
    assert!(matches!(error, RpcError::MethodNotFound(_)), "{error:?}");
}

#[tokio::test]
async fn placeholder_slices_add_no_generation_hooks() {
    let (_registry, hooks) = pa_services::register_slices(
        Registry::new(),
        "supervisor,ompBridge,runners,library,terminal,fleet,projects,workItems,squad",
    );
    tokio::time::timeout(QUICK, hooks.close_generation(1))
        .await
        .unwrap();
    assert_eq!(hooks.running(), Vec::<&str>::new());
}

/// Node side whose reverse calls never answer in time.
struct SlowNode;

impl Service for SlowNode {
    fn call(&self, _method: &str, _params: Value) -> BoxFuture<Result<Value, RpcError>> {
        Box::pin(async {
            tokio::time::sleep(Duration::from_secs(5)).await;
            Ok(Value::Null)
        })
    }
}

fn herdr_settings(dir: &std::path::Path) -> HerdrSettings {
    HerdrSettings {
        socket_path: Some(dir.join("no-herdr.sock").to_string_lossy().into_owned()),
        sleep_registry_file: Some(dir.join("omp-ngu.json")),
        wake_stub_file: Some(dir.join("cho-omp.ps1").to_string_lossy().into_owned()),
        git: vec!["git-not-used".to_owned()],
        scheduler: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn tc_rpc_13_p2_sync_parts_answer_while_a_task_of_their_service_awaits_a_reverse_reply() {
    let dir = std::env::temp_dir().join(format!("pa-p2-sync-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut settings = pa_services::Settings::from_lookup(|_| None);
    settings.herdr = herdr_settings(&dir);
    settings.powershell = dir.join("powershell-not-used.exe");
    let registry = pa_services::register_with(Registry::new(), "herdr,reaper", &settings);
    let node = Registry::new().with("reaper", Arc::new(SlowNode));
    let (_server, client) = serve(registry, node).await;
    let client = Arc::new(client);
    client
        .call("reaper.start", json!([true]), QUICK)
        .await
        .unwrap();
    // The check awaits Node's resolveCommand, which answers after 5 s.
    let checker = Arc::clone(&client);
    let check = tokio::spawn(async move {
        let _ = checker
            .call("reaper.check", Value::Null, Duration::from_secs(20))
            .await;
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    let calls = [
        ("reaper.$replica", Value::Null),
        ("herdr.$replica", Value::Null),
        ("herdr.start", Value::Null),
        ("herdr.watch", json!(["w1:p1", true])),
        ("herdr.stop", Value::Null),
    ];
    let mut answered = Vec::new();
    for (method, params) in calls {
        let reply = tokio::time::timeout(QUICK, client.call(method, params, QUICK)).await;
        answered.push((method, reply.is_ok_and(|r| r.is_ok())));
    }
    let _ = client.call("reaper.start", json!([false]), QUICK).await;
    check.abort();
    assert!(answered.iter().all(|(_, ok)| *ok), "{answered:?}");
}
