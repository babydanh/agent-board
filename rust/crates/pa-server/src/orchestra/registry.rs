//! The features that run, and the clients that use them.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use pa_orchestra::screen::{Opening, Screens, Start};

use super::feature::{Context, Feature, Spec, UNKNOWN_COMMAND};
use super::terminal;

const NOT_BUILT: &str = "Chưa có";
/// Client numbers start at 1.
const NO_CLIENT: u64 = 0;
const CLOSING: &str = "Ứng dụng đang tắt";
/// How long one feature may take to end with the app.
const SHUTDOWN: Duration = Duration::from_secs(3);

pub(super) struct Registry {
    specs: Vec<Spec>,
    context: Arc<Context>,
    state: Mutex<State>,
}

/// The terminals, for the conductors. The service holds it, and the registry the service: not the
/// other way round too.
pub(super) struct Doorway(pub(super) Weak<Registry>);

impl fmt::Debug for Doorway {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Doorway")
    }
}

impl Screens for Doorway {
    fn open<'a>(&'a self, conductor: &'a str, start: Start) -> Opening<'a> {
        Box::pin(async move {
            let registry = self.0.upgrade().ok_or(CLOSING)?;
            let (_, feature) = registry.feature(terminal::SPEC.name, NO_CLIENT)?;
            let screens = feature.screens().ok_or(NOT_BUILT)?;
            screens.open(conductor, start).await
        })
    }
}

#[derive(Default)]
struct State {
    running: HashMap<&'static str, Running>,
    clients: u64,
    closed: bool,
}

struct Running {
    feature: Arc<dyn Feature>,
    clients: HashSet<u64>,
}

impl Registry {
    pub(super) fn new(specs: Vec<Spec>, context: Context) -> Self {
        Self {
            specs,
            context: Arc::new(context),
            state: Mutex::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Builds `name` now and lets it go on with what it left unfinished.
    pub(super) fn resume(&self, name: &str) {
        // No client holds it: `busy` is what keeps it.
        if let Ok((_, feature)) = self.feature(name, NO_CLIENT) {
            feature.resume();
        }
    }

    /// A number for a new client.
    pub(super) fn number(&self) -> u64 {
        let mut state = self.state();
        state.clients += 1;
        state.clients
    }

    /// The feature that owns `name`, built when it is its first use. The client counts as using it
    /// until it leaves.
    pub(super) fn feature(
        &self,
        name: &str,
        client: u64,
    ) -> Result<(&'static str, Arc<dyn Feature>), String> {
        let owner = name.split('.').next();
        let spec = self.specs.iter().find(|spec| Some(spec.name) == owner);
        let spec = spec.ok_or(UNKNOWN_COMMAND)?;
        let build = spec.build.ok_or(NOT_BUILT)?;
        let mut state = self.state();
        if state.closed {
            return Err(CLOSING.to_owned());
        }
        let running = state.running.entry(spec.name).or_insert_with(|| Running {
            feature: build(&self.context),
            clients: HashSet::new(),
        });
        running.clients.insert(client);
        Ok((spec.name, Arc::clone(&running.feature)))
    }

    /// Shuts down what nobody uses any more.
    pub(super) async fn leave(&self, client: u64) {
        let mut idle = Vec::new();
        self.state().running.retain(|_, running| {
            running.clients.remove(&client);
            let keep = !running.clients.is_empty() || running.feature.busy();
            if !keep {
                idle.push(Arc::clone(&running.feature));
            }
            keep
        });
        for feature in idle {
            feature.shutdown().await;
        }
    }

    /// Shuts down everything; nothing is built any more.
    pub(super) async fn shutdown(&self) {
        let running = {
            let mut state = self.state();
            state.closed = true;
            std::mem::take(&mut state.running)
        };
        for running in running.into_values() {
            // One that hangs must not keep the others from ending.
            let _ = tokio::time::timeout(SHUTDOWN, running.feature.shutdown()).await;
        }
    }
}
