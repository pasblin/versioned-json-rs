//! Deprecation paths and the deprecation walker: grammar, path walking and warning shape.

use proptest::prelude::*;
use serde_json::{Map, Value, json};
use versioned_json::codes;
use versioned_json::deprecation::{
    DeprecatedField, DeprecationPath, PathError, PathSegment, collect_deprecation_warnings,
};
use versioned_json::{Issue, Severity};

fn key(name: &str) -> PathSegment {
    PathSegment::Key(name.to_owned())
}

#[allow(
    clippy::unwrap_used,
    reason = "test helper over literals that must parse"
)]
fn path(text: &str) -> DeprecationPath {
    DeprecationPath::parse(text).unwrap()
}

#[allow(
    clippy::unwrap_used,
    reason = "test helper over literals that must be invalid"
)]
fn parse_error(text: &str) -> PathError {
    DeprecationPath::parse(text).unwrap_err()
}

#[allow(
    clippy::unwrap_used,
    reason = "test helper over literals that must be valid"
)]
fn field<V: versioned_json::Version>(text: &str, since: V) -> DeprecatedField<V> {
    DeprecatedField::new(text, since).unwrap()
}

fn object(value: &Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

/// Concrete `(path, value)` pairs found by walking `text` over `doc`.
fn hits(doc: &Value, text: &str) -> Vec<(String, Value)> {
    path(text)
        .find(doc)
        .into_iter()
        .map(|hit| (hit.path, hit.value.clone()))
        .collect()
}

// ---- Path grammar (ports of path.test.ts `parsePath`) ----

#[test]
fn parses_a_bare_key() {
    assert_eq!(path("foo").segments(), [key("foo")]);
}

#[test]
fn parses_dotted_keys() {
    assert_eq!(
        path("foo.bar.baz").segments(),
        [key("foo"), key("bar"), key("baz")]
    );
}

#[test]
fn parses_numeric_indices() {
    assert_eq!(
        path("foo[0]").segments(),
        [key("foo"), PathSegment::Index(0)]
    );
    assert_eq!(
        path("foo[12].bar").segments(),
        [key("foo"), PathSegment::Index(12), key("bar")]
    );
}

#[test]
fn parses_wildcards() {
    assert_eq!(
        path("items[*].sub.flag").segments(),
        [key("items"), PathSegment::Wildcard, key("sub"), key("flag")]
    );
}

#[test]
fn parses_nested_wildcards_and_leading_indices() {
    assert_eq!(
        path("items[*].children[*].name").segments(),
        [
            key("items"),
            PathSegment::Wildcard,
            key("children"),
            PathSegment::Wildcard,
            key("name")
        ]
    );
    assert_eq!(path("[0].a").segments(), [PathSegment::Index(0), key("a")]);
}

#[test]
fn display_and_as_str_return_the_declared_text() {
    let parsed = path("items[*].sub.flag");
    assert_eq!(parsed.as_str(), "items[*].sub.flag");
    assert_eq!(parsed.to_string(), "items[*].sub.flag");
}

#[test]
fn from_str_matches_parse() {
    assert_eq!(
        "a.b[0]".parse::<DeprecationPath>(),
        DeprecationPath::parse("a.b[0]")
    );
    assert!("a..b".parse::<DeprecationPath>().is_err());
}

#[test]
fn rejects_an_empty_path() {
    let error = parse_error("");
    assert_eq!(error.path(), "");
    assert_eq!(error.position(), 0);
    assert_eq!(error.reason(), "path is empty");
}

/// Mirrors the `it.each` table of `path.test.ts`, plus the exact position and reason the
/// TypeScript `InvalidPathError` reports for each input.
#[test]
fn rejects_malformed_paths_with_position_and_reason() {
    let cases: &[(&str, usize, &str)] = &[
        (".foo", 0, "unexpected leading \".\""),
        ("foo.", 4, "trailing \".\""),
        ("foo..bar", 4, "expected a key after \".\""),
        ("foo[", 3, "unterminated \"[\""),
        ("foo[]", 4, "empty index \"[]\""),
        (
            "foo[-1]",
            4,
            "invalid index \"-1\" (expected non-negative integer or \"*\")",
        ),
        (
            "foo[01]",
            4,
            "invalid index \"01\" (expected non-negative integer or \"*\")",
        ),
        (
            "foo[a]",
            4,
            "invalid index \"a\" (expected non-negative integer or \"*\")",
        ),
        ("foo]", 3, "unmatched \"]\""),
    ];
    for &(input, position, reason) in cases {
        let error = parse_error(input);
        assert_eq!(error.path(), input, "path of {input:?}");
        assert_eq!(error.position(), position, "position of {input:?}");
        assert_eq!(error.reason(), reason, "reason of {input:?}");
    }
}

#[test]
fn rejects_the_other_malformed_shapes_the_typescript_parser_rejects() {
    let cases: &[(&str, usize, &str)] = &[
        ("a.[0]", 2, "expected a key after \".\""),
        ("a.]", 2, "expected a key after \".\""),
        ("a[0]]", 4, "unmatched \"]\""),
        (
            "a[ 1 ]",
            2,
            "invalid index \" 1 \" (expected non-negative integer or \"*\")",
        ),
        (
            "a[**]",
            2,
            "invalid index \"**\" (expected non-negative integer or \"*\")",
        ),
        (
            "a[[0]",
            2,
            "invalid index \"[0\" (expected non-negative integer or \"*\")",
        ),
        (
            "a[1.5]",
            2,
            "invalid index \"1.5\" (expected non-negative integer or \"*\")",
        ),
        ("[", 0, "unterminated \"[\""),
        ("[]", 1, "empty index \"[]\""),
        ("]", 0, "unmatched \"]\""),
        (".", 0, "unexpected leading \".\""),
    ];
    for &(input, position, reason) in cases {
        let error = parse_error(input);
        assert_eq!(error.position(), position, "position of {input:?}");
        assert_eq!(error.reason(), reason, "reason of {input:?}");
    }
}

#[test]
fn rejects_an_index_that_does_not_fit_in_usize() {
    let error = parse_error("a[99999999999999999999999999]");
    assert_eq!(error.position(), 2);
    assert_eq!(
        error.reason(),
        "index \"99999999999999999999999999\" is too large"
    );
}

#[test]
fn path_error_display_is_lowercase_without_trailing_period() {
    assert_eq!(
        parse_error("foo.").to_string(),
        "invalid path \"foo.\" at position 4: trailing \".\""
    );
    assert_eq!(
        parse_error("").to_string(),
        "invalid path \"\" at position 0: path is empty"
    );
}

#[test]
fn keys_may_contain_any_character_outside_the_separators() {
    assert_eq!(path("a b.c-d").segments(), [key("a b"), key("c-d")]);
    assert_eq!(path("naïve.ключ").segments(), [key("naïve"), key("ключ")]);
}

#[test]
fn rejects_a_key_right_after_a_closing_bracket() {
    let error = parse_error("a[0]b");
    assert_eq!(error.position(), 4);
    assert_eq!(error.reason(), "expected \".\" before a key after \"]\"");
    assert_eq!(parse_error("a[*]b").position(), 4);
    assert_eq!(parse_error("a[\"x\"]b").position(), 6);
    // A dot or another bracket after `]` stays valid.
    assert!(DeprecationPath::parse("a[0].b").is_ok());
    assert!(DeprecationPath::parse("a[0][1]").is_ok());
}

#[test]
fn rejects_a_bare_key_with_leading_or_trailing_whitespace() {
    let cases: &[(&str, usize, &str)] = &[
        (
            " items",
            0,
            "key has leading whitespace; use a quoted key such as [\" items\"]",
        ),
        (
            "items[*]. name",
            9,
            "key has leading whitespace; use a quoted key such as [\" name\"]",
        ),
        (
            "items ",
            5,
            "key has trailing whitespace; use a quoted key such as [\"items \"]",
        ),
        (
            "a.b \t.c",
            3,
            "key has trailing whitespace; use a quoted key such as [\"b \\t\"]",
        ),
        (
            "   ",
            0,
            "key has leading whitespace; use a quoted key such as [\"   \"]",
        ),
    ];
    for &(input, position, reason) in cases {
        let error = parse_error(input);
        assert_eq!(error.position(), position, "position of {input:?}");
        assert_eq!(error.reason(), reason, "reason of {input:?}");
    }
}

#[test]
fn keeps_inner_whitespace_in_bare_keys_valid() {
    assert_eq!(path("first name").segments(), [key("first name")]);
    assert_eq!(
        path("a.first  name[0]").segments(),
        [key("a"), key("first  name"), PathSegment::Index(0)]
    );
}

#[test]
fn rejects_a_bare_star_key_and_suggests_the_bracket_forms() {
    let reason = "bare \"*\" is not a key; use \"[*]\" for every array element or [\"*\"] for the literal key \"*\"";
    for (input, position) in [("*", 0), ("a.*.b", 2), ("a.*", 2), ("*.a", 0)] {
        let error = parse_error(input);
        assert_eq!(error.position(), position, "position of {input:?}");
        assert_eq!(error.reason(), reason, "reason of {input:?}");
    }
    // Keys that merely contain a star stay valid.
    assert_eq!(path("a*").segments(), [key("a*")]);
    assert_eq!(path("**").segments(), [key("**")]);
}

#[test]
fn parses_quoted_keys_in_every_position() {
    assert_eq!(path("[\"a.b\"]").segments(), [key("a.b")]);
    assert_eq!(path("[\"a.b\"].x").segments(), [key("a.b"), key("x")]);
    assert_eq!(
        path("a[\"b.c\"][0]").segments(),
        [key("a"), key("b.c"), PathSegment::Index(0)]
    );
    assert_eq!(
        path("a.b[\"c\"][*]").segments(),
        [key("a"), key("b"), key("c"), PathSegment::Wildcard]
    );
    assert_eq!(path("[\"*\"]").segments(), [key("*")]);
    assert_eq!(path("[\"\"]").segments(), [key("")]);
    assert_eq!(path("[\" padded \"]").segments(), [key(" padded ")]);
    assert_eq!(path("[\"a]b[c\"]").segments(), [key("a]b[c")]);
}

#[test]
fn quoted_keys_decode_json_escapes() {
    assert_eq!(path(r#"["a\"b"]"#).segments(), [key("a\"b")]);
    assert_eq!(path(r#"["a\\b"]"#).segments(), [key("a\\b")]);
    assert_eq!(path(r#"["tab\there"]"#).segments(), [key("tab\there")]);
    assert_eq!(path(r#"["\u00e9\u0041"]"#).segments(), [key("éA")]);
    assert_eq!(path(r#"["\ud83d\ude00"]"#).segments(), [key("\u{1F600}")]);
}

#[test]
fn quoted_paths_keep_their_declared_text() {
    let text = r#"a["b.c"][0].d["\u00e9"]"#;
    let parsed = path(text);
    assert_eq!(parsed.as_str(), text);
    assert_eq!(parsed.to_string(), text);
}

#[test]
fn rejects_malformed_quoted_keys_with_positions() {
    let cases: &[(&str, usize, &str)] = &[
        ("[\"abc", 1, "unterminated string literal"),
        ("a[\"abc]", 2, "unterminated string literal"),
        ("a[\"abc\\\"]", 2, "unterminated string literal"),
        ("[\"a\"", 4, "expected \"]\" after the quoted key"),
        ("[\"a\"x]", 4, "expected \"]\" after the quoted key"),
        ("[\"a\" ]", 4, "expected \"]\" after the quoted key"),
    ];
    for &(input, position, reason) in cases {
        let error = parse_error(input);
        assert_eq!(error.position(), position, "position of {input:?}");
        assert_eq!(error.reason(), reason, "reason of {input:?}");
    }
}

#[test]
fn rejects_invalid_escapes_in_quoted_keys() {
    for (input, position) in [(r#"["a\x"]"#, 4), (r#"["\u12"]"#, 6), ("[\"a\nb\"]", 1)] {
        let error = parse_error(input);
        assert_eq!(error.path(), input);
        assert_eq!(error.position(), position, "position of {input:?}");
        assert!(
            error.reason().starts_with("invalid string literal: "),
            "reason of {input:?}: {}",
            error.reason()
        );
        assert!(!error.reason().contains(" at line "), "{}", error.reason());
    }
}

#[test]
fn previously_valid_paths_still_parse_and_render_as_before() {
    for text in ["a.b", "tags[0]", "items[*].x", "a[*].b[*].c", "a[0][1].b"] {
        assert_eq!(path(text).as_str(), text);
    }
    let doc = json!({
        "a": { "b": 1 },
        "tags": ["x"],
        "items": [{ "x": 1 }, { "x": 2 }],
        "n": [{ "m": [{ "c": 1 }] }]
    });
    assert_eq!(hits(&doc, "a.b"), [("a.b".to_owned(), json!(1))]);
    assert_eq!(hits(&doc, "tags[0]"), [("tags[0]".to_owned(), json!("x"))]);
    assert_eq!(
        hits(&doc, "items[*].x"),
        [
            ("items[0].x".to_owned(), json!(1)),
            ("items[1].x".to_owned(), json!(2))
        ]
    );
    assert_eq!(
        hits(&doc, "n[*].m[*].c"),
        [("n[0].m[0].c".to_owned(), json!(1))]
    );
    assert_eq!(hits(&json!([{ "a": 1 }]), "[0].a")[0].0, "[0].a");
}

#[test]
fn positions_are_byte_offsets() {
    // `é` is two bytes, so the trailing dot sits at byte 3 (it would be char 2).
    assert_eq!(parse_error("é.").position(), 3);
}

// ---- Path walking (ports of path.test.ts `walkPath`) ----

fn walk_doc() -> Value {
    json!({
        "label": "demo",
        "items": [
            { "sub": { "flag": true } },
            { "sub": { "flag": false } },
            { "sub": { "flag": null } },
        ],
        "nested": { "a": { "b": 42 } },
    })
}

#[test]
fn resolves_a_single_key() {
    assert_eq!(
        hits(&walk_doc(), "label"),
        [("label".to_owned(), json!("demo"))]
    );
}

#[test]
fn resolves_a_nested_key() {
    assert_eq!(
        hits(&walk_doc(), "nested.a.b"),
        [("nested.a.b".to_owned(), json!(42))]
    );
}

#[test]
fn resolves_an_explicit_index() {
    assert_eq!(
        hits(&walk_doc(), "items[1].sub.flag"),
        [("items[1].sub.flag".to_owned(), json!(false))]
    );
}

#[test]
fn expands_wildcards_over_every_element_in_document_order() {
    assert_eq!(
        hits(&walk_doc(), "items[*].sub.flag"),
        [
            ("items[0].sub.flag".to_owned(), json!(true)),
            ("items[1].sub.flag".to_owned(), json!(false)),
            ("items[2].sub.flag".to_owned(), Value::Null),
        ]
    );
}

#[test]
fn nested_wildcards_expand_in_document_order() {
    let doc = json!({
        "parents": [
            { "children": [{ "id": 1 }, { "id": 2 }] },
            { "children": [{ "id": 3 }] },
        ]
    });
    let paths: Vec<String> = hits(&doc, "parents[*].children[*].id")
        .into_iter()
        .map(|(concrete, _)| concrete)
        .collect();
    assert_eq!(
        paths,
        [
            "parents[0].children[0].id",
            "parents[0].children[1].id",
            "parents[1].children[0].id",
        ]
    );
}

#[test]
fn returns_no_hits_when_a_segment_does_not_match() {
    let doc = walk_doc();
    assert!(hits(&doc, "items[99].sub.flag").is_empty());
    assert!(hits(&doc, "does.not.exist").is_empty());
    assert!(hits(&doc, "label[*]").is_empty()); // not an array
}

#[test]
fn key_segments_skip_null_and_arrays() {
    assert!(hits(&json!({ "a": null }), "a.b").is_empty());
    assert!(hits(&json!({ "a": [1, 2] }), "a.b").is_empty());
}

#[test]
fn index_segments_skip_non_arrays() {
    assert!(hits(&json!({ "foo": { "0": "x" } }), "foo[0]").is_empty());
    assert!(hits(&json!({ "foo": null }), "foo[0]").is_empty());
}

#[test]
fn a_present_null_value_is_a_hit() {
    assert_eq!(
        hits(&json!({ "a": null }), "a"),
        [("a".to_owned(), Value::Null)]
    );
}

#[test]
fn a_root_array_can_be_walked_with_a_leading_index() {
    assert_eq!(
        hits(&json!([{ "a": 1 }, { "a": 2 }]), "[*].a"),
        [
            ("[0].a".to_owned(), json!(1)),
            ("[1].a".to_owned(), json!(2))
        ]
    );
}

#[test]
fn quoted_keys_address_keys_that_the_bare_syntax_cannot() {
    let doc = json!({
        "a.b": 1,
        "*": 2,
        "": 3,
        "q\"uote": 4,
        "back\\slash": 5,
        "a": { "b": [ { "c.d": 6 } ] },
        "x": 7
    });
    let found = |text: &str| hits(&doc, text);
    assert_eq!(found("[\"a.b\"]"), [("[\"a.b\"]".to_owned(), json!(1))]);
    assert_eq!(found("[\"*\"]"), [("[\"*\"]".to_owned(), json!(2))]);
    assert_eq!(found("[\"\"]"), [("[\"\"]".to_owned(), json!(3))]);
    assert_eq!(
        found(r#"["q\"uote"]"#),
        [(r#"["q\"uote"]"#.to_owned(), json!(4))]
    );
    assert_eq!(
        found(r#"["back\\slash"]"#),
        [("back\\slash".to_owned(), json!(5))]
    );
    assert_eq!(
        found("a.b[*][\"c.d\"]"),
        [("a.b[0][\"c.d\"]".to_owned(), json!(6))]
    );
    // A backslash alone does not force quoting in the rendered path.
    // A quoted key that needs no quoting renders bare, with the usual dot joining.
    assert_eq!(found("[\"x\"]"), [("x".to_owned(), json!(7))]);
    // A quoted key is a key, never a wildcard.
    assert!(hits(&json!({ "a": [1, 2] }), "a[\"*\"]").is_empty());
}

#[test]
fn rendered_hit_paths_quote_a_key_if_and_only_if_it_needs_it() {
    let keys = [
        ("", true),
        ("*", true),
        ("a.b", true),
        ("a[b", true),
        ("a]b", true),
        ("a\"b", true),
        (" lead", true),
        ("trail ", true),
        ("\ttab", true),
        ("plain", false),
        ("first name", false),
        ("a*", false),
        ("ключ", false),
    ];
    for (name, quoted) in keys {
        let doc = json!({ "outer": { name: 1 } });
        let declared = format!("outer[{}]", serde_json::to_string(name).unwrap_or_default());
        let found = hits(&doc, &declared);
        assert_eq!(found.len(), 1, "hit for {name:?}");
        let expected = if quoted {
            format!("outer[{}]", serde_json::to_string(name).unwrap_or_default())
        } else {
            format!("outer.{name}")
        };
        assert_eq!(found[0].0, expected, "rendering of {name:?}");
    }
}

#[test]
fn rendered_hit_paths_never_put_a_dot_before_a_quoted_key_or_an_index() {
    let doc = json!({ "a": [{ "b.c": { "d": [1] } }] });
    assert_eq!(
        hits(&doc, "a[0][\"b.c\"].d[0]"),
        [("a[0][\"b.c\"].d[0]".to_owned(), json!(1))]
    );
    // The first segment is quoted without a leading dot either.
    let doc = json!({ "a.b": { "c": 1 } });
    assert_eq!(hits(&doc, "[\"a.b\"].c")[0].0, "[\"a.b\"].c");
}

#[test]
fn a_wildcard_matches_arrays_only() {
    let doc = json!({ "a": { "0": 1, "1": 2 }, "b": "text", "c": null });
    assert!(hits(&doc, "a[*]").is_empty());
    assert!(hits(&doc, "b[*]").is_empty());
    assert!(hits(&doc, "c[*]").is_empty());
}

#[test]
fn a_key_present_with_null_counts_as_present_through_quoted_keys_too() {
    let doc = json!({ "a.b": null, "plain": null });
    assert_eq!(
        hits(&doc, "[\"a.b\"]"),
        [("[\"a.b\"]".to_owned(), Value::Null)]
    );
    assert_eq!(hits(&doc, "plain"), [("plain".to_owned(), Value::Null)]);
    let fields = [field("[\"a.b\"]", 1_u64)];
    let warnings = collect_deprecation_warnings(&doc, &fields);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].path, "[\"a.b\"]");
    let meta = warnings[0]
        .meta
        .as_ref()
        .and_then(|meta| meta.get("declaredPath"));
    assert_eq!(meta, Some(&json!("[\"a.b\"]")));
}

#[test]
fn hits_borrow_from_the_document() {
    let doc = json!({ "a": { "b": 1 } });
    let parsed = path("a.b");
    let found = parsed.find(&doc);
    assert_eq!(found.len(), 1);
    let expected: *const Value = &raw const doc["a"]["b"];
    assert!(
        found
            .first()
            .is_some_and(|hit| std::ptr::eq(hit.value, expected))
    );
}

// ---- DeprecatedField ----

#[test]
fn a_deprecated_field_rejects_an_invalid_path_at_construction() {
    let error = DeprecatedField::new("items[", 2_u64).unwrap_err();
    assert_eq!(error.position(), 5);
    assert_eq!(error.reason(), "unterminated \"[\"");
}

#[test]
fn a_deprecated_field_exposes_what_it_was_built_with() {
    let built = field("old.name", 3_u64)
        .with_planned_removal(5)
        .with_replacement("new.name")
        .with_reason("renamed");
    assert_eq!(built.path().as_str(), "old.name");
    assert_eq!(*built.since_version(), 3);
    assert_eq!(built.planned_removal_version(), Some(&5));
    assert_eq!(built.replacement(), Some("new.name"));
    assert_eq!(built.reason(), Some("renamed"));

    let bare = field("old.name", 3_u64);
    assert_eq!(bare.planned_removal_version(), None);
    assert_eq!(bare.replacement(), None);
    assert_eq!(bare.reason(), None);
}

// ---- collect_deprecation_warnings (ports of deprecationWalker.test.ts) ----

#[test]
fn no_deprecated_fields_yield_no_warnings() {
    let none: [DeprecatedField<u64>; 0] = [];
    assert!(collect_deprecation_warnings(&json!({ "any": "thing" }), &none).is_empty());
}

#[test]
fn no_warnings_when_no_deprecated_field_is_present() {
    let fields = [field("oldField", 2_u64)];
    assert!(collect_deprecation_warnings(&json!({ "other": 1 }), &fields).is_empty());
}

#[test]
fn emits_one_warning_per_present_deprecated_field() {
    let fields = [field("items[*].sub.flag", 4_u64)
        .with_planned_removal(6)
        .with_replacement("items[*].sub.flaggedAt")
        .with_reason("moved under a structured object")];
    let doc = json!({
        "items": [
            { "sub": { "flag": true } },
            { "sub": { "flag": false } },
            { "sub": {} },
        ]
    });

    let warnings = collect_deprecation_warnings(&doc, &fields);

    assert_eq!(warnings.len(), 2);
    for warning in &warnings {
        assert_eq!(warning.severity, Severity::Warning);
        assert_eq!(warning.code, codes::DEPRECATED_FIELD);
        assert_eq!(warning.stage, None);
        assert!(warning.message.contains("deprecated since version 4"));
        assert!(
            warning
                .message
                .contains("scheduled for removal in version 6")
        );
        assert!(warning.message.contains("moved under a structured object"));
        assert!(warning.message.contains("items[*].sub.flaggedAt"));
    }
    let paths: Vec<&str> = warnings.iter().map(|w| w.path.as_str()).collect();
    assert_eq!(paths, ["items[0].sub.flag", "items[1].sub.flag"]);
}

#[test]
fn includes_structured_meta_for_tooling() {
    let fields = [field("oldName", 3_u64)
        .with_planned_removal(5)
        .with_replacement("newName")
        .with_reason("renamed")];

    let warnings = collect_deprecation_warnings(&json!({ "oldName": "x" }), &fields);

    assert_eq!(
        warnings.first().and_then(|w| w.meta.clone()),
        Some(object(&json!({
            "declaredPath": "oldName",
            "sinceVersion": 3,
            "plannedRemovalVersion": 5,
            "replacement": "newName",
            "reason": "renamed",
        })))
    );
}

#[test]
fn omits_optional_meta_entries_when_not_provided() {
    let fields = [field("oldName", 3_u64)];

    let warnings = collect_deprecation_warnings(&json!({ "oldName": "x" }), &fields);

    let warning = warnings.first();
    assert_eq!(
        warning.and_then(|w| w.meta.clone()),
        Some(object(
            &json!({ "declaredPath": "oldName", "sinceVersion": 3 })
        ))
    );
    assert_eq!(
        warning.map(|w| w.message.as_str()),
        Some("Field \"oldName\" is deprecated since version 3.")
    );
}

#[test]
fn builds_the_documented_message_with_the_concrete_path_and_the_declared_replacement() {
    let fields = [field("parents[*].children[*].oldId", 3_u64)
        .with_planned_removal(5)
        .with_replacement("parents[*].children[*].id")
        .with_reason("renamed for clarity")];
    let doc = json!({ "parents": [{ "children": [{}, { "oldId": 7 }] }] });

    let warnings = collect_deprecation_warnings(&doc, &fields);

    assert_eq!(
        warnings
            .iter()
            .map(|w| w.message.as_str())
            .collect::<Vec<_>>(),
        [
            "Field \"parents[0].children[1].oldId\" is deprecated since version 3 and is scheduled for removal in version 5; use \"parents[*].children[*].id\" instead (renamed for clarity)."
        ]
    );
    assert_eq!(
        warnings.first().map(|w| w.path.as_str()),
        Some("parents[0].children[1].oldId")
    );
}

#[test]
fn empty_replacement_and_reason_are_left_out_of_the_message_but_not_of_the_meta() {
    let fields = [field("a", 1_u64).with_replacement("").with_reason("")];

    let warnings = collect_deprecation_warnings(&json!({ "a": 1 }), &fields);

    assert_eq!(
        warnings.first().map(|w| w.message.as_str()),
        Some("Field \"a\" is deprecated since version 1.")
    );
    assert_eq!(
        warnings.first().and_then(|w| w.meta.clone()),
        Some(object(&json!({
            "declaredPath": "a",
            "sinceVersion": 1,
            "replacement": "",
            "reason": "",
        })))
    );
}

#[test]
fn warnings_follow_declaration_order_then_document_order() {
    let fields = [field("b", 1_u64), field("a[*]", 1_u64)];
    let doc = json!({ "a": [1, 2], "b": true });

    let warnings = collect_deprecation_warnings(&doc, &fields);

    let paths: Vec<&str> = warnings.iter().map(|w| w.path.as_str()).collect();
    assert_eq!(paths, ["b", "a[0]", "a[1]"]);
}

#[test]
fn a_present_null_value_still_warns() {
    let fields = [field("a", 1_u64)];
    assert_eq!(
        collect_deprecation_warnings(&json!({ "a": null }), &fields).len(),
        1
    );
}

#[test]
fn string_versions_render_with_display_in_messages_and_with_to_json_in_meta() {
    let fields = [field("old", "2024-01".to_owned()).with_planned_removal("2025-01".to_owned())];

    let warnings = collect_deprecation_warnings(&json!({ "old": 1 }), &fields);

    assert_eq!(
        warnings.first().map(|w| w.message.as_str()),
        Some(
            "Field \"old\" is deprecated since version 2024-01 and is scheduled for removal in version 2025-01."
        )
    );
    assert_eq!(
        warnings.first().and_then(|w| w.meta.clone()),
        Some(object(&json!({
            "declaredPath": "old",
            "sinceVersion": "2024-01",
            "plannedRemovalVersion": "2025-01",
        })))
    );
}

#[test]
fn warnings_are_plain_issues_equal_to_hand_built_ones() {
    let fields = [field("a", 2_u64)];
    let expected = Issue::warning(
        codes::DEPRECATED_FIELD,
        "Field \"a\" is deprecated since version 2.",
    )
    .with_path("a")
    .with_meta_entry("declaredPath", "a")
    .with_meta_entry("sinceVersion", 2);

    assert_eq!(
        collect_deprecation_warnings(&json!({ "a": 1 }), &fields),
        [expected]
    );
}

// ---- Properties ----

#[derive(Debug, Clone)]
enum Piece {
    Key(String),
    Index(u32),
    Wildcard,
}

fn piece() -> impl Strategy<Value = Piece> {
    prop_oneof![
        "[A-Za-z_][A-Za-z0-9_]{0,6}".prop_map(Piece::Key),
        (0_u32..10_000).prop_map(Piece::Index),
        Just(Piece::Wildcard),
    ]
}

fn render(pieces: &[Piece]) -> String {
    let mut text = String::new();
    for (position, piece) in pieces.iter().enumerate() {
        match piece {
            Piece::Key(name) => {
                if position > 0 {
                    text.push('.');
                }
                text.push_str(name);
            }
            Piece::Index(index) => text.push_str(&["[", &index.to_string(), "]"].concat()),
            Piece::Wildcard => text.push_str("[*]"),
        }
    }
    text
}

fn expected_segments(pieces: &[Piece]) -> Vec<PathSegment> {
    pieces
        .iter()
        .map(|piece| match piece {
            Piece::Key(name) => PathSegment::Key(name.clone()),
            Piece::Index(index) => PathSegment::Index(*index as usize),
            Piece::Wildcard => PathSegment::Wildcard,
        })
        .collect()
}

proptest! {
    #[test]
    fn every_generated_valid_path_parses_and_round_trips(
        pieces in prop::collection::vec(piece(), 1..8)
    ) {
        let text = render(&pieces);
        let parsed = DeprecationPath::parse(&text);
        prop_assert!(parsed.is_ok(), "{text:?} should parse");
        if let Ok(parsed) = parsed {
            prop_assert_eq!(parsed.as_str(), text.as_str());
            prop_assert_eq!(parsed.to_string(), text.clone());
            let expected = expected_segments(&pieces);
            prop_assert_eq!(parsed.segments(), expected.as_slice());
        }
    }

    #[test]
    fn parse_never_panics_on_arbitrary_strings(text in any::<String>()) {
        let _ = DeprecationPath::parse(&text);
    }

    #[test]
    fn parse_never_panics_on_strings_made_of_path_punctuation(
        text in r"[a-z0-9.\[\]*\- é]{0,24}"
    ) {
        if let Err(error) = DeprecationPath::parse(&text) {
            prop_assert_eq!(error.path(), text.as_str());
            prop_assert!(error.position() <= text.len());
        }
    }
}
