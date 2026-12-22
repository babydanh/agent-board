//! What the service keeps of a finished request.

use super::super::engine::EngineDeps;
use super::super::test_support::TempDir;
use super::*;
use crate::alloc_probe::heap_of;

/// Three replies of many small values and the end of a request, kept by `projects`.
fn finish(projects: &Projects, call: &str) -> (usize, usize) {
    let key = (1, call.to_owned());
    let shared = projects.shared();
    lock(&shared.requests).by_call.insert(
        key.clone(),
        Record {
            socket: "s".to_owned(),
            frames: Vec::new(),
            bytes: 0,
            done: false,
            tasks: Vec::new(),
        },
    );
    let (sender, frames) = tokio::sync::mpsc::unbounded_channel();
    drop(frames);
    let out = Out {
        shared: Arc::clone(&shared),
        key: key.clone(),
        sender,
    };
    let ((), _, held) = heap_of(|| {
        for reply in 0..3 {
            let row = |n: u32| json!({ "id": n, "a": "x", "b": null, "c": true });
            let nodes: Vec<Value> = (0..2_000).map(row).collect();
            out.push(Some(
                &json!({ "type": "projectTreeSnapshot", "n": reply, "nodes": nodes }),
            ));
        }
        out.finish();
    });
    let counted = lock(&shared.requests).by_call[&key].bytes;
    (held, counted)
}

fn projects(home: &TempDir) -> Projects {
    let engine = ProjectsEngine::new(home.path(), EngineDeps::default());
    Projects::new(Hub::default(), engine)
}

/// TC-RAM-PROJECTS-01: the board asks for the tree every 5 s and each finished tree stays
/// readable; kept as values they held 100 MB of live heap under a 32 MB cap.
#[tokio::test]
async fn a_finished_request_should_take_about_the_room_its_byte_count_says() {
    let home = TempDir::new("service-kept");
    let (held, counted) = finish(&projects(&home), "c");
    assert!(held < counted * 2, "{held} held for {counted} counted");
}

#[tokio::test]
async fn status_should_read_the_kept_replies_back_from_an_index() {
    let home = TempDir::new("service-status");
    let projects = projects(&home);
    finish(&projects, "c");
    let answer = projects.status(1, &json!({ "calls": [{ "callId": "c", "from": 2 }] }));
    let call = &answer["calls"][0];
    assert_eq!(
        (&call["state"], &call["more"]),
        (&json!("done"), &json!(false))
    );
    assert_eq!(call["replies"][0]["message"]["n"], 2);
    assert_eq!(call["replies"][0]["message"]["nodes"][1_999]["id"], 1_999);
    assert_eq!(
        call["replies"][1],
        json!({ "callId": "c", "index": 3, "final": true })
    );
}
