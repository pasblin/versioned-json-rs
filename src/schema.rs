//! Per-version schemas: the validator of one version plus the fields deprecated in it.

use std::fmt;

use crate::Version;
use crate::deprecation::DeprecatedField;
use crate::validation::Validator;

/// The description of one document version: its validator and its deprecated fields.
///
/// # Examples
///
/// ```
/// use serde_json::Value;
/// use versioned_json::deprecation::DeprecatedField;
/// use versioned_json::validation::from_fn;
/// use versioned_json::{Schema, Validation};
///
/// let schema = Schema::new(2_u64, from_fn(|doc: &Value| Validation::valid(doc.clone())))
///     .deprecate(DeprecatedField::new("title", 2)?);
/// assert_eq!(*schema.version(), 2);
/// assert_eq!(schema.deprecated().len(), 1);
/// # Ok::<(), versioned_json::deprecation::PathError>(())
/// ```
pub struct Schema<V: Version> {
    version: V,
    validator: Box<dyn Validator>,
    deprecated: Vec<DeprecatedField<V>>,
}

impl<V: Version> Schema<V> {
    /// Creates the schema of `version`, validated by `validator`, with no deprecated fields.
    pub fn new(version: V, validator: impl Validator + 'static) -> Self {
        Self {
            version,
            validator: Box::new(validator),
            deprecated: Vec::new(),
        }
    }

    /// Declares a field deprecated in this version.
    #[must_use]
    pub fn deprecate(mut self, field: DeprecatedField<V>) -> Self {
        self.deprecated.push(field);
        self
    }

    /// The version this schema describes.
    #[must_use]
    pub fn version(&self) -> &V {
        &self.version
    }

    /// The validator of this version.
    #[must_use]
    pub fn validator(&self) -> &dyn Validator {
        self.validator.as_ref()
    }

    /// The fields deprecated in this version, in declaration order.
    #[must_use]
    pub fn deprecated(&self) -> &[DeprecatedField<V>] {
        &self.deprecated
    }
}

impl<V: Version> fmt::Debug for Schema<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Schema")
            .field("version", &self.version)
            .field("deprecated", &self.deprecated)
            .finish_non_exhaustive()
    }
}
