//! JSON Schema validation through the [`jsonschema`] crate.

use std::fmt;

use jsonschema::paths::LocationSegment;
use serde_json::Value;

use super::issue_path::IssuePath;
use super::{Validation, Validator};
use crate::Issue;

/// Prefix of every issue code reported by [`JsonSchemaValidator`].
///
/// Concrete codes append the failing keyword: `JSONSCHEMA_required`, `JSONSCHEMA_type`,
/// `JSONSCHEMA_minLength`, mirroring the `ZOD_<code>` scheme of the TypeScript library.
pub const JSONSCHEMA_PREFIX: &str = "JSONSCHEMA_";

/// Code used when the failing keyword of a JSON Schema error is not known.
pub const JSONSCHEMA_INVALID: &str = "JSONSCHEMA_INVALID";

/// The schema given to [`JsonSchemaValidator::new`] is not a valid JSON Schema.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid JSON Schema: {message}")]
#[non_exhaustive]
pub struct InvalidSchemaError {
    message: String,
}

impl InvalidSchemaError {
    /// The reason the schema was rejected, as reported by the JSON Schema engine.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.message
    }
}

/// Validates documents against a JSON Schema (draft detected from `$schema`, latest by default).
///
/// Unlike [`SerdeValidator`](super::SerdeValidator), which stops at the first problem, this
/// validator reports **every** error: one [`Issue`] each, with
///
/// - severity error;
/// - code `JSONSCHEMA_<keyword>` (for example `JSONSCHEMA_required`), see [`JSONSCHEMA_PREFIX`];
/// - the engine's message;
/// - `path` in the crate's format (`items[0].sub.flag`; empty for the whole document);
/// - `meta.schemaPath`: the location of the failing keyword in the schema, as a JSON pointer.
///
/// On success the data is the input, unchanged: JSON Schema does not transform documents.
/// Remote `$ref`s are not resolved (the `jsonschema` crate is used without its HTTP features).
///
/// # Examples
///
/// ```
/// use serde_json::json;
/// use versioned_json::Validator;
/// use versioned_json::validation::JsonSchemaValidator;
///
/// # fn main() -> Result<(), versioned_json::validation::InvalidSchemaError> {
/// let validator = JsonSchemaValidator::new(&json!({
///     "type": "object",
///     "required": ["title"],
///     "properties": { "tags": { "type": "array" } },
/// }))?;
///
/// let errors = validator.validate(&json!({ "tags": 1 })).result.unwrap_err();
/// assert_eq!(errors.len(), 2);
/// assert_eq!(errors[0].code, "JSONSCHEMA_required");
/// assert_eq!(errors[1].path, "tags");
/// # Ok(())
/// # }
/// ```
#[derive(Clone)]
pub struct JsonSchemaValidator {
    compiled: jsonschema::Validator,
}

impl JsonSchemaValidator {
    /// Compiles `schema`.
    ///
    /// # Errors
    ///
    /// Returns [`InvalidSchemaError`] when `schema` is not a valid JSON Schema or has a
    /// reference that cannot be resolved.
    pub fn new(schema: &Value) -> Result<Self, InvalidSchemaError> {
        jsonschema::validator_for(schema)
            .map(|compiled| Self { compiled })
            .map_err(|error| InvalidSchemaError {
                message: error.to_string(),
            })
    }
}

impl fmt::Debug for JsonSchemaValidator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JsonSchemaValidator")
            .finish_non_exhaustive()
    }
}

impl Validator for JsonSchemaValidator {
    fn validate(&self, input: &Value) -> Validation {
        let errors: Vec<Issue> = self
            .compiled
            .iter_errors(input)
            .map(|error| to_issue(&error, input))
            .collect();
        if errors.is_empty() {
            Validation::valid(input.clone())
        } else {
            Validation::invalid(errors)
        }
    }
}

fn to_issue(error: &jsonschema::ValidationError<'_>, input: &Value) -> Issue {
    let keyword = error.kind().keyword();
    let code = if keyword.is_empty() {
        JSONSCHEMA_INVALID.to_owned()
    } else {
        format!("{JSONSCHEMA_PREFIX}{keyword}")
    };
    Issue::error(code, error.to_string())
        .with_path(render_path(error.instance_path(), input))
        .with_meta_entry("schemaPath", error.schema_path().as_str())
}

/// Renders the instance location by walking `input`: the engine's segments cannot tell the
/// property `"0"` from the index `0`, but the document can.
fn render_path(location: &jsonschema::paths::Location, input: &Value) -> String {
    let mut rendered = IssuePath::new();
    let mut current = Some(input);
    for segment in location.segments() {
        match (current, segment) {
            (Some(Value::Array(items)), LocationSegment::Index(index)) => {
                rendered.push_index(index);
                current = items.get(index);
            }
            (Some(Value::Object(map)), segment) => {
                let key = segment.to_string();
                current = map.get(&key);
                rendered.push_key(&key);
            }
            (_, LocationSegment::Index(index)) => {
                rendered.push_index(index);
                current = None;
            }
            (_, segment) => {
                rendered.push_key(&segment.to_string());
                current = None;
            }
        }
    }
    rendered.into_string()
}
