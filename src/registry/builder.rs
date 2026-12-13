//! Configuration of a registry, checked when it is built.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::Value;

use super::{DeprecationHook, MigrationHook, Registry, VersionResolver};
use crate::migration::{AppliedMigration, Migration, Migrator};
use crate::{Issue, RegistryError, Schema, Version};

/// The default name of the version field.
const DEFAULT_VERSION_FIELD: &str = "version";

/// Builder of a [`Registry`]; see [`Registry::builder`].
#[must_use = "a builder does nothing until `build` is called"]
pub struct RegistryBuilder<V: Version> {
    schemas: Vec<Schema<V>>,
    migrations: Vec<Migration<V>>,
    latest: Option<V>,
    min_supported_version: Option<V>,
    assume_version: Option<V>,
    version_field: String,
    strict_source: bool,
    resolve_version: Option<VersionResolver>,
    on_migration: Option<MigrationHook<V>>,
    on_deprecation: Option<DeprecationHook>,
}

impl<V: Version> Default for RegistryBuilder<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V: Version> RegistryBuilder<V> {
    /// A builder with no schemas, no migrations and the default options.
    pub fn new() -> Self {
        Self {
            schemas: Vec::new(),
            migrations: Vec::new(),
            latest: None,
            min_supported_version: None,
            assume_version: None,
            version_field: DEFAULT_VERSION_FIELD.to_owned(),
            strict_source: true,
            resolve_version: None,
            on_migration: None,
            on_deprecation: None,
        }
    }

    /// Registers the schema of one version. Order is irrelevant; duplicates are rejected.
    pub fn schema(mut self, schema: Schema<V>) -> Self {
        self.schemas.push(schema);
        self
    }

    /// Registers a migration. Order is irrelevant.
    pub fn migration(mut self, migration: Migration<V>) -> Self {
        self.migrations.push(migration);
        self
    }

    /// Sets the latest version, the one every document is migrated to. Defaults to the highest
    /// registered version.
    pub fn latest(mut self, version: V) -> Self {
        self.latest = Some(version);
        self
    }

    /// Sets the oldest version still accepted. Defaults to the lowest registered version.
    ///
    /// Older documents are rejected with `UNSUPPORTED_LEGACY_VERSION`, even if their schemas and
    /// migrations are still registered: this retires a version.
    pub fn min_supported_version(mut self, version: V) -> Self {
        self.min_supported_version = Some(version);
        self
    }

    /// Sets the version assumed for documents without a detectable version. Without it, such
    /// documents are rejected with `MISSING_VERSION`. It must be registered and not newer than
    /// the latest version (checked by [`build`](Self::build)).
    pub fn assume_version(mut self, version: V) -> Self {
        self.assume_version = Some(version);
        self
    }

    /// Sets the top-level field that carries the version. Defaults to `"version"`; ignored when
    /// a resolver is set with [`resolve_version`](Self::resolve_version).
    pub fn version_field(mut self, field: impl Into<String>) -> Self {
        self.version_field = field.into();
        self
    }

    /// Validates documents against their source schema before migrating them. Defaults to
    /// `true`; with `false` only the migrated document is validated, against the latest schema.
    pub fn strict_source(mut self, strict: bool) -> Self {
        self.strict_source = strict;
        self
    }

    /// Locates the raw version value with a custom function, instead of the version field.
    ///
    /// Return `None` when the document carries no version: the assumed version applies, else
    /// the document is rejected with `MISSING_VERSION`. A value that is not a valid version is
    /// rejected with `UNKNOWN_VERSION`. The function must be pure.
    ///
    /// The resolver is also called on the migrated output, which must declare the latest
    /// version, so it has to read the document. A version known only from outside (a file name,
    /// an HTTP header) works as a fallback, such as `read_version(doc).or(external)`, never on
    /// its own: an external-only resolver makes every migrated run fail with
    /// `MIGRATION_OUTPUT_INVALID`.
    ///
    /// # Examples
    ///
    /// ```
    /// use serde_json::{Value, json};
    /// use versioned_json::validation::from_fn;
    /// use versioned_json::{Registry, Schema, Validation};
    ///
    /// let registry = Registry::builder()
    ///     .schema(Schema::new(1_u64, from_fn(|doc: &Value| Validation::valid(doc.clone()))))
    ///     .resolve_version(|doc| doc.pointer("/meta/schemaVersion").cloned())
    ///     .build()?;
    /// let processed = registry.process(json!({ "meta": { "schemaVersion": 1 } })).unwrap();
    /// assert_eq!(processed.meta.detected_version, 1);
    /// # Ok::<(), versioned_json::RegistryError>(())
    /// ```
    pub fn resolve_version(
        mut self,
        resolve: impl Fn(&Value) -> Option<Value> + Send + Sync + 'static,
    ) -> Self {
        self.resolve_version = Some(Box::new(resolve));
        self
    }

    /// Calls `hook` once per applied migration step, in order, as soon as the whole chain
    /// succeeded, even when the migrated output then fails the version check or validation, so
    /// it always matches the applied migrations. It is not called when no migration runs.
    pub fn on_migration(
        mut self,
        hook: impl Fn(&AppliedMigration<V>) + Send + Sync + 'static,
    ) -> Self {
        self.on_migration = Some(Box::new(hook));
        self
    }

    /// Calls `hook` once per reported deprecation warning, as soon as it is found, from both the
    /// source and the latest schema walk, whatever the outcome of the run.
    pub fn on_deprecation(mut self, hook: impl Fn(&Issue) + Send + Sync + 'static) -> Self {
        self.on_deprecation = Some(Box::new(hook));
        self
    }

    /// Checks the configuration and builds the registry.
    ///
    /// # Errors
    ///
    /// Returns a [`RegistryError`] when no schema is registered, two schemas or two migrations
    /// share a version, the latest, minimum supported or assumed version has no schema, the
    /// minimum supported or assumed version is newer than the latest, a migration does not move
    /// forward or starts or ends at a version without a schema, or the migrations do not form a
    /// contiguous chain from the minimum supported version to the latest one. An assumed version
    /// older than the minimum supported version is accepted: it retires unversioned documents.
    pub fn build(self) -> Result<Registry<V>, RegistryError> {
        let mut schemas = BTreeMap::new();
        for schema in self.schemas {
            let version = schema.version().clone();
            if schemas.contains_key(&version) {
                return Err(RegistryError::DuplicateSchema {
                    version: version.to_string(),
                });
            }
            schemas.insert(version, schema);
        }
        let lowest = schemas
            .keys()
            .next()
            .cloned()
            .ok_or(RegistryError::NoSchemas)?;
        let latest = match self.latest {
            Some(latest) => latest,
            None => schemas
                .keys()
                .next_back()
                .cloned()
                .ok_or(RegistryError::NoSchemas)?,
        };
        let latest_schema =
            schemas
                .remove(&latest)
                .ok_or_else(|| RegistryError::LatestNotRegistered {
                    version: latest.to_string(),
                })?;

        let min_supported_version = self.min_supported_version.unwrap_or(lowest);
        if min_supported_version != latest && !schemas.contains_key(&min_supported_version) {
            return Err(RegistryError::MinSupportedNotRegistered {
                version: min_supported_version.to_string(),
            });
        }
        if min_supported_version > latest {
            return Err(RegistryError::MinSupportedAboveLatest {
                min_supported: min_supported_version.to_string(),
                latest: latest.to_string(),
            });
        }

        if let Some(assumed) = &self.assume_version {
            if *assumed != latest && !schemas.contains_key(assumed) {
                return Err(RegistryError::AssumedVersionNotRegistered {
                    version: assumed.to_string(),
                });
            }
            if *assumed > latest {
                return Err(RegistryError::AssumedVersionAboveLatest {
                    assumed: assumed.to_string(),
                    latest: latest.to_string(),
                });
            }
        }

        check_migration_endpoints(&self.migrations, &schemas, &latest)?;
        let migrator = Migrator::new(self.migrations)?;
        check_contiguous_chain(&schemas, &migrator, &min_supported_version, &latest)?;

        Ok(Registry {
            latest_schema,
            other_schemas: schemas,
            migrator,
            min_supported_version,
            assume_version: self.assume_version,
            version_field: self.version_field,
            strict_source: self.strict_source,
            resolve_version: self.resolve_version,
            on_migration: self.on_migration,
            on_deprecation: self.on_deprecation,
        })
    }
}

/// Every registered version from `min_supported` to `latest` must have a migration to the next
/// registered version.
/// Rejects a migration whose source or target version has no registered schema.
fn check_migration_endpoints<V: Version>(
    migrations: &[Migration<V>],
    other_schemas: &BTreeMap<V, Schema<V>>,
    latest: &V,
) -> Result<(), RegistryError> {
    let is_registered = |version: &V| version == latest || other_schemas.contains_key(version);
    for migration in migrations {
        let unregistered = [migration.from(), migration.to()]
            .into_iter()
            .find(|version| !is_registered(version));
        if let Some(version) = unregistered {
            return Err(RegistryError::MigrationVersionNotRegistered {
                from: migration.from().to_string(),
                to: migration.to().to_string(),
                version: version.to_string(),
            });
        }
    }
    Ok(())
}

fn check_contiguous_chain<V: Version>(
    other_schemas: &BTreeMap<V, Schema<V>>,
    migrator: &Migrator<V>,
    min_supported: &V,
    latest: &V,
) -> Result<(), RegistryError> {
    let window: Vec<&V> = other_schemas
        .keys()
        .filter(|version| *version >= min_supported && *version < latest)
        .chain(std::iter::once(latest))
        .collect();
    for pair in window.windows(2) {
        let [from, to] = pair else { continue };
        let reaches_next = migrator
            .migration_from(from)
            .is_some_and(|step| step.to() == *to);
        if !reaches_next {
            return Err(RegistryError::MigrationGap {
                from: from.to_string(),
                to: to.to_string(),
            });
        }
    }
    Ok(())
}

impl<V: Version> fmt::Debug for RegistryBuilder<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RegistryBuilder")
            .field("schemas", &self.schemas)
            .field("migrations", &self.migrations)
            .field("latest", &self.latest)
            .field("min_supported_version", &self.min_supported_version)
            .field("assume_version", &self.assume_version)
            .field("version_field", &self.version_field)
            .field("strict_source", &self.strict_source)
            .finish_non_exhaustive()
    }
}
