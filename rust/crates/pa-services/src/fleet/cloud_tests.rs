//! Unit tests of the cloud control's terminal bookkeeping (`openTerminal`).

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use serde_json::json;

use super::{CloudControl, FleetError, Opened, TerminalPort, futures_lite, lock};
use crate::fleet::instabox::Launcher;

/// A terminal slice that records what it is asked; its announce fails while `refuse` holds.
#[derive(Default)]
struct FakePort {
    refuse: Mutex<bool>,
    live: Mutex<Vec<u64>>,
    serials: Mutex<u64>,
    disposed: Mutex<Vec<Opened>>,
}

impl TerminalPort for FakePort {
    fn has(&self, id: u64) -> futures_lite::BoxedHas {
        let live = lock(&self.live).contains(&id);
        Box::pin(async move { live })
    }

    fn open(
        &self,
        id: u64,
        _file: String,
        _argv: Vec<String>,
        _cwd: PathBuf,
        _env: BTreeMap<String, String>,
    ) -> futures_lite::BoxedOpen {
        lock(&self.live).push(id);
        let serial = {
            let mut serials = lock(&self.serials);
            *serials += 1;
            format!("r{serials}")
        };
        Box::pin(async move {
            Ok(Opened {
                id,
                serial,
                pid: json!(7),
            })
        })
    }

    fn announce(&self, _opened: &Opened) -> futures_lite::BoxedAnnounce {
        let refused = *lock(&self.refuse);
        Box::pin(async move {
            if refused {
                Err(FleetError::Other("connection closed".to_owned()))
            } else {
                Ok(())
            }
        })
    }

    fn dispose(&self, opened: &Opened) -> pa_rpc::BoxFuture<()> {
        lock(&self.live).retain(|id| *id != opened.id);
        lock(&self.disposed).push(opened.clone());
        Box::pin(async {})
    }
}

/// A cloud control whose `danh1` account is known; its `InstaBox` never starts (no real CLI).
fn cloud() -> CloudControl {
    let home = std::env::temp_dir();
    let cloud = CloudControl::new(
        home.clone(),
        Launcher {
            file: "pa-fleet-test-no-instabox".to_owned(),
            args: Vec::new(),
        },
    );
    *lock(&cloud.accounts) = Some((Instant::now(), HashMap::from([("danh1".to_owned(), home)])));
    cloud
}

#[tokio::test]
async fn a_terminal_node_never_heard_of_is_disposed_and_its_id_forgotten() {
    let cloud = cloud();
    let port = FakePort::default();
    *lock(&port.refuse) = true;
    let failed = cloud.open_terminal(&port, "danh1", "work").await;
    assert!(failed.is_err(), "{failed:?}");
    let disposed = lock(&port.disposed).clone();
    assert_eq!(disposed.len(), 1, "{disposed:?}");
    assert!(lock(&cloud.terminal_ids).get("danh1/work").is_none());

    // The next open spawns again under an id Node will hear about.
    *lock(&port.refuse) = false;
    let id = cloud
        .open_terminal(&port, "danh1", "work")
        .await
        .expect("opened");
    assert_eq!(lock(&port.live).clone(), vec![id]);
    assert_ne!(id, disposed[0].id);
}
