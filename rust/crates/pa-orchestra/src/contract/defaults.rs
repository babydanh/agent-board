//! What a new session starts from, and the app's own switches.
#![expect(missing_docs, reason = "documented in core/src/orchestra.ts")]

use serde::{Deserialize, Serialize};

use crate::wire::Engine;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Defaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<Engine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    pub ask_plan: bool,
    pub full_rights: bool,
    pub keep_awake: bool,
}

impl Default for Defaults {
    fn default() -> Self {
        Self {
            engine: None,
            account: None,
            model: None,
            mode: None,
            ask_plan: true,
            full_rights: true,
            keep_awake: true,
        }
    }
}
