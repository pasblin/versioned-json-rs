//! Registry construction checks and the `process` pipeline, ported from the TypeScript
//! `createRegistry` tests.
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test fixtures and helpers may panic"
)]

use std::sync::{Arc, Mutex};

use serde::Deserialize;
use serde_json::{Value, json};
use versioned_json::deprecation::DeprecatedField;
use versioned_json::migration::{AppliedMigration, Migration};
use versioned_json::validation::from_fn;
use versioned_json::{
    Issue, ProcessError, Registry, RegistryBuilder, RegistryError, Schema, Stage, Validation, codes,
};

// ---------------------------------------------------------------------------
// Fixtures: a minimal three-version document family.
//   v1 { version, title }
//   v2 { version, title, tags }
//   v3 { version, title, tags, status }   ("title" deprecated since 3)
// ---------------------------------------------------------------------------

fn pass_through(version: u64) -> Schema<u64> {
    Schema::new(
        version,
        from_fn(|input: &Value| Validation::valid(input.clone())),
    )
}

fn rejecting(version: u64, message: &'static str) -> Schema<u64> {
    Schema::new(
        version,
        from_fn(move |_: &Value| Validation::invalid(vec![Issue::error("BAD", message)])),
    )
}

fn warning(version: u64, code: &'static str) -> Schema<u64> {
    Schema::new(
        version,
        from_fn(move |input: &Value| {
            Validation::valid(input.clone())
                .with_warnings(vec![Issue::warning(code, "soft warning")])
        }),
    )
}

fn schema_v3() -> Schema<u64> {
    pass_through(3).deprecate(DeprecatedField::new("title", 3).unwrap())
}

fn m1to2() -> Migration<u64> {
    Migration::new(1, 2, |mut doc: Value| {
        doc["version"] = json!(2);
        doc["tags"] = json!([]);
        Ok(doc)
    })
}

fn m2to3() -> Migration<u64> {
    Migration::new(2, 3, |mut doc: Value| {
        doc["version"] = json!(3);
        doc["status"] = json!("draft");
        Ok(doc)
    })
}

fn builder() -> RegistryBuilder<u64> {
    Registry::builder()
        .schema(pass_through(1))
        .schema(pass_through(2))
        .schema(schema_v3())
        .migration(m1to2())
        .migration(m2to3())
}

fn registry() -> Registry<u64> {
    builder().latest(3).build().unwrap()
}

fn codes_of(issues: &[Issue]) -> Vec<&str> {
    issues.iter().map(|issue| issue.code.as_str()).collect()
}

fn meta_of(issue: &Issue) -> Value {
    Value::Object(issue.meta.clone().unwrap_or_default())
}

fn process_err(registry: &Registry<u64>, input: Value) -> ProcessError<u64> {
    registry.process(input).expect_err("processing should fail")
}

// ---------------------------------------------------------------------------
// Construction checks
// ---------------------------------------------------------------------------

#[test]
fn rejects_an_empty_schema_list() {
    let error = Registry::<u64>::builder().build().unwrap_err();
    assert_eq!(error, RegistryError::NoSchemas);
    assert_eq!(error.code(), codes::INVALID_REGISTRY);
}

#[test]
fn rejects_duplicate_schema_versions() {
    let error = Registry::builder()
        .schema(pass_through(1))
        .schema(pass_through(1))
        .build();
    assert_eq!(
        error.unwrap_err(),
        RegistryError::DuplicateSchema {
            version: "1".to_owned()
        }
    );
}

#[test]
fn rejects_a_latest_version_without_schema() {
    let error = builder().latest(4).build().unwrap_err();
    assert_eq!(
        error,
        RegistryError::LatestNotRegistered {
            version: "4".to_owned()
        }
    );
}

#[test]
fn defaults_latest_to_the_highest_registered_version() {
    let registry = builder().build().unwrap();
    assert_eq!(*registry.latest(), 3);
}

#[test]
fn detects_a_gap_in_the_contiguous_chain() {
    let error = Registry::builder()
        .schema(pass_through(1))
        .schema(pass_through(2))
        .schema(schema_v3())
        .migration(m1to2())
        .build()
        .unwrap_err();
    assert_eq!(
        error,
        RegistryError::MigrationGap {
            from: "2".to_owned(),
            to: "3".to_owned()
        }
    );
    assert_eq!(error.code(), codes::MIGRATION_GAP);
}

#[test]
fn detects_a_broken_chain_when_a_migration_skips_the_next_version() {
    let error = Registry::builder()
        .schema(pass_through(1))
        .schema(pass_through(2))
        .schema(schema_v3())
        .migration(Migration::new(1, 3, Ok))
        .migration(m2to3())
        .build()
        .unwrap_err();
    assert_eq!(
        error,
        RegistryError::MigrationGap {
            from: "1".to_owned(),
            to: "2".to_owned()
        }
    );
}

#[test]
fn accepts_a_registry_without_migrations_when_latest_is_the_minimum() {
    let registry = Registry::builder().schema(schema_v3()).build().unwrap();
    assert_eq!(*registry.latest(), 3);
    assert_eq!(*registry.min_supported_version(), 3);
}

#[test]
fn defaults_the_minimum_supported_version_to_the_smallest_registered_version() {
    assert_eq!(*registry().min_supported_version(), 1);
}

#[test]
fn honours_an_explicit_minimum_supported_version() {
    let registry = Registry::builder()
        .schema(pass_through(1))
        .schema(pass_through(2))
        .schema(schema_v3())
        .migration(m2to3())
        .min_supported_version(2)
        .build()
        .unwrap();
    assert_eq!(*registry.min_supported_version(), 2);
}

#[test]
fn rejects_a_minimum_supported_version_without_schema() {
    let error = builder().min_supported_version(0).build().unwrap_err();
    assert_eq!(
        error,
        RegistryError::MinSupportedNotRegistered {
            version: "0".to_owned()
        }
    );
}

#[test]
fn rejects_a_minimum_supported_version_greater_than_latest() {
    let error = builder()
        .latest(2)
        .min_supported_version(3)
        .build()
        .unwrap_err();
    assert_eq!(
        error,
        RegistryError::MinSupportedAboveLatest {
            min_supported: "3".to_owned(),
            latest: "2".to_owned()
        }
    );
}

#[test]
fn propagates_migrator_construction_errors() {
    let backwards = builder()
        .migration(Migration::new(3, 1, Ok))
        .build()
        .unwrap_err();
    assert_eq!(
        backwards,
        RegistryError::NonForwardMigration {
            from: "3".to_owned(),
            to: "1".to_owned()
        }
    );
    let duplicate = builder().migration(m1to2()).build().unwrap_err();
    assert_eq!(
        duplicate,
        RegistryError::DuplicateMigration {
            from: "1".to_owned()
        }
    );
}

#[test]
fn invalid_deprecation_paths_convert_into_registry_errors() {
    fn build() -> Result<Registry<u64>, RegistryError> {
        Registry::builder()
            .schema(pass_through(1).deprecate(DeprecatedField::new("items[", 1)?))
            .build()
    }
    let error = build().unwrap_err();
    assert!(matches!(error, RegistryError::InvalidDeprecationPath(_)));
    assert_eq!(error.code(), codes::INVALID_REGISTRY);
}

#[test]
fn registries_are_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Registry<u64>>();
    assert_send_sync::<RegistryBuilder<String>>();
}

// ---------------------------------------------------------------------------
// Happy path
// ---------------------------------------------------------------------------

#[test]
fn migrates_a_v1_document_up_to_v3_and_emits_deprecation_warnings() {
    let processed = registry()
        .process(json!({ "version": 1, "title": "t" }))
        .unwrap();

    assert_eq!(
        processed.data,
        json!({ "version": 3, "title": "t", "tags": [], "status": "draft" })
    );
    assert_eq!(processed.meta.detected_version, 1);
    assert_eq!(processed.meta.target_version, 3);
    assert_eq!(
        processed.meta.applied_migrations,
        [AppliedMigration::new(1, 2), AppliedMigration::new(2, 3)]
    );
    assert_eq!(codes_of(&processed.warnings), ["DEPRECATED_FIELD"]);
    assert_eq!(processed.warnings[0].path, "title");
}

#[test]
fn returns_the_document_unchanged_when_it_is_already_at_latest() {
    let input = json!({ "version": 3, "title": "t", "tags": [], "status": "published" });
    let processed = registry().process(input.clone()).unwrap();
    assert_eq!(processed.data, input);
    assert_eq!(processed.meta.applied_migrations, []);
}

#[test]
fn reports_source_schema_deprecations_even_when_a_migration_removes_the_field() {
    let registry = Registry::builder()
        .schema(
            pass_through(1).deprecate(
                DeprecatedField::new("legacy", 1)
                    .unwrap()
                    .with_planned_removal(2)
                    .with_replacement("title"),
            ),
        )
        .schema(pass_through(2))
        .migration(Migration::new(1, 2, |mut doc: Value| {
            if let Some(object) = doc.as_object_mut() {
                object.remove("legacy");
            }
            doc["version"] = json!(2);
            Ok(doc)
        }))
        .build()
        .unwrap();

    let processed = registry
        .process(json!({ "version": 1, "legacy": "x" }))
        .unwrap();
    assert_eq!(processed.data, json!({ "version": 2 }));
    assert_eq!(codes_of(&processed.warnings), ["DEPRECATED_FIELD"]);
    assert_eq!(processed.warnings[0].path, "legacy");
    assert_eq!(processed.warnings[0].stage, Some(Stage::Source));
}

#[test]
fn does_not_emit_deprecations_twice_when_the_source_is_latest() {
    let processed = registry()
        .process(json!({ "version": 3, "title": "t", "tags": [], "status": "draft" }))
        .unwrap();
    assert_eq!(codes_of(&processed.warnings), ["DEPRECATED_FIELD"]);
}

#[test]
fn does_not_emit_validator_warnings_twice_when_the_source_is_latest() {
    let registry = Registry::builder()
        .schema(warning(1, "SOFT"))
        .build()
        .unwrap();
    let processed = registry.process(json!({ "version": 1 })).unwrap();
    assert_eq!(codes_of(&processed.warnings), ["SOFT"]);
    assert_eq!(processed.warnings[0].stage, Some(Stage::Source));
}

#[test]
fn deserializes_the_processed_document_into_a_typed_value() {
    #[derive(Debug, Deserialize, PartialEq)]
    struct DocV3 {
        version: u64,
        title: String,
        tags: Vec<String>,
        status: String,
    }

    let processed = registry()
        .process_into::<DocV3>(json!({ "version": 1, "title": "t" }))
        .unwrap();
    assert_eq!(
        processed.data,
        DocV3 {
            version: 3,
            title: "t".to_owned(),
            tags: vec![],
            status: "draft".to_owned()
        }
    );
    assert_eq!(codes_of(&processed.warnings), ["DEPRECATED_FIELD"]);
}

#[test]
fn reports_a_typed_value_mismatch_as_a_validation_failure() {
    #[derive(Debug, Deserialize)]
    #[allow(dead_code, reason = "only the deserialization outcome matters")]
    struct Wrong {
        tags: Vec<u64>,
    }

    let error =
        registry().process_into::<Wrong>(json!({ "version": 2, "title": "t", "tags": ["a"] }));
    let error = error.unwrap_err();
    assert_eq!(codes_of(&error.errors), [codes::VALIDATION_FAILED]);
    assert_eq!(error.errors[0].path, "tags[0]");
    assert_eq!(codes_of(&error.warnings), ["DEPRECATED_FIELD"]);
    assert_eq!(error.meta.detected_version, Some(2));
}

#[test]
fn serializes_results_with_the_typescript_shape() {
    let processed = registry()
        .process(json!({ "version": 2, "title": "t", "tags": [] }))
        .unwrap();
    let value = serde_json::to_value(&processed).unwrap();
    assert_eq!(
        value["meta"],
        json!({
            "detectedVersion": 2,
            "targetVersion": 3,
            "appliedMigrations": [{ "from": 2, "to": 3 }],
        })
    );
    assert_eq!(value["data"]["status"], json!("draft"));
    assert_eq!(value["warnings"][0]["code"], json!("DEPRECATED_FIELD"));

    let error = process_err(&registry(), json!({ "version": 9 }));
    assert_eq!(
        serde_json::to_value(&error).unwrap()["meta"],
        json!({ "detectedVersion": 9 })
    );
}

// ---------------------------------------------------------------------------
// Error branches
// ---------------------------------------------------------------------------

#[test]
fn errors_on_a_missing_version_field() {
    let error = process_err(&registry(), json!({ "title": "t" }));
    assert_eq!(codes_of(&error.errors), [codes::MISSING_VERSION]);
    assert_eq!(
        error.errors[0].message,
        "Missing required version field \"version\"."
    );
    assert_eq!(
        meta_of(&error.errors[0]),
        json!({ "versionField": "version" })
    );
    assert_eq!(error.meta.detected_version, None);
    assert_eq!(error.errors[0].stage, None);
}

#[test]
fn errors_on_non_object_inputs() {
    for input in [Value::Null, json!([1, 2]), json!("v1"), json!(1)] {
        let error = process_err(&registry(), input);
        assert_eq!(codes_of(&error.errors), [codes::MISSING_VERSION]);
    }
}

#[test]
fn honours_the_assumed_version_when_the_input_is_not_an_object() {
    let registry = builder().assume_version(3).build().unwrap();
    let processed = registry.process(json!("plain")).unwrap();
    assert_eq!(processed.data, json!("plain"));
    assert_eq!(processed.meta.detected_version, 3);
}

#[test]
fn uses_the_assumed_version_when_the_version_is_missing() {
    let registry = builder().assume_version(1).build().unwrap();
    let processed = registry.process(json!({ "title": "t" })).unwrap();
    assert_eq!(processed.meta.detected_version, 1);
    assert_eq!(processed.data["status"], json!("draft"));
}

#[test]
fn reads_the_version_from_a_custom_field() {
    let registry = builder().version_field("schemaVersion").build().unwrap();
    assert_eq!(registry.version_field(), "schemaVersion");
    let error = process_err(&registry, json!({ "version": 1 }));
    assert_eq!(
        meta_of(&error.errors[0]),
        json!({ "versionField": "schemaVersion" })
    );
    let processed = registry
        .process(json!({ "schemaVersion": 3, "title": "t" }))
        .unwrap();
    assert_eq!(processed.meta.detected_version, 3);
}

#[test]
fn errors_on_future_versions() {
    let error = process_err(&registry(), json!({ "version": 9 }));
    assert_eq!(codes_of(&error.errors), [codes::FUTURE_VERSION]);
    assert_eq!(
        error.errors[0].message,
        "Detected version 9 is newer than the latest supported version 3."
    );
    assert_eq!(
        meta_of(&error.errors[0]),
        json!({ "detectedVersion": 9, "latestVersion": 3 })
    );
    assert_eq!(error.meta.detected_version, Some(9));
    assert_eq!(error.meta.target_version, None);
}

#[test]
fn errors_on_retired_versions_when_the_minimum_supported_version_is_raised() {
    let registry = builder().min_supported_version(2).build().unwrap();
    let error = process_err(&registry, json!({ "version": 1, "title": "t" }));
    assert_eq!(codes_of(&error.errors), [codes::UNSUPPORTED_LEGACY_VERSION]);
    assert_eq!(
        error.errors[0].message,
        "Detected version 1 has been retired; minimum supported version is 2."
    );
    assert_eq!(
        meta_of(&error.errors[0]),
        json!({ "detectedVersion": 1, "minSupportedVersion": 2 })
    );
}

#[test]
fn errors_on_non_integer_version_values() {
    let error = process_err(&registry(), json!({ "version": "1" }));
    assert_eq!(codes_of(&error.errors), [codes::UNKNOWN_VERSION]);
    assert_eq!(
        error.errors[0].message,
        "Field \"version\" carries an unsupported value: \"1\"."
    );
    assert_eq!(
        meta_of(&error.errors[0]),
        json!({ "versionField": "version", "rawValue": "1" })
    );
}

#[test]
fn errors_when_an_intermediate_unregistered_version_is_detected() {
    let registry = Registry::builder()
        .schema(pass_through(1))
        .schema(schema_v3())
        .migration(Migration::new(1, 3, Ok))
        .build()
        .unwrap();
    let error = process_err(&registry, json!({ "version": 2 }));
    assert_eq!(codes_of(&error.errors), [codes::UNKNOWN_VERSION]);
    assert_eq!(
        error.errors[0].message,
        "Detected version 2 is not registered."
    );
    assert_eq!(meta_of(&error.errors[0]), json!({ "detectedVersion": 2 }));
}

#[test]
fn errors_when_the_source_schema_rejects_the_input_in_strict_mode() {
    let registry = Registry::builder()
        .schema(rejecting(1, "bad source"))
        .schema(pass_through(2))
        .schema(schema_v3())
        .migration(m1to2())
        .migration(m2to3())
        .build()
        .unwrap();
    let error = process_err(&registry, json!({ "version": 1, "title": "t" }));
    assert_eq!(codes_of(&error.errors), ["BAD"]);
    assert_eq!(error.meta.detected_version, Some(1));
    assert_eq!(error.meta.target_version, Some(3));
    assert_eq!(error.meta.applied_migrations, None);
}

#[test]
fn skips_source_validation_when_strict_source_is_disabled() {
    let registry = Registry::builder()
        .schema(rejecting(1, "bad source"))
        .schema(pass_through(2))
        .schema(schema_v3())
        .migration(m1to2())
        .migration(m2to3())
        .strict_source(false)
        .build()
        .unwrap();
    assert!(
        registry
            .process(json!({ "version": 1, "title": "t" }))
            .is_ok()
    );
}

#[test]
fn errors_when_the_latest_schema_rejects_the_migrated_document() {
    let registry = Registry::builder()
        .schema(pass_through(1))
        .schema(pass_through(2))
        .schema(rejecting(3, "migration under-delivered"))
        .migration(m1to2())
        .migration(m2to3())
        .build()
        .unwrap();
    let error = process_err(&registry, json!({ "version": 1, "title": "t" }));
    assert_eq!(
        codes_of(&error.errors),
        [codes::MIGRATION_OUTPUT_INVALID, "BAD"]
    );
    assert_eq!(
        error.errors[0].message,
        "Migrated output (1 → 3) failed validation against the latest schema; the migration \
         chain must normalize the reported fields — fix the migration, not the input document."
    );
    assert_eq!(
        meta_of(&error.errors[0]),
        json!({
            "detectedVersion": 1,
            "targetVersion": 3,
            "appliedMigrations": [{ "from": 1, "to": 2 }, { "from": 2, "to": 3 }],
        })
    );
    assert_eq!(
        error.meta.applied_migrations.as_deref(),
        Some([AppliedMigration::new(1, 2), AppliedMigration::new(2, 3)].as_slice())
    );
}

#[test]
fn captures_migration_failures_as_errors() {
    let registry = Registry::builder()
        .schema(pass_through(1))
        .schema(pass_through(2))
        .migration(Migration::new(1, 2, |_| Err("boom".into())))
        .build()
        .unwrap();
    let error = process_err(&registry, json!({ "version": 1 }));
    assert_eq!(codes_of(&error.errors), [codes::MIGRATION_FAILED]);
    assert_eq!(
        error.errors[0].message,
        "Migration from version 1 to 2 failed."
    );
    assert_eq!(
        meta_of(&error.errors[0]),
        json!({ "from": 1, "to": 2, "cause": "boom" })
    );
    assert_eq!(error.meta.target_version, Some(2));
}

#[test]
fn caps_a_long_migration_failure_cause() {
    let long_message = "x".repeat(20_000);
    let registry = Registry::builder()
        .schema(pass_through(1))
        .schema(pass_through(2))
        .migration(Migration::new(1, 2, move |_| {
            Err(long_message.clone().into())
        }))
        .build()
        .unwrap();
    let error = process_err(&registry, json!({ "version": 1 }));
    let cause = meta_of(&error.errors[0])["cause"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(cause.chars().count(), 10_001);
    assert_eq!(cause, format!("{}…", "x".repeat(10_000)));
}

fn failure_cause(message: String) -> String {
    let registry = Registry::builder()
        .schema(pass_through(1))
        .schema(pass_through(2))
        .migration(Migration::new(1, 2, move |_| Err(message.clone().into())))
        .build()
        .unwrap();
    let error = process_err(&registry, json!({ "version": 1 }));
    meta_of(&error.errors[0])["cause"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn keeps_a_migration_failure_cause_of_exactly_the_cap() {
    let at_cap = "x".repeat(10_000);
    assert_eq!(failure_cause(at_cap.clone()), at_cap);
}

#[test]
fn caps_a_multibyte_migration_failure_cause_by_characters() {
    let cause = failure_cause("é".repeat(15_000));
    assert_eq!(cause, format!("{}…", "é".repeat(10_000)));
}

#[test]
fn reports_a_validation_failure_even_when_a_validator_returns_no_errors() {
    let registry = Registry::builder()
        .schema(Schema::new(
            1_u64,
            from_fn(|_: &Value| Validation::invalid(Vec::new())),
        ))
        .build()
        .unwrap();
    let error = process_err(&registry, json!({ "version": 1 }));
    assert_eq!(codes_of(&error.errors), [codes::VALIDATION_FAILED]);
    assert_eq!(
        error.errors[0].message,
        "Validator returned ok: false without any issues."
    );
    assert_eq!(error.errors[0].stage, Some(Stage::Source));
}

#[test]
fn process_errors_are_std_errors_with_a_stable_code() {
    fn run(registry: &Registry<u64>) -> Result<Value, Box<dyn std::error::Error>> {
        Ok(registry.process(json!({ "title": "t" }))?.data)
    }
    let error = run(&registry()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "validation produced 1 error(s); first: error[MISSING_VERSION]: Missing required \
         version field \"version\"."
    );
    assert_eq!(
        process_err(&registry(), json!({})).code(),
        codes::VALIDATION_FAILED
    );
}

// ---------------------------------------------------------------------------
// Custom version detection
// ---------------------------------------------------------------------------

#[test]
fn uses_the_resolver_and_ignores_the_version_field() {
    let registry = builder()
        .resolve_version(|doc: &Value| doc.pointer("/meta/schemaVersion").cloned())
        .build()
        .unwrap();
    let processed = registry
        .process(json!({ "version": 1, "meta": { "schemaVersion": 3 }, "title": "t", "tags": [] }))
        .unwrap();
    assert_eq!(processed.meta.detected_version, 3);
}

#[test]
fn falls_back_to_the_assumed_version_when_the_resolver_finds_nothing() {
    let registry = builder()
        .resolve_version(|_: &Value| None)
        .assume_version(3)
        .build()
        .unwrap();
    let processed = registry.process(json!({ "version": 1 })).unwrap();
    assert_eq!(processed.meta.detected_version, 3);
}

#[test]
fn errors_when_the_resolver_finds_nothing_and_no_version_is_assumed() {
    let registry = builder().resolve_version(|_: &Value| None).build().unwrap();
    let error = process_err(&registry, json!({ "version": 1 }));
    assert_eq!(codes_of(&error.errors), [codes::MISSING_VERSION]);
    assert_eq!(error.errors[0].meta, None);
}

#[test]
fn errors_when_the_resolver_returns_an_unsupported_value() {
    let registry = builder()
        .resolve_version(|_: &Value| Some(json!("v2")))
        .build()
        .unwrap();
    let error = process_err(&registry, json!({ "version": 1 }));
    assert_eq!(codes_of(&error.errors), [codes::UNKNOWN_VERSION]);
    assert_eq!(meta_of(&error.errors[0]), json!({ "rawValue": "v2" }));
}

#[test]
fn passes_the_original_input_to_the_resolver_even_when_it_is_not_an_object() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let registry = builder()
        .resolve_version(move |doc: &Value| {
            sink.lock().unwrap().push(doc.clone());
            Some(json!(3))
        })
        .build()
        .unwrap();
    assert!(registry.process(json!("raw")).is_ok());
    assert_eq!(*seen.lock().unwrap(), [json!("raw")]);
}

// ---------------------------------------------------------------------------
// Observability hooks
// ---------------------------------------------------------------------------

type Recorded<T> = Arc<Mutex<Vec<T>>>;

fn recorder<T: Send + 'static>() -> (Recorded<T>, Recorded<T>) {
    let store = Arc::new(Mutex::new(Vec::new()));
    (Arc::clone(&store), store)
}

#[test]
fn calls_on_migration_once_per_applied_step_in_order() {
    let (sink, steps) = recorder();
    let registry = builder()
        .on_migration(move |step: &AppliedMigration<u64>| sink.lock().unwrap().push(step.clone()))
        .build()
        .unwrap();
    registry
        .process(json!({ "version": 1, "title": "t" }))
        .unwrap();
    assert_eq!(
        *steps.lock().unwrap(),
        [AppliedMigration::new(1, 2), AppliedMigration::new(2, 3)]
    );
}

#[test]
fn does_not_call_on_migration_when_the_source_is_latest() {
    let (sink, steps) = recorder::<AppliedMigration<u64>>();
    let registry = builder()
        .on_migration(move |step: &AppliedMigration<u64>| sink.lock().unwrap().push(step.clone()))
        .build()
        .unwrap();
    registry
        .process(json!({ "version": 3, "title": "t" }))
        .unwrap();
    assert!(steps.lock().unwrap().is_empty());
}

#[test]
fn calls_on_migration_even_when_the_migrated_output_is_invalid() {
    let (sink, steps) = recorder::<AppliedMigration<u64>>();
    let registry = Registry::builder()
        .schema(pass_through(1))
        .schema(rejecting(2, "under-delivered"))
        .migration(m1to2())
        .on_migration(move |step: &AppliedMigration<u64>| sink.lock().unwrap().push(step.clone()))
        .build()
        .unwrap();
    assert!(registry.process(json!({ "version": 1 })).is_err());
    assert_eq!(*steps.lock().unwrap(), [AppliedMigration::new(1, 2)]);
}

#[test]
fn calls_on_deprecation_for_each_latest_schema_warning() {
    let (sink, seen) = recorder();
    let registry = builder()
        .on_deprecation(move |issue: &Issue| sink.lock().unwrap().push(issue.path.clone()))
        .build()
        .unwrap();
    registry
        .process(json!({ "version": 3, "title": "t" }))
        .unwrap();
    assert_eq!(*seen.lock().unwrap(), ["title"]);
}

#[test]
fn calls_on_deprecation_for_source_schema_warnings_too() {
    let (sink, seen) = recorder();
    let registry = Registry::builder()
        .schema(pass_through(1).deprecate(DeprecatedField::new("legacy", 1).unwrap()))
        .schema(schema_v3().deprecate(DeprecatedField::new("status", 3).unwrap()))
        .migration(Migration::new(1, 3, |mut doc: Value| {
            if let Some(object) = doc.as_object_mut() {
                object.remove("legacy");
            }
            doc["version"] = json!(3);
            doc["status"] = json!("draft");
            Ok(doc)
        }))
        .on_deprecation(move |issue: &Issue| sink.lock().unwrap().push(issue.path.clone()))
        .build()
        .unwrap();
    let processed = registry
        .process(json!({ "version": 1, "legacy": 1, "title": "t" }))
        .unwrap();
    assert_eq!(*seen.lock().unwrap(), ["legacy", "title", "status"]);
    assert_eq!(processed.warnings.len(), 3);
}

// ---------------------------------------------------------------------------
// Validation stage discrimination
// ---------------------------------------------------------------------------

fn rejecting_latest(strict_source: bool) -> Registry<u64> {
    Registry::builder()
        .schema(pass_through(1))
        .schema(pass_through(2))
        .schema(rejecting(3, "migration under-delivered"))
        .migration(m1to2())
        .migration(m2to3())
        .strict_source(strict_source)
        .build()
        .unwrap()
}

#[test]
fn tags_source_validation_errors_with_the_source_stage() {
    let registry = Registry::builder()
        .schema(rejecting(1, "bad source"))
        .schema(pass_through(2))
        .schema(schema_v3())
        .migration(m1to2())
        .migration(m2to3())
        .build()
        .unwrap();
    let error = process_err(&registry, json!({ "version": 1, "title": "t" }));
    assert_eq!(error.errors.len(), 1);
    assert_eq!(error.errors[0].stage, Some(Stage::Source));
}

#[test]
fn prefixes_migration_output_failures_with_a_migrated_summary() {
    let error = process_err(
        &rejecting_latest(true),
        json!({ "version": 1, "title": "t" }),
    );
    let [summary, rest @ ..] = error.errors.as_slice() else {
        panic!("expected errors");
    };
    assert_eq!(summary.code, codes::MIGRATION_OUTPUT_INVALID);
    assert!(summary.is_error());
    assert_eq!(summary.stage, Some(Stage::Migrated));
    assert_eq!(codes_of(rest), ["BAD"]);
    assert_eq!(rest[0].stage, Some(Stage::Migrated));
}

#[test]
fn treats_a_latest_failure_without_migrations_as_a_source_failure() {
    let error = process_err(
        &rejecting_latest(false),
        json!({ "version": 3, "title": "t", "tags": [], "status": "draft" }),
    );
    assert_eq!(codes_of(&error.errors), ["BAD"]);
    assert_eq!(error.errors[0].stage, Some(Stage::Source));
}

#[test]
fn leaves_version_detection_issues_unstaged() {
    let missing = process_err(&registry(), json!({ "title": "no version field" }));
    assert_eq!(missing.errors[0].stage, None);
}

#[test]
fn tags_validator_warnings_with_the_stage_that_produced_them() {
    let registry = Registry::builder()
        .schema(warning(1, "SOFT_V1"))
        .schema(pass_through(2))
        .schema(warning(3, "SOFT_V3"))
        .migration(m1to2())
        .migration(m2to3())
        .build()
        .unwrap();
    let processed = registry
        .process(json!({ "version": 1, "title": "t" }))
        .unwrap();
    let stage_of = |code: &str| {
        processed
            .warnings
            .iter()
            .find(|w| w.code == code)
            .map(|w| w.stage)
    };
    assert_eq!(stage_of("SOFT_V1"), Some(Some(Stage::Source)));
    assert_eq!(stage_of("SOFT_V3"), Some(Some(Stage::Migrated)));
}

// ---------------------------------------------------------------------------
// Assumed version checks (fixes a TS gap: an unregistered or future assumed version made every
// unversioned document fail at runtime)
// ---------------------------------------------------------------------------

#[test]
fn rejects_an_assumed_version_without_schema() {
    let error = builder().assume_version(99).build().unwrap_err();
    assert_eq!(
        error,
        RegistryError::AssumedVersionNotRegistered {
            version: "99".to_owned()
        }
    );
    assert_eq!(error.code(), codes::INVALID_REGISTRY);
}

#[test]
fn rejects_an_assumed_version_newer_than_latest() {
    let error = builder().latest(2).assume_version(3).build().unwrap_err();
    assert_eq!(
        error,
        RegistryError::AssumedVersionAboveLatest {
            assumed: "3".to_owned(),
            latest: "2".to_owned()
        }
    );
}

#[test]
fn accepts_an_assumed_version_below_the_minimum_supported_version() {
    // Retiring the assumed version is legitimate: unversioned documents are then rejected.
    let registry = builder()
        .min_supported_version(2)
        .assume_version(1)
        .build()
        .unwrap();
    let error = process_err(&registry, json!({ "title": "t" }));
    assert_eq!(codes_of(&error.errors), [codes::UNSUPPORTED_LEGACY_VERSION]);
}

// ---------------------------------------------------------------------------
// Migration endpoints must be registered schema versions
// ---------------------------------------------------------------------------

#[test]
fn rejects_a_migration_to_a_version_without_schema() {
    let error = builder()
        .migration(Migration::new(3, 4, Ok))
        .build()
        .unwrap_err();
    assert_eq!(
        error,
        RegistryError::MigrationVersionNotRegistered {
            from: "3".to_owned(),
            to: "4".to_owned(),
            version: "4".to_owned()
        }
    );
    assert_eq!(error.code(), codes::INVALID_REGISTRY);
    assert_eq!(
        error.to_string(),
        "migration from version 3 to 4 uses version 4, which has no registered schema"
    );
}

#[test]
fn rejects_a_migration_from_a_version_without_schema() {
    let error = builder()
        .migration(Migration::new(0, 1, Ok))
        .build()
        .unwrap_err();
    assert_eq!(
        error,
        RegistryError::MigrationVersionNotRegistered {
            from: "0".to_owned(),
            to: "1".to_owned(),
            version: "0".to_owned()
        }
    );
    assert_eq!(error.code(), codes::INVALID_REGISTRY);
}

#[test]
fn accepts_migrations_between_registered_versions_below_the_minimum() {
    // Retired versions keep their schemas, so their migrations stay legitimate.
    let registry = builder().min_supported_version(2).build();
    assert!(registry.is_ok(), "{registry:?}");
}

// ---------------------------------------------------------------------------
// TS review-fix parity (S10): deprecation walks on unvalidated data, the output version check,
// hook timing, blame when strict_source is off, and warning order
// ---------------------------------------------------------------------------

/// A schema whose validator fills `key` with `value` when the document lacks it.
fn defaulting(version: u64, key: &'static str, value: Value) -> Schema<u64> {
    Schema::new(
        version,
        from_fn(move |input: &Value| {
            let mut data = input.clone();
            if let Some(object) = data.as_object_mut() {
                object.entry(key).or_insert_with(|| value.clone());
            }
            Validation::valid(data)
        }),
    )
}

/// A schema whose validator rejects with `error_code` and warns with `warning_code`.
fn rejecting_with_warning(
    version: u64,
    error_code: &'static str,
    warning_code: &'static str,
) -> Schema<u64> {
    Schema::new(
        version,
        from_fn(move |_: &Value| {
            Validation::invalid(vec![Issue::error(error_code, "rejected")])
                .with_warnings(vec![Issue::warning(warning_code, "soft warning")])
        }),
    )
}

/// A migration that only stamps the target version.
fn bump(from: u64, to: u64) -> Migration<u64> {
    Migration::new(from, to, move |mut doc: Value| {
        doc["version"] = json!(to);
        Ok(doc)
    })
}

/// A migration from 1 to 2 that stamps the version and adds `status`.
fn bump_with_status() -> Migration<u64> {
    Migration::new(1, 2, |mut doc: Value| {
        doc["version"] = json!(2);
        doc["status"] = json!("draft");
        Ok(doc)
    })
}

fn deprecated(path: &str, since: u64) -> DeprecatedField<u64> {
    DeprecatedField::new(path, since).unwrap()
}

fn staged_paths(warnings: &[Issue]) -> Vec<(&str, Option<Stage>)> {
    warnings
        .iter()
        .filter(|w| w.code == codes::DEPRECATED_FIELD)
        .map(|w| (w.path.as_str(), w.stage))
        .collect()
}

#[test]
fn defaults_filled_by_validators_never_raise_deprecation_warnings() {
    let registry = Registry::builder()
        .schema(defaulting(1, "legacy", json!(true)).deprecate(deprecated("legacy", 1)))
        .schema(defaulting(2, "old", json!(0)).deprecate(deprecated("old", 2)))
        .migration(bump(1, 2))
        .build()
        .unwrap();
    let processed = registry.process(json!({ "version": 1 })).unwrap();
    assert_eq!(
        processed.data,
        json!({ "version": 2, "legacy": true, "old": 0 })
    );
    assert!(processed.warnings.is_empty(), "{:?}", processed.warnings);
}

#[test]
fn stamps_deprecation_warnings_with_the_stage_of_their_walk() {
    let registry = Registry::builder()
        .schema(pass_through(1).deprecate(deprecated("legacy", 1)))
        .schema(pass_through(2).deprecate(deprecated("status", 2)))
        .migration(bump_with_status())
        .build()
        .unwrap();
    let processed = registry
        .process(json!({ "version": 1, "legacy": 1 }))
        .unwrap();
    assert_eq!(
        staged_paths(&processed.warnings),
        [
            ("legacy", Some(Stage::Source)),
            ("status", Some(Stage::Migrated))
        ]
    );
}

#[test]
fn the_latest_walk_skips_paths_the_source_walk_already_reported() {
    let (sink, seen) = recorder();
    let registry = Registry::builder()
        .schema(pass_through(1).deprecate(deprecated("title", 1)))
        .schema(pass_through(2).deprecate(deprecated("title", 2)))
        .migration(bump(1, 2))
        .on_deprecation(move |issue: &Issue| sink.lock().unwrap().push(issue.path.clone()))
        .build()
        .unwrap();
    let processed = registry
        .process(json!({ "version": 1, "title": "t" }))
        .unwrap();
    assert_eq!(
        staged_paths(&processed.warnings),
        [("title", Some(Stage::Source))]
    );
    assert_eq!(*seen.lock().unwrap(), ["title"]);
}

#[test]
fn only_the_source_walk_runs_on_the_raw_input_when_the_source_is_latest() {
    let registry = Registry::builder()
        .schema(
            defaulting(1, "legacy", json!(true))
                .deprecate(deprecated("legacy", 1))
                .deprecate(deprecated("title", 1)),
        )
        .build()
        .unwrap();
    let processed = registry
        .process(json!({ "version": 1, "title": "t" }))
        .unwrap();
    assert_eq!(
        staged_paths(&processed.warnings),
        [("title", Some(Stage::Source))]
    );
}

#[test]
fn source_deprecations_survive_a_strict_validation_failure() {
    let (sink, seen) = recorder();
    let registry = Registry::builder()
        .schema(rejecting(1, "bad source").deprecate(deprecated("legacy", 1)))
        .schema(pass_through(2))
        .migration(bump(1, 2))
        .on_deprecation(move |issue: &Issue| sink.lock().unwrap().push(issue.path.clone()))
        .build()
        .unwrap();
    let error = process_err(&registry, json!({ "version": 1, "legacy": 1 }));
    assert_eq!(codes_of(&error.errors), ["BAD"]);
    assert_eq!(
        staged_paths(&error.warnings),
        [("legacy", Some(Stage::Source))]
    );
    assert_eq!(*seen.lock().unwrap(), ["legacy"]);
}

#[test]
fn returns_warnings_in_the_order_they_were_produced() {
    let registry = Registry::builder()
        .schema(warning(1, "SOFT_V1").deprecate(deprecated("legacy", 1)))
        .schema(warning(2, "SOFT_V2").deprecate(deprecated("status", 2)))
        .migration(bump_with_status())
        .build()
        .unwrap();
    let processed = registry
        .process(json!({ "version": 1, "legacy": 1 }))
        .unwrap();
    assert_eq!(
        codes_of(&processed.warnings),
        [
            codes::DEPRECATED_FIELD,
            "SOFT_V1",
            codes::DEPRECATED_FIELD,
            "SOFT_V2"
        ]
    );
}

#[test]
fn rejects_a_migrated_output_that_declares_no_version() {
    let registry = Registry::builder()
        .schema(warning(1, "SOFT_V1"))
        .schema(warning(2, "SOFT_V2").deprecate(deprecated("title", 2)))
        .migration(Migration::new(1, 2, |mut doc: Value| {
            if let Some(object) = doc.as_object_mut() {
                object.remove("version");
            }
            Ok(doc)
        }))
        .build()
        .unwrap();
    let error = process_err(&registry, json!({ "version": 1, "title": "t" }));

    assert_eq!(codes_of(&error.errors), [codes::MIGRATION_OUTPUT_INVALID]);
    let issue = &error.errors[0];
    assert!(issue.is_error());
    assert_eq!(issue.stage, Some(Stage::Migrated));
    assert_eq!(issue.path, "");
    assert_eq!(
        issue.message,
        "Migrated output declares no version; expected latest version 2. The migration chain \
         must set the version."
    );
    assert_eq!(meta_of(issue), json!({ "expected": 2, "actual": null }));
    // Neither the latest walk nor the latest validation ran.
    assert_eq!(codes_of(&error.warnings), ["SOFT_V1"]);
    assert_eq!(
        error.meta.applied_migrations.as_deref(),
        Some([AppliedMigration::new(1, 2)].as_slice())
    );
}

#[test]
fn rejects_a_migrated_output_that_declares_another_version() {
    let keeps_version = || {
        Registry::builder()
            .schema(pass_through(1))
            .schema(pass_through(2))
    };
    let stale = keeps_version()
        .migration(Migration::new(1, 2, Ok))
        .build()
        .unwrap();
    let error = process_err(&stale, json!({ "version": 1 }));
    assert_eq!(codes_of(&error.errors), [codes::MIGRATION_OUTPUT_INVALID]);
    assert_eq!(
        error.errors[0].message,
        "Migrated output declares version 1; expected latest version 2. The migration chain \
         must set the version."
    );
    assert_eq!(
        meta_of(&error.errors[0]),
        json!({ "expected": 2, "actual": 1 })
    );

    let unsupported = keeps_version()
        .migration(Migration::new(1, 2, |mut doc: Value| {
            doc["version"] = json!("two");
            Ok(doc)
        }))
        .build()
        .unwrap();
    let error = process_err(&unsupported, json!({ "version": 1 }));
    assert_eq!(
        error.errors[0].message,
        "Migrated output declares version \"two\"; expected latest version 2. The migration \
         chain must set the version."
    );
    assert_eq!(
        meta_of(&error.errors[0]),
        json!({ "expected": 2, "actual": "two" })
    );
}

#[test]
fn checks_the_output_version_with_the_resolver_and_never_assumes_it() {
    let resolved = |migration: Migration<u64>| {
        Registry::builder()
            .schema(pass_through(1))
            .schema(pass_through(2))
            .migration(migration)
            .resolve_version(|doc: &Value| doc.pointer("/meta/v").cloned())
            .assume_version(1)
            .build()
            .unwrap()
    };

    let stamps_the_field_only = resolved(Migration::new(1, 2, |mut doc: Value| {
        if let Some(object) = doc.as_object_mut() {
            object.remove("meta");
        }
        doc["version"] = json!(2);
        Ok(doc)
    }));
    let error = process_err(&stamps_the_field_only, json!({ "meta": { "v": 1 } }));
    assert_eq!(codes_of(&error.errors), [codes::MIGRATION_OUTPUT_INVALID]);
    assert_eq!(
        meta_of(&error.errors[0]),
        json!({ "expected": 2, "actual": null })
    );

    let stamps_the_resolved_location = resolved(Migration::new(1, 2, |mut doc: Value| {
        doc["meta"]["v"] = json!(2);
        Ok(doc)
    }));
    assert!(
        stamps_the_resolved_location
            .process(json!({ "meta": { "v": 1 } }))
            .is_ok()
    );
}

#[test]
fn calls_on_migration_even_when_the_output_version_check_fails() {
    let (sink, steps) = recorder::<AppliedMigration<u64>>();
    let registry = Registry::builder()
        .schema(pass_through(1))
        .schema(pass_through(2))
        .migration(Migration::new(1, 2, Ok))
        .on_migration(move |step: &AppliedMigration<u64>| sink.lock().unwrap().push(step.clone()))
        .build()
        .unwrap();
    assert!(registry.process(json!({ "version": 1 })).is_err());
    assert_eq!(*steps.lock().unwrap(), [AppliedMigration::new(1, 2)]);
}

#[test]
fn blames_the_input_when_strict_source_is_off_and_the_source_schema_rejects_it() {
    let registry = Registry::builder()
        .schema(
            rejecting_with_warning(1, "BAD_SOURCE", "SOFT_SOURCE")
                .deprecate(deprecated("legacy", 1)),
        )
        .schema(
            rejecting_with_warning(2, "BAD_LATEST", "SOFT_LATEST")
                .deprecate(deprecated("status", 2)),
        )
        .migration(bump_with_status())
        .strict_source(false)
        .build()
        .unwrap();
    let error = process_err(&registry, json!({ "version": 1, "legacy": 1 }));

    assert_eq!(codes_of(&error.errors), ["BAD_SOURCE"]);
    assert_eq!(error.errors[0].stage, Some(Stage::Source));
    // The chain did run, so the metadata is complete.
    assert_eq!(error.meta.detected_version, Some(1));
    assert_eq!(error.meta.target_version, Some(2));
    assert_eq!(
        error.meta.applied_migrations.as_deref(),
        Some([AppliedMigration::new(1, 2)].as_slice())
    );
    let produced: Vec<(&str, Option<Stage>)> = error
        .warnings
        .iter()
        .map(|w| (w.code.as_str(), w.stage))
        .collect();
    assert_eq!(
        produced,
        [
            (codes::DEPRECATED_FIELD, Some(Stage::Source)),
            (codes::DEPRECATED_FIELD, Some(Stage::Migrated)),
            ("SOFT_LATEST", Some(Stage::Migrated)),
            ("SOFT_SOURCE", Some(Stage::Source)),
        ]
    );
}

#[test]
fn blames_the_migration_when_strict_source_is_off_and_the_source_schema_accepts_the_input() {
    let registry = Registry::builder()
        .schema(warning(1, "SOFT_SOURCE"))
        .schema(rejecting_with_warning(2, "BAD_LATEST", "SOFT_LATEST"))
        .migration(bump(1, 2))
        .strict_source(false)
        .build()
        .unwrap();
    let error = process_err(&registry, json!({ "version": 1 }));

    assert_eq!(
        codes_of(&error.errors),
        [codes::MIGRATION_OUTPUT_INVALID, "BAD_LATEST"]
    );
    assert_eq!(error.errors[1].stage, Some(Stage::Migrated));
    // The source validator's warnings are discarded.
    assert_eq!(codes_of(&error.warnings), ["SOFT_LATEST"]);
}
