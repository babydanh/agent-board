//! Node's `path` functions for the strings the library reports: the same text Node would print for
//! the same input on this platform (`path.join`, `basename`, `extname`, `dirname`).

#[cfg(windows)]
const SEP: char = '\\';
#[cfg(not(windows))]
const SEP: char = '/';

fn is_sep(c: char) -> bool {
    if cfg!(windows) {
        c == '/' || c == '\\'
    } else {
        c == '/'
    }
}

/// The root of `path` (`C:\`, `\\server\share\`, `/`) and the rest, separators already native.
fn split_root(path: &str) -> (String, &str) {
    #[cfg(windows)]
    {
        let bytes = path.as_bytes();
        if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
            let rest = &path[2..];
            return if rest.starts_with(is_sep) {
                (
                    format!("{}:{SEP}", &path[..1]),
                    rest.trim_start_matches(is_sep),
                )
            } else {
                (path[..2].to_owned(), rest)
            };
        }
        if path.starts_with(['/', '\\']) && path[1..].starts_with(['/', '\\']) {
            let mut parts = path[2..].splitn(3, is_sep);
            if let (Some(server), Some(share)) = (parts.next(), parts.next())
                && !server.is_empty()
                && !share.is_empty()
            {
                return (
                    format!("{SEP}{SEP}{server}{SEP}{share}{SEP}"),
                    parts.next().unwrap_or(""),
                );
            }
        }
    }
    if path.starts_with(is_sep) {
        return (SEP.to_string(), path.trim_start_matches(is_sep));
    }
    (String::new(), path)
}

/// `path.normalize`.
fn normalize(path: &str) -> String {
    if path.is_empty() {
        return ".".to_owned();
    }
    let (root, rest) = split_root(path);
    let absolute = root.ends_with(SEP);
    let mut segments: Vec<&str> = Vec::new();
    for segment in rest.split(is_sep) {
        match segment {
            "" | "." => {}
            ".." if segments.last().is_some_and(|last| *last != "..") => {
                segments.pop();
            }
            ".." if absolute => {}
            other => segments.push(other),
        }
    }
    let mut out = root;
    out.push_str(&segments.join(&SEP.to_string()));
    if out.is_empty() {
        out.push('.');
    }
    if !segments.is_empty() && path.ends_with(is_sep) {
        out.push(SEP);
    }
    out
}

/// `path.join(base, ...parts)`.
pub(crate) fn join(base: &str, parts: &[&str]) -> String {
    let mut text = base.to_owned();
    for part in parts.iter().filter(|part| !part.is_empty()) {
        if !text.is_empty() {
            text.push(SEP);
        }
        text.push_str(part);
    }
    normalize(&text)
}

fn last_segment(path: &str, separator: impl Fn(char) -> bool) -> &str {
    let trimmed = path.trim_end_matches(&separator);
    trimmed.rsplit(&separator).next().unwrap_or("")
}

/// `path.basename(path)` of this platform.
pub(crate) fn basename(path: &str) -> String {
    let (_, rest) = split_root(path);
    last_segment(rest, is_sep).to_owned()
}

/// `path.posix.basename(path)`.
pub(crate) fn posix_basename(path: &str) -> String {
    last_segment(path, |c| c == '/').to_owned()
}

/// `path.extname(path)`.
pub(crate) fn extname(path: &str) -> String {
    let base = last_segment(path, is_sep);
    match base.rfind('.') {
        Some(at) if at > 0 && base != ".." => base[at..].to_owned(),
        _ => String::new(),
    }
}

/// `path.dirname(path)`.
pub(crate) fn dirname(path: &str) -> String {
    let (root, rest) = split_root(path);
    let trimmed = rest.trim_end_matches(is_sep);
    match trimmed.rfind(is_sep) {
        Some(at) => format!("{root}{}", &trimmed[..at]),
        None if root.is_empty() => ".".to_owned(),
        None => root,
    }
}
