//! Validators: the `Validator` contract shared by every implementation, plus the behavior of
//! `from_fn`, `SerdeValidator` and (behind the `jsonschema` feature) `JsonSchemaValidator`.

// Helpers in this test crate may panic like tests do; clippy.toml only covers `#[test]` items.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use versioned_json::validation::{FnValidator, SERDE_INVALID, SerdeValidator, from_fn};
use versioned_json::{Issue, Severity, Validation, Validator};

/// Arbitrary JSON that no validator may panic on.
fn arbitrary_documents() -> Vec<Value> {
    let mut deep = json!(null);
    for _ in 0..64 {
        deep = json!({ "k": [deep] });
    }
    vec![
        json!(null),
        json!(true),
        json!(false),
        json!(0),
        json!(-1),
        json!(1.5),
        json!(1e300),
        json!(u64::MAX),
        json!(""),
        json!("text"),
        json!([]),
        json!([[]]),
        json!([null, 1, "a"]),
        json!({}),
        json!({ "a": { "b": [1, { "c": null }] } }),
        json!({ "": "", "0": "zero", "a.b": [] }),
        deep,
    ]
}

/// The behavior every `Validator` promises, whatever engine is behind it.
fn assert_validator_contract(validator: &dyn Validator, valid: &[Value], invalid: &[Value]) {
    for input in valid {
        let outcome = validator.validate(input);
        assert!(outcome.is_valid(), "expected {input} to be valid");
        assert!(
            outcome
                .warnings
                .iter()
                .all(|w| w.severity == Severity::Warning)
        );
    }
    for input in invalid {
        let outcome = validator.validate(input);
        let errors = outcome
            .result
            .as_ref()
            .expect_err(&format!("expected {input} to be invalid"));
        assert!(
            !errors.is_empty(),
            "invalid result without errors for {input}"
        );
        assert!(errors.iter().all(|e| e.severity == Severity::Error));
        assert!(
            outcome
                .warnings
                .iter()
                .all(|w| w.severity == Severity::Warning)
        );
    }
    for input in arbitrary_documents() {
        // Must not panic, and the outcome must respect the same rules.
        let outcome = validator.validate(&input);
        if let Err(errors) = &outcome.result {
            assert!(!errors.is_empty());
            assert!(errors.iter().all(|e| e.severity == Severity::Error));
        }
        assert!(
            outcome
                .warnings
                .iter()
                .all(|w| w.severity == Severity::Warning)
        );
    }
}

// ---------------------------------------------------------------------------------------------
// from_fn (port of validatorAdapter.test.ts)
// ---------------------------------------------------------------------------------------------

fn number_validator() -> impl Validator {
    from_fn(|input: &Value| {
        if input.is_number() {
            Validation::valid(input.clone())
        } else {
            Validation::invalid(vec![Issue::error("NOT_A_NUMBER", "expected number")])
        }
    })
}

#[test]
fn from_fn_wraps_a_function_into_a_validator() {
    let validator = number_validator();

    let ok = validator.validate(&json!(42));
    assert_eq!(ok.result, Ok(json!(42)));
    assert!(ok.warnings.is_empty());

    let err = validator.validate(&json!("nope"));
    let errors = err.result.unwrap_err();
    assert_eq!(errors[0].code, "NOT_A_NUMBER");
    assert_eq!(errors[0].path, "");
}

#[test]
fn from_fn_validator_satisfies_the_contract() {
    assert_validator_contract(
        &number_validator(),
        &[json!(1), json!(2.5)],
        &[json!("x"), json!(null), json!([1])],
    );
}

#[test]
fn from_fn_validator_debug_does_not_require_debug_on_the_closure() {
    struct NotDebug(u8);
    let marker = NotDebug(1);
    let validator = from_fn(move |input: &Value| {
        assert_eq!(marker.0, 1);
        Validation::valid(input.clone())
    });
    assert!(format!("{validator:?}").contains("FnValidator"));
}

#[test]
fn from_fn_validator_keeps_warnings_on_both_outcomes() {
    let validator = from_fn(|input: &Value| {
        let warnings = vec![Issue::warning("W", "careful")];
        if input.is_null() {
            Validation::invalid(vec![Issue::error("E", "no")]).with_warnings(warnings)
        } else {
            Validation::valid(input.clone()).with_warnings(warnings)
        }
    });
    assert_eq!(validator.validate(&json!(1)).warnings.len(), 1);
    assert_eq!(validator.validate(&json!(null)).warnings.len(), 1);
    assert_validator_contract(&validator, &[json!(1)], &[json!(null)]);
}

#[test]
fn smart_pointers_and_references_are_validators() {
    fn takes_validator(v: &impl Validator) -> bool {
        v.validate(&json!(1)).is_valid()
    }
    let boxed: Box<dyn Validator> = Box::new(number_validator());
    let shared: Arc<dyn Validator> = Arc::new(number_validator());
    let plain = number_validator();
    assert!(takes_validator(&boxed));
    assert!(takes_validator(&shared));
    assert!(takes_validator(&&plain));
    assert!(!boxed.validate(&json!("x")).is_valid());
    assert_validator_contract(&boxed, &[json!(1)], &[json!("x")]);
    assert_validator_contract(&shared, &[json!(1)], &[json!("x")]);
}

#[test]
fn validators_can_be_stored_as_boxed_trait_objects_and_shared_across_threads() {
    let validators: Vec<Box<dyn Validator>> = vec![
        Box::new(number_validator()),
        Box::new(SerdeValidator::<Doc>::new()),
    ];
    std::thread::scope(|scope| {
        for validator in &validators {
            scope.spawn(move || {
                let _ = validator.validate(&json!(1));
            });
        }
    });
}

#[test]
fn a_custom_validator_can_be_written_by_an_external_user() {
    // Everything here goes through the public constructors only.
    let validator: FnValidator<_> = from_fn(|input: &Value| {
        let Some(items) = input.get("items").and_then(Value::as_array) else {
            return Validation::invalid(vec![
                Issue::error("MISSING_ITEMS", "Field \"items\" must be an array.")
                    .with_path("items"),
            ]);
        };
        let errors: Vec<Issue> = items
            .iter()
            .enumerate()
            .filter(|(_, item)| !item.is_string())
            .map(|(index, _)| {
                Issue::error("NOT_A_STRING", "Item must be a string.")
                    .with_path(format!("items[{index}]"))
                    .with_meta_entry("index", index)
            })
            .collect();
        let warnings = if items.is_empty() {
            vec![Issue::warning("EMPTY_ITEMS", "No items.").with_path("items")]
        } else {
            Vec::new()
        };
        if errors.is_empty() {
            Validation::valid(input.clone()).with_warnings(warnings)
        } else {
            Validation::invalid(errors).with_warnings(warnings)
        }
    });

    let outcome = validator.validate(&json!({ "items": ["a", 1, "b", null] }));
    let errors = outcome.result.unwrap_err();
    assert_eq!(errors.len(), 2);
    assert_eq!(errors[0].path, "items[1]");
    assert_eq!(errors[1].path, "items[3]");
    assert_eq!(errors[1].meta.as_ref().unwrap()["index"], json!(3));

    let empty = validator.validate(&json!({ "items": [] }));
    assert!(empty.is_valid());
    assert_eq!(empty.warnings[0].code, "EMPTY_ITEMS");

    assert_validator_contract(
        &validator,
        &[json!({ "items": ["a"] }), json!({ "items": [] })],
        &[json!({}), json!({ "items": [1] }), json!(null)],
    );
}

// ---------------------------------------------------------------------------------------------
// SerdeValidator
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Doc {
    version: u64,
    title: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default = "default_status")]
    status: String,
    items: Vec<Item>,
}

fn default_status() -> String {
    "draft".to_owned()
}

#[derive(Debug, Serialize, Deserialize)]
struct Item {
    sub: Sub,
}

#[derive(Debug, Serialize, Deserialize)]
struct Sub {
    flag: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct Renamed {
    #[serde(rename = "displayName")]
    display_name: String,
}

fn valid_doc() -> Value {
    json!({ "version": 1, "title": "t", "items": [{ "sub": { "flag": true } }] })
}

fn serde_errors(input: &Value) -> Vec<Issue> {
    SerdeValidator::<Doc>::new()
        .validate(input)
        .result
        .unwrap_err()
}

#[test]
fn serde_validator_satisfies_the_contract() {
    assert_validator_contract(
        &SerdeValidator::<Doc>::new(),
        &[
            valid_doc(),
            json!({ "version": 2, "title": "x", "tags": ["a"], "status": "ok", "items": [] }),
        ],
        &[
            json!(null),
            json!({}),
            json!([]),
            json!({ "version": 1, "title": "t" }),
            json!({ "version": "1", "title": "t", "items": [] }),
        ],
    );
}

#[test]
fn serde_validator_returns_the_reserialized_data_with_defaults_applied() {
    let outcome = SerdeValidator::<Doc>::new().validate(&valid_doc());
    assert_eq!(
        outcome.result,
        Ok(json!({
            "version": 1,
            "title": "t",
            "tags": [],
            "status": "draft",
            "items": [{ "sub": { "flag": true } }],
        }))
    );
    assert!(outcome.warnings.is_empty());
}

#[test]
fn serde_validator_applies_renames_in_the_returned_data() {
    let outcome = SerdeValidator::<Renamed>::new().validate(&json!({ "displayName": "Ada" }));
    assert_eq!(outcome.result, Ok(json!({ "displayName": "Ada" })));
}

#[test]
fn serde_validator_renders_nested_paths_with_dots_and_brackets() {
    let mut input = valid_doc();
    input["items"] = json!([{ "sub": { "flag": true } }, { "sub": { "flag": "yes" } }]);
    let errors = serde_errors(&input);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].path, "items[1].sub.flag");
    assert_eq!(errors[0].code, SERDE_INVALID);
    assert_eq!(errors[0].severity, Severity::Error);
    assert!(
        errors[0].message.contains("invalid type"),
        "{}",
        errors[0].message
    );
}

#[test]
fn serde_validator_renders_the_whole_document_as_an_empty_path() {
    let errors = serde_errors(&json!(42));
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].path, "");
    assert_eq!(errors[0].code, SERDE_INVALID);
}

#[test]
fn serde_validator_is_fail_fast_and_reports_exactly_one_issue() {
    // Three independent problems: wrong version type, wrong title type, missing items.
    let errors = serde_errors(&json!({ "version": "x", "title": 1 }));
    assert_eq!(errors.len(), 1);
}

#[test]
fn serde_validator_reports_unknown_fields_and_missing_fields() {
    let mut input = valid_doc();
    input["extra"] = json!(1);
    let errors = serde_errors(&input);
    assert_eq!(errors[0].path, "extra");
    assert!(
        errors[0].message.contains("unknown field `extra`"),
        "{}",
        errors[0].message
    );

    let errors = serde_errors(&json!({ "version": 1, "title": "t" }));
    assert!(
        errors[0].message.contains("missing field `items`"),
        "{}",
        errors[0].message
    );
}

#[test]
fn serde_validator_messages_carry_no_line_or_column_noise() {
    for input in [json!(42), json!({ "version": "x" }), json!(null)] {
        let message = &serde_errors(&input)[0].message;
        assert!(!message.contains("line"), "{message}");
        assert!(!message.contains("column"), "{message}");
    }
}

#[test]
fn serde_validator_renders_map_keys_and_sequence_indices() {
    #[derive(Serialize, Deserialize)]
    struct Nested {
        by_name: std::collections::BTreeMap<String, Vec<u8>>,
    }
    let errors = SerdeValidator::<Nested>::new()
        .validate(&json!({ "by_name": { "a": [1, 2], "b": [3, 300] } }))
        .result
        .unwrap_err();
    assert_eq!(errors[0].path, "by_name.b[1]");
}

/// Every key that the shared path formatter must quote, plus keys it must leave bare, with the
/// path it renders for `{ key: <bad value> }` nested under `outer`.
const PATH_KEY_CASES: [(&str, &str); 14] = [
    ("", "outer[\"\"]"),
    ("*", "outer[\"*\"]"),
    ("a.b", "outer[\"a.b\"]"),
    ("a[b", "outer[\"a[b\"]"),
    ("a]b", "outer[\"a]b\"]"),
    ("a\"b", "outer[\"a\\\"b\"]"),
    (" lead", "outer[\" lead\"]"),
    ("trail ", "outer[\"trail \"]"),
    ("\ttab", "outer[\"\\ttab\"]"),
    ("plain", "outer.plain"),
    ("first name", "outer.first name"),
    ("a*", "outer.a*"),
    ("0", "outer.0"),
    ("ключ", "outer.ключ"),
];

#[test]
fn serde_validator_quotes_keys_with_the_shared_path_formatter() {
    #[derive(Serialize, Deserialize)]
    struct Doc {
        outer: std::collections::BTreeMap<String, u8>,
    }
    for (key, expected) in PATH_KEY_CASES {
        let errors = SerdeValidator::<Doc>::new()
            .validate(&json!({ "outer": { key: 300 } }))
            .result
            .unwrap_err();
        assert_eq!(errors[0].path, expected, "path for key {key:?}");
    }
}

#[test]
fn serde_validator_renders_a_quoted_top_level_key_without_a_leading_dot() {
    let errors = SerdeValidator::<std::collections::BTreeMap<String, Vec<u8>>>::new()
        .validate(&json!({ "a.b": [1, 300] }))
        .result
        .unwrap_err();
    assert_eq!(errors[0].path, "[\"a.b\"][1]");
}

#[test]
fn serde_validator_renders_paths_exactly_as_before_for_plain_keys() {
    #[derive(Serialize, Deserialize)]
    struct Item {
        flag: bool,
    }
    #[derive(Serialize, Deserialize)]
    struct Doc {
        items: Vec<Item>,
    }
    let errors = SerdeValidator::<Doc>::new()
        .validate(&json!({ "items": [{ "flag": true }, { "flag": 1 }] }))
        .result
        .unwrap_err();
    assert_eq!(errors[0].path, "items[1].flag");
}

#[test]
fn serde_validator_reports_a_reserialization_failure_as_one_issue_with_an_empty_path() {
    use serde::Serializer;

    struct FailsToSerialize;
    impl Serialize for FailsToSerialize {
        fn serialize<S: Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("cannot serialize"))
        }
    }
    impl<'de> Deserialize<'de> for FailsToSerialize {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            serde::de::IgnoredAny::deserialize(d).map(|_| Self)
        }
    }
    let errors = SerdeValidator::<FailsToSerialize>::new()
        .validate(&json!({ "a": 1 }))
        .result
        .unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, SERDE_INVALID);
    assert_eq!(errors[0].path, "");
    assert!(
        errors[0].message.contains("cannot serialize"),
        "{}",
        errors[0].message
    );
}

#[test]
fn serde_validator_is_send_sync_copy_and_debug_for_any_type() {
    fn assert_traits<V: Validator + Copy + Clone + Default + std::fmt::Debug>() {}
    // `Rc<u8>` is neither `Send`, `Sync` nor `Copy`; the validator still is.
    fn assert_send_sync<V: Send + Sync + Copy + std::fmt::Debug>(_: &V) {}
    assert_traits::<SerdeValidator<Doc>>();
    assert_send_sync(&SerdeValidator::<std::rc::Rc<u8>>::default());
    assert!(format!("{:?}", SerdeValidator::<Doc>::new()).contains("SerdeValidator"));
}

// ---------------------------------------------------------------------------------------------
// JsonSchemaValidator
// ---------------------------------------------------------------------------------------------

#[cfg(feature = "jsonschema")]
mod json_schema {
    use super::{assert_validator_contract, valid_doc};
    use serde_json::{Value, json};
    use versioned_json::validation::{
        InvalidSchemaError, JSONSCHEMA_INVALID, JSONSCHEMA_PREFIX, JsonSchemaValidator,
    };
    use versioned_json::{Severity, Validator};

    fn schema() -> Value {
        json!({
            "type": "object",
            "required": ["version", "title", "items"],
            "properties": {
                "version": { "type": "integer" },
                "title": { "type": "string", "minLength": 1 },
                "items": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["sub"],
                        "properties": {
                            "sub": {
                                "type": "object",
                                "properties": { "flag": { "type": "boolean" } }
                            }
                        }
                    }
                }
            }
        })
    }

    fn validator() -> JsonSchemaValidator {
        JsonSchemaValidator::new(&schema()).unwrap()
    }

    #[test]
    fn json_schema_validator_satisfies_the_contract() {
        assert_validator_contract(
            &validator(),
            &[
                valid_doc(),
                json!({ "version": 3, "title": "x", "items": [], "extra": true }),
            ],
            &[json!(null), json!({}), json!([]), json!({ "version": "1" })],
        );
    }

    #[test]
    fn json_schema_validator_returns_the_input_unchanged_on_success() {
        let input = valid_doc();
        assert_eq!(validator().validate(&input).result, Ok(input));
    }

    #[test]
    fn json_schema_validator_reports_every_error() {
        let errors = validator()
            .validate(&json!({
                "version": "x",
                "title": "",
                "items": [{ "sub": { "flag": "yes" } }, {}],
            }))
            .result
            .unwrap_err();
        let mut summary: Vec<(String, String)> = errors
            .iter()
            .map(|e| (e.path.clone(), e.code.clone()))
            .collect();
        summary.sort();
        assert_eq!(
            summary,
            vec![
                ("items[0].sub.flag".to_owned(), "JSONSCHEMA_type".to_owned()),
                ("items[1]".to_owned(), "JSONSCHEMA_required".to_owned()),
                ("title".to_owned(), "JSONSCHEMA_minLength".to_owned()),
                ("version".to_owned(), "JSONSCHEMA_type".to_owned()),
            ]
        );
        assert!(errors.iter().all(|e| e.severity == Severity::Error));
        assert!(errors.iter().all(|e| e.code.starts_with(JSONSCHEMA_PREFIX)));
        assert!(errors.iter().all(|e| !e.message.is_empty()));
    }

    #[test]
    fn json_schema_validator_renders_the_whole_document_as_an_empty_path() {
        let errors = validator().validate(&json!(42)).result.unwrap_err();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].path, "");
        assert_eq!(errors[0].code, "JSONSCHEMA_type");
    }

    #[test]
    fn json_schema_validator_puts_the_schema_location_in_meta() {
        let errors = validator()
            .validate(&json!({
                "version": 1, "title": "t",
                "items": [{ "sub": { "flag": "yes" } }],
            }))
            .result
            .unwrap_err();
        assert_eq!(errors.len(), 1);
        let meta = errors[0].meta.as_ref().unwrap();
        assert_eq!(
            meta["schemaPath"],
            json!("/properties/items/items/properties/sub/properties/flag/type")
        );
    }

    #[test]
    fn json_schema_validator_treats_numeric_property_names_as_keys_not_indices() {
        let validator = JsonSchemaValidator::new(&json!({
            "properties": { "0": { "type": "string" }, "list": { "items": { "type": "string" } } }
        }))
        .unwrap();
        let errors = validator
            .validate(&json!({ "0": 1, "list": ["a", 2] }))
            .result
            .unwrap_err();
        let mut paths: Vec<_> = errors.iter().map(|e| e.path.as_str()).collect();
        paths.sort_unstable();
        assert_eq!(paths, ["0", "list[1]"]);
    }

    #[test]
    fn json_schema_validator_quotes_keys_with_the_shared_path_formatter() {
        let validator = JsonSchemaValidator::new(&json!({
            "properties": {
                "outer": { "additionalProperties": { "type": "string" } }
            }
        }))
        .unwrap();
        for (key, expected) in super::PATH_KEY_CASES {
            let errors = validator
                .validate(&json!({ "outer": { key: 1 } }))
                .result
                .unwrap_err();
            assert_eq!(errors[0].path, expected, "path for key {key:?}");
        }
    }

    #[test]
    fn json_schema_validator_renders_quoted_keys_next_to_indices() {
        let validator = JsonSchemaValidator::new(&json!({
            "additionalProperties": { "items": { "type": "string" } }
        }))
        .unwrap();
        let errors = validator
            .validate(&json!({ "a.b": ["x", 2] }))
            .result
            .unwrap_err();
        assert_eq!(errors[0].path, "[\"a.b\"][1]");
    }

    #[test]
    fn json_schema_validator_rejects_an_invalid_schema() {
        let error: InvalidSchemaError =
            JsonSchemaValidator::new(&json!({ "type": 12 })).unwrap_err();
        let message = error.to_string();
        assert!(message.starts_with("invalid JSON Schema"), "{message}");
        assert!(message.len() > "invalid JSON Schema".len());
    }

    #[test]
    fn json_schema_fallback_code_is_prefixed_consistently() {
        assert_eq!(JSONSCHEMA_PREFIX, "JSONSCHEMA_");
        assert!(JSONSCHEMA_INVALID.starts_with(JSONSCHEMA_PREFIX));
    }

    #[test]
    fn json_schema_validator_is_cloneable_debug_and_boxable() {
        let boxed: Box<dyn Validator> = Box::new(validator());
        assert!(boxed.validate(&valid_doc()).is_valid());
        assert!(format!("{:?}", validator()).contains("JsonSchemaValidator"));
    }
}

// ---------------------------------------------------------------------------------------------
// GardeValidator
// ---------------------------------------------------------------------------------------------

#[cfg(feature = "garde")]
mod garde {
    use super::assert_validator_contract;
    use serde::{Deserialize, Serialize};
    use serde_json::json;
    use versioned_json::validation::{GARDE_INVALID, GardeValidator, SERDE_INVALID};
    use versioned_json::{Severity, Validator};

    #[derive(Debug, Serialize, Deserialize, garde::Validate)]
    struct Item {
        #[garde(length(min = 1))]
        name: String,
        #[garde(range(min = 0, max = 10))]
        qty: u8,
    }

    #[derive(Debug, Serialize, Deserialize, garde::Validate)]
    struct Order {
        #[garde(length(min = 3))]
        title: String,
        #[serde(default = "default_status")]
        #[garde(skip)]
        status: String,
        #[garde(dive)]
        items: Vec<Item>,
    }

    fn default_status() -> String {
        "draft".to_owned()
    }

    fn validator() -> GardeValidator<Order> {
        GardeValidator::new()
    }

    fn valid_order() -> serde_json::Value {
        json!({ "title": "abc", "items": [{ "name": "a", "qty": 1 }] })
    }

    #[test]
    fn garde_validator_satisfies_the_contract() {
        assert_validator_contract(
            &validator(),
            &[
                valid_order(),
                json!({ "title": "long title", "status": "sent", "items": [] }),
            ],
            &[
                json!(null),
                json!({}),
                json!([]),
                json!({ "title": "ab", "items": [] }),
                json!({ "title": "abc", "items": [{ "name": "", "qty": 1 }] }),
                json!({ "title": "abc", "items": [{ "name": "a", "qty": 300 }] }),
            ],
        );
    }

    #[test]
    fn garde_validator_reports_every_rule_violation_at_once() {
        let errors = validator()
            .validate(&json!({
                "title": "ab",
                "items": [
                    { "name": "ok", "qty": 1 },
                    { "name": "", "qty": 11 },
                ],
            }))
            .result
            .unwrap_err();
        let mut paths: Vec<&str> = errors.iter().map(|e| e.path.as_str()).collect();
        paths.sort_unstable();
        assert_eq!(paths, ["items[1].name", "items[1].qty", "title"]);
        assert!(errors.iter().all(|e| e.severity == Severity::Error));
        assert!(errors.iter().all(|e| e.code == GARDE_INVALID));
        assert!(errors.iter().all(|e| !e.message.is_empty()));
    }

    #[test]
    fn garde_validator_uses_the_garde_message() {
        let errors = validator()
            .validate(&json!({ "title": "ab", "items": [] }))
            .result
            .unwrap_err();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].path, "title");
        assert_eq!(errors[0].message, "length is lower than 3");
    }

    #[test]
    fn garde_validator_reports_a_structural_failure_as_one_serde_issue() {
        // `qty` has the wrong type AND `title` would break a rule: serde fails first, alone.
        let errors = validator()
            .validate(&json!({
                "title": "ab",
                "items": [{ "name": "a", "qty": "many" }],
            }))
            .result
            .unwrap_err();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].code, SERDE_INVALID);
        assert_eq!(errors[0].path, "items[0].qty");
        assert_eq!(errors[0].severity, Severity::Error);
    }

    #[test]
    fn garde_validator_reports_a_missing_field_as_a_serde_issue() {
        let errors = validator()
            .validate(&json!({ "title": "abc" }))
            .result
            .unwrap_err();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].code, SERDE_INVALID);
    }

    #[test]
    fn garde_codes_are_documented_and_stable() {
        assert_eq!(GARDE_INVALID, "GARDE_INVALID");
        assert_eq!(SERDE_INVALID, "SERDE_INVALID");
    }

    #[test]
    fn garde_validator_returns_the_reserialized_data_with_defaults_applied() {
        let outcome = validator().validate(&valid_order());
        assert_eq!(
            outcome.result,
            Ok(json!({
                "title": "abc",
                "status": "draft",
                "items": [{ "name": "a", "qty": 1 }],
            }))
        );
        assert!(outcome.warnings.is_empty());
    }

    #[test]
    fn garde_validator_renders_a_rule_violation_at_the_document_root_as_an_empty_path() {
        #[derive(Serialize, Deserialize, garde::Validate)]
        #[garde(transparent)]
        struct Name(#[garde(length(min = 2))] String);

        let errors = GardeValidator::<Name>::new()
            .validate(&json!("a"))
            .result
            .unwrap_err();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].path, "");
    }

    #[test]
    fn garde_validator_renders_map_keys_and_top_level_sequence_indices() {
        #[derive(Serialize, Deserialize, garde::Validate)]
        struct Catalog {
            #[garde(dive)]
            by_name: std::collections::BTreeMap<String, Item>,
        }

        let errors = GardeValidator::<Catalog>::new()
            .validate(&json!({
                "by_name": { "a": { "name": "x", "qty": 1 }, "b": { "name": "", "qty": 1 } },
            }))
            .result
            .unwrap_err();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].path, "by_name.b.name");

        let errors = GardeValidator::<Vec<Item>>::new()
            .validate(&json!([{ "name": "a", "qty": 1 }, { "name": "", "qty": 1 }]))
            .result
            .unwrap_err();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].path, "[1].name");
    }

    #[test]
    fn garde_validator_is_send_sync_copy_and_debug_for_any_type() {
        fn assert_traits<V: Validator + Copy + Clone + Default + std::fmt::Debug>() {}
        fn assert_send_sync<V: Send + Sync + Copy + std::fmt::Debug>(_: &V) {}
        assert_traits::<GardeValidator<Order>>();
        assert_send_sync(&GardeValidator::<std::rc::Rc<u8>>::default());
        assert!(format!("{:?}", validator()).contains("GardeValidator"));
    }

    #[test]
    fn garde_validator_works_boxed_for_an_external_user_type() {
        // What a user of the crate writes: derive serde and garde, hand the validator over.
        #[derive(Deserialize, Serialize, garde::Validate)]
        struct Signup {
            #[garde(length(min = 3, max = 16))]
            username: String,
            #[garde(range(min = 18))]
            age: u8,
        }

        let boxed: Box<dyn Validator> = Box::new(GardeValidator::<Signup>::new());
        assert!(
            boxed
                .validate(&json!({ "username": "ada", "age": 36 }))
                .is_valid()
        );
        let errors = boxed
            .validate(&json!({ "username": "al", "age": 12 }))
            .result
            .unwrap_err();
        assert_eq!(errors.len(), 2);
    }
}
