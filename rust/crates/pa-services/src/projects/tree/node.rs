//! A tree node as Node builds it: an object whose keys keep the order they were
//! first set in, so the JSON matches `JSON.stringify` byte for byte.

use serde::Serialize;
use serde::ser::{SerializeMap, Serializer};

use crate::projects::progress::{SessionProgress, TranscriptFacts};

/// A field value of `ProjectTreeNode`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NodeValue {
    Text(String),
    Number(i64),
    Flag(bool),
    Texts(Vec<String>),
    Progress(SessionProgress),
}

impl Serialize for NodeValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Text(text) => serializer.serialize_str(text),
            Self::Number(number) => serializer.serialize_i64(*number),
            Self::Flag(flag) => serializer.serialize_bool(*flag),
            Self::Texts(texts) => texts.serialize(serializer),
            Self::Progress(progress) => progress.serialize(serializer),
        }
    }
}

/// `ProjectTreeNode`: fields in insertion order; setting a field again keeps its place.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TreeNode {
    fields: Vec<(&'static str, NodeValue)>,
}

impl TreeNode {
    pub(crate) fn set(&mut self, key: &'static str, value: NodeValue) {
        match self.fields.iter_mut().find(|(name, _)| *name == key) {
            Some(slot) => slot.1 = value,
            None => self.fields.push((key, value)),
        }
    }

    pub(crate) fn with(mut self, key: &'static str, value: NodeValue) -> Self {
        self.set(key, value);
        self
    }

    pub(crate) fn with_text(self, key: &'static str, value: impl Into<String>) -> Self {
        self.with(key, NodeValue::Text(value.into()))
    }

    /// Sets the text when there is one (Node's `...(x === undefined ? {} : { x })`).
    pub(crate) fn with_some(self, key: &'static str, value: Option<&String>) -> Self {
        match value {
            Some(text) => self.with_text(key, text.clone()),
            None => self,
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&NodeValue> {
        self.fields
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value)
    }

    pub(crate) fn has(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    pub(crate) fn text(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            NodeValue::Text(text) => Some(text),
            _ => None,
        }
    }

    pub(crate) fn number(&self, key: &str) -> Option<i64> {
        match self.get(key)? {
            NodeValue::Number(number) => Some(*number),
            _ => None,
        }
    }

    pub(crate) fn flag(&self, key: &str) -> Option<bool> {
        match self.get(key)? {
            NodeValue::Flag(flag) => Some(*flag),
            _ => None,
        }
    }

    pub(crate) fn texts(&self, key: &str) -> Option<&[String]> {
        match self.get(key)? {
            NodeValue::Texts(texts) => Some(texts),
            _ => None,
        }
    }

    /// `factFields`: only the facts that are set.
    pub(crate) fn with_facts(self, facts: &TranscriptFacts) -> Self {
        let node = match &facts.progress {
            Some(progress) => self.with("progress", NodeValue::Progress(progress.clone())),
            None => self,
        };
        let node = node
            .with_some("request", facts.request.as_ref())
            .with_some("lastRequest", facts.last_request.as_ref());
        let node = match &facts.recent_requests {
            Some(recent) => node.with("recentRequests", NodeValue::Texts(recent.clone())),
            None => node,
        };
        node.with_some("interrupted", facts.interrupted.as_ref())
            .with_some("lastReply", facts.last_reply.as_ref())
    }
}

impl Serialize for TreeNode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.fields.len()))?;
        for (key, value) in &self.fields {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

/// `ProjectTreeSnapshot`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct TreeSnapshot {
    pub(crate) nodes: Vec<TreeNode>,
}
