//! Which models the company runs on, from the host OMP's `modelRoles` record: the pure half of
//! `server/src/company/hostModelRoles.ts` (parse and resolve). Running `omp config get modelRoles`
//! stays with the caller; this module never spawns.

use std::collections::BTreeMap;

use pa_protocol::messages::CompanyRole;

/// Company roles, in the order the board shows them (`COMPANY_ROLES`).
pub const COMPANY_ROLES: [CompanyRole; 6] = [
    CompanyRole::Director,
    CompanyRole::Advisor,
    CompanyRole::Worker,
    CompanyRole::Qa,
    CompanyRole::Judge,
    CompanyRole::Chat,
];

/// The host role a company role borrows when the host has nothing more specific.
pub const COMPANY_HOST_DEFAULT_ROLE: &str = "default";

/// Wire name of a company role (`"director"`, …).
#[must_use]
pub fn role_name(role: CompanyRole) -> &'static str {
    match role {
        CompanyRole::Director => "director",
        CompanyRole::Advisor => "advisor",
        CompanyRole::Worker => "worker",
        CompanyRole::Qa => "qa",
        CompanyRole::Judge => "judge",
        CompanyRole::Chat => "chat",
    }
}

/// The host `modelRoles` entry each company role reads first (`COMPANY_HOST_ROLE_BY_ROLE`).
#[must_use]
pub fn host_role_for(role: CompanyRole) -> &'static str {
    match role {
        CompanyRole::Director => "plan",
        CompanyRole::Advisor => "advisor",
        CompanyRole::Worker => "task",
        CompanyRole::Qa | CompanyRole::Judge | CompanyRole::Chat => COMPANY_HOST_DEFAULT_ROLE,
    }
}

/// Fallback model per role (`COMPANY_DEFAULT_MODELS`).
#[must_use]
pub fn default_model(role: CompanyRole) -> &'static str {
    match role {
        CompanyRole::Director => "openai-codex/gpt-6.1-sol",
        _ => "openai-codex/gpt-6-luna",
    }
}

/// Fallback effort per role (`COMPANY_FALLBACK_ROLE_THINKING`).
#[must_use]
pub fn fallback_thinking(role: CompanyRole) -> &'static str {
    match role {
        CompanyRole::Director => "max",
        _ => "xhigh",
    }
}

/// One host role as the company uses it: a bare selector and its optional effort.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostRoleSelector {
    /// Bare `provider/model` id.
    pub model: String,
    /// Effort from an `:effort` suffix; `None` when the selector had none.
    pub thinking: Option<String>,
}

/// What one company role runs on, and where that came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanyRoleModelAssignment {
    /// The company role.
    pub role: CompanyRole,
    /// Bare model id, never with an `:effort` suffix.
    pub model: String,
    /// Effort.
    pub thinking: String,
    /// The host role that answered (own or `default`); `None` for the fallback.
    pub host_role: Option<&'static str>,
    /// False when `thinking` fell back because the host selector had no effort.
    pub thinking_from_host: bool,
}

/// Whether every, some or no role resolved from the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelSource {
    /// Every role from the host.
    Host,
    /// Some roles from the host.
    Mixed,
    /// No role from the host.
    Fallback,
}

/// The board's models (`CompanyModelResolution`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanyModelResolution {
    /// One assignment per role, in [`COMPANY_ROLES`] order.
    pub assignments: Vec<CompanyRoleModelAssignment>,
    /// Provenance of the whole board.
    pub source: ModelSource,
    /// Host roles the company does not map, sorted.
    pub ignored_host_roles: Vec<String>,
    /// Why the fallback is in play; `None` when the host answered every role.
    pub diagnostic: Option<String>,
}

impl CompanyModelResolution {
    /// The assignment of one role.
    #[must_use]
    pub fn assignment(&self, role: CompanyRole) -> Option<&CompanyRoleModelAssignment> {
        self.assignments.iter().find(|a| a.role == role)
    }
}

fn is_js_space(c: char) -> bool {
    c.is_whitespace() || c as u32 == 0xFEFF
}

/// `splitRoleSelector`: the suffix after the last colon is an effort when the first `/` (if
/// any) comes before that colon and the suffix has no `/`. As in Node, a selector with no `/`
/// at all still splits (`indexOf('/')` is -1, which is before the colon).
fn split_role_selector(value: &str) -> Option<HostRoleSelector> {
    let selector = value.trim_matches(is_js_space);
    if selector.is_empty() || selector.chars().any(is_js_space) {
        return None;
    }
    if let Some(colon) = selector.rfind(':')
        && colon > 0
        && selector.find('/').is_none_or(|slash| slash < colon)
    {
        let base = &selector[..colon];
        let effort = &selector[colon + 1..];
        if !base.is_empty() && !effort.is_empty() && !effort.contains('/') {
            return Some(HostRoleSelector {
                model: base.to_owned(),
                thinking: Some(effort.to_owned()),
            });
        }
    }
    Some(HostRoleSelector {
        model: selector.to_owned(),
        thinking: None,
    })
}

/// `parseHostModelRolesPayload`: the `--json` envelope `{key, value, type}` or a bare record.
/// Never fails: unreadable output is an empty record.
#[must_use]
pub fn parse_host_model_roles_payload(stdout: &str) -> BTreeMap<String, HostRoleSelector> {
    let mut parsed = BTreeMap::new();
    let Ok(payload) = serde_json::from_str::<serde_json::Value>(stdout) else {
        return parsed;
    };
    let serde_json::Value::Object(envelope) = &payload else {
        return parsed;
    };
    // JS `typeof value === 'object'` is also true for an array, whose entries are its indexes.
    let entries: Vec<(String, &serde_json::Value)> = match envelope.get("value") {
        Some(serde_json::Value::Object(roles)) => {
            roles.iter().map(|(k, v)| (k.clone(), v)).collect()
        }
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v))
            .collect(),
        _ => envelope.iter().map(|(k, v)| (k.clone(), v)).collect(),
    };
    for (name, value) in entries {
        if matches!(name.as_str(), "key" | "type" | "description") {
            continue;
        }
        let Some(text) = value.as_str() else { continue };
        if let Some(selector) = split_role_selector(text) {
            parsed.insert(name, selector);
        }
    }
    parsed
}

/// `resolveCompanyModelRoles`: each role takes its own host role, else `default`, else the
/// documented fallback; `None` is the offline board.
#[must_use]
pub fn resolve_company_model_roles(
    roles: Option<&BTreeMap<String, HostRoleSelector>>,
) -> CompanyModelResolution {
    let empty = BTreeMap::new();
    let host = roles.unwrap_or(&empty);
    let shared = host.get(COMPANY_HOST_DEFAULT_ROLE);
    let assignments: Vec<CompanyRoleModelAssignment> = COMPANY_ROLES
        .iter()
        .map(|&role| {
            let own_role = host_role_for(role);
            let own = host.get(own_role);
            let selector = own.or(shared);
            CompanyRoleModelAssignment {
                role,
                model: selector.map_or_else(|| default_model(role).to_owned(), |s| s.model.clone()),
                thinking: selector
                    .and_then(|s| s.thinking.clone())
                    .unwrap_or_else(|| fallback_thinking(role).to_owned()),
                host_role: if own.is_some() {
                    Some(own_role)
                } else if shared.is_some() {
                    Some(COMPANY_HOST_DEFAULT_ROLE)
                } else {
                    None
                },
                thinking_from_host: selector.is_some_and(|s| s.thinking.is_some()),
            }
        })
        .collect();
    let from_host = assignments.iter().filter(|a| a.host_role.is_some()).count();
    let source = if from_host == 0 {
        ModelSource::Fallback
    } else if from_host == COMPANY_ROLES.len() {
        ModelSource::Host
    } else {
        ModelSource::Mixed
    };
    let mapped: Vec<&str> = COMPANY_ROLES.iter().map(|&r| host_role_for(r)).collect();
    let ignored_host_roles = host
        .keys()
        .filter(|name| !mapped.contains(&name.as_str()))
        .cloned()
        .collect();
    let diagnostic = match source {
        ModelSource::Fallback => Some(
            "the host OMP exposed no usable model roles; Company is running on its documented fallback models",
        ),
        ModelSource::Mixed => Some(
            "the host OMP resolved only some of the roles Company reads; the rest use the documented fallback",
        ),
        ModelSource::Host => None,
    }
    .map(str::to_owned);
    CompanyModelResolution {
        assignments,
        source,
        ignored_host_roles,
        diagnostic,
    }
}
