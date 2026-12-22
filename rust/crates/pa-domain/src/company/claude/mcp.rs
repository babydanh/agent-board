//! The MCP servers a Claude Code worker run may load, as the host replicates them to Node (port of
//! the entry filter of `server/src/company/claudeCode/claudeMcp.ts`).
//!
//! The user's Claude config (`~/.claude.json`) can hold credentials, so it never crosses the pipe:
//! `sanitize_config` copies every server entry that is safe to share verbatim and writes `null` for
//! the rest. A `null` keeps its place, so a project's unshareable entry still overrides a
//! shareable top-level one, exactly as Node's `visibleServers` does. Node lists the names and builds
//! a run's config from the replica with the same pure functions it uses on the file.

use std::fmt;

use serde::Deserialize;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use serde_json::value::RawValue;

use super::cli::minify_json;

/// Environment variable names that look like a credential, matched anywhere in the name.
const CREDENTIAL_ENV_NAMES: [&str; 7] = [
    "token",
    "key",
    "secret",
    "password",
    "pat",
    "auth",
    "credential",
];

/// Argument fragments that name or carry a credential.
const CREDENTIAL_ARGS: [&str; 13] = [
    "token",
    "secret",
    "password",
    "passwd",
    "apikey",
    "api-key",
    "api_key",
    "auth",
    "bearer",
    "ghp_",
    "gho_",
    "github_pat_",
    "sk-",
];

/// Whether a URL carries a credential inline: user info before the host, or any query string.
fn url_has_credential(url: &str) -> bool {
    if url.contains('?') {
        return true;
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let mut chars = scheme.chars();
    let scheme_ok = chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'));
    scheme_ok
        && rest
            .split('/')
            .next()
            .is_some_and(|authority| authority.contains('@'))
}

fn contains_any(text: &str, needles: &[&str]) -> bool {
    let lower = text.to_ascii_lowercase();
    needles.iter().any(|needle| lower.contains(needle))
}

/// Whether a server entry may be listed and copied: an object without `headers`, whose `url` has
/// no user info or query, whose `args` carry no credential and whose `env` has no credential-like name.
#[must_use]
pub fn is_shareable_entry(entry: &Value) -> bool {
    let Some(record) = entry.as_object() else {
        return false;
    };
    if record.contains_key("headers") {
        return false;
    }
    if record
        .get("url")
        .and_then(Value::as_str)
        .is_some_and(url_has_credential)
    {
        return false;
    }
    if let Some(args) = record.get("args").and_then(Value::as_array)
        && args
            .iter()
            .filter_map(Value::as_str)
            .any(|arg| contains_any(arg, &CREDENTIAL_ARGS))
    {
        return false;
    }
    match record.get("env").and_then(Value::as_object) {
        Some(env) => !env
            .keys()
            .any(|name| contains_any(name, &CREDENTIAL_ENV_NAMES)),
        None => true,
    }
}

/// The members of a JSON object as raw text, in file order; a repeated key keeps its first position
/// and its last value, as `JSON.parse` does.
struct Pairs(Vec<(String, Box<RawValue>)>);

impl<'de> Deserialize<'de> for Pairs {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PairsVisitor;
        impl<'de> Visitor<'de> for PairsVisitor {
            type Value = Pairs;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Pairs, A::Error> {
                let mut pairs: Vec<(String, Box<RawValue>)> = Vec::new();
                while let Some((key, value)) = map.next_entry::<String, Box<RawValue>>()? {
                    match pairs.iter_mut().find(|(seen, _)| *seen == key) {
                        Some(slot) => slot.1 = value,
                        None => pairs.push((key, value)),
                    }
                }
                Ok(Pairs(pairs))
            }
        }
        deserializer.deserialize_map(PairsVisitor)
    }
}

/// Any JSON value whose objects, at every depth, name each key once; a repeated key fails it.
struct UniqueKeys;

impl<'de> Deserialize<'de> for UniqueKeys {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct UniqueVisitor;
        impl<'de> Visitor<'de> for UniqueVisitor {
            type Value = UniqueKeys;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON value")
            }

            fn visit_bool<E>(self, _: bool) -> Result<UniqueKeys, E> {
                Ok(UniqueKeys)
            }

            fn visit_i64<E>(self, _: i64) -> Result<UniqueKeys, E> {
                Ok(UniqueKeys)
            }

            fn visit_u64<E>(self, _: u64) -> Result<UniqueKeys, E> {
                Ok(UniqueKeys)
            }

            fn visit_f64<E>(self, _: f64) -> Result<UniqueKeys, E> {
                Ok(UniqueKeys)
            }

            fn visit_str<E>(self, _: &str) -> Result<UniqueKeys, E> {
                Ok(UniqueKeys)
            }

            fn visit_unit<E>(self) -> Result<UniqueKeys, E> {
                Ok(UniqueKeys)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<UniqueKeys, A::Error> {
                while seq.next_element::<UniqueKeys>()?.is_some() {}
                Ok(UniqueKeys)
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<UniqueKeys, A::Error> {
                let mut seen = std::collections::HashSet::new();
                while let Some(key) = map.next_key::<String>()? {
                    if !seen.insert(key) {
                        map.next_value::<IgnoredAny>()?;
                        return Err(de::Error::custom("a repeated key"));
                    }
                    map.next_value::<UniqueKeys>()?;
                }
                Ok(UniqueKeys)
            }
        }
        deserializer.deserialize_any(UniqueVisitor)
    }
}

/// Whether an entry's raw text may be copied as it is: JSON whose objects repeat no key (the text
/// of a repeated key is not what `JSON.parse` keeps, so the check on the parsed value would not
/// cover it) and whose parsed value is shareable.
fn is_shareable_text(text: &str) -> bool {
    serde_json::from_str::<UniqueKeys>(text).is_ok()
        && serde_json::from_str::<Value>(text).is_ok_and(|value| is_shareable_entry(&value))
}

fn pairs_of(text: &str) -> Vec<(String, Box<RawValue>)> {
    serde_json::from_str::<Pairs>(text).map_or_else(|_| Vec::new(), |pairs| pairs.0)
}

fn key_json(key: &str) -> String {
    serde_json::to_string(key).unwrap_or_else(|_| "\"\"".to_owned())
}

/// The `mcpServers` table of an owner object as JSON text: shareable entries verbatim, the others `null`.
fn servers_json(owner: &str) -> String {
    let servers = pairs_of(owner)
        .into_iter()
        .find(|(key, _)| key == "mcpServers")
        .map_or_else(Vec::new, |(_, table)| pairs_of(table.get()));
    let members: Vec<String> = servers
        .iter()
        .map(|(name, entry)| {
            let body = if is_shareable_text(entry.get()) {
                minify_json(entry.get())
            } else {
                "null".to_owned()
            };
            format!("{}:{body}", key_json(name))
        })
        .collect();
    format!("{{{}}}", members.join(","))
}

/// The replica of a Claude config: `{"mcpServers":{…},"projects":{path:{"mcpServers":{…}}}}`, or
/// `None` when the text is not JSON (Node reads that as a config that defines no server).
#[must_use]
pub fn sanitize_config(text: &str) -> Option<String> {
    serde_json::from_str::<Value>(text).ok()?;
    let top = pairs_of(text);
    let servers = servers_json(text);
    let projects: Vec<String> = top
        .iter()
        .find(|(key, _)| key == "projects")
        .map_or_else(Vec::new, |(_, table)| pairs_of(table.get()))
        .iter()
        .map(|(path, entry)| {
            format!(
                "{}:{{\"mcpServers\":{}}}",
                key_json(path),
                servers_json(entry.get())
            )
        })
        .collect();
    Some(format!(
        "{{\"mcpServers\":{},\"projects\":{{{}}}}}",
        servers,
        projects.join(",")
    ))
}
