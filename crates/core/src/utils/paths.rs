//! One spelling of a path for every caller that names the same file.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use super::validation::escape_like;

/// `path` as one spelling for every caller: canonical when it exists; when
/// only its directory does (a database not created yet), that directory
/// canonical with the file's name; else absolute.
#[must_use]
pub fn canonical(path: &Path) -> PathBuf {
    if let Ok(path) = dunce::canonicalize(path) {
        return path;
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
        && let Ok(parent) = dunce::canonicalize(if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        })
    {
        return parent.join(name);
    }
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// `path` with `/` between its folders, however it was written.
///
/// Paths are compared in this form: a scan on Windows stores `src\config.rs`,
/// a caller writes `src/config.rs`, and a note's link keeps the spelling of the
/// machine it was made on. A `\` in a Unix file's name counts as a separator
/// too, which can only make a filter match more.
#[must_use]
pub fn slashed(path: &str) -> Cow<'_, str> {
    if path.contains('\\') {
        Cow::Owned(path.replace('\\', "/"))
    } else {
        Cow::Borrowed(path)
    }
}

/// Whether `fragment` is part of `path`, `/` and `\` being the same.
#[must_use]
pub fn path_contains(path: &str, fragment: &str) -> bool {
    slashed(path).contains(&*slashed(fragment))
}

/// The SQL condition that `column` contains the fragment whose
/// [`path_pattern`] is bound to `placeholder`: [`path_contains`], but, as
/// `LIKE` is, blind to the case of ASCII letters.
#[must_use]
pub fn path_like(column: &str, placeholder: &str) -> String {
    format!(r"replace({column}, '\', '/') LIKE {placeholder} ESCAPE '\'")
}

/// The pattern [`path_like`] matches `fragment` with, its `%` and `_` literal.
#[must_use]
pub fn path_pattern(fragment: &str) -> String {
    format!("%{}%", escape_like(&slashed(fragment)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS: &str = r"C:\work\app\src\config_rate%.rs";
    const UNIX: &str = "/work/app/src/config_rate%.rs";

    /// (fragment, whether it is part of both paths)
    const FRAGMENTS: [(&str, bool); 8] = [
        ("config_rate%.rs", true),
        ("src/config_rate%.rs", true),
        (r"src\config_rate%.rs", true),
        (r"app/src\config", true),
        ("src/", true),
        ("src/configXrate%.rs", false),
        ("src/config_rate2.rs", false),
        ("lib/config_rate%.rs", false),
    ];

    #[test]
    fn a_fragment_matches_whichever_separator_either_side_uses() {
        for path in [WINDOWS, UNIX] {
            for (fragment, part) in FRAGMENTS {
                assert_eq!(path_contains(path, fragment), part, "{fragment} in {path}");
            }
        }
    }

    /// The SQL form answers as [`path_contains`] does.
    #[test]
    fn the_sql_filter_agrees() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        let sql = format!("SELECT {} FROM (SELECT ?1 AS p)", path_like("p", "?2"));
        for path in [WINDOWS, UNIX] {
            for (fragment, part) in FRAGMENTS {
                let matched: bool = conn
                    .query_row(&sql, [path, &path_pattern(fragment)], |row| row.get(0))
                    .unwrap();
                assert_eq!(matched, part, "{fragment} in {path}");
            }
        }
    }

    #[test]
    fn a_missing_file_is_named_by_its_canonical_directory() {
        let dir = tempfile::tempdir().unwrap();
        let named = dir.path().join(".").join("index.db");
        assert_eq!(
            canonical(&named),
            dunce::canonicalize(dir.path()).unwrap().join("index.db")
        );
        // Created, it keeps that name.
        std::fs::write(&named, "").unwrap();
        assert_eq!(
            canonical(&named),
            dunce::canonicalize(dir.path()).unwrap().join("index.db")
        );
    }
}
