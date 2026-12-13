//! Rendering of locations inside a document into the path format of [`Issue::path`](crate::Issue).

/// Builds an issue path such as `items[0].sub.flag`: map keys are joined with `.`, sequence
/// indices are rendered as `[i]`, and the whole document is the empty string.
#[derive(Debug, Default)]
pub(super) struct IssuePath {
    rendered: String,
}

impl IssuePath {
    /// The path of the whole document.
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// Appends a map key.
    pub(super) fn push_key(&mut self, key: &str) {
        if !self.rendered.is_empty() {
            self.rendered.push('.');
        }
        self.rendered.push_str(key);
    }

    /// Appends a sequence index.
    pub(super) fn push_index(&mut self, index: usize) {
        self.rendered.push('[');
        self.rendered.push_str(&index.to_string());
        self.rendered.push(']');
    }

    /// The rendered path.
    pub(super) fn into_string(self) -> String {
        self.rendered
    }
}
