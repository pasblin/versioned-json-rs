//! Validation by deserializing into a Rust type and then checking its [`garde`] rules.

use std::fmt;
use std::marker::PhantomData;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{SERDE_INVALID, Validation, Validator, render_serde_path};
use crate::Issue;

/// Code of every issue reported for a failed [`garde`] rule by [`GardeValidator`].
///
/// `garde` 0.22 does not expose which rule failed (its errors carry only a message), so there
/// is no `GARDE_<rule>` family like `JSONSCHEMA_<keyword>`: every rule violation carries this
/// single code and the cause is in the message.
pub const GARDE_INVALID: &str = "GARDE_INVALID";

/// Validates a document by deserializing it into `T` and then running its [`garde`] rules.
///
/// Validation runs in two steps:
///
/// 1. **Structure (serde, fail-fast).** The document is deserialized into `T`, like
///    [`SerdeValidator`](super::SerdeValidator). If that fails, the result is **exactly one**
///    issue with code [`SERDE_INVALID`] and the path where deserialization stopped.
/// 2. **Rules (garde, exhaustive).** The parsed value is validated with
///    [`garde::Validate::validate`]. **Every** entry of garde's report becomes one error
///    [`Issue`] with code [`GARDE_INVALID`], garde's message, and its path rendered in the
///    crate's format (`items[1].name`; empty for the whole document). The order of the issues
///    follows the garde report and is not part of the contract.
///
/// # Path format
///
/// Structural (serde) issues render their path through the crate's shared path formatter, so a
/// key such as `a.b` or `*` appears quoted (`["a.b"]`). Rule violations are different: garde 0.22
/// only exposes the components of its paths through a `#[doc(hidden)]` method (and a serde
/// implementation behind a `garde` feature this crate does not enable), so their path is garde's
/// own [`Display`](std::fmt::Display) rendering. It matches the crate's format for ordinary keys
/// and indices (`items[1].name`, `[0].name` for a top-level sequence) but **does not quote**
/// keys that contain `.`, `[`, `]` or `"`, are empty, are `*` or have surrounding whitespace.
///
/// So this validator reports every rule violation at once, but only after the document
/// deserializes: a type error hides the rule violations until it is fixed.
///
/// On success the data is `T` serialized back with [`serde_json::to_value`], so serde defaults,
/// renames and skipped fields are reflected in the document the pipeline continues with.
///
/// `T::Context` must be [`Default`] (the unit context of a plain `#[derive(garde::Validate)]`
/// qualifies), because the validator has no way to receive a custom context.
///
/// # Examples
///
/// ```
/// use serde::{Deserialize, Serialize};
/// use serde_json::json;
/// use versioned_json::Validator;
/// use versioned_json::validation::GardeValidator;
///
/// #[derive(Deserialize, Serialize, garde::Validate)]
/// struct Signup {
///     #[garde(length(min = 3))]
///     username: String,
///     #[garde(dive)]
///     emails: Vec<Email>,
/// }
///
/// #[derive(Deserialize, Serialize, garde::Validate)]
/// struct Email {
///     #[garde(length(min = 5))]
///     address: String,
/// }
///
/// let validator = GardeValidator::<Signup>::new();
///
/// let ok = validator.validate(&json!({ "username": "ada", "emails": [{ "address": "a@b.cd" }] }));
/// assert!(ok.is_valid());
///
/// // Every rule violation is reported, with a path.
/// let errors = validator
///     .validate(&json!({ "username": "al", "emails": [{ "address": "a@b" }] }))
///     .result
///     .unwrap_err();
/// assert_eq!(errors.len(), 2);
/// assert!(errors.iter().all(|error| error.code == "GARDE_INVALID"));
/// let mut paths: Vec<&str> = errors.iter().map(|error| error.path.as_str()).collect();
/// paths.sort_unstable();
/// assert_eq!(paths, ["emails[0].address", "username"]);
///
/// // A structural failure is a single serde issue.
/// let errors = validator.validate(&json!({ "username": 1 })).result.unwrap_err();
/// assert_eq!(errors.len(), 1);
/// assert_eq!(errors[0].code, "SERDE_INVALID");
/// ```
pub struct GardeValidator<T> {
    // `fn() -> T` keeps the validator `Send + Sync` whatever `T` is.
    marker: PhantomData<fn() -> T>,
}

impl<T> GardeValidator<T> {
    /// Creates a validator for `T`.
    ///
    /// # Examples
    ///
    /// ```
    /// use serde::{Deserialize, Serialize};
    /// use versioned_json::validation::GardeValidator;
    ///
    /// #[derive(Deserialize, Serialize, garde::Validate)]
    /// struct Name(#[garde(length(min = 1))] String);
    ///
    /// let _validator = GardeValidator::<Name>::new();
    /// ```
    #[must_use]
    pub const fn new() -> Self {
        Self {
            marker: PhantomData,
        }
    }
}

impl<T> Default for GardeValidator<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Clone for GardeValidator<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for GardeValidator<T> {}

impl<T> fmt::Debug for GardeValidator<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GardeValidator")
            .field("type", &std::any::type_name::<T>())
            .finish()
    }
}

impl<T> Validator for GardeValidator<T>
where
    T: DeserializeOwned + Serialize + garde::Validate,
    T::Context: Default,
{
    fn validate(&self, input: &Value) -> Validation {
        let parsed: T = match serde_path_to_error::deserialize(input) {
            Ok(parsed) => parsed,
            Err(error) => {
                return Validation::invalid(vec![
                    Issue::error(SERDE_INVALID, error.inner().to_string())
                        .with_path(render_serde_path(error.path())),
                ]);
            }
        };
        if let Err(report) = parsed.validate() {
            let errors: Vec<Issue> = report
                .iter()
                .map(|(path, error)| {
                    // `Path`'s `Display` is garde's only public rendering and has the crate's
                    // shape for ordinary keys (`items[1].name`, `[0].name` for a top-level
                    // sequence) but no quoting; see "Path format" in the type docs.
                    Issue::error(GARDE_INVALID, error.message()).with_path(path.to_string())
                })
                .collect();
            if !errors.is_empty() {
                return Validation::invalid(errors);
            }
        }
        match serde_json::to_value(&parsed) {
            Ok(data) => Validation::valid(data),
            Err(error) => Validation::invalid(vec![Issue::error(
                SERDE_INVALID,
                format!("the validated value could not be serialized back to JSON: {error}"),
            )]),
        }
    }
}
