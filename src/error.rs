//! Errors raised when a registry is built.

use thiserror::Error;

use crate::codes;
use crate::deprecation::PathError;

/// Boxed error returned by migrations and other user callbacks.
pub type BoxError = Box<dyn std::error::Error + Send + Sync + 'static>;

/// A registry configuration mistake, detected when the registry is built.
///
/// A registry that builds is internally consistent: no document that passes the version checks
/// can hit a missing migration later. Versions are rendered with their [`Display`](std::fmt::Display)
/// implementation.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum RegistryError {
    /// No schema was registered.
    #[error("at least one schema must be registered")]
    NoSchemas,

    /// Two schemas share a version.
    #[error("duplicate schema for version {version}")]
    DuplicateSchema {
        /// The duplicated version.
        version: String,
    },

    /// The latest version has no schema.
    #[error("latest version {version} has no registered schema")]
    LatestNotRegistered {
        /// The configured latest version.
        version: String,
    },

    /// The minimum supported version has no schema.
    #[error("minimum supported version {version} has no registered schema")]
    MinSupportedNotRegistered {
        /// The configured minimum supported version.
        version: String,
    },

    /// The minimum supported version is newer than the latest version.
    #[error(
        "minimum supported version {min_supported} cannot be greater than latest version {latest}"
    )]
    MinSupportedAboveLatest {
        /// The configured minimum supported version.
        min_supported: String,
        /// The configured latest version.
        latest: String,
    },

    /// The assumed version has no schema.
    #[error("assumed version {version} has no registered schema")]
    AssumedVersionNotRegistered {
        /// The configured assumed version.
        version: String,
    },

    /// The assumed version is newer than the latest version.
    #[error("assumed version {assumed} cannot be greater than latest version {latest}")]
    AssumedVersionAboveLatest {
        /// The configured assumed version.
        assumed: String,
        /// The configured latest version.
        latest: String,
    },

    /// Two migrations start from the same version.
    #[error("duplicate migration starting from version {from}")]
    DuplicateMigration {
        /// The shared source version.
        from: String,
    },

    /// A migration does not move to a newer version.
    #[error("migration from version {from} to {to} does not move forward")]
    NonForwardMigration {
        /// Source version of the migration.
        from: String,
        /// Target version of the migration.
        to: String,
    },

    /// A migration starts or ends at a version that has no registered schema.
    #[error(
        "migration from version {from} to {to} uses version {version}, which has no registered schema"
    )]
    MigrationVersionNotRegistered {
        /// Source version of the migration.
        from: String,
        /// Target version of the migration.
        to: String,
        /// The endpoint without a schema.
        version: String,
    },

    /// The migrations do not form a contiguous chain from the minimum supported version to the
    /// latest one.
    #[error("missing migration from version {from} to {to}")]
    MigrationGap {
        /// Version the chain cannot leave.
        from: String,
        /// Version the chain should reach next.
        to: String,
    },

    /// A deprecated field declares an invalid path.
    #[error(transparent)]
    InvalidDeprecationPath(#[from] PathError),
}

impl RegistryError {
    /// Stable code of this error: [`codes::MIGRATION_GAP`] for gaps, [`codes::INVALID_REGISTRY`]
    /// otherwise.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::MigrationGap { .. } => codes::MIGRATION_GAP,
            _ => codes::INVALID_REGISTRY,
        }
    }
}
