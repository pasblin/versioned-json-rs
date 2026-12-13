//! Migrations between contiguous versions and the migrator that chains them.
//!
//! A [`Migration`] is a pure step that turns a document at version `from` into the same
//! document at the newer version `to`. A [`Migrator`] indexes migrations by their source
//! version and walks the chain between two versions, reporting every applied step as an
//! [`AppliedMigration`].
//!
//! The migrator knows nothing about validation or deprecations; the registry composes those
//! concerns. Backward ("down") migrations are out of scope: the migration pipeline only ever
//! moves documents forward.
//!
//! # Examples
//!
//! ```
//! use serde_json::json;
//! use versioned_json::migration::{Migration, Migrator};
//!
//! let migrator = Migrator::new(vec![
//!     Migration::new(1_u64, 2, |mut doc| {
//!         doc["bar"] = json!("b");
//!         Ok(doc)
//!     }),
//!     Migration::new(2_u64, 3, |mut doc| {
//!         doc["baz"] = json!(true);
//!         Ok(doc)
//!     }),
//! ])?;
//!
//! let migrated = migrator.migrate(json!({ "foo": 7 }), &1, &3)?;
//! assert_eq!(migrated.data, json!({ "foo": 7, "bar": "b", "baz": true }));
//! assert_eq!(migrated.applied.len(), 2);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod migrator;
mod step;

pub use migrator::{MigrateError, Migrated, Migrator};
pub use step::{AppliedMigration, Migration};
