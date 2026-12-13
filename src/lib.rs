//! Lifecycle toolkit for versioned JSON documents: version detection, migrations, field
//! deprecations, version retirement and pluggable validators.
#![cfg_attr(docsrs, feature(doc_cfg))]

pub mod codes;
pub mod deprecation;
mod error;
mod issue;
pub mod migration;
pub mod registry;
mod schema;
pub mod validation;
mod version;

pub use deprecation::DeprecatedField;
pub use error::{BoxError, RegistryError};
pub use issue::{Issue, Severity, Stage};
pub use migration::{AppliedMigration, Migration};
pub use registry::{PartialMeta, ProcessError, ProcessMeta, Processed, Registry, RegistryBuilder};
pub use schema::Schema;
pub use validation::{Validation, Validator};
pub use version::Version;
