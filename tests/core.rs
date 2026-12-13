//! Core building blocks: versions, issues, codes, registry errors and validation results.

use serde_json::{Value, json};
use versioned_json::{Issue, RegistryError, Severity, Stage, Validation, Version, codes};

#[test]
fn integer_versions_read_non_negative_integers() {
    assert_eq!(u64::from_json(&json!(4)), Some(4));
    assert_eq!(u64::from_json(&json!(0)), Some(0));
    // JSON numbers with a zero fraction are integers, as in the TypeScript library.
    assert_eq!(u64::from_json(&json!(4.0)), Some(4));
    assert_eq!(u64::from_json(&json!(-1)), None);
    assert_eq!(u64::from_json(&json!(1.5)), None);
    assert_eq!(u64::from_json(&json!("4")), None);
    assert_eq!(u64::from_json(&Value::Null), None);
    assert_eq!(4_u64.to_json(), json!(4));
}

#[test]
fn signed_and_narrow_integer_versions_reject_out_of_range_values() {
    assert_eq!(i32::from_json(&json!(7)), Some(7));
    assert_eq!(i32::from_json(&json!(-7)), None);
    assert_eq!(u8::from_json(&json!(256)), None);
    assert_eq!(u8::from_json(&json!(255)), Some(255));
    assert_eq!(7_i32.to_json(), json!(7));
}

#[test]
fn string_versions_are_non_empty_and_ordered_lexicographically() {
    assert_eq!(
        String::from_json(&json!("2024-01")),
        Some("2024-01".to_owned())
    );
    assert_eq!(String::from_json(&json!("")), None);
    assert_eq!(String::from_json(&json!(1)), None);
    let ten = String::from_json(&json!("10")).unwrap();
    let nine = String::from_json(&json!("9")).unwrap();
    assert!(ten < nine, "byte-wise lexicographic order, not numeric");
    assert_eq!(String::from("A").to_json(), json!("A"));
}

#[cfg(feature = "semver")]
#[test]
fn semver_versions_parse_strings_and_order_by_precedence() {
    let parsed = semver::Version::from_json(&json!("1.10.0")).unwrap();
    assert_eq!(parsed, semver::Version::new(1, 10, 0));
    assert!(parsed > semver::Version::new(1, 9, 0));
    assert_eq!(semver::Version::from_json(&json!("not-semver")), None);
    assert_eq!(semver::Version::from_json(&json!(1)), None);
    assert_eq!(parsed.to_json(), json!("1.10.0"));
}

#[test]
fn issue_codes_match_the_typescript_library() {
    let pairs = [
        (codes::MISSING_VERSION, "MISSING_VERSION"),
        (codes::UNKNOWN_VERSION, "UNKNOWN_VERSION"),
        (codes::FUTURE_VERSION, "FUTURE_VERSION"),
        (
            codes::UNSUPPORTED_LEGACY_VERSION,
            "UNSUPPORTED_LEGACY_VERSION",
        ),
        (codes::MIGRATION_GAP, "MIGRATION_GAP"),
        (codes::MIGRATION_FAILED, "MIGRATION_FAILED"),
        (codes::MIGRATION_OUTPUT_INVALID, "MIGRATION_OUTPUT_INVALID"),
        (codes::VALIDATION_FAILED, "VALIDATION_FAILED"),
        (codes::INVALID_REGISTRY, "INVALID_REGISTRY"),
        (codes::DEPRECATED_FIELD, "DEPRECATED_FIELD"),
    ];
    for (constant, expected) in pairs {
        assert_eq!(constant, expected);
    }
}

#[test]
fn issue_serializes_with_the_typescript_shape() {
    let issue = Issue::error(
        codes::MISSING_VERSION,
        "Missing required version field \"version\".",
    );
    assert_eq!(issue.severity, Severity::Error);
    assert_eq!(issue.path, "");
    assert_eq!(
        serde_json::to_value(&issue).unwrap(),
        json!({
            "severity": "error",
            "code": "MISSING_VERSION",
            "message": "Missing required version field \"version\".",
            "path": "",
        })
    );

    let staged = Issue::warning("CUSTOM", "Soft problem.")
        .with_path("items[0].sub.flag")
        .with_meta_entry("versionField", "version")
        .with_stage(Stage::Migrated);
    let value = serde_json::to_value(&staged).unwrap();
    assert_eq!(
        value,
        json!({
            "severity": "warning",
            "code": "CUSTOM",
            "message": "Soft problem.",
            "path": "items[0].sub.flag",
            "meta": { "versionField": "version" },
            "stage": "migrated",
        })
    );
    let back: Issue = serde_json::from_value(value).unwrap();
    assert_eq!(back, staged);
}

#[test]
fn issue_with_meta_replaces_the_whole_map() {
    let meta = json!({ "a": 1, "b": [true] }).as_object().cloned().unwrap();
    let issue = Issue::error("X", "m")
        .with_meta_entry("old", 0)
        .with_meta(meta.clone());
    assert_eq!(issue.meta, Some(meta));
    assert!(issue.is_error());
    assert!(!Issue::warning("X", "m").is_error());
}

#[test]
fn issue_display_names_severity_code_message_and_path() {
    assert_eq!(
        Issue::error(
            codes::UNKNOWN_VERSION,
            "Detected version 9 is not registered."
        )
        .to_string(),
        "error[UNKNOWN_VERSION]: Detected version 9 is not registered."
    );
    assert_eq!(
        Issue::warning(codes::DEPRECATED_FIELD, "Field \"a\" is deprecated.")
            .with_path("a")
            .to_string(),
        "warning[DEPRECATED_FIELD] at a: Field \"a\" is deprecated."
    );
    assert_eq!(Severity::Warning.to_string(), "warning");
    assert_eq!(Stage::Source.to_string(), "source");
}

#[test]
fn registry_errors_carry_stable_codes_and_messages() {
    let gap = RegistryError::MigrationGap {
        from: "2".to_owned(),
        to: "3".to_owned(),
    };
    assert_eq!(gap.code(), codes::MIGRATION_GAP);
    assert_eq!(gap.to_string(), "missing migration from version 2 to 3");

    let cases = [
        (
            RegistryError::NoSchemas,
            "at least one schema must be registered",
        ),
        (
            RegistryError::DuplicateSchema {
                version: "1".to_owned(),
            },
            "duplicate schema for version 1",
        ),
        (
            RegistryError::LatestNotRegistered {
                version: "4".to_owned(),
            },
            "latest version 4 has no registered schema",
        ),
        (
            RegistryError::MinSupportedNotRegistered {
                version: "0".to_owned(),
            },
            "minimum supported version 0 has no registered schema",
        ),
        (
            RegistryError::MinSupportedAboveLatest {
                min_supported: "5".to_owned(),
                latest: "4".to_owned(),
            },
            "minimum supported version 5 cannot be greater than latest version 4",
        ),
        (
            RegistryError::DuplicateMigration {
                from: "1".to_owned(),
            },
            "duplicate migration starting from version 1",
        ),
        (
            RegistryError::NonForwardMigration {
                from: "2".to_owned(),
                to: "1".to_owned(),
            },
            "migration from version 2 to 1 does not move forward",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.code(), codes::INVALID_REGISTRY);
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn validation_results_carry_data_or_errors_plus_warnings() {
    let ok = Validation::valid(json!({ "version": 1 }))
        .with_warnings(vec![Issue::warning("SOFT", "Heads up.")]);
    assert!(ok.is_valid());
    assert_eq!(ok.result, Ok(json!({ "version": 1 })));
    assert_eq!(ok.warnings.len(), 1);

    let failed = Validation::invalid(vec![Issue::error("HARD", "Broken.")]);
    assert!(!failed.is_valid());
    assert_eq!(failed.result.as_ref().unwrap_err().len(), 1);
    assert!(failed.warnings.is_empty());
}

/// Contract every `Version` implementation must honour: `from_json` reads back what `to_json`
/// writes, and the order is total and consistent with equality.
fn assert_version_contract<V: Version>(ascending: &[V]) {
    for (i, a) in ascending.iter().enumerate() {
        assert_eq!(
            V::from_json(&a.to_json()).as_ref(),
            Some(a),
            "round trip of {a}"
        );
        for (j, b) in ascending.iter().enumerate() {
            assert_eq!(a.cmp(b), i.cmp(&j), "order of {a} and {b}");
            assert_eq!(a == b, i == j, "equality of {a} and {b}");
        }
    }
}

#[test]
fn builtin_versions_honour_the_version_contract() {
    assert_version_contract(&[0_u64, 1, 2, 10, u64::MAX]);
    assert_version_contract(&[0_i32, 1, i32::MAX]);
    assert_version_contract(&[0_u8, 255]);
    assert_version_contract(&[
        "1".to_owned(),
        "10".to_owned(),
        "2".to_owned(),
        "a".to_owned(),
    ]);
    #[cfg(feature = "semver")]
    assert_version_contract(&[
        semver::Version::parse("1.0.0-alpha").unwrap(),
        semver::Version::new(1, 0, 0),
        semver::Version::new(1, 9, 0),
        semver::Version::new(1, 10, 0),
    ]);
}

#[test]
fn downstream_crates_can_destructure_passive_types_with_rest_patterns() {
    let Issue {
        severity,
        code,
        path,
        ..
    } = Issue::warning(codes::DEPRECATED_FIELD, "m");
    assert_eq!(
        (severity, code.as_str(), path.as_str()),
        (Severity::Warning, "DEPRECATED_FIELD", "")
    );

    let Validation {
        result, warnings, ..
    } = Validation::valid(json!(1));
    assert_eq!((result, warnings.len()), (Ok(json!(1)), 0));

    let label = match Stage::Migrated {
        Stage::Source => "source",
        Stage::Migrated => "migrated",
        _ => "other",
    };
    assert_eq!(label, "migrated");
}
