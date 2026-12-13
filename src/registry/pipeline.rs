//! The steps of a registry run. [`Registry::process`] orchestrates them in order.

use std::collections::HashSet;

use serde_json::{Value, json};

use super::{ProcessError, ProcessMeta, Registry};
use crate::deprecation::collect_deprecation_warnings;
use crate::migration::{AppliedMigration, MigrateError};
use crate::{Issue, Schema, Stage, Validation, Version, codes};

impl<V: Version> Registry<V> {
    /// Step 1: detect the version, with the resolver, else the version field, else the assumed
    /// version.
    pub(super) fn read_version(&self, input: &Value) -> Result<V, Box<Issue>> {
        if let Some(resolve) = &self.resolve_version {
            return match resolve(input) {
                Some(raw) => V::from_json(&raw).ok_or_else(|| {
                    Box::new(
                        Issue::error(
                            codes::UNKNOWN_VERSION,
                            format!("resolve_version returned an unsupported value: {raw}."),
                        )
                        .with_meta_entry("rawValue", raw),
                    )
                }),
                None => self.assumed_version_or(|| {
                    Issue::error(
                        codes::MISSING_VERSION,
                        "resolve_version found no version and no assume_version is configured.",
                    )
                }),
            };
        }

        let Some(object) = input.as_object() else {
            return self.assumed_version_or(|| {
                Issue::error(
                    codes::MISSING_VERSION,
                    "Input is not a JSON object; cannot read the version field.",
                )
            });
        };
        let field = self.version_field.as_str();
        let Some(raw) = object.get(field) else {
            return self.assumed_version_or(|| {
                Issue::error(
                    codes::MISSING_VERSION,
                    format!("Missing required version field \"{field}\"."),
                )
                .with_meta_entry("versionField", field)
            });
        };
        V::from_json(raw).ok_or_else(|| {
            Box::new(
                Issue::error(
                    codes::UNKNOWN_VERSION,
                    format!("Field \"{field}\" carries an unsupported value: {raw}."),
                )
                .with_meta_entry("versionField", field)
                .with_meta_entry("rawValue", raw.clone()),
            )
        })
    }

    fn assumed_version_or(&self, missing: impl FnOnce() -> Issue) -> Result<V, Box<Issue>> {
        self.assume_version
            .clone()
            .ok_or_else(|| Box::new(missing()))
    }

    /// Step 2: reject future, retired and unregistered versions; return the source schema.
    pub(super) fn gate_version(&self, detected: &V) -> Result<&Schema<V>, Box<Issue>> {
        let latest = self.latest();
        if detected > latest {
            return Err(Box::new(
                Issue::error(
                    codes::FUTURE_VERSION,
                    format!(
                        "Detected version {detected} is newer than the latest supported version \
                     {latest}."
                    ),
                )
                .with_meta_entry("detectedVersion", detected.to_json())
                .with_meta_entry("latestVersion", latest.to_json()),
            ));
        }
        let min_supported = &self.min_supported_version;
        if detected < min_supported {
            return Err(Box::new(Issue::error(
                codes::UNSUPPORTED_LEGACY_VERSION,
                format!(
                    "Detected version {detected} has been retired; minimum supported version is \
                     {min_supported}."
                ),
            )
            .with_meta_entry("detectedVersion", detected.to_json())
            .with_meta_entry("minSupportedVersion", min_supported.to_json())));
        }
        self.schema(detected).ok_or_else(|| {
            Box::new(
                Issue::error(
                    codes::UNKNOWN_VERSION,
                    format!("Detected version {detected} is not registered."),
                )
                .with_meta_entry("detectedVersion", detected.to_json()),
            )
        })
    }

    /// Walks the deprecations of `schema` on `doc`, stamping `stage` and skipping the concrete
    /// paths in `already_reported`; notifies the deprecation hook of every reported warning.
    pub(super) fn report_deprecations(
        &self,
        schema: &Schema<V>,
        doc: &Value,
        stage: Stage,
        already_reported: &HashSet<String>,
    ) -> Vec<Issue> {
        let found: Vec<Issue> = collect_deprecation_warnings(doc, schema.deprecated())
            .into_iter()
            .filter(|warning| !already_reported.contains(&warning.path))
            .map(|warning| warning.with_stage(stage))
            .collect();
        if let Some(hook) = &self.on_deprecation {
            for issue in &found {
                hook(issue);
            }
        }
        found
    }

    /// The migrated output must declare the latest version, detected like the input's version
    /// (resolver, else version field) but never falling back to the assumed version.
    pub(super) fn check_output_version(&self, output: &Value) -> Result<(), Box<Issue>> {
        let declared = match &self.resolve_version {
            Some(resolve) => resolve(output),
            None => output
                .as_object()
                .and_then(|object| object.get(&self.version_field))
                .cloned(),
        };
        let latest = self.latest();
        if declared.as_ref().and_then(V::from_json).as_ref() == Some(latest) {
            return Ok(());
        }
        let expected = latest.to_json();
        let message = match &declared {
            Some(actual) => format!(
                "Migrated output declares version {actual}; expected latest version {expected}. \
                 The migration chain must set the version."
            ),
            None => format!(
                "Migrated output declares no version; expected latest version {expected}. The \
                 migration chain must set the version."
            ),
        };
        Err(Box::new(
            Issue::error(codes::MIGRATION_OUTPUT_INVALID, message)
                .with_stage(Stage::Migrated)
                .with_meta_entry("expected", expected)
                .with_meta_entry("actual", declared.unwrap_or(Value::Null)),
        ))
    }

    /// Notifies the migration hook of every applied step, in order.
    pub(super) fn report_migrations(&self, applied: &[AppliedMigration<V>]) {
        if let Some(hook) = &self.on_migration {
            for step in applied {
                hook(step);
            }
        }
    }
}

/// Validates `doc` against `schema`, stamping `stage` on every validator issue. Warnings go to
/// `warnings`; the errors are never empty.
pub(super) fn validate_at_stage<V: Version>(
    schema: &Schema<V>,
    doc: &Value,
    stage: Stage,
    warnings: &mut Vec<Issue>,
) -> Result<Value, Vec<Issue>> {
    let Validation {
        result,
        warnings: found,
    } = schema.validator().validate(doc);
    warnings.extend(found.into_iter().map(|issue| issue.with_stage(stage)));
    result.map_err(|errors| {
        let mut errors: Vec<Issue> = errors
            .into_iter()
            .map(|issue| issue.with_stage(stage))
            .collect();
        if errors.is_empty() {
            errors.push(
                Issue::error(
                    codes::VALIDATION_FAILED,
                    "Validator returned ok: false without any issues.",
                )
                .with_stage(stage),
            );
        }
        errors
    })
}

/// Builds the error of a failed latest-schema validation.
///
/// Without migrations the errors stand as they are. After migrations, a lenient run (`raw_input`
/// is the unvalidated input, kept only when `strict_source` is off) first validates the input
/// against its `source` schema: when that fails too, the input is blamed with those source-stage
/// errors and their warnings are appended. Otherwise the migration is blamed with a leading
/// `MIGRATION_OUTPUT_INVALID` issue, and the source validator's warnings are discarded.
pub(super) fn blame_latest_failure<V: Version>(
    source: &Schema<V>,
    raw_input: Option<Value>,
    mut errors: Vec<Issue>,
    mut warnings: Vec<Issue>,
    meta: ProcessMeta<V>,
) -> ProcessError<V> {
    if meta.applied_migrations.is_empty() {
        return ProcessError::new(errors, warnings, meta.into());
    }
    if let Some(raw_input) = raw_input {
        let mut source_warnings = Vec::new();
        if let Err(source_errors) =
            validate_at_stage(source, &raw_input, Stage::Source, &mut source_warnings)
        {
            warnings.extend(source_warnings);
            return ProcessError::new(source_errors, warnings, meta.into());
        }
    }
    errors.insert(
        0,
        migration_output_invalid(
            &meta.detected_version,
            &meta.target_version,
            &meta.applied_migrations,
        ),
    );
    ProcessError::new(errors, warnings, meta.into())
}

/// The issue reported when a migration step fails.
pub(super) fn migration_failure<V: Version>(error: &MigrateError<V>) -> Issue {
    match error {
        MigrateError::Failed { from, to, source } => Issue::error(
            codes::MIGRATION_FAILED,
            format!("Migration from version {from} to {to} failed."),
        )
        .with_meta_entry("from", from.to_json())
        .with_meta_entry("to", to.to_json())
        .with_meta_entry("cause", capped_cause(&source.to_string())),
        // The registry checks the chain when it is built, so gaps and backwards requests
        // cannot happen here; report them instead of panicking.
        other => Issue::error(
            other.code(),
            format!("Internal invariant violated: {other}."),
        ),
    }
}

/// The longest `meta.cause` kept, in characters, so a migration that puts the document in its
/// error message cannot make every failed result unbounded.
const MAX_CAUSE_CHARS: usize = 10_000;

/// `cause` cut to [`MAX_CAUSE_CHARS`] characters, with `…` appended when it was cut.
fn capped_cause(cause: &str) -> String {
    match cause.char_indices().nth(MAX_CAUSE_CHARS) {
        Some((cut, _)) => format!("{}…", cause.get(..cut).unwrap_or(cause)),
        None => cause.to_owned(),
    }
}

/// The summary issue placed before the latest-schema errors of a migrated document.
pub(super) fn migration_output_invalid<V: Version>(
    detected: &V,
    target: &V,
    applied: &[AppliedMigration<V>],
) -> Issue {
    let applied: Vec<Value> = applied
        .iter()
        .map(|step| json!({ "from": step.from.to_json(), "to": step.to.to_json() }))
        .collect();
    Issue::error(
        codes::MIGRATION_OUTPUT_INVALID,
        format!(
            "Migrated output ({detected} → {target}) failed validation against the latest schema; \
             the migration chain must normalize the reported fields — fix the migration, not the \
             input document."
        ),
    )
    .with_stage(Stage::Migrated)
    .with_meta_entry("detectedVersion", detected.to_json())
    .with_meta_entry("targetVersion", target.to_json())
    .with_meta_entry("appliedMigrations", applied)
}
