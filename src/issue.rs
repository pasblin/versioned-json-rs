//! Issues: the problems the pipeline reports as data instead of panicking.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Severity of an [`Issue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Severity {
    /// Blocks the result: the document is invalid.
    Error,
    /// Does not block the result, for example a deprecated field.
    Warning,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Error => "error",
            Self::Warning => "warning",
        })
    }
}

/// Pipeline stage that produced an [`Issue`]: a validation or a deprecation walk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Stage {
    /// The issue refers to the input document as supplied: the fix belongs in the document (or
    /// in the code that wrote it).
    Source,
    /// The issue refers to the output of the migration chain: the input was accepted, so the
    /// fix belongs in a migration.
    Migrated,
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Source => "source",
            Self::Migrated => "migrated",
        })
    }
}

/// A single problem found by a validator or by the pipeline.
///
/// Issues are data: they are returned inside results so callers can render them. The serialized
/// shape matches the TypeScript library (`severity`, `code`, `message`, `path`, optional `meta`
/// and `stage`).
///
/// # Examples
///
/// ```
/// use versioned_json::{Issue, Severity, codes};
///
/// let issue = Issue::warning(codes::DEPRECATED_FIELD, "Field \"a\" is deprecated.")
///     .with_path("items[0].a")
///     .with_meta_entry("declaredPath", "items[*].a");
/// assert_eq!(issue.severity, Severity::Warning);
/// assert_eq!(issue.to_string(), "warning[DEPRECATED_FIELD] at items[0].a: Field \"a\" is deprecated.");
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Issue {
    /// Whether the issue blocks the result.
    pub severity: Severity,
    /// Stable machine-readable code, such as [`codes::DEPRECATED_FIELD`](crate::codes::DEPRECATED_FIELD).
    pub code: String,
    /// Human-readable message, safe to show in user interfaces and logs.
    pub message: String,
    /// Location of the offending value, such as `items[0].sub.flag`; empty for the whole
    /// document.
    pub path: String,
    /// Optional structured payload for tooling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Map<String, Value>>,
    /// Pipeline stage that produced the issue; set by the registry on validator issues,
    /// deprecation warnings and the output version check, never on version detection issues.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<Stage>,
}

impl Issue {
    /// Creates an issue about the whole document, without metadata or stage.
    pub fn new(severity: Severity, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity,
            code: code.into(),
            message: message.into(),
            path: String::new(),
            meta: None,
            stage: None,
        }
    }

    /// Creates an [`Severity::Error`] issue about the whole document.
    pub fn error(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(Severity::Error, code, message)
    }

    /// Creates a [`Severity::Warning`] issue about the whole document.
    pub fn warning(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(Severity::Warning, code, message)
    }

    /// Sets the location of the offending value.
    #[must_use]
    pub fn with_path(mut self, path: impl Into<String>) -> Self {
        self.path = path.into();
        self
    }

    /// Replaces the metadata.
    #[must_use]
    pub fn with_meta(mut self, meta: Map<String, Value>) -> Self {
        self.meta = Some(meta);
        self
    }

    /// Adds one metadata entry, creating the metadata map if needed.
    #[must_use]
    pub fn with_meta_entry(mut self, key: impl Into<String>, value: impl Into<Value>) -> Self {
        self.meta
            .get_or_insert_with(Map::new)
            .insert(key.into(), value.into());
        self
    }

    /// Sets the validation stage.
    #[must_use]
    pub fn with_stage(mut self, stage: Stage) -> Self {
        self.stage = Some(stage);
        self
    }

    /// Returns `true` for [`Severity::Error`] issues.
    #[must_use]
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}[{}]", self.severity, self.code)?;
        if !self.path.is_empty() {
            write!(f, " at {}", self.path)?;
        }
        write!(f, ": {}", self.message)
    }
}
