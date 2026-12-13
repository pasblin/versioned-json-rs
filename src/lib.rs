//! Lifecycle toolkit for versioned JSON documents: version detection, forward migrations, field
//! deprecations, version retirement and pluggable validators.
//!
//! A [`Registry`] reads a JSON document of any supported version, migrates it to the latest one
//! and reports what is wrong or deprecated along the way. Problems are data ([`Issue`]s with
//! stable [`codes`] and paths), never panics.
//!
//! # Quick start
//!
//! ```
//! use serde::{Deserialize, Serialize};
//! use serde_json::{Value, json};
//! use versioned_json::validation::SerdeValidator;
//! use versioned_json::{DeprecatedField, Migration, Registry, Schema};
//!
//! #[derive(Serialize, Deserialize)]
//! struct NoteV1 {
//!     version: u64,
//!     title: String,
//! }
//!
//! #[derive(Serialize, Deserialize)]
//! struct NoteV2 {
//!     version: u64,
//!     title: String,
//!     name: String,
//! }
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let registry = Registry::builder()
//!     .schema(Schema::new(1_u64, SerdeValidator::<NoteV1>::new()))
//!     .schema(
//!         Schema::new(2, SerdeValidator::<NoteV2>::new())
//!             .deprecate(DeprecatedField::new("title", 2)?.with_replacement("name")),
//!     )
//!     .migration(Migration::new(1, 2, |mut doc: Value| {
//!         doc["version"] = json!(2);
//!         doc["name"] = doc["title"].clone();
//!         Ok(doc)
//!     }))
//!     .build()?;
//!
//! let processed = registry.process(json!({ "version": 1, "title": "Hello" }))?;
//! assert_eq!(processed.data["name"], "Hello");
//! assert_eq!(processed.warnings[0].code, "DEPRECATED_FIELD");
//! # Ok(())
//! # }
//! ```
//!
//! # Where to look
//!
//! | Item | Purpose |
//! |---|---|
//! | [`Registry`], [`RegistryBuilder`] | Build once, then [`process`](Registry::process) documents; see the pipeline in [`registry`] |
//! | [`Schema`], [`DeprecatedField`] | One version: its validator and its deprecated fields ([`deprecation`] has the path syntax) |
//! | [`Migration`] | A pure forward step between two versions ([`migration`]) |
//! | [`Validator`], [`Validation`] | Pluggable validation ([`validation`]) |
//! | [`Version`] | Version identifiers and their ordering |
//! | [`Issue`], [`Severity`], [`Stage`], [`codes`] | What the pipeline reports |
//! | [`Processed`], [`ProcessError`] | The outcome of a run |
//! | [`RegistryError`] | A configuration mistake found when the registry is built |
//!
//! # Features
//!
//! None is enabled by default.
//!
//! - `semver`: [`Version`] for `semver::Version`.
//! - `jsonschema`: [`validation::JsonSchemaValidator`], every error reported.
//! - `garde`: [`validation::GardeValidator`], serde structure check plus `garde` rules.
//! - `preserve_order`: keep JSON object keys in document order.
//! - `cli`: the `cli` module, a command-line front end for your own binary (implies
//!   `preserve_order`).
#![cfg_attr(docsrs, feature(doc_cfg))]

#[cfg(feature = "cli")]
#[cfg_attr(docsrs, doc(cfg(feature = "cli")))]
pub mod cli;
pub mod codes;
pub mod deprecation;
mod error;
mod issue;
mod issue_path;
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

// The README examples use the optional adapters, so they only compile with those features on.
#[cfg(all(doctest, feature = "cli", feature = "garde", feature = "jsonschema"))]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
