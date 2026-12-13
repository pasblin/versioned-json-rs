//! A single migration step and its record in a migration trace.

use std::fmt;

use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};
use serde_json::Value;

use crate::{BoxError, Version};

type StepFn = dyn Fn(Value) -> Result<Value, BoxError> + Send + Sync;

/// A pure step from version `from` to the newer version `to`.
///
/// The step receives the document by value, so it can transform it in place, and returns the
/// document at version `to`. Steps must be pure: no I/O, no side effects, no time-dependent
/// behavior. The registry validates the output of the whole chain against the latest schema, so
/// a step must deliver everything its target version requires.
///
/// Only forward steps exist: backward ("down") migrations are out of scope because the
/// migration pipeline never uses them.
///
/// # Examples
///
/// ```
/// use serde_json::json;
/// use versioned_json::migration::Migration;
///
/// let migration = Migration::new(3_u64, 4, |mut doc| {
///     doc["tags"] = json!([]);
///     Ok(doc)
/// });
///
/// assert_eq!((*migration.from(), *migration.to()), (3, 4));
/// assert_eq!(migration.apply(json!({}))?, json!({ "tags": [] }));
/// # Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
/// ```
pub struct Migration<V: Version> {
    from: V,
    to: V,
    up: Box<StepFn>,
}

impl<V: Version> Migration<V> {
    /// Creates a migration from `from` to `to` that runs `up`.
    ///
    /// The direction is checked when the migration is added to a migrator (see
    /// [`Migrator::new`](crate::migration::Migrator::new)), not here.
    #[must_use]
    pub fn new(
        from: V,
        to: V,
        up: impl Fn(Value) -> Result<Value, BoxError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            from,
            to,
            up: Box::new(up),
        }
    }

    /// The version this migration starts from.
    #[must_use]
    pub fn from(&self) -> &V {
        &self.from
    }

    /// The version this migration produces.
    #[must_use]
    pub fn to(&self) -> &V {
        &self.to
    }

    /// Runs the step on `doc`.
    ///
    /// # Errors
    ///
    /// Returns the error of the step, unchanged.
    ///
    /// # Examples
    ///
    /// ```
    /// use serde_json::{Value, json};
    /// use versioned_json::{BoxError, migration::Migration};
    ///
    /// let failing = Migration::new(1_u64, 2, |_doc| Err::<Value, BoxError>("no".into()));
    /// assert_eq!(failing.apply(json!({})).unwrap_err().to_string(), "no");
    /// ```
    pub fn apply(&self, doc: Value) -> Result<Value, BoxError> {
        (self.up)(doc)
    }
}

impl<V: Version> fmt::Debug for Migration<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Migration")
            .field("from", &self.from)
            .field("to", &self.to)
            .finish_non_exhaustive()
    }
}

/// A migration step that was applied, as reported in a migration trace.
///
/// It serializes as `{"from": <version>, "to": <version>}`, rendering each version with
/// [`Version::to_json`].
///
/// # Examples
///
/// ```
/// use serde_json::json;
/// use versioned_json::migration::AppliedMigration;
///
/// let step = AppliedMigration::new(1_u64, 2);
/// assert_eq!(serde_json::to_value(&step)?, json!({ "from": 1, "to": 2 }));
/// # Ok::<(), serde_json::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct AppliedMigration<V: Version> {
    /// The version the step started from.
    pub from: V,
    /// The version the step produced.
    pub to: V,
}

impl<V: Version> AppliedMigration<V> {
    /// Creates the record of a step from `from` to `to`.
    #[must_use]
    pub fn new(from: V, to: V) -> Self {
        Self { from, to }
    }
}

impl<V: Version> Serialize for AppliedMigration<V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("AppliedMigration", 2)?;
        state.serialize_field("from", &self.from.to_json())?;
        state.serialize_field("to", &self.to.to_json())?;
        state.end()
    }
}
