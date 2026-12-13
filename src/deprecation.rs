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
//! path    := segment ( ('.' key) | index )*
//! segment := key | index
//! key     := any characters except '.', '[' and ']'
//! index   := '[' ( <non-negative integer> | '*' ) ']'
//! ```
//!
//! - `items` is a key, `items.sub.flag` follows object keys.
//! - `items[0]` is an array element and `items[*]` matches every element of an array.
//! - Wildcards nest: `parents[*].children[*].id`.
//! - Indices are canonical: no sign, no leading zeros, no whitespace.
//!
//! Whitespace and other separators are not supported on purpose, so the syntax stays small and
//! the walker predictable. Positions in [`PathError`] are byte offsets.
//!
//! # Examples
//!
//! ```
//! use serde_json::json;
//! use versioned_json::deprecation::{DeprecatedField, collect_deprecation_warnings};
//!
//! # fn main() -> Result<(), versioned_json::deprecation::PathError> {
//! let fields = [DeprecatedField::new("items[*].flag", 2_u64)?.with_replacement("items[*].enabled")];
//! let doc = json!({ "items": [{ "flag": true }, { "enabled": true }] });
//!
//! let warnings = collect_deprecation_warnings(&doc, &fields);
//! assert_eq!(warnings.len(), 1);
//! assert_eq!(warnings[0].path, "items[0].flag");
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
