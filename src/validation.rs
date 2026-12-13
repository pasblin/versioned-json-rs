//! Pluggable validators.
//!
//! A [`Validator`] checks a raw JSON document against the shape of one version and returns a
//! [`Validation`]: the normalized document plus warnings, or errors plus warnings.

mod fn_validator;
#[cfg(feature = "garde")]
mod garde_validator;
mod issue_path;
#[cfg(feature = "jsonschema")]
mod json_schema;
mod serde_validator;

use std::sync::Arc;

use serde_json::Value;

use crate::Issue;

pub use fn_validator::{FnValidator, from_fn};
#[cfg(feature = "garde")]
#[cfg_attr(docsrs, doc(cfg(feature = "garde")))]
pub use garde_validator::{GARDE_INVALID, GardeValidator};
#[cfg(feature = "jsonschema")]
#[cfg_attr(docsrs, doc(cfg(feature = "jsonschema")))]
pub use json_schema::{
    InvalidSchemaError, JSONSCHEMA_INVALID, JSONSCHEMA_PREFIX, JsonSchemaValidator,
};
pub(crate) use serde_validator::render_path as render_serde_path;
pub use serde_validator::{SERDE_INVALID, SerdeValidator};

/// Validates raw JSON documents of one version.
///
/// Validators must be pure: the same input always gives the same result, without side effects.
/// A validator may normalize the document (for example fill in defaults); the registry continues
/// with the data it returns.
///
/// # Examples
///
/// ```
/// use serde_json::Value;
/// use versioned_json::{Issue, Validation, Validator};
///
/// struct RequiresName;
///
/// impl Validator for RequiresName {
///     fn validate(&self, input: &Value) -> Validation {
///         if input.get("name").is_some_and(Value::is_string) {
///             Validation::valid(input.clone())
///         } else {
///             Validation::invalid(vec![
///                 Issue::error("REQUIRED", "Field \"name\" is required.").with_path("name"),
///             ])
///         }
///     }
/// }
///
/// assert!(RequiresName.validate(&serde_json::json!({ "name": "a" })).is_valid());
/// assert!(!RequiresName.validate(&serde_json::json!({})).is_valid());
/// ```
pub trait Validator: Send + Sync {
    /// Validates `input`.
    fn validate(&self, input: &Value) -> Validation;
}

impl<T: Validator + ?Sized> Validator for Box<T> {
    fn validate(&self, input: &Value) -> Validation {
        (**self).validate(input)
    }
}

impl<T: Validator + ?Sized> Validator for Arc<T> {
    fn validate(&self, input: &Value) -> Validation {
        (**self).validate(input)
    }
}

impl<T: Validator + ?Sized> Validator for &T {
    fn validate(&self, input: &Value) -> Validation {
        (**self).validate(input)
    }
}

/// Result of [`Validator::validate`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Validation {
    /// The normalized document, or the errors that make it invalid (expected to be non-empty).
    pub result: Result<Value, Vec<Issue>>,
    /// Non-blocking issues, present on both outcomes.
    pub warnings: Vec<Issue>,
}

impl Validation {
    /// A successful validation that produced `data`.
    #[must_use]
    pub fn valid(data: Value) -> Self {
        Self {
            result: Ok(data),
            warnings: Vec::new(),
        }
    }

    /// A failed validation with the given errors.
    #[must_use]
    pub fn invalid(errors: Vec<Issue>) -> Self {
        Self {
            result: Err(errors),
            warnings: Vec::new(),
        }
    }

    /// Replaces the warnings.
    #[must_use]
    pub fn with_warnings(mut self, warnings: Vec<Issue>) -> Self {
        self.warnings = warnings;
        self
    }

    /// Returns `true` when the document is valid.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.result.is_ok()
    }
}
