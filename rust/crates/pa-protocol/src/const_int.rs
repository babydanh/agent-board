//! Integer `const` schema values.

use std::fmt;

use serde::de::{self, Deserialize, Deserializer};
use serde::ser::{Serialize, Serializer};

/// A JSON integer that must equal `N` (a schema `const`).
///
/// Serializes as `N`; deserializing any other value fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ConstInt<const N: i64>;

impl<const N: i64> ConstInt<N> {
    /// The only value this type accepts.
    pub const VALUE: i64 = N;
}

impl<const N: i64> fmt::Display for ConstInt<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{N}")
    }
}

impl<const N: i64> Serialize for ConstInt<N> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i64(N)
    }
}

impl<'de, const N: i64> Deserialize<'de> for ConstInt<N> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = i64::deserialize(deserializer)?;
        if value == N {
            Ok(Self)
        } else {
            Err(de::Error::custom(format_args!(
                "expected constant {N}, got {value}"
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ConstInt;

    #[test]
    fn const_int_should_round_trip_its_value() {
        let json = serde_json::to_string(&ConstInt::<4>).unwrap();
        assert_eq!(
            serde_json::from_str::<ConstInt<4>>(&json).unwrap(),
            ConstInt::<4>
        );
    }

    #[test]
    fn const_int_should_reject_other_values() {
        assert!(serde_json::from_str::<ConstInt<4>>("5").is_err());
    }
}
