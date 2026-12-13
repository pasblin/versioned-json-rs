//! Field deprecations: declared paths and the walker that reports them as warnings.
//!
//! Fields are never removed directly: a schema marks them as deprecated first, and the
//! registry reports every *present* deprecated field as a [`Severity::Warning`] issue with the
//! code [`codes::DEPRECATED_FIELD`]. Deprecation is a non-blocking concern, so a field that is
//! absent, or a path that does not fit the document, simply produces no warning.
//!
//! # Path syntax
//!
//! A [`DeprecationPath`] is a small, JSON-pointer-like language:
//!
//! ```text
//! path    := first ( ('.' key) | bracket )*
//! first   := key | bracket
//! key     := any characters except '.', '[' and ']'; not '*'; no leading or trailing whitespace
//! bracket := index | quoted
//! index   := '[' ( <non-negative integer> | '*' ) ']'
//! quoted  := '[' <JSON string literal> ']'
//! ```
//!
//! - `items` is a key, `items.sub.flag` follows object keys. Inner whitespace is fine
//!   (`first name`); leading or trailing whitespace is rejected, so a stray space is never a
//!   silent part of a key.
//! - `items[0]` is an array element and `items[*]` matches every element of an array only.
//! - Wildcards nest: `parents[*].children[*].id`.
//! - Indices are canonical: no sign, no leading zeros, no whitespace.
//! - A key must follow a `.`: `a[0].b` is valid, `a[0]b` is rejected.
//! - A bare `*` is rejected as a key, because it reads like a wildcard. Write `[*]` for every
//!   array element, or the quoted key `["*"]` for the literal key `*`.
//! - A quoted key `["a.b"]` is a JSON string literal inside brackets, with the usual escapes
//!   (`["say \"hi\""]`). It addresses any key, including `a.b`, `*`, the empty key `[""]` and keys
//!   with surrounding whitespace. It can appear anywhere a segment can: first (`["a.b"].c`),
//!   after a bracket (`a["b.c"][0]`), or after a `.`-less bracket group.
//! - A key present with the value `null` counts as present.
//!
//! The paths reported for hits (and by the validators) use the same notation, with one shared
//! rule: a key is rendered quoted as `["…"]` if and only if it is empty, equals `*`, contains
//! `.`, `[`, `]` or `"`, or has leading or trailing whitespace; every other key is rendered
//! bare. A rendered path can therefore be declared back as a deprecation path.
//!
//! Positions in [`PathError`] are byte offsets.
//!
//! # Examples
//!
//! ```
//! use serde_json::json;
//! use versioned_json::deprecation::{DeprecatedField, collect_deprecation_warnings};
//!
//! # fn main() -> Result<(), versioned_json::deprecation::PathError> {
//! let fields = [
//!     DeprecatedField::new("items[*].flag", 2_u64)?.with_replacement("items[*].enabled"),
//!     // A key that contains a dot needs the quoted form.
//!     DeprecatedField::new("[\"legacy.id\"]", 2_u64)?,
//! ];
//! let doc = json!({ "items": [{ "flag": true }, { "enabled": true }], "legacy.id": 7 });
//!
//! let warnings = collect_deprecation_warnings(&doc, &fields);
//! assert_eq!(warnings.len(), 2);
//! assert_eq!(warnings[0].path, "items[0].flag");
//! assert_eq!(warnings[1].path, "[\"legacy.id\"]");
//! # Ok(())
//! # }
//! ```
//!
//! [`Severity::Warning`]: crate::Severity::Warning
//! [`codes::DEPRECATED_FIELD`]: crate::codes::DEPRECATED_FIELD

mod field;
mod path;
mod walker;

pub use field::DeprecatedField;
pub use path::{DeprecationPath, PathError, PathHit, PathSegment};
pub use walker::collect_deprecation_warnings;
