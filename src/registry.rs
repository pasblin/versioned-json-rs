//! The registry: the single entry point of a document family.
//!
//! [`Registry::process`] runs the pipeline on a raw document:
//!
//! 1. Detect the version (resolver, else version field, else assumed version) and reject future
//!    (`FUTURE_VERSION`), retired (`UNSUPPORTED_LEGACY_VERSION`) and unregistered
//!    (`UNKNOWN_VERSION`) versions.
//! 2. Report the deprecated fields of the source schema found in the raw input, stamped
//!    [`Stage::Source`], so a field that a migration removes is still reported and a default
//!    filled in by a validator never is.
//! 3. Validate the input against its source schema (strict source, the default); issues are
//!    stamped [`Stage::Source`].
//! 4. Run the migration chain up to the latest version (`MIGRATION_FAILED` when a step fails),
//!    then notify the migration hook once per applied step.
//! 5. When migrations ran, check that the migrated output declares the latest version
//!    (`MIGRATION_OUTPUT_INVALID` otherwise), then report the deprecated fields of the latest
//!    schema found in it, stamped [`Stage::Migrated`] and skipping the paths step 2 reported.
//! 6. Validate the result against the latest schema; issues are stamped [`Stage::Migrated`] when
//!    migrations ran, after a leading `MIGRATION_OUTPUT_INVALID` issue. A strict run of a
//!    latest-version document reuses step 3 instead.
//! 7. When `strict_source` is off and the migrated output fails, validate the raw input against
//!    its source schema: if it fails too, the input is blamed with those source-stage errors.
//!
//! Hooks fire as their events happen, whatever the outcome. Warnings come back in the order they
//! were produced, in every outcome. Problems are returned as data in a [`ProcessError`];
//! `process` never panics.

mod builder;
mod outcome;
mod pipeline;

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use serde::de::DeserializeOwned;
use serde_json::Value;

pub use builder::RegistryBuilder;
pub use outcome::{PartialMeta, ProcessError, ProcessMeta, Processed};

use crate::migration::{AppliedMigration, Migrated, Migrator};
use crate::validation::render_serde_path;
use crate::{Issue, Schema, Stage, Version, codes};
use pipeline::{blame_latest_failure, migration_failure, validate_at_stage};

type VersionResolver = Box<dyn Fn(&Value) -> Option<Value> + Send + Sync>;
type MigrationHook<V> = Box<dyn Fn(&AppliedMigration<V>) + Send + Sync>;
type DeprecationHook = Box<dyn Fn(&Issue) + Send + Sync>;

/// Detects, validates, migrates and reports deprecations for one family of versioned JSON
/// documents.
///
/// A registry is immutable once built, and `Send + Sync`: build it once and share it.
///
/// # Examples
///
/// ```
/// use serde_json::{Value, json};
/// use versioned_json::deprecation::DeprecatedField;
/// use versioned_json::validation::from_fn;
/// use versioned_json::{Migration, Registry, Schema, Validation};
///
/// let accept = || from_fn(|doc: &Value| Validation::valid(doc.clone()));
/// let registry = Registry::builder()
///     .schema(Schema::new(1_u64, accept()))
///     .schema(Schema::new(2, accept()).deprecate(DeprecatedField::new("title", 2)?))
///     .migration(Migration::new(1, 2, |mut doc: Value| {
///         doc["version"] = json!(2);
///         doc["tags"] = json!([]);
///         Ok(doc)
///     }))
///     .build()?;
///
/// let processed = registry.process(json!({ "version": 1, "title": "Hello" })).unwrap();
/// assert_eq!(processed.data, json!({ "version": 2, "title": "Hello", "tags": [] }));
/// assert_eq!(processed.warnings[0].code, "DEPRECATED_FIELD");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct Registry<V: Version> {
    latest_schema: Schema<V>,
    other_schemas: BTreeMap<V, Schema<V>>,
    migrator: Migrator<V>,
    min_supported_version: V,
    assume_version: Option<V>,
    version_field: String,
    strict_source: bool,
    resolve_version: Option<VersionResolver>,
    on_migration: Option<MigrationHook<V>>,
    on_deprecation: Option<DeprecationHook>,
}

impl<V: Version> Registry<V> {
    /// Starts building a registry.
    pub fn builder() -> RegistryBuilder<V> {
        RegistryBuilder::new()
    }

    /// The latest version: every document is migrated to it.
    #[must_use]
    pub fn latest(&self) -> &V {
        self.latest_schema.version()
    }

    /// The oldest version still accepted.
    #[must_use]
    pub fn min_supported_version(&self) -> &V {
        &self.min_supported_version
    }

    /// The top-level field read to detect the version (unless a resolver is set).
    #[must_use]
    pub fn version_field(&self) -> &str {
        &self.version_field
    }

    /// The schema registered for `version`.
    #[must_use]
    pub fn schema(&self, version: &V) -> Option<&Schema<V>> {
        if version == self.latest() {
            Some(&self.latest_schema)
        } else {
            self.other_schemas.get(version)
        }
    }

    /// Runs the pipeline on `input`: detect the version, check it, report deprecations,
    /// validate, migrate to the latest version and check the result (see the
    /// [module documentation](self) for the steps).
    ///
    /// # Errors
    ///
    /// Returns a [`ProcessError`] with the blocking issues (never empty), the warnings collected
    /// so far and partial metadata when the version is missing, unknown, newer than the latest
    /// or retired, when validation fails, when a migration step fails, or when the migrated
    /// output does not declare the latest version.
    pub fn process(&self, input: Value) -> Result<Processed<V>, ProcessError<V>> {
        let detected = self
            .read_version(&input)
            .map_err(|issue| ProcessError::new(vec![*issue], Vec::new(), PartialMeta::default()))?;
        let source = self.gate_version(&detected).map_err(|issue| {
            let meta = PartialMeta {
                detected_version: Some(detected.clone()),
                ..PartialMeta::default()
            };
            ProcessError::new(vec![*issue], Vec::new(), meta)
        })?;
        let target = self.latest().clone();
        let source_is_latest = detected == target;

        let source_deprecations =
            self.report_deprecations(source, &input, Stage::Source, &HashSet::new());
        let reported: HashSet<String> = source_deprecations
            .iter()
            .map(|warning| warning.path.clone())
            .collect();
        let mut warnings = source_deprecations;

        // Kept only when a lenient run may later have to blame the input (step 7).
        let raw_input = (!self.strict_source && !source_is_latest).then(|| input.clone());
        let doc = if self.strict_source {
            match validate_at_stage(source, &input, Stage::Source, &mut warnings) {
                Ok(data) => data,
                Err(errors) => {
                    return Err(ProcessError::new(
                        errors,
                        warnings,
                        targeted(detected, target),
                    ));
                }
            }
        } else {
            input
        };

        let Migrated {
            data: migrated,
            applied,
        } = match self.migrator.migrate(doc, &detected, &target) {
            Ok(migrated) => migrated,
            Err(error) => {
                let errors = vec![migration_failure(&error)];
                return Err(ProcessError::new(
                    errors,
                    warnings,
                    targeted(detected, target),
                ));
            }
        };
        self.report_migrations(&applied);
        let migrations_ran = !applied.is_empty();
        let meta = ProcessMeta {
            detected_version: detected,
            target_version: target,
            applied_migrations: applied,
        };

        if migrations_ran {
            if let Err(issue) = self.check_output_version(&migrated) {
                return Err(ProcessError::new(vec![*issue], warnings, meta.into()));
            }
            warnings.extend(self.report_deprecations(
                &self.latest_schema,
                &migrated,
                Stage::Migrated,
                &reported,
            ));
        }

        // A strict run of a latest-version document already validated it against the latest
        // schema; validating it again would only repeat the validator's warnings.
        if self.strict_source && source_is_latest {
            return Ok(Processed {
                data: migrated,
                warnings,
                meta,
            });
        }
        let stage = if migrations_ran {
            Stage::Migrated
        } else {
            Stage::Source
        };
        match validate_at_stage(&self.latest_schema, &migrated, stage, &mut warnings) {
            Ok(data) => Ok(Processed {
                data,
                warnings,
                meta,
            }),
            Err(errors) => Err(blame_latest_failure(
                source, raw_input, errors, warnings, meta,
            )),
        }
    }

    /// Like [`process`](Self::process), then deserializes the document into `T`.
    ///
    /// # Errors
    ///
    /// Returns the [`ProcessError`] of [`process`](Self::process), or one with a single
    /// `VALIDATION_FAILED` issue when the processed document does not deserialize into `T`.
    ///
    /// # Examples
    ///
    /// ```
    /// use serde::Deserialize;
    /// use serde_json::{Value, json};
    /// use versioned_json::validation::from_fn;
    /// use versioned_json::{Registry, Schema, Validation};
    ///
    /// #[derive(Deserialize)]
    /// struct Doc {
    ///     title: String,
    /// }
    ///
    /// let registry = Registry::builder()
    ///     .schema(Schema::new(1_u64, from_fn(|doc: &Value| Validation::valid(doc.clone()))))
    ///     .build()?;
    /// let processed = registry.process_into::<Doc>(json!({ "version": 1, "title": "Hi" })).unwrap();
    /// assert_eq!(processed.data.title, "Hi");
    /// # Ok::<(), versioned_json::RegistryError>(())
    /// ```
    pub fn process_into<T: DeserializeOwned>(
        &self,
        input: Value,
    ) -> Result<Processed<V, T>, ProcessError<V>> {
        let Processed {
            data,
            warnings,
            meta,
        } = self.process(input)?;
        match serde_path_to_error::deserialize::<_, T>(data) {
            Ok(data) => Ok(Processed {
                data,
                warnings,
                meta,
            }),
            Err(error) => {
                let issue = Issue::error(
                    codes::VALIDATION_FAILED,
                    format!(
                        "The processed document does not match the requested type: {}.",
                        error.inner()
                    ),
                )
                .with_path(render_serde_path(error.path()));
                Err(ProcessError::new(vec![issue], warnings, meta.into()))
            }
        }
    }
}

fn targeted<V: Version>(detected: V, target: V) -> PartialMeta<V> {
    PartialMeta {
        detected_version: Some(detected),
        target_version: Some(target),
        applied_migrations: None,
    }
}

impl<V: Version> fmt::Debug for Registry<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Registry")
            .field("latest_schema", &self.latest_schema)
            .field("other_schemas", &self.other_schemas)
            .field("migrator", &self.migrator)
            .field("min_supported_version", &self.min_supported_version)
            .field("assume_version", &self.assume_version)
            .field("version_field", &self.version_field)
            .field("strict_source", &self.strict_source)
            .finish_non_exhaustive()
    }
}
