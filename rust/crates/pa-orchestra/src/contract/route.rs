//! Where the parts of an approved plan run.
#![expect(missing_docs, reason = "documented in core/src/orchestra.ts")]

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The machine name of this computer in [`Run`] and [`Slot`].
pub const HOME: &str = "";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ask {
    pub id: String,
    /// One machine for every part; without it, by the rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_at: Option<String>,
    /// By job id, what the user chose.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub machines: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Move {
    pub id: String,
    pub job_id: String,
    pub machine: String,
}

/// Parts that run on one machine, one after the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub job_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    pub reason: String,
    /// The branch its machine pushes the work back to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<String>,
    /// The branch a press would push for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub plan_id: String,
    pub groups: Vec<Group>,
    /// Machines a part can be moved to, beside this computer.
    pub machines: Vec<String>,
    pub commits: u32,
    pub uncommitted: u32,
    /// Marks the commit and origin that were looked at.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub seen: String,
    /// Machines of those that sleep: giving work wakes one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asleep: Vec<String>,
    /// By machine, what keeps the app from picking it by itself.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lacking: BTreeMap<String, String>,
    /// Why nothing can go to another machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: String,
    pub plan_id: String,
    /// By job id, what the user chose instead of the preview.
    pub machines: BTreeMap<String, String>,
    /// The preview's mark.
    #[serde(default)]
    pub seen: String,
    /// By job id, the model chosen for a part.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub models: BTreeMap<String, String>,
}

/// The user agrees to push a branch no press has listed, named as the page showed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Allow {
    pub id: String,
    pub job_id: String,
    pub branch: String,
}

/// Whether the origin of the project at `folder` answers; nothing is pushed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready {
    pub folder: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Readiness {
    pub github: bool,
}

/// What parts that are over still hold on their machines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub items: Vec<KeptOn>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptOn {
    pub machine: String,
    /// The task's name on the machine.
    pub slug: String,
    pub why: String,
    /// The size of its folder; 0 while unknown.
    pub kb: u64,
}

/// Where new parts run: of the conductor `id`, or of every one that did not say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mode {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// "" leaves it to the app; for one conductor, to what holds for all.
    pub mode: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub machine: String,
    pub on: bool,
    /// Children at once.
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub machines: Vec<Slot>,
    /// Where new parts run: "" lets the app pick, "home" or "cloud".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    #[serde(flatten)]
    pub limits: Limits,
}

/// What keeps this computer usable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    /// Under this many free gigabytes no new child starts here; 0 never holds one back.
    #[serde(default = "Limits::free_gb")]
    pub free_gb: u32,
    /// Conductors with a program at once.
    #[serde(default = "Limits::conductors")]
    pub conductors: u32,
}

impl Limits {
    const fn free_gb() -> u32 {
        4
    }

    const fn conductors() -> u32 {
        crate::service::CONDUCTORS_AT_ONCE
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            free_gb: Self::free_gb(),
            conductors: Self::conductors(),
        }
    }
}
