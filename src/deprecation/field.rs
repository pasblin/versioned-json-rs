//! Declarative description of a deprecated field.

use crate::Version;

use super::path::{DeprecationPath, PathError};

/// A field that is deprecated since some version, with optional removal plan.
///
/// The path is validated when the field is built, so an invalid field cannot exist. Warnings for
/// present fields come from [`collect_deprecation_warnings`](super::collect_deprecation_warnings).
///
/// # Examples
///
/// ```
/// use versioned_json::deprecation::DeprecatedField;
///
/// # fn main() -> Result<(), versioned_json::deprecation::PathError> {
/// let field = DeprecatedField::new("items[*].flag", 4_u64)?
///     .with_planned_removal(6)
///     .with_replacement("items[*].enabled")
///     .with_reason("renamed for clarity");
///
/// assert_eq!(field.path().as_str(), "items[*].flag");
/// assert_eq!(*field.since_version(), 4);
/// assert_eq!(field.planned_removal_version(), Some(&6));
/// assert_eq!(field.replacement(), Some("items[*].enabled"));
/// assert_eq!(field.reason(), Some("renamed for clarity"));
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeprecatedField<V: Version> {
    path: DeprecationPath,
    since_version: V,
    planned_removal_version: Option<V>,
    replacement: Option<String>,
    reason: Option<String>,
}

impl<V: Version> DeprecatedField<V> {
    /// Declares that the field at `path` is deprecated since `since_version`.
    ///
    /// # Errors
    ///
    /// Returns a [`PathError`] when `path` does not fit the
    /// [grammar](crate::deprecation#path-syntax).
    ///
    /// # Examples
    ///
    /// ```
    /// use versioned_json::deprecation::DeprecatedField;
    ///
    /// assert!(DeprecatedField::new("old.name", 2_u64).is_ok());
    /// assert!(DeprecatedField::new("old..name", 2_u64).is_err());
    /// ```
    pub fn new(path: &str, since_version: V) -> Result<Self, PathError> {
        Ok(Self {
            path: DeprecationPath::parse(path)?,
            since_version,
            planned_removal_version: None,
            replacement: None,
            reason: None,
        })
    }

    /// Sets the version in which the field is scheduled to be removed.
    #[must_use]
    pub fn with_planned_removal(mut self, version: V) -> Self {
        self.planned_removal_version = Some(version);
        self
    }

    /// Sets the suggested replacement, such as another field path or a documentation URL.
    #[must_use]
    pub fn with_replacement(mut self, replacement: impl Into<String>) -> Self {
        self.replacement = Some(replacement.into());
        self
    }

    /// Sets the human-readable explanation shown in the warning message.
    #[must_use]
    pub fn with_reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = Some(reason.into());
        self
    }

    /// Path of the deprecated field inside the document.
    #[must_use]
    pub fn path(&self) -> &DeprecationPath {
        &self.path
    }

    /// Version in which the deprecation was introduced.
    #[must_use]
    pub fn since_version(&self) -> &V {
        &self.since_version
    }

    /// Version in which the field is scheduled to be removed, if any.
    #[must_use]
    pub fn planned_removal_version(&self) -> Option<&V> {
        self.planned_removal_version.as_ref()
    }

    /// Suggested replacement, if any.
    #[must_use]
    pub fn replacement(&self) -> Option<&str> {
        self.replacement.as_deref()
    }

    /// Human-readable explanation, if any.
    #[must_use]
    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }
}
