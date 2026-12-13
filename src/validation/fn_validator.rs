//! Closure adapter: the quickest way to write a [`Validator`].

use std::fmt;

use serde_json::Value;

use super::{Validation, Validator};

/// A [`Validator`] backed by a closure; build it with [`from_fn`].
#[derive(Clone, Copy)]
pub struct FnValidator<F> {
    validate: F,
}

impl<F> fmt::Debug for FnValidator<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FnValidator").finish_non_exhaustive()
    }
}

impl<F> Validator for FnValidator<F>
where
    F: Fn(&Value) -> Validation + Send + Sync,
{
    fn validate(&self, input: &Value) -> Validation {
        (self.validate)(input)
    }
}

/// Wraps a closure into a [`Validator`].
///
/// Useful for hand-written validators and for wrapping any validation engine that has no
/// dedicated adapter. The closure must be pure: the same input always gives the same result.
///
/// # Examples
///
/// ```
/// use serde_json::{Value, json};
/// use versioned_json::validation::from_fn;
/// use versioned_json::{Issue, Validation, Validator};
///
/// let number = from_fn(|input: &Value| {
///     if input.is_number() {
///         Validation::valid(input.clone())
///     } else {
///         Validation::invalid(vec![Issue::error("NOT_A_NUMBER", "expected number")])
///     }
/// });
///
/// assert_eq!(number.validate(&json!(42)).result, Ok(json!(42)));
/// assert!(!number.validate(&json!("nope")).is_valid());
/// ```
#[must_use]
pub fn from_fn<F>(validate: F) -> FnValidator<F>
where
    F: Fn(&Value) -> Validation + Send + Sync,
{
    FnValidator { validate }
}
