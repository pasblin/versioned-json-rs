//! Stable, machine-readable issue and error codes.
//!
//! Codes are part of the public contract and match the TypeScript library
//! `@pasblin/versioned-json`: once published, a code never changes meaning. New codes may be
//! added in minor releases.

/// The document carries no version and no fallback version is configured.
pub const MISSING_VERSION: &str = "MISSING_VERSION";

/// The document declares a version that is not valid or not registered.
pub const UNKNOWN_VERSION: &str = "UNKNOWN_VERSION";

/// The document declares a version newer than the latest supported one.
pub const FUTURE_VERSION: &str = "FUTURE_VERSION";

/// The document declares a version older than the minimum supported one (a retired version).
pub const UNSUPPORTED_LEGACY_VERSION: &str = "UNSUPPORTED_LEGACY_VERSION";

/// The migrations do not form a contiguous chain (raised when the registry is built).
pub const MIGRATION_GAP: &str = "MIGRATION_GAP";

/// A migration step returned an error.
pub const MIGRATION_FAILED: &str = "MIGRATION_FAILED";

/// The output of the migration chain failed validation against the latest schema.
pub const MIGRATION_OUTPUT_INVALID: &str = "MIGRATION_OUTPUT_INVALID";

/// Validation produced errors.
pub const VALIDATION_FAILED: &str = "VALIDATION_FAILED";

/// The registry configuration is invalid (raised when the registry is built).
pub const INVALID_REGISTRY: &str = "INVALID_REGISTRY";

/// A deprecated field is present in the document.
pub const DEPRECATED_FIELD: &str = "DEPRECATED_FIELD";
