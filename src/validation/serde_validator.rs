//! Validation by deserializing into a Rust type.

use std::fmt;
use std::marker::PhantomData;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::issue_path::IssuePath;
use super::{Validation, Validator};
use crate::Issue;

/// Code of every issue reported by [`SerdeValidator`].
///
/// Unlike the JSON Schema validator, serde does not expose a machine-readable error kind, so
/// every failure carries this single code; the cause is in the message.
pub const SERDE_INVALID: &str = "SERDE_INVALID";

/// Validates a document by deserializing it into `T`.
///
/// On success the data is `T` serialized back with [`serde_json::to_value`], so serde defaults
/// (`#[serde(default)]`), renames and skipped fields are reflected in the document the pipeline
/// continues with. Serde ignores unknown fields by default, so they are dropped from the
/// returned data unless `T` keeps them (for example with `#[serde(flatten)]` into a map); use
/// `#[serde(deny_unknown_fields)]` to reject them instead.
///
/// # Fail-fast
///
/// Serde stops at the first problem, so an invalid document yields **exactly one**
/// [`Issue`], with code [`SERDE_INVALID`], the serde message, and the path where
/// deserialization stopped (`items[0].sub.flag`; empty for the whole document or for a
/// missing field, which serde reports on its parent). To get every error at once use
/// `JsonSchemaValidator` (feature `jsonschema`).
///
/// # Examples
///
/// ```
/// use serde::{Deserialize, Serialize};
/// use serde_json::json;
/// use versioned_json::Validator;
/// use versioned_json::validation::SerdeValidator;
///
/// #[derive(Serialize, Deserialize)]
/// struct Doc {
///     title: String,
///     #[serde(default)]
///     tags: Vec<String>,
/// }
///
/// let validator = SerdeValidator::<Doc>::new();
///
/// let ok = validator.validate(&json!({ "title": "a" }));
/// assert_eq!(ok.result, Ok(json!({ "title": "a", "tags": [] })));
///
/// let errors = validator.validate(&json!({ "title": 1 })).result.unwrap_err();
/// assert_eq!(errors[0].code, "SERDE_INVALID");
/// assert_eq!(errors[0].path, "title");
/// ```
pub struct SerdeValidator<T> {
    // `fn() -> T` keeps the validator `Send + Sync` whatever `T` is.
    marker: PhantomData<fn() -> T>,
}

impl<T> SerdeValidator<T> {
    /// Creates a validator for `T`.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            marker: PhantomData,
        }
    }
}

impl<T> Default for SerdeValidator<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Clone for SerdeValidator<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for SerdeValidator<T> {}

impl<T> fmt::Debug for SerdeValidator<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SerdeValidator")
            .field("type", &std::any::type_name::<T>())
            .finish()
    }
}

impl<T> Validator for SerdeValidator<T>
where
    T: DeserializeOwned + Serialize,
{
    fn validate(&self, input: &Value) -> Validation {
        let parsed: T = match serde_path_to_error::deserialize(input) {
            Ok(parsed) => parsed,
            Err(error) => {
                return Validation::invalid(vec![
                    Issue::error(SERDE_INVALID, error.inner().to_string())
                        .with_path(render_path(error.path())),
                ]);
            }
        };
        match serde_json::to_value(&parsed) {
            Ok(data) => Validation::valid(data),
            Err(error) => Validation::invalid(vec![Issue::error(
                SERDE_INVALID,
                format!("the validated value could not be serialized back to JSON: {error}"),
            )]),
        }
    }
}

pub(crate) fn render_path(path: &serde_path_to_error::Path) -> String {
    use serde_path_to_error::Segment;

    let mut rendered = IssuePath::new();
    for segment in path {
        match segment {
            Segment::Seq { index } => rendered.push_index(*index),
            Segment::Map { key } => rendered.push_key(key),
            Segment::Enum { variant } => rendered.push_key(variant),
            // The segment is unknown (for example a flattened field): keep the path so far.
            Segment::Unknown => {}
        }
    }
    rendered.into_string()
}
