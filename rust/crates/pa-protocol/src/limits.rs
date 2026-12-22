//! Size limits from the schema (`maxLength`, `maxItems`, `maximum`, integer `enum`).
//!
//! Serde enforces structure; these limits are checked separately by the generated
//! `validate()` methods so the front door can decide where to enforce them.

use std::fmt;

/// A message field broke a schema limit.
#[derive(Debug, Clone, PartialEq)]
pub struct LimitError {
    /// Schema path of the field, e.g. `ProjectSettingsSetMessage.nodeId`.
    pub path: &'static str,
    /// Which limit was broken.
    pub kind: LimitKind,
}

/// The limit a value broke.
#[derive(Debug, Clone, PartialEq)]
pub enum LimitKind {
    /// String longer than `maxLength` (counted in Unicode scalar values).
    MaxLength {
        /// Schema limit.
        max: usize,
        /// Actual length.
        actual: usize,
    },
    /// Array longer than `maxItems`.
    MaxItems {
        /// Schema limit.
        max: usize,
        /// Actual length.
        actual: usize,
    },
    /// Integer above `maximum`.
    MaximumInt {
        /// Schema limit.
        max: i64,
        /// Actual value.
        actual: i64,
    },
    /// Number above `maximum`.
    Maximum {
        /// Schema limit.
        max: f64,
        /// Actual value.
        actual: f64,
    },
    /// Integer not in the schema `enum`.
    NotInEnum {
        /// Actual value.
        actual: i64,
    },
}

impl fmt::Display for LimitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path;
        match &self.kind {
            LimitKind::MaxLength { max, actual } => {
                write!(f, "{path}: length {actual} exceeds maxLength {max}")
            }
            LimitKind::MaxItems { max, actual } => {
                write!(f, "{path}: {actual} items exceed maxItems {max}")
            }
            LimitKind::MaximumInt { max, actual } => {
                write!(f, "{path}: {actual} exceeds maximum {max}")
            }
            LimitKind::Maximum { max, actual } => {
                write!(f, "{path}: {actual} exceeds maximum {max}")
            }
            LimitKind::NotInEnum { actual } => {
                write!(f, "{path}: {actual} is not an allowed value")
            }
        }
    }
}

impl std::error::Error for LimitError {}

fn fail(path: &'static str, kind: LimitKind) -> Result<(), LimitError> {
    Err(LimitError { path, kind })
}

pub(crate) fn check_max_length(
    path: &'static str,
    value: &str,
    max: usize,
) -> Result<(), LimitError> {
    let actual = value.chars().count();
    if actual > max {
        return fail(path, LimitKind::MaxLength { max, actual });
    }
    Ok(())
}

pub(crate) fn check_max_items(
    path: &'static str,
    actual: usize,
    max: usize,
) -> Result<(), LimitError> {
    if actual > max {
        return fail(path, LimitKind::MaxItems { max, actual });
    }
    Ok(())
}

pub(crate) fn check_max_int(path: &'static str, actual: i64, max: i64) -> Result<(), LimitError> {
    if actual > max {
        return fail(path, LimitKind::MaximumInt { max, actual });
    }
    Ok(())
}

pub(crate) fn check_max_num(path: &'static str, actual: f64, max: f64) -> Result<(), LimitError> {
    if actual > max {
        return fail(path, LimitKind::Maximum { max, actual });
    }
    Ok(())
}

pub(crate) fn check_int_enum(
    path: &'static str,
    actual: i64,
    allowed: &[i64],
) -> Result<(), LimitError> {
    if !allowed.contains(&actual) {
        return fail(path, LimitKind::NotInEnum { actual });
    }
    Ok(())
}

/// `anyOf` semantics: passes when any branch passes, otherwise reports the first failure.
pub(crate) fn any_of<const K: usize>(
    results: [Result<(), LimitError>; K],
) -> Result<(), LimitError> {
    let mut first = None;
    for result in results {
        match result {
            Ok(()) => return Ok(()),
            Err(err) => {
                first.get_or_insert(err);
            }
        }
    }
    first.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_max_length_should_count_chars_not_bytes() {
        assert_eq!(check_max_length("p", "\u{e9}\u{e9}", 2), Ok(()));
    }

    #[test]
    fn any_of_should_pass_when_one_branch_passes() {
        let failed = fail("p", LimitKind::NotInEnum { actual: 1 });
        assert_eq!(any_of([failed, Ok(())]), Ok(()));
    }

    #[test]
    fn any_of_should_report_first_failure_when_all_fail() {
        let first = LimitError {
            path: "a",
            kind: LimitKind::NotInEnum { actual: 1 },
        };
        let second = LimitError {
            path: "b",
            kind: LimitKind::NotInEnum { actual: 2 },
        };
        assert_eq!(any_of([Err(first.clone()), Err(second)]), Err(first));
    }
}
