//! The one renderer of concrete locations inside a document, shared by every issue path.
//!
//! Deprecation hits, [`SerdeValidator`](crate::validation::SerdeValidator),
//! `JsonSchemaValidator` and the registry all build the paths of [`Issue::path`](crate::Issue)
//! through [`IssuePath`], so a location reads the same whoever reports it.

/// Builds an issue path such as `items[0].sub.flag`.
///
/// - Sequence indices render as `[n]`.
/// - A map key renders bare and is joined to what precedes it with `.`, unless it needs quoting.
/// - A key needs quoting if and only if it is empty, equals `*`, contains `.`, `[`, `]` or `"`,
///   or has leading or trailing whitespace. It then renders as `["…"]` (a JSON string literal)
///   with no `.` before it, exactly like an index.
/// - The whole document is the empty string.
///
/// The quoted form is the same syntax a [`DeprecationPath`](crate::deprecation::DeprecationPath)
/// accepts, so a rendered path can be declared back as a deprecation path.
#[derive(Debug, Default, Clone)]
pub(crate) struct IssuePath {
    rendered: String,
}

impl IssuePath {
    /// The path of the whole document.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Appends a map key.
    pub(crate) fn push_key(&mut self, key: &str) {
        if needs_quoting(key) {
            self.rendered.push('[');
            self.rendered.push_str(&quote_key(key));
            self.rendered.push(']');
        } else {
            if !self.rendered.is_empty() {
                self.rendered.push('.');
            }
            self.rendered.push_str(key);
        }
    }

    /// Appends a sequence index.
    pub(crate) fn push_index(&mut self, index: usize) {
        self.rendered.push('[');
        self.rendered.push_str(&index.to_string());
        self.rendered.push(']');
    }

    /// The rendered path.
    pub(crate) fn into_string(self) -> String {
        self.rendered
    }
}

/// Whether `key` cannot be written as a bare key and must be rendered as `["…"]`.
fn needs_quoting(key: &str) -> bool {
    key.is_empty() || key == "*" || key.contains(['.', '[', ']', '"']) || key.trim() != key
}

/// `key` as a JSON string literal, for example `"a.b"` with its quotes.
pub(crate) fn quote_key(key: &str) -> String {
    // Serializing a `str` cannot fail; the fallback only keeps the function total.
    serde_json::to_string(key).unwrap_or_else(|_| format!("{key:?}"))
}
