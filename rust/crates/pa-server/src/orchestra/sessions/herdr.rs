//! The agents herdr runs right now, through the herdr service of the Board. Started on the first
//! list; only asked to read.

use std::path::Path;
use std::time::Duration;

use pa_orchestra::contract::{PastKind, PastLine};
use pa_orchestra::wire::Engine;
use pa_services::herdr::HerdrSettings;
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use crate::company::services::{Mirror, Services, member};

/// Keeps a pane's id apart from a session's.
pub(super) const PREFIX: &str = "herdr:";
const CALL_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the first list waits for herdr to answer.
const CONNECT: Duration = Duration::from_millis(1500);
const STEP: Duration = Duration::from_millis(100);
const SCREEN_LINES: u64 = 200;

/// An agent in a pane.
pub(super) struct Agent {
    pub(super) pane: String,
    pub(super) engine: Engine,
    pub(super) title: String,
    pub(super) folder: String,
    /// The id of its session file, when herdr knows it: the two are one.
    pub(super) session: Option<String>,
}

/// The connection, made on the first use.
#[derive(Default)]
pub(super) struct Herdr {
    started: OnceCell<Option<(Services, Mirror)>>,
}

async fn start(settings: HerdrSettings) -> Option<(Services, Mirror)> {
    let settings = pa_services::Settings {
        herdr: settings,
        ..pa_services::Settings::default()
    };
    let services = Services::start("herdr", &settings, pa_rpc::Registry::new());
    let services = services.await.ok()?;
    let mirror = services.mirror("herdr").await;
    services
        .call("herdr.start", json!([]), CALL_TIMEOUT)
        .await
        .ok()?;
    let connected = async {
        while member(&mirror, "snapshot")["available"] != true {
            tokio::time::sleep(STEP).await;
        }
    };
    // Not there: the list goes without it, and a later one finds it connected.
    let _ = tokio::time::timeout(CONNECT, connected).await;
    Some((services, mirror))
}

impl Herdr {
    async fn connected(&self, settings: Option<&HerdrSettings>) -> Option<&(Services, Mirror)> {
        let settings = settings?.clone();
        self.started.get_or_init(|| start(settings)).await.as_ref()
    }

    pub(super) async fn agents(&self, settings: Option<&HerdrSettings>) -> Vec<Agent> {
        let Some((_, mirror)) = self.connected(settings).await else {
            return Vec::new();
        };
        of_replica(mirror)
    }

    /// What a pane shows now, as one line of a conversation.
    pub(super) async fn screen(
        &self,
        settings: Option<&HerdrSettings>,
        pane: &str,
    ) -> Option<Vec<PastLine>> {
        let (services, _) = self.connected(settings).await?;
        let params = json!([pane, SCREEN_LINES]);
        let screen = services
            .call("herdr.read", params, CALL_TIMEOUT)
            .await
            .ok()?;
        Some(vec![PastLine {
            at: None,
            kind: PastKind::Result,
            text: plain(screen["text"].as_str()?),
        }])
    }

    pub(super) async fn stop(&self) {
        if let Some(Some((services, _))) = self.started.get() {
            let _ = services.call("herdr.stop", json!([]), CALL_TIMEOUT).await;
        }
    }
}

fn of_replica(mirror: &Mirror) -> Vec<Agent> {
    let roster = member(mirror, "snapshot");
    agents(&roster["agents"])
}

/// The agents of the replica that run Claude Code or omp.
fn agents(replica: &Value) -> Vec<Agent> {
    let list = replica.as_array().map_or(&[][..], Vec::as_slice);
    list.iter().filter_map(agent).collect()
}

fn agent(value: &Value) -> Option<Agent> {
    let engine = match value["kind"].as_str()? {
        "claude" => Engine::Claude,
        "omp" => Engine::Omp,
        _ => return None,
    };
    let text = |key: &str| value[key].as_str().filter(|text| !text.is_empty());
    let pane = text("paneId")?.to_owned();
    let title = text("title").or_else(|| text("name")).unwrap_or(&pane);
    let file = text("sessionFile").and_then(|file| Path::new(file).file_stem()?.to_str());
    let session = match engine {
        Engine::Claude => text("sessionId").or(file).map(str::to_owned),
        Engine::Omp => file.map(|stem| format!("{}{stem}", super::omp::PREFIX)),
    };
    Some(Agent {
        engine,
        title: title.to_owned(),
        folder: text("cwd").unwrap_or_default().to_owned(),
        session,
        pane,
    })
}

/// Text without the terminal's colour and cursor codes.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.extend((!c.is_control() || matches!(c, '\n' | '\t')).then_some(c));
            continue;
        }
        match chars.next() {
            // CSI ends at its first letter or sign; OSC at a bell or the string terminator.
            Some('[') => drop(chars.by_ref().find(|c| ('@'..='~').contains(c))),
            Some(']') => drop(chars.by_ref().find(|c| matches!(c, '\u{7}' | '\\'))),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_roster_gives_claude_and_omp_agents_with_their_session() {
        let replica = json!([
            { "paneId": "p1", "kind": "claude", "sessionId": "abc", "cwd": "/x", "title": "Sửa" },
            { "paneId": "p2", "kind": "omp", "sessionFile": "/s/2026_b.jsonl" },
            { "paneId": "p3", "kind": "codex" },
        ]);
        let found = agents(&replica);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].session.as_deref(), Some("abc"));
        assert_eq!(found[1].session.as_deref(), Some("omp:2026_b"));
        assert_eq!(found[1].title, "p2");
        assert_eq!(agents(&Value::Null).len(), 0);
    }

    #[test]
    fn the_agents_are_read_from_the_replica_the_service_publishes() {
        let roster = json!({ "available": true, "agents": [{ "paneId": "p1", "kind": "claude" }] });
        let replica = json!({ "snapshot": roster });
        let mirror = std::sync::Arc::new(std::sync::Mutex::new((0, replica)));
        assert_eq!(of_replica(&mirror).len(), 1);
    }

    #[test]
    fn a_screen_is_shown_without_its_codes() {
        let screen = "\u{1b}[31mđỏ\u{1b}[0m\r\n\u{1b}]0;t\u{7}xong";
        assert_eq!(plain(screen), "đỏ\nxong");
    }
}
