//! What a registry run returns: the processed document or the issues that stopped it.

use std::fmt;

use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::Value;

use crate::migration::AppliedMigration;
use crate::{Issue, Version, codes};

/// A successfully processed document.
///
/// `T` is the document type: [`Value`] for [`Registry::process`](crate::Registry::process), or
/// the requested type for [`Registry::process_into`](crate::Registry::process_into).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Processed<V: Version, T = Value> {
    /// The validated document at the latest version.
    pub data: T,
    /// Non-blocking issues, such as deprecated fields and validator warnings.
    pub warnings: Vec<Issue>,
    /// Run metadata.
    pub meta: ProcessMeta<V>,
}

/// Metadata of a successful run.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProcessMeta<V: Version> {
    /// The version detected on the input.
    pub detected_version: V,
    /// The version of the schema used for the final validation (the latest version).
    pub target_version: V,
    /// The migrations applied, in order; empty when the input was already at the latest version.
    pub applied_migrations: Vec<AppliedMigration<V>>,
}

/// Metadata of a failed run: only what was known when it stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PartialMeta<V: Version> {
    /// The detected version, unless version detection failed.
    pub detected_version: Option<V>,
    /// The target version, once the detected version passed the version checks.
    pub target_version: Option<V>,
    /// The migrations applied, when the run failed after migrating.
    pub applied_migrations: Option<Vec<AppliedMigration<V>>>,
}

impl<V: Version> Default for PartialMeta<V> {
    fn default() -> Self {
        Self {
            detected_version: None,
            target_version: None,
            applied_migrations: None,
        }
    }
}

impl<V: Version> From<ProcessMeta<V>> for PartialMeta<V> {
    fn from(meta: ProcessMeta<V>) -> Self {
        Self {
            detected_version: Some(meta.detected_version),
            target_version: Some(meta.target_version),
            applied_migrations: Some(meta.applied_migrations),
        }
    }
}

/// The issues that stopped a registry run.
///
/// It implements [`std::error::Error`], so `?` works in functions that return boxed errors.
/// The warnings collected before the failure are kept: a document can be deprecated *and*
/// invalid.
///
/// # Examples
///
/// ```
/// use serde_json::{Value, json};
/// use versioned_json::validation::from_fn;
/// use versioned_json::{Registry, Schema, Validation, codes};
///
/// let registry = Registry::builder()
///     .schema(Schema::new(1_u64, from_fn(|doc: &Value| Validation::valid(doc.clone()))))
///     .build()?;
/// let error = registry.process(json!({ "title": "no version" })).unwrap_err();
/// assert_eq!(error.errors[0].code, codes::MISSING_VERSION);
/// assert_eq!(error.code(), codes::VALIDATION_FAILED);
/// # Ok::<(), versioned_json::RegistryError>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ProcessError<V: Version> {
    /// Blocking issues; never empty.
    pub errors: Vec<Issue>,
    /// Non-blocking issues collected before the failure.
    pub warnings: Vec<Issue>,
    /// What was known about the run when it stopped.
    pub meta: PartialMeta<V>,
}

impl<V: Version> ProcessError<V> {
    pub(super) fn new(errors: Vec<Issue>, warnings: Vec<Issue>, meta: PartialMeta<V>) -> Self {
        Self {
            errors,
            warnings,
            meta,
        }
    }

    /// Stable code of this error: [`codes::VALIDATION_FAILED`].
    #[must_use]
    pub fn code(&self) -> &'static str {
        codes::VALIDATION_FAILED
    }
}

impl<V: Version> fmt::Display for ProcessError<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "validation produced {} error(s)", self.errors.len())?;
        if let Some(first) = self.errors.first() {
            write!(f, "; first: {first}")?;
        }
        Ok(())
    }
}

impl<V: Version> std::error::Error for ProcessError<V> {}

impl<V: Version, T: Serialize> Serialize for Processed<V, T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(3))?;
        map.serialize_entry("data", &self.data)?;
        map.serialize_entry("warnings", &self.warnings)?;
        map.serialize_entry("meta", &self.meta)?;
        map.end()
    }
}

impl<V: Version> Serialize for ProcessMeta<V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(3))?;
        map.serialize_entry("detectedVersion", &self.detected_version.to_json())?;
        map.serialize_entry("targetVersion", &self.target_version.to_json())?;
        map.serialize_entry("appliedMigrations", &self.applied_migrations)?;
        map.end()
    }
}

impl<V: Version> Serialize for PartialMeta<V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        if let Some(version) = &self.detected_version {
            map.serialize_entry("detectedVersion", &version.to_json())?;
        }
        if let Some(version) = &self.target_version {
            map.serialize_entry("targetVersion", &version.to_json())?;
        }
        if let Some(applied) = &self.applied_migrations {
            map.serialize_entry("appliedMigrations", applied)?;
        }
        map.end()
    }
}

impl<V: Version> Serialize for ProcessError<V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(3))?;
        map.serialize_entry("errors", &self.errors)?;
        map.serialize_entry("warnings", &self.warnings)?;
        map.serialize_entry("meta", &self.meta)?;
        map.end()
    }
}
