//! The front door's token, Host and Origin predicates: a port of
//! `server/src/wsAuth.ts`, one implementation for every gate (the hook and
//! agent routes' Bearer header, the `/ws` and `/terminal/:agentId` privilege
//! verdict, and the same-origin connection check).
//!
//! Scope: pure functions over plain values, no state.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use url::Url;

/// Names of this machine's loopback (`LOOPBACK_HOSTNAMES`).
pub const LOOPBACK_HOSTNAMES: [&str; 3] = ["127.0.0.1", "localhost", "::1"];
/// Bind targets that are not addresses (`WILDCARD_HOSTNAMES`).
pub const WILDCARD_HOSTNAMES: [&str; 2] = ["0.0.0.0", "::"];

/// Constant-time byte comparison, length-guarded (the length is not secret),
/// as `timingSafeStringEqual`.
#[must_use]
pub fn timing_safe_eq(actual: &[u8], expected: &[u8]) -> bool {
    if actual.len() != expected.len() {
        return false;
    }
    let diff = actual
        .iter()
        .zip(expected)
        .fold(0_u8, |acc, (a, b)| acc | (a ^ b));
    std::hint::black_box(diff) == 0
}

/// `Authorization: Bearer <token>` check for the HTTP routes.
#[must_use]
pub fn bearer_token_valid(authorization: Option<&str>, expected: &str) -> bool {
    let wanted = format!("Bearer {expected}");
    timing_safe_eq(authorization.unwrap_or("").as_bytes(), wanted.as_bytes())
}

/// Whether a handshake url carries the board token in its first `token`
/// query parameter (`standaloneTokenValid`). An empty configured token never
/// privileges anything.
#[must_use]
pub fn standalone_token_valid(url: Option<&str>, expected: &str) -> bool {
    if expected.is_empty() {
        return false;
    }
    token_query(url.unwrap_or(""))
        .is_some_and(|provided| timing_safe_eq(provided.as_bytes(), expected.as_bytes()))
}

/// `new URL(url, 'http://localhost').searchParams.get('token') ?? ''`; `None`
/// when the url does not parse.
fn token_query(raw: &str) -> Option<String> {
    let base = Url::parse("http://localhost").ok()?;
    let parsed = base.join(raw).ok()?;
    let token = parsed
        .query_pairs()
        .find(|(key, _)| key == "token")
        .map(|(_, value)| value.into_owned());
    Some(token.unwrap_or_default())
}

/// Standalone CONNECTION gate (`isAllowedWebSocketOrigin`): a missing or empty
/// Origin connects; otherwise the Origin's `host` (hostname plus a
/// non-default port) must equal the request's Host header verbatim.
#[must_use]
pub fn is_allowed_ws_origin(origin: Option<&str>, host: Option<&str>) -> bool {
    match origin {
        None | Some("") => true,
        Some(origin) => Url::parse(origin).is_ok_and(|url| host == Some(url_host(&url).as_str())),
    }
}

/// WHATWG `URL.host`.
fn url_host(url: &Url) -> String {
    match (url.host_str(), url.port()) {
        (Some(name), Some(port)) => format!("{name}:{port}"),
        (Some(name), None) => name.to_owned(),
        (None, _) => String::new(),
    }
}

static TOKEN_QUERY: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"([?&]token=)[^&#]*").ok());
static SHARE_PATH: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(/share(?:-ws)?/)[^/?#]+").ok());
static HOST_CHARS: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9.\-:\[\]]+$").ok());

/// Strips the token from a url before it is printed (`redactTokenQuery`):
/// the `token` query value and the secret path segment of share links.
#[must_use]
pub fn redact_token_query(url: &str) -> String {
    let Some((query, share)) = TOKEN_QUERY.as_ref().zip(SHARE_PATH.as_ref()) else {
        return "[redacted]".to_owned();
    };
    let without_query = query.replace_all(url, "${1}[redacted]");
    share
        .replace_all(&without_query, "${1}[redacted]")
        .into_owned()
}

/// Lower-cased hostname of a Host header or a bare host argument, port and
/// IPv6 brackets stripped, or `None` when empty or unparseable
/// (`normalizeHostname`).
#[must_use]
pub fn normalize_hostname(host: Option<&str>) -> Option<String> {
    let host = host.filter(|h| !h.is_empty())?;
    if !HOST_CHARS.as_ref().is_some_and(|re| re.is_match(host)) {
        return None;
    }
    // A bare IPv6 literal has no brackets; URL parsing needs them.
    let bracketed = if !host.starts_with('[') && host.split(':').count() > 2 {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    let url = Url::parse(&format!("http://{bracketed}")).ok()?;
    let name = url.host_str()?;
    let bare = name
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(name);
    (!bare.is_empty()).then(|| bare.to_owned())
}

/// True when a bind host or Host header names this machine's loopback.
#[must_use]
pub fn is_loopback_host(host: Option<&str>) -> bool {
    normalize_hostname(host).is_some_and(|name| LOOPBACK_HOSTNAMES.contains(&name.as_str()))
}

/// Host names a privileged handshake may arrive under: loopback, a specific
/// bind address and every `--allowed-host` (`privilegedHostnames`).
#[must_use]
pub fn privileged_hostnames(bind: &str, allowed: &[String]) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = LOOPBACK_HOSTNAMES.iter().map(|h| (*h).to_owned()).collect();
    for host in std::iter::once(bind).chain(allowed.iter().map(String::as_str)) {
        if let Some(name) = normalize_hostname(Some(host))
            && !WILDCARD_HOSTNAMES.contains(&name.as_str())
        {
            names.insert(name);
        }
    }
    names
}

/// What a standalone handshake proves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandshakeVerdict {
    /// The token, under an allowed Host.
    Privileged,
    /// No or a wrong token.
    BadToken,
    /// The right token under a Host nobody listed (DNS rebinding, an unlisted proxy).
    UntrustedHost,
}

/// The privilege predicate of `/ws` and `/terminal/:agentId`
/// (`standaloneHandshakeVerdict`): token first, so an untokened probe learns
/// nothing about the allowlist.
#[must_use]
pub fn handshake_verdict(
    url: Option<&str>,
    host: Option<&str>,
    token: &str,
    allowed: &BTreeSet<String>,
) -> HandshakeVerdict {
    if !standalone_token_valid(url, token) {
        return HandshakeVerdict::BadToken;
    }
    match normalize_hostname(host) {
        Some(name) if allowed.contains(&name) => HandshakeVerdict::Privileged,
        _ => HandshakeVerdict::UntrustedHost,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(extra: &[&str]) -> BTreeSet<String> {
        let extra: Vec<String> = extra.iter().map(|h| (*h).to_owned()).collect();
        privileged_hostnames("127.0.0.1", &extra)
    }

    #[test]
    fn timing_safe_eq_needs_equal_bytes() {
        assert!(timing_safe_eq(b"abc", b"abc"));
        assert!(!timing_safe_eq(b"abc", b"abd"));
        assert!(!timing_safe_eq(b"abc", b"abcd"));
        assert!(timing_safe_eq(b"", b""));
    }

    #[test]
    fn bearer_needs_the_scheme_and_the_exact_token() {
        assert!(bearer_token_valid(
            Some("Bearer tok-0123456789abcdef"),
            "tok-0123456789abcdef"
        ));
        assert!(!bearer_token_valid(
            Some("tok-0123456789abcdef"),
            "tok-0123456789abcdef"
        ));
        assert!(!bearer_token_valid(
            Some("bearer tok-0123456789abcdef"),
            "tok-0123456789abcdef"
        ));
        assert!(!bearer_token_valid(None, "tok-0123456789abcdef"));
    }

    #[test]
    fn standalone_token_reads_the_first_token_query_parameter() {
        let token = "tok-0123456789abcdef";
        assert!(standalone_token_valid(
            Some("/ws?token=tok-0123456789abcdef"),
            token
        ));
        assert!(standalone_token_valid(
            Some("/ws?a=1&token=tok-0123456789abcdef&token=x"),
            token
        ));
        assert!(standalone_token_valid(
            Some("/ws?token=tok%2D0123456789abcdef"),
            token
        ));
        assert!(!standalone_token_valid(
            Some("/ws?token=x&token=tok-0123456789abcdef"),
            token
        ));
        assert!(!standalone_token_valid(Some("/ws"), token));
        assert!(!standalone_token_valid(None, token));
        // An empty configured token never privileges a tokenless handshake.
        assert!(!standalone_token_valid(Some("/ws?token="), ""));
        assert!(!standalone_token_valid(Some("/ws"), ""));
    }

    #[test]
    fn origin_must_name_the_request_host() {
        assert!(is_allowed_ws_origin(None, Some("127.0.0.1:3197")));
        assert!(is_allowed_ws_origin(Some(""), Some("127.0.0.1:3197")));
        assert!(is_allowed_ws_origin(
            Some("http://127.0.0.1:3197"),
            Some("127.0.0.1:3197")
        ));
        assert!(is_allowed_ws_origin(
            Some("http://LocalHost:3197"),
            Some("localhost:3197")
        ));
        assert!(is_allowed_ws_origin(
            Some("http://[::1]:3197"),
            Some("[::1]:3197")
        ));
        // Default ports are dropped from URL.host, as in Node.
        assert!(is_allowed_ws_origin(
            Some("http://proxy.example:80"),
            Some("proxy.example")
        ));
        assert!(is_allowed_ws_origin(
            Some("https://proxy.example"),
            Some("proxy.example")
        ));
        assert!(!is_allowed_ws_origin(
            Some("http://evil.example"),
            Some("127.0.0.1:3197")
        ));
        assert!(!is_allowed_ws_origin(Some("null"), Some("127.0.0.1:3197")));
        assert!(!is_allowed_ws_origin(
            Some("http://127.0.0.1:1"),
            Some("127.0.0.1:3197")
        ));
        assert!(!is_allowed_ws_origin(Some("http://127.0.0.1:3197"), None));
        // The Host header is compared verbatim (Node compares strings).
        assert!(!is_allowed_ws_origin(
            Some("http://localhost:3197"),
            Some("LOCALHOST:3197")
        ));
    }

    #[test]
    fn normalize_hostname_matches_node() {
        assert_eq!(
            normalize_hostname(Some("[::1]:3100")).as_deref(),
            Some("::1")
        );
        assert_eq!(normalize_hostname(Some("::1")).as_deref(), Some("::1"));
        assert_eq!(
            normalize_hostname(Some("Example.ts.net")).as_deref(),
            Some("example.ts.net")
        );
        assert_eq!(
            normalize_hostname(Some("127.0.0.1:80")).as_deref(),
            Some("127.0.0.1")
        );
        // WHATWG IPv4 forms collapse, as in Node's URL.
        assert_eq!(
            normalize_hostname(Some("127.1")).as_deref(),
            Some("127.0.0.1")
        );
        assert_eq!(normalize_hostname(Some("evil@127.0.0.1")), None);
        assert_eq!(normalize_hostname(Some("127.0.0.1/x")), None);
        assert_eq!(normalize_hostname(Some("")), None);
        assert_eq!(normalize_hostname(None), None);
        assert_eq!(normalize_hostname(Some("host:99999")), None);
    }

    #[test]
    fn privileged_hostnames_drop_wildcards() {
        let names = privileged_hostnames("0.0.0.0", &["Proxy.Example".to_owned(), "::".to_owned()]);
        let expected: BTreeSet<String> = ["127.0.0.1", "localhost", "::1", "proxy.example"]
            .iter()
            .map(|h| (*h).to_owned())
            .collect();
        assert_eq!(names, expected);
        assert!(privileged_hostnames("192.168.1.5", &[]).contains("192.168.1.5"));
    }

    #[test]
    fn verdict_checks_the_token_first_then_the_host() {
        let token = "tok-0123456789abcdef";
        let names = allowed(&["proxy.example"]);
        let url = Some("/ws?token=tok-0123456789abcdef");
        assert_eq!(
            handshake_verdict(url, Some("127.0.0.1:3197"), token, &names),
            HandshakeVerdict::Privileged
        );
        assert_eq!(
            handshake_verdict(url, Some("proxy.example"), token, &names),
            HandshakeVerdict::Privileged
        );
        assert_eq!(
            handshake_verdict(url, Some("evil.example:3197"), token, &names),
            HandshakeVerdict::UntrustedHost
        );
        assert_eq!(
            handshake_verdict(url, None, token, &names),
            HandshakeVerdict::UntrustedHost
        );
        assert_eq!(
            handshake_verdict(Some("/ws?token=no"), Some("evil.example"), token, &names),
            HandshakeVerdict::BadToken
        );
        assert_eq!(
            handshake_verdict(Some("/ws"), Some("127.0.0.1:3197"), token, &names),
            HandshakeVerdict::BadToken
        );
    }

    #[test]
    fn redaction_hides_token_query_and_share_paths() {
        assert_eq!(
            redact_token_query("/ws?token=abc&x=1"),
            "/ws?token=[redacted]&x=1"
        );
        assert_eq!(
            redact_token_query("/terminal/1?a=1&token=abc#f"),
            "/terminal/1?a=1&token=[redacted]#f"
        );
        assert_eq!(
            redact_token_query("http://127.0.0.1:3197/?token=abc"),
            "http://127.0.0.1:3197/?token=[redacted]"
        );
        assert_eq!(
            redact_token_query("/share/abcdefabcdefabcd?x"),
            "/share/[redacted]?x"
        );
        assert_eq!(
            redact_token_query("/share-ws/abcdefabcdefabcd"),
            "/share-ws/[redacted]"
        );
        assert_eq!(redact_token_query("/api/health"), "/api/health");
    }

    #[test]
    fn loopback_hosts() {
        assert!(is_loopback_host(Some("localhost:3197")));
        assert!(is_loopback_host(Some("[::1]")));
        assert!(!is_loopback_host(Some("0.0.0.0")));
    }
}
