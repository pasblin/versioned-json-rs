//! Human-readable lines for the issues and the run metadata, in the TypeScript CLI format.

use crate::{Issue, PartialMeta, ProcessMeta, Version};

/// `<prefix> [CODE] path: message`, with `<root>` standing for the whole document.
pub(super) fn issue_line(prefix: &str, issue: &Issue) -> String {
    let location = if issue.path.is_empty() {
        "<root>"
    } else {
        issue.path.as_str()
    };
    format!("{prefix} [{}] {location}: {}\n", issue.code, issue.message)
}

/// `meta  detected=1 target=2 steps=1` for a successful run.
pub(super) fn meta_line<V: Version>(meta: &ProcessMeta<V>) -> String {
    format!(
        "meta  detected={} target={} steps={}\n",
        meta.detected_version,
        meta.target_version,
        meta.applied_migrations.len()
    )
}

/// The same summary for a failed run, listing only what was known; `None` when nothing was.
pub(super) fn partial_meta_line<V: Version>(meta: &PartialMeta<V>) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(version) = &meta.detected_version {
        parts.push(format!("detected={version}"));
    }
    if let Some(version) = &meta.target_version {
        parts.push(format!("target={version}"));
    }
    if let Some(applied) = &meta.applied_migrations {
        parts.push(format!("steps={}", applied.len()));
    }
    if parts.is_empty() {
        None
    } else {
        Some(format!("meta  {}\n", parts.join(" ")))
    }
}
