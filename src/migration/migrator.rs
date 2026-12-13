//! Resolution and execution of migration chains.

use std::collections::BTreeMap;

use serde_json::Value;
use thiserror::Error;

use super::step::{AppliedMigration, Migration};
use crate::{BoxError, RegistryError, Version, codes};

/// Indexes migrations by source version and runs the chain between two versions.
///
/// The migrator is intentionally minimal: it knows nothing about validation or deprecations.
/// It guarantees that every migration moves forward and that no two share a source version, but
/// it does not require the chain to be contiguous: the registry enforces that between the
/// minimum supported and the latest version.
///
/// # Examples
///
/// ```
/// use serde_json::json;
/// use versioned_json::migration::{Migration, Migrator};
///
/// let migrator = Migrator::new(vec![Migration::new(1_u64, 2, Ok)])?;
/// assert!(migrator.has_from(&1));
/// assert!(!migrator.has_from(&2));
/// # Ok::<(), versioned_json::RegistryError>(())
/// ```
#[derive(Debug)]
pub struct Migrator<V: Version> {
    by_from: BTreeMap<V, Migration<V>>,
}

impl<V: Version> Migrator<V> {
    /// Builds a migrator from `migrations`.
    ///
    /// # Errors
    ///
    /// - [`RegistryError::NonForwardMigration`] when a migration does not move to a newer
    ///   version (checked first, so chains can never loop);
    /// - [`RegistryError::DuplicateMigration`] when two migrations start from the same version.
    ///
    /// # Examples
    ///
    /// ```
    /// use versioned_json::RegistryError;
    /// use versioned_json::migration::{Migration, Migrator};
    ///
    /// let err = Migrator::new(vec![Migration::new(2_u64, 1, Ok)]).unwrap_err();
    /// assert!(matches!(err, RegistryError::NonForwardMigration { .. }));
    /// ```
    pub fn new(migrations: Vec<Migration<V>>) -> Result<Self, RegistryError> {
        if let Some(step) = migrations.iter().find(|step| step.to() <= step.from()) {
            return Err(RegistryError::NonForwardMigration {
                from: step.from().to_string(),
                to: step.to().to_string(),
            });
        }
        let mut by_from = BTreeMap::new();
        for step in migrations {
            let from = step.from().clone();
            if by_from.contains_key(&from) {
                return Err(RegistryError::DuplicateMigration {
                    from: from.to_string(),
                });
            }
            by_from.insert(from, step);
        }
        Ok(Self { by_from })
    }

    /// The migration that starts from `version`, if any.
    #[must_use]
    pub fn migration_from(&self, version: &V) -> Option<&Migration<V>> {
        self.by_from.get(version)
    }

    /// Whether a migration starts from `version`.
    #[must_use]
    pub fn has_from(&self, version: &V) -> bool {
        self.by_from.contains_key(version)
    }

    /// Migrates `doc` from version `from` up to version `to`.
    ///
    /// When `from == to` the document is returned unchanged with an empty trace.
    ///
    /// # Errors
    ///
    /// - [`MigrateError::Backwards`] when `from > to`;
    /// - [`MigrateError::Gap`] when no migration starts at an intermediate version, or when a
    ///   migration jumps past `to` without stopping at it;
    /// - [`MigrateError::Failed`] when a step returns an error; the error is its source.
    ///
    /// # Examples
    ///
    /// ```
    /// use serde_json::json;
    /// use versioned_json::migration::{MigrateError, Migration, Migrator};
    ///
    /// let migrator = Migrator::new(vec![Migration::new(1_u64, 2, Ok)])?;
    /// let err = migrator.migrate(json!({}), &1, &3).unwrap_err();
    /// assert_eq!(err.to_string(), "missing migration from version 2 to 3");
    /// # Ok::<(), versioned_json::RegistryError>(())
    /// ```
    pub fn migrate(&self, doc: Value, from: &V, to: &V) -> Result<Migrated<V>, MigrateError<V>> {
        if from > to {
            return Err(MigrateError::Backwards {
                from: from.clone(),
                to: to.clone(),
            });
        }
        // Termination: every applied step moves the cursor strictly forward (`new` rejects
        // non-forward migrations) and the cursor never passes `to`, so the loop ends at the
        // target, at a missing step, or at a failing one.
        let mut data = doc;
        let mut cursor = from.clone();
        let mut applied = Vec::new();
        while cursor < *to {
            let Some(step) = self.by_from.get(&cursor) else {
                return Err(MigrateError::Gap {
                    from: cursor,
                    to: to.clone(),
                });
            };
            if step.to() > to {
                // The chain points beyond the target without stopping at it; detect it before
                // running the step, so an overshooting step never runs.
                return Err(MigrateError::Gap {
                    from: step.from().clone(),
                    to: to.clone(),
                });
            }
            data = step.apply(data).map_err(|source| MigrateError::Failed {
                from: step.from().clone(),
                to: step.to().clone(),
                source,
            })?;
            applied.push(AppliedMigration::new(
                step.from().clone(),
                step.to().clone(),
            ));
            cursor = step.to().clone();
        }
        Ok(Migrated { data, applied })
    }
}

/// The result of a successful [`Migrator::migrate`].
///
/// # Examples
///
/// ```
/// use serde_json::json;
/// use versioned_json::migration::Migrator;
///
/// let migrator = Migrator::<u64>::new(Vec::new())?;
/// let migrated = migrator.migrate(json!({ "a": 1 }), &1, &1)?;
/// assert_eq!(migrated.data, json!({ "a": 1 }));
/// assert!(migrated.applied.is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Migrated<V: Version> {
    /// The document at the target version.
    pub data: Value,
    /// The steps that were applied, in order.
    pub applied: Vec<AppliedMigration<V>>,
}

/// Why [`Migrator::migrate`] could not reach the target version.
///
/// # Examples
///
/// ```
/// use versioned_json::codes;
/// use versioned_json::migration::MigrateError;
///
/// let err = MigrateError::Gap { from: 2_u64, to: 4 };
/// assert_eq!(err.to_string(), "missing migration from version 2 to 4");
/// assert_eq!(err.code(), codes::MIGRATION_GAP);
/// ```
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum MigrateError<V: Version> {
    /// A migration step returned an error.
    #[error("migration from version {from} to {to} failed")]
    Failed {
        /// Source version of the failing step.
        from: V,
        /// Target version of the failing step.
        to: V,
        /// The error returned by the step.
        #[source]
        source: BoxError,
    },

    /// No migration continues the chain.
    #[error("missing migration from version {from} to {to}")]
    Gap {
        /// Version the chain cannot leave, or the step that jumped past the target.
        from: V,
        /// The requested target version.
        to: V,
    },

    /// The requested target is older than the starting version.
    #[error("cannot migrate backwards from version {from} to {to}")]
    Backwards {
        /// The starting version.
        from: V,
        /// The older requested target.
        to: V,
    },
}

impl<V: Version> MigrateError<V> {
    /// Stable code of this error: [`codes::MIGRATION_FAILED`] for failed steps,
    /// [`codes::MIGRATION_GAP`] for gaps and [`codes::INVALID_REGISTRY`] for backward requests.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Failed { .. } => codes::MIGRATION_FAILED,
            Self::Gap { .. } => codes::MIGRATION_GAP,
            Self::Backwards { .. } => codes::INVALID_REGISTRY,
        }
    }
}
