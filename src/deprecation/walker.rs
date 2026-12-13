//! Turns the deprecated fields present in a document into warnings.

use serde_json::Value;

use crate::{Issue, Version, codes};

use super::field::DeprecatedField;

/// Returns one warning per *present* deprecated field in `doc`.
///
/// Fields are visited in declaration order and, within a field, hits come in document order.
/// Each warning is a [`Severity::Warning`](crate::Severity::Warning) issue with the code
/// [`codes::DEPRECATED_FIELD`], the concrete hit path (wildcards expanded, such as
/// `items[1].flag`, or `items[1]["a.b"]` for a key that needs quoting) as its `path`, and no
/// stage. Its `meta` carries `declaredPath` and
/// `sinceVersion`, plus `plannedRemovalVersion`, `replacement` and `reason` when set; versions
/// are rendered with [`Version::to_json`] there and with [`Display`](std::fmt::Display) in the
/// message.
///
/// A field that is absent, or whose path does not fit the document, produces no warning.
///
/// # Examples
///
/// ```
/// use serde_json::json;
/// use versioned_json::deprecation::{DeprecatedField, collect_deprecation_warnings};
///
/// # fn main() -> Result<(), versioned_json::deprecation::PathError> {
/// let fields = [DeprecatedField::new("parents[*].children[*].oldId", 3_u64)?
///     .with_planned_removal(5)
///     .with_replacement("parents[*].children[*].id")
///     .with_reason("renamed for clarity")];
/// let doc = json!({ "parents": [{ "children": [{}, { "oldId": 7 }] }] });
///
/// let warnings = collect_deprecation_warnings(&doc, &fields);
///
/// assert_eq!(warnings.len(), 1);
/// assert_eq!(warnings[0].path, "parents[0].children[1].oldId");
/// assert_eq!(
///     warnings[0].message,
///     "Field \"parents[0].children[1].oldId\" is deprecated since version 3 and is scheduled \
///      for removal in version 5; use \"parents[*].children[*].id\" instead (renamed for clarity)."
/// );
/// # Ok(())
/// # }
/// ```
#[must_use]
pub fn collect_deprecation_warnings<V: Version>(
    doc: &Value,
    fields: &[DeprecatedField<V>],
) -> Vec<Issue> {
    fields
        .iter()
        .flat_map(|field| {
            field.path().find(doc).into_iter().map(|hit| {
                let issue = Issue::warning(codes::DEPRECATED_FIELD, message(field, &hit.path))
                    .with_path(hit.path);
                with_meta(issue, field)
            })
        })
        .collect()
}

fn message<V: Version>(field: &DeprecatedField<V>, concrete_path: &str) -> String {
    let mut parts = vec![format!(
        "Field \"{concrete_path}\" is deprecated since version {}",
        field.since_version()
    )];
    if let Some(removal) = field.planned_removal_version() {
        parts.push(format!("and is scheduled for removal in version {removal}"));
    }
    let mut message = parts.join(" ");
    if let Some(replacement) = field.replacement().filter(|text| !text.is_empty()) {
        message = format!("{message}; use \"{replacement}\" instead");
    }
    if let Some(reason) = field.reason().filter(|text| !text.is_empty()) {
        message = format!("{message} ({reason})");
    }
    format!("{message}.")
}

fn with_meta<V: Version>(issue: Issue, field: &DeprecatedField<V>) -> Issue {
    let mut issue = issue
        .with_meta_entry("declaredPath", field.path().as_str())
        .with_meta_entry("sinceVersion", field.since_version().to_json());
    if let Some(removal) = field.planned_removal_version() {
        issue = issue.with_meta_entry("plannedRemovalVersion", removal.to_json());
    }
    if let Some(replacement) = field.replacement() {
        issue = issue.with_meta_entry("replacement", replacement);
    }
    if let Some(reason) = field.reason() {
        issue = issue.with_meta_entry("reason", reason);
    }
    issue
}
