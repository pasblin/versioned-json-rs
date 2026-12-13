//! Version identifiers and their ordering.

use std::fmt::{Debug, Display};

use serde_json::Value;

/// A document version identifier.
///
/// Ordering comes from [`Ord`]: the greater version is the newer one. The registry reads the
/// version of every incoming document with [`Version::from_json`] and renders versions back to
/// JSON (for issue and process metadata) with [`Version::to_json`].
///
/// Implementations are provided for:
///
/// - every primitive integer type except the 128-bit ones; `u64` is the recommended choice.
///   They read non-negative integral JSON numbers that fit in the type (`4` and `4.0` both
///   read as `4`);
/// - [`String`], ordered lexicographically by bytes; it reads non-empty JSON strings;
/// - `semver::Version`, with the `semver` feature; it reads JSON strings that parse as semver.
///
/// Implement it for your own type to use any other scheme, such as calendar versions.
///
/// # Examples
///
/// ```
/// use serde_json::json;
/// use versioned_json::Version;
///
/// assert_eq!(u64::from_json(&json!(3)), Some(3));
/// assert_eq!(u64::from_json(&json!("3")), None);
/// assert_eq!(String::from_json(&json!("2024-01")), Some("2024-01".to_owned()));
/// assert_eq!(7_u64.to_json(), json!(7));
/// ```
pub trait Version: Ord + Clone + Debug + Display + Send + Sync + 'static {
    /// Reads a version from a raw JSON value.
    ///
    /// Returns `None` when the value is not a valid version of this type.
    fn from_json(value: &Value) -> Option<Self>;

    /// Renders this version as a JSON value.
    fn to_json(&self) -> Value;
}

/// 2^64, the first `f64` above `u64::MAX`.
const TWO_POW_64: f64 = 18_446_744_073_709_551_616.0;

/// Reads a non-negative integral JSON number, including floats with a zero fraction.
fn json_to_u64(value: &Value) -> Option<u64> {
    let Value::Number(number) = value else {
        return None;
    };
    if let Some(n) = number.as_u64() {
        return Some(n);
    }
    let float = number.as_f64()?;
    if float.fract() != 0.0 || !(0.0..TWO_POW_64).contains(&float) {
        return None;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the value is integral and within 0..2^64"
    )]
    Some(float as u64)
}

macro_rules! impl_integer_version {
    ($($ty:ty),* $(,)?) => {$(
        impl Version for $ty {
            fn from_json(value: &Value) -> Option<Self> {
                json_to_u64(value).and_then(|n| Self::try_from(n).ok())
            }

            fn to_json(&self) -> Value {
                Value::from(*self)
            }
        }
    )*};
}

impl_integer_version!(u8, u16, u32, u64, usize, i8, i16, i32, i64, isize);

impl Version for String {
    fn from_json(value: &Value) -> Option<Self> {
        value.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
    }

    fn to_json(&self) -> Value {
        Value::String(self.clone())
    }
}

#[cfg(feature = "semver")]
impl Version for semver::Version {
    fn from_json(value: &Value) -> Option<Self> {
        value.as_str().and_then(|s| Self::parse(s).ok())
    }

    fn to_json(&self) -> Value {
        Value::String(self.to_string())
    }
}
