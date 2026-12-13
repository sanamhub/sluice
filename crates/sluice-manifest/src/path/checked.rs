//! A path that has passed the rules, which is the only form a manifest holds.

use crate::Error;

use super::check;

/// A manifest path that passed every receiver rule: relative, in NFC, with forward slashes, and
/// with no component that Windows, macOS or Linux would read as something other than a file name.
///
/// It holds the text only. Joining it onto a directory is the writer's job, because a symlink
/// that is already on disk is outside what the text can say.
///
/// # Examples
///
/// ```
/// use sluice_manifest::path::ManifestPath;
///
/// let path = ManifestPath::parse("photos/2026/IMG_0001.jpg")?;
/// assert_eq!(path.as_str(), "photos/2026/IMG_0001.jpg");
/// assert_eq!(path.components().collect::<Vec<_>>(), ["photos", "2026", "IMG_0001.jpg"]);
///
/// assert!(ManifestPath::parse("../etc/passwd").is_err());
/// # Ok::<(), sluice_manifest::Error>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ManifestPath(String);

impl ManifestPath {
    /// Applies the eight rules of `SPEC.md` section 8 and keeps the path if it passes them all.
    ///
    /// The path is never normalized: text that is not in NFC is rejected, because two spellings
    /// of one name would name one file. The error is [`Error::Policy`]. Its message names the
    /// lowest rule the path breaks and quotes at most 32 characters of the offending component,
    /// so it is safe to log whatever the sender wrote.
    ///
    /// # Examples
    ///
    /// ```
    /// use sluice_manifest::{Error, path::ManifestPath};
    ///
    /// assert!(ManifestPath::parse("a/.hidden/..a").is_ok());
    ///
    /// let err = ManifestPath::parse("a/../b").unwrap_err();
    /// assert!(matches!(err, Error::Policy(_)));
    /// assert_eq!(
    ///     err.to_string(),
    ///     r#"policy denied: manifest path rule 4: component ".." is not a name"#
    /// );
    /// ```
    pub fn parse(path: &str) -> Result<Self, Error> {
        match check(path) {
            Ok(()) => Ok(Self(path.to_owned())),
            Err(violation) => Err(Error::Policy(violation.message())),
        }
    }

    /// [`ManifestPath::parse`] for a decoder that reports the rule number and never the text, so
    /// a manifest from a stranger cannot reach a log through its own error.
    pub fn parse_rule(path: &str) -> Result<Self, u8> {
        check(path)
            .map(|()| Self(path.to_owned()))
            .map_err(|v| v.rule)
    }

    /// The path as it was parsed, with `/` between components.
    ///
    /// # Examples
    ///
    /// ```
    /// use sluice_manifest::path::ManifestPath;
    ///
    /// assert_eq!(ManifestPath::parse("é/日本語.txt")?.as_str(), "é/日本語.txt");
    /// # Ok::<(), sluice_manifest::Error>(())
    /// ```
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The components in order. None is empty, and none is `.` or `..`.
    ///
    /// # Examples
    ///
    /// ```
    /// use sluice_manifest::path::ManifestPath;
    ///
    /// let path = ManifestPath::parse("a/b/c")?;
    /// assert_eq!(path.components().last(), Some("c"));
    /// # Ok::<(), sluice_manifest::Error>(())
    /// ```
    pub fn components(&self) -> std::str::Split<'_, char> {
        self.0.split('/')
    }

    /// This path joined under `root`, one component at a time. A single `join` of the whole text
    /// would keep the `/` separators on Windows, which then print beside `\` in one path and make
    /// a message hard to read and a long-path call refuse the name.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::path::Path;
    /// use sluice_manifest::path::ManifestPath;
    ///
    /// let path = ManifestPath::parse("a/b.txt")?;
    /// assert_eq!(path.under(Path::new("out")), Path::new("out").join("a").join("b.txt"));
    /// # Ok::<(), sluice_manifest::Error>(())
    /// ```
    pub fn under(&self, root: &std::path::Path) -> std::path::PathBuf {
        self.components()
            .fold(root.to_path_buf(), |at, name| at.join(name))
    }
}
