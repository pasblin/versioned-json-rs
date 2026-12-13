//! TypeScript parity suite: ports `recipe.integration.test.ts` of `@pasblin/versioned-json` and
//! its v1..v4 fixtures, asserting the same data, warnings, meta and error codes.
//!
//! The Zod schemas of the original are mirrored with serde structs and `SerdeValidator`. Zod
//! issue codes (`ZOD_<code>`) have no serde equivalent, so the malformed-source case asserts
//! `SERDE_INVALID` instead; every other expectation is compared verbatim.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test helpers unwrap and index to keep the assertions readable"
)]

use std::num::NonZeroU64;
use std::sync::{Arc, Mutex};

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value, json};
use versioned_json::validation::SerdeValidator;
use versioned_json::{
    BoxError, DeprecatedField, Issue, Migration, ProcessError, Processed, Registry,
    RegistryBuilder, Schema, Severity, Stage, codes,
};

type Applied = versioned_json::AppliedMigration<u64>;

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

fn fixture(name: &str) -> Value {
    let raw = match name {
        "v1.json" => include_str!("fixtures/recipe/v1.json"),
        "v2.json" => include_str!("fixtures/recipe/v2.json"),
        "v3.json" => include_str!("fixtures/recipe/v3.json"),
        "v4.json" => include_str!("fixtures/recipe/v4.json"),
        other => panic!("unknown fixture {other}"),
    };
    serde_json::from_str(raw).unwrap()
}

// ---------------------------------------------------------------------------
// Schemas: one serde type per historical version (Zod objects strip unknown keys, which is
// serde's default, so no `deny_unknown_fields`)
// ---------------------------------------------------------------------------

/// `z.literal(N)`: accepts exactly the integer `N`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Literal<const N: u64>;

impl<const N: u64> Serialize for Literal<N> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u64(N)
    }
}

impl<'de, const N: u64> Deserialize<'de> for Literal<N> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let got = u64::deserialize(deserializer)?;
        if got == N {
            Ok(Self)
        } else {
            Err(D::Error::custom(format!("expected literal {N}, got {got}")))
        }
    }
}

/// `.optional()` of Zod: the key may be missing, but an explicit `null` is rejected.
fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(Debug, Serialize, Deserialize)]
enum Kind {
    Main,
    Side,
}

#[derive(Debug, Serialize, Deserialize)]
struct Timer {
    active: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct StepV1 {
    timer: Timer,
    tags: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct RecipeV1 {
    version: Literal<1>,
    title: String,
    cuisine: String,
    year: i64,
    r#type: Kind,
    steps: Vec<StepV1>,
}

fn none_notes() -> String {
    "NONE".to_owned()
}

fn home_cookbook() -> String {
    "home".to_owned()
}

#[derive(Debug, Serialize, Deserialize)]
struct RecipeV2 {
    version: Literal<2>,
    title: String,
    cuisine: String,
    year: i64,
    r#type: Kind,
    steps: Vec<StepV1>,
    #[serde(default = "none_notes")]
    notes: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Timing {
    method: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    min_minutes: Option<NonZeroU64>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    max_minutes: Option<NonZeroU64>,
}

#[derive(Debug, Serialize, Deserialize)]
struct StepV3 {
    timer: Timer,
    tags: Vec<String>,
    timing: Timing,
}

#[derive(Debug, Serialize, Deserialize)]
struct RecipeV3 {
    version: Literal<3>,
    title: String,
    cuisine: String,
    year: i64,
    r#type: Kind,
    steps: Vec<StepV3>,
    #[serde(default = "none_notes")]
    notes: String,
    #[serde(default = "home_cookbook")]
    cookbook: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct StepV4 {
    timer: Timer,
    tags: Vec<String>,
    timing: Timing,
    category: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecipeV4 {
    version: Literal<4>,
    title: String,
    cuisine: String,
    year: i64,
    r#type: Kind,
    steps: Vec<StepV4>,
    #[serde(default = "none_notes")]
    notes: String,
    #[serde(default = "home_cookbook")]
    cookbook: String,
    #[serde(default)]
    related_dishes: Vec<String>,
}

fn schema_v4() -> Schema<u64> {
    Schema::new(4, SerdeValidator::<RecipeV4>::new())
        .deprecate(
            DeprecatedField::new("steps[*].timing.minMinutes", 4)
                .unwrap()
                .with_planned_removal(6)
                .with_replacement("steps[*].timing.range.min")
                .with_reason("flattened range fields will be grouped under a single object"),
        )
        .deprecate(
            DeprecatedField::new("steps[*].timing.maxMinutes", 4)
                .unwrap()
                .with_planned_removal(6),
        )
}

// ---------------------------------------------------------------------------
// Migrations: strict pairwise, each adds explicit defaults
// ---------------------------------------------------------------------------

fn object(doc: Value) -> Result<Map<String, Value>, BoxError> {
    match doc {
        Value::Object(map) => Ok(map),
        other => Err(format!("expected an object, got {other}").into()),
    }
}

fn map_steps(
    doc: &mut Map<String, Value>,
    f: impl Fn(&mut Map<String, Value>),
) -> Result<(), BoxError> {
    let steps = doc
        .get_mut("steps")
        .and_then(Value::as_array_mut)
        .ok_or("steps must be an array")?;
    for step in steps {
        f(step.as_object_mut().ok_or("step must be an object")?);
    }
    Ok(())
}

fn m1_to_2(doc: Value) -> Result<Value, BoxError> {
    let mut doc = object(doc)?;
    doc.insert("version".into(), json!(2));
    doc.insert("notes".into(), json!("NONE"));
    Ok(Value::Object(doc))
}

fn m2_to_3(doc: Value) -> Result<Value, BoxError> {
    let mut doc = object(doc)?;
    doc.insert("version".into(), json!(3));
    doc.insert("cookbook".into(), json!("home"));
    map_steps(&mut doc, |step| {
        step.insert("timing".into(), json!({ "method": "manual" }));
    })?;
    Ok(Value::Object(doc))
}

fn m3_to_4(doc: Value) -> Result<Value, BoxError> {
    let mut doc = object(doc)?;
    doc.insert("version".into(), json!(4));
    doc.insert("relatedDishes".into(), json!([]));
    map_steps(&mut doc, |step| {
        step.insert("category".into(), json!("general"));
    })?;
    Ok(Value::Object(doc))
}

fn recipe_builder() -> RegistryBuilder<u64> {
    Registry::builder()
        .schema(Schema::new(1, SerdeValidator::<RecipeV1>::new()))
        .schema(Schema::new(2, SerdeValidator::<RecipeV2>::new()))
        .schema(Schema::new(3, SerdeValidator::<RecipeV3>::new()))
        .schema(schema_v4())
        .migration(Migration::new(1, 2, m1_to_2))
        .migration(Migration::new(2, 3, m2_to_3))
        .migration(Migration::new(3, 4, m3_to_4))
        .latest(4)
}

fn recipe_registry() -> Registry<u64> {
    recipe_builder().build().unwrap()
}

fn step(from: u64, to: u64) -> Applied {
    Applied::new(from, to)
}

fn processed(registry: &Registry<u64>, input: Value) -> Processed<u64> {
    registry.process(input).unwrap()
}

fn failed(registry: &Registry<u64>, input: Value) -> ProcessError<u64> {
    registry.process(input).unwrap_err()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn migrates_v1_to_v4_with_explicit_defaults_applied_at_every_step() {
    let result = processed(&recipe_registry(), fixture("v1.json"));

    assert_eq!(result.meta.detected_version, 1);
    assert_eq!(result.meta.target_version, 4);
    assert_eq!(
        result.meta.applied_migrations,
        vec![step(1, 2), step(2, 3), step(3, 4)]
    );
    assert!(result.warnings.is_empty());

    assert_eq!(result.data["version"], json!(4));
    assert_eq!(result.data["notes"], json!("NONE"));
    assert_eq!(result.data["cookbook"], json!("home"));
    assert_eq!(result.data["relatedDishes"], json!([]));
    for step in result.data["steps"].as_array().unwrap() {
        assert_eq!(step["category"], json!("general"));
        assert_eq!(step["timing"]["method"], json!("manual"));
    }

    // The whole migrated document, beyond the fields the TypeScript test spot-checks.
    assert_eq!(
        result.data,
        json!({
            "version": 4,
            "title": "Tomato Soup",
            "cuisine": "italian",
            "year": 2018,
            "type": "Main",
            "notes": "NONE",
            "cookbook": "home",
            "relatedDishes": [],
            "steps": [
                {
                    "timer": { "active": true },
                    "tags": ["prep", "knife"],
                    "timing": { "method": "manual" },
                    "category": "general"
                },
                {
                    "timer": { "active": false },
                    "tags": ["plate"],
                    "timing": { "method": "manual" },
                    "category": "general"
                }
            ]
        })
    );
}

#[test]
fn migrates_v2_to_v4_preserving_v2_only_fields() {
    let result = processed(&recipe_registry(), fixture("v2.json"));

    assert_eq!(result.data["notes"], json!("BETA"));
    assert_eq!(result.meta.detected_version, 2);
    assert_eq!(result.meta.target_version, 4);
    assert_eq!(result.meta.applied_migrations, vec![step(2, 3), step(3, 4)]);
    let targets: Vec<u64> = result
        .meta
        .applied_migrations
        .iter()
        .map(|applied| applied.to)
        .collect();
    assert_eq!(targets, vec![3, 4]);
    assert!(result.warnings.is_empty());
}

#[test]
fn migrates_v3_to_v4_and_surfaces_deprecation_warnings_present_in_the_source() {
    let result = processed(&recipe_registry(), fixture("v3.json"));

    assert_eq!(result.meta.detected_version, 3);
    assert_eq!(result.meta.applied_migrations, vec![step(3, 4)]);

    let deprecations: Vec<&Issue> = result
        .warnings
        .iter()
        .filter(|warning| warning.code == "DEPRECATED_FIELD")
        .collect();
    // Fixture step 0 has both minMinutes and maxMinutes; step 1 has neither.
    assert_eq!(deprecations.len(), 2);
    let mut paths: Vec<&str> = deprecations.iter().map(|w| w.path.as_str()).collect();
    paths.sort_unstable();
    assert_eq!(
        paths,
        vec!["steps[0].timing.maxMinutes", "steps[0].timing.minMinutes"]
    );
    assert_eq!(deprecations[0].severity, Severity::Warning);
    assert_eq!(deprecations[0].code, codes::DEPRECATED_FIELD);
}

#[test]
fn deprecation_warnings_match_the_typescript_message_and_meta_byte_for_byte() {
    let result = processed(&recipe_registry(), fixture("v3.json"));

    let actual = serde_json::to_value(&result.warnings).unwrap();
    assert_eq!(
        actual,
        json!([
            {
                "severity": "warning",
                "code": "DEPRECATED_FIELD",
                "message": "Field \"steps[0].timing.minMinutes\" is deprecated since version 4 \
                            and is scheduled for removal in version 6; use \
                            \"steps[*].timing.range.min\" instead (flattened range fields will \
                            be grouped under a single object).",
                "path": "steps[0].timing.minMinutes",
                "meta": {
                    "declaredPath": "steps[*].timing.minMinutes",
                    "sinceVersion": 4,
                    "plannedRemovalVersion": 6,
                    "replacement": "steps[*].timing.range.min",
                    "reason": "flattened range fields will be grouped under a single object"
                },
                // Deprecation warnings carry the stage of their walk (TS review fixes).
                "stage": "migrated"
            },
            {
                "severity": "warning",
                "code": "DEPRECATED_FIELD",
                "message": "Field \"steps[0].timing.maxMinutes\" is deprecated since version 4 \
                            and is scheduled for removal in version 6.",
                "path": "steps[0].timing.maxMinutes",
                "meta": {
                    "declaredPath": "steps[*].timing.maxMinutes",
                    "sinceVersion": 4,
                    "plannedRemovalVersion": 6
                },
                "stage": "migrated"
            }
        ])
    );
    // The v3 fixture migrates to v4, so both warnings come from the latest-schema walk.
    assert!(
        result
            .warnings
            .iter()
            .all(|warning| warning.stage == Some(Stage::Migrated))
    );
}

#[test]
fn migrated_v3_data_keeps_the_deprecated_fields() {
    let result = processed(&recipe_registry(), fixture("v3.json"));

    let timing = &result.data["steps"][0]["timing"];
    assert_eq!(timing["minMinutes"], json!(10));
    assert_eq!(timing["maxMinutes"], json!(15));
    assert_eq!(
        result.data["steps"][1]["timing"],
        json!({ "method": "oven" })
    );
    assert_eq!(result.data["steps"][1]["category"], json!("general"));
}

#[test]
fn returns_identity_meta_when_the_input_is_already_at_the_latest_version() {
    let result = processed(&recipe_registry(), fixture("v4.json"));

    assert!(result.meta.applied_migrations.is_empty());
    assert_eq!(result.meta.detected_version, 4);
    assert_eq!(result.meta.target_version, 4);
    assert!(result.warnings.is_empty());
    assert_eq!(result.data, fixture("v4.json"));
}

#[test]
fn rejects_a_doc_whose_version_field_is_missing() {
    let error = failed(&recipe_registry(), json!({ "cuisine": "italian" }));

    assert_eq!(error.errors[0].code, codes::MISSING_VERSION);
    assert_eq!(error.errors[0].severity, Severity::Error);
    assert_eq!(error.errors[0].path, "");
    assert_eq!(
        error.errors[0].message,
        "Missing required version field \"version\"."
    );
    assert_eq!(
        error.errors[0].meta,
        json!({ "versionField": "version" }).as_object().cloned()
    );
    assert_eq!(error.meta.detected_version, None);
}

#[test]
fn respects_min_supported_version_legacy_v1_is_rejected_when_retired() {
    let retired = recipe_builder().min_supported_version(3).build().unwrap();
    let error = failed(&retired, fixture("v1.json"));

    assert_eq!(error.errors[0].code, codes::UNSUPPORTED_LEGACY_VERSION);
    assert_eq!(
        error.errors[0].message,
        "Detected version 1 has been retired; minimum supported version is 3."
    );
    assert_eq!(
        error.errors[0].meta,
        json!({ "detectedVersion": 1, "minSupportedVersion": 3 })
            .as_object()
            .cloned()
    );
    assert_eq!(error.meta.detected_version, Some(1));
    // Supported versions still migrate.
    let ok = processed(&retired, fixture("v3.json"));
    assert_eq!(ok.meta.applied_migrations, vec![step(3, 4)]);
}

#[test]
fn reports_validation_errors_with_adapter_prefixed_codes_when_the_source_is_malformed() {
    let malformed = json!({
        "version": 1,
        "title": "Broken Recipe",
        "cuisine": "italian",
        "year": "not-a-number", // wrong type
        "type": "Main",
        "steps": []
    });
    let error = failed(&recipe_registry(), malformed);

    // TypeScript asserts a `ZOD_` prefix; the serde adapter reports `SERDE_INVALID`.
    assert!(error.errors.iter().any(|e| e.code.starts_with("SERDE_")));
    assert!(error.errors.iter().any(|e| e.path == "year"));
    assert_eq!(error.errors.len(), 1);
    assert_eq!(error.errors[0].code, "SERDE_INVALID");
    assert_eq!(error.errors[0].severity, Severity::Error);
    assert_eq!(error.errors[0].stage, Some(Stage::Source));
    assert_eq!(error.meta.detected_version, Some(1));
    assert_eq!(error.meta.target_version, Some(4));
}

#[test]
fn hooks_run_once_per_applied_step_and_once_per_deprecation_warning() {
    let steps: Arc<Mutex<Vec<(u64, u64)>>> = Arc::default();
    let deprecations: Arc<Mutex<Vec<String>>> = Arc::default();
    let registry = {
        let steps = Arc::clone(&steps);
        let deprecations = Arc::clone(&deprecations);
        recipe_builder()
            .on_migration(move |applied| {
                steps.lock().unwrap().push((applied.from, applied.to));
            })
            .on_deprecation(move |warning| {
                deprecations.lock().unwrap().push(warning.path.clone());
            })
            .build()
            .unwrap()
    };

    let _ = processed(&registry, fixture("v3.json"));
    assert_eq!(*steps.lock().unwrap(), vec![(3, 4)]);
    assert_eq!(
        *deprecations.lock().unwrap(),
        vec!["steps[0].timing.minMinutes", "steps[0].timing.maxMinutes"]
    );

    steps.lock().unwrap().clear();
    let _ = processed(&registry, fixture("v4.json"));
    assert!(steps.lock().unwrap().is_empty());
}
