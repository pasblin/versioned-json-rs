//! The deprecation path language: parsing, validation and walking.

use std::fmt;
use std::str::FromStr;

use serde_json::Value;
use thiserror::Error;

/// One step of a [`DeprecationPath`].
///
/// # Examples
///
/// ```
/// use versioned_json::deprecation::{DeprecationPath, PathSegment};
///
/// # fn main() -> Result<(), versioned_json::deprecation::PathError> {
/// let path = DeprecationPath::parse("items[*].name")?;
/// assert_eq!(
///     path.segments(),
///     [
///         PathSegment::Key("items".to_owned()),
///         PathSegment::Wildcard,
///         PathSegment::Key("name".to_owned()),
///     ]
/// );
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PathSegment {
    /// An object key, as in `items` or `.sub`.
    Key(String),
    /// A fixed array position, as in `[0]`.
    Index(usize),
    /// Every element of an array, as in `[*]`.
    Wildcard,
}

/// A path that does not fit the [grammar](crate::deprecation#path-syntax).
///
/// # Examples
///
/// ```
/// use versioned_json::deprecation::DeprecationPath;
///
/// let error = DeprecationPath::parse("items[").unwrap_err();
/// assert_eq!(error.path(), "items[");
/// assert_eq!(error.position(), 5);
/// assert_eq!(error.reason(), "unterminated \"[\"");
/// assert_eq!(error.to_string(), "invalid path \"items[\" at position 5: unterminated \"[\"");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("invalid path \"{path}\" at position {position}: {reason}")]
pub struct PathError {
    path: String,
    position: usize,
    reason: String,
}

impl PathError {
    fn new(path: &str, position: usize, reason: impl Into<String>) -> Self {
        Self {
            path: path.to_owned(),
            position,
            reason: reason.into(),
        }
    }

    /// The rejected path text.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Byte offset in [`path`](Self::path) where the problem was found.
    #[must_use]
    pub fn position(&self) -> usize {
        self.position
    }

    /// What is wrong, for example `trailing "."`.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }
}

/// A parsed, validated deprecation path such as `items[*].sub.flag`.
///
/// The [`Display`](fmt::Display) output and [`as_str`](Self::as_str) are the declared text, so a
/// path round-trips through parsing unchanged. See the [module docs](crate::deprecation) for the
/// grammar.
///
/// # Examples
///
/// ```
/// use serde_json::json;
/// use versioned_json::deprecation::DeprecationPath;
///
/// # fn main() -> Result<(), versioned_json::deprecation::PathError> {
/// let path: DeprecationPath = "items[*].flag".parse()?;
/// assert_eq!(path.as_str(), "items[*].flag");
///
/// let doc = json!({ "items": [{ "flag": true }, {}] });
/// let hits = path.find(&doc);
/// assert_eq!(hits.len(), 1);
/// assert_eq!(hits[0].path, "items[0].flag");
/// assert_eq!(hits[0].value, &json!(true));
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeprecationPath {
    text: String,
    segments: Vec<PathSegment>,
}

/// A value found by [`DeprecationPath::find`], with its concrete location.
///
/// # Examples
///
/// ```
/// use serde_json::json;
/// use versioned_json::deprecation::DeprecationPath;
///
/// # fn main() -> Result<(), versioned_json::deprecation::PathError> {
/// let doc = json!({ "a": [10, 20] });
/// let hits = DeprecationPath::parse("a[*]")?.find(&doc);
/// assert_eq!(hits[1].path, "a[1]");
/// assert_eq!(hits[1].value, &json!(20));
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct PathHit<'a> {
    /// Concrete path with no wildcards, such as `parents[0].children[1].oldId`.
    pub path: String,
    /// The value at that path.
    pub value: &'a Value,
}

impl DeprecationPath {
    /// Parses and validates a path.
    ///
    /// # Errors
    ///
    /// Returns a [`PathError`] naming the byte position and the reason when `text` does not fit
    /// the grammar: it is empty, starts or ends with `.`, has `..` or a bracket right after a
    /// `.`, has an unterminated `[` or an unmatched `]`, or has an index that is empty, not a
    /// canonical non-negative integer (or `*`), or too large.
    ///
    /// # Examples
    ///
    /// ```
    /// use versioned_json::deprecation::DeprecationPath;
    ///
    /// assert!(DeprecationPath::parse("items[0].sub.flag").is_ok());
    /// assert!(DeprecationPath::parse("items[01]").is_err());
    /// assert!(DeprecationPath::parse("").is_err());
    /// ```
    pub fn parse(text: &str) -> Result<Self, PathError> {
        Ok(Self {
            text: text.to_owned(),
            segments: parse_segments(text)?,
        })
    }

    /// The declared text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The parsed steps, in order. Never empty.
    #[must_use]
    pub fn segments(&self) -> &[PathSegment] {
        &self.segments
    }

    /// Finds every value in `doc` that this path leads to, in document order.
    ///
    /// Wildcards expand into every element of an array. A branch that does not fit the document
    /// (a missing key, a key on a non-object, an index or wildcard on a non-array, an index out
    /// of range) yields no hit and is not an error: deprecation is non-blocking, so an absent
    /// field has nothing to report. A present `null` is a hit.
    ///
    /// # Examples
    ///
    /// ```
    /// use serde_json::json;
    /// use versioned_json::deprecation::DeprecationPath;
    ///
    /// # fn main() -> Result<(), versioned_json::deprecation::PathError> {
    /// let doc = json!({ "a": null, "b": [1] });
    /// assert_eq!(DeprecationPath::parse("a")?.find(&doc).len(), 1);
    /// assert!(DeprecationPath::parse("a.x")?.find(&doc).is_empty());
    /// assert!(DeprecationPath::parse("b[5]")?.find(&doc).is_empty());
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn find<'a>(&self, doc: &'a Value) -> Vec<PathHit<'a>> {
        let mut hits = Vec::new();
        walk(doc, &self.segments, "", &mut hits);
        hits
    }
}

impl fmt::Display for DeprecationPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl FromStr for DeprecationPath {
    type Err = PathError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

/// Characters that end a bare key.
const SEPARATORS: [char; 3] = ['.', '[', ']'];

fn parse_segments(path: &str) -> Result<Vec<PathSegment>, PathError> {
    if path.is_empty() {
        return Err(PathError::new(path, 0, "path is empty"));
    }

    let mut segments = Vec::new();
    let mut offset = 0;
    while let Some(rest) = path.get(offset..).filter(|rest| !rest.is_empty()) {
        match rest.as_bytes().first() {
            Some(b'.') => {
                if segments.is_empty() {
                    return Err(PathError::new(path, offset, "unexpected leading \".\""));
                }
                offset += 1;
                match path.as_bytes().get(offset) {
                    None => return Err(PathError::new(path, offset, "trailing \".\"")),
                    Some(b'.' | b'[' | b']') => {
                        return Err(PathError::new(path, offset, "expected a key after \".\""));
                    }
                    Some(_) => {}
                }
            }
            Some(b'[') => {
                let (segment, consumed) = parse_bracket(path, offset, rest)?;
                segments.push(segment);
                offset += consumed;
            }
            Some(b']') => return Err(PathError::new(path, offset, "unmatched \"]\"")),
            _ => {
                let end = rest.find(SEPARATORS).unwrap_or(rest.len());
                let (key, _) = rest.split_at_checked(end).unwrap_or((rest, ""));
                segments.push(PathSegment::Key(key.to_owned()));
                offset += end;
            }
        }
    }
    Ok(segments)
}

/// Parses the `[...]` group at the start of `rest`, which begins at `offset` in `path`.
///
/// Returns the segment and the number of bytes consumed.
fn parse_bracket(path: &str, offset: usize, rest: &str) -> Result<(PathSegment, usize), PathError> {
    let inside_offset = offset + 1;
    let Some(end) = rest.find(']') else {
        return Err(PathError::new(path, offset, "unterminated \"[\""));
    };
    let inside = rest.get(1..end).unwrap_or_default();
    if inside.is_empty() {
        return Err(PathError::new(path, inside_offset, "empty index \"[]\""));
    }
    let segment = if inside == "*" {
        PathSegment::Wildcard
    } else {
        PathSegment::Index(parse_index(path, inside_offset, inside)?)
    };
    Ok((segment, end + 1))
}

/// Accepts only canonical non-negative integers: no sign, no leading zeros except `0` itself,
/// no whitespace.
fn parse_index(path: &str, position: usize, inside: &str) -> Result<usize, PathError> {
    let canonical = inside.bytes().all(|byte| byte.is_ascii_digit())
        && (inside.len() == 1 || !inside.starts_with('0'));
    if !canonical {
        return Err(PathError::new(
            path,
            position,
            format!("invalid index \"{inside}\" (expected non-negative integer or \"*\")"),
        ));
    }
    inside
        .parse()
        .map_err(|_| PathError::new(path, position, format!("index \"{inside}\" is too large")))
}

fn walk<'a>(doc: &'a Value, segments: &[PathSegment], prefix: &str, out: &mut Vec<PathHit<'a>>) {
    let Some((segment, rest)) = segments.split_first() else {
        out.push(PathHit {
            path: prefix.to_owned(),
            value: doc,
        });
        return;
    };
    match segment {
        PathSegment::Key(name) => {
            if let Some(child) = doc.as_object().and_then(|object| object.get(name)) {
                let next = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}.{name}")
                };
                walk(child, rest, &next, out);
            }
        }
        PathSegment::Index(index) => {
            if let Some(child) = doc.as_array().and_then(|array| array.get(*index)) {
                walk(child, rest, &format!("{prefix}[{index}]"), out);
            }
        }
        PathSegment::Wildcard => {
            if let Some(array) = doc.as_array() {
                for (index, child) in array.iter().enumerate() {
                    walk(child, rest, &format!("{prefix}[{index}]"), out);
                }
            }
        }
    }
}
