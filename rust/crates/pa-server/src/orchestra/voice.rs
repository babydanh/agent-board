//! F10: a recording becomes text through the voice service of the Board, which sends it to Groq.
//! The key stays inside that service: only whether there is one leaves it.

use std::sync::Arc;
use std::time::Duration;

use pa_orchestra::contract::voice::{State, Write, Written};
use serde_json::json;
use tokio::sync::OnceCell;

use super::feature::{Answer, Context, Feature, Request, Spec, Task, UNKNOWN_COMMAND, data};
use crate::company::services::Services;
use crate::voice_routes::{NO_KEY_REASON, VoiceRoutes};

pub(super) const SPEC: Spec = Spec {
    name: "voice",
    build: Some(build),
};

const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const UNAVAILABLE: &str = "Chưa chép được giọng nói";
const NOT_SOUND: &str = "Đây không phải âm thanh";

fn build(context: &Arc<Context>) -> Arc<dyn Feature> {
    Arc::new(Voice {
        context: Arc::clone(context),
        services: OnceCell::new(),
    })
}

struct Voice {
    context: Arc<Context>,
    services: OnceCell<Arc<Services>>,
}

impl Voice {
    async fn services(&self) -> Result<&Arc<Services>, String> {
        let start = || async {
            let settings = &self.context.config.voice;
            let started = Services::start("voice", settings, pa_rpc::Registry::new()).await;
            started.map(Arc::new)
        };
        let started = self.services.get_or_try_init(start).await;
        started.map_err(|_| UNAVAILABLE.to_owned())
    }

    /// The service looks for the key before it opens the recording: asked for a file that is not
    /// there, it answers "no key" or fails on the file, and sends nothing either way.
    async fn state(&self) -> Result<State, String> {
        let nowhere = self.context.config.home.join("no-recording");
        let params = json!([nowhere.to_string_lossy(), "audio/webm"]);
        let services = self.services().await?;
        let probed = services
            .call("voice.transcribe", params, PROBE_TIMEOUT)
            .await;
        let ready = !matches!(probed, Ok(ref body) if body.is_null());
        Ok(State {
            ready,
            note: (!ready).then(|| NO_KEY_REASON.to_owned()),
        })
    }

    async fn write(&self, wanted: Write, sound: Vec<u8>) -> Answer {
        if !is_sound(&wanted.mime) {
            return Err(NOT_SOUND.to_owned());
        }
        let routes = VoiceRoutes::new(Arc::clone(self.services().await?));
        let (status, mut body) = routes.transcribe(&sound, &wanted.mime).await;
        if status != 200 {
            return Err(body["error"].as_str().unwrap_or(UNAVAILABLE).to_owned());
        }
        let text = serde_json::from_value(body["text"].take()).unwrap_or_default();
        data(Written { text })
    }
}

/// A name a recorder gives, such as `audio/webm;codecs=opus`.
fn is_sound(mime: &str) -> bool {
    let kind = |c: char| c.is_ascii_alphanumeric() || "/-+.;=,\" ".contains(c);
    mime.starts_with("audio/") && mime.len() < 100 && mime.chars().all(kind)
}

impl Feature for Voice {
    fn call(self: Arc<Self>, request: Request) -> Task<Answer> {
        Box::pin(async move {
            match request.name.as_str() {
                "voice.state" => data(self.state().await?),
                "voice.write" => {
                    let wanted = request.params()?;
                    let sound = request.upload.ok_or(UNKNOWN_COMMAND)?;
                    self.write(wanted, sound).await
                }
                _ => Err(UNKNOWN_COMMAND.to_owned()),
            }
        })
    }
}
