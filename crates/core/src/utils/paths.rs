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

/// How many leading parts — folders, and the root — `a` and `b` share. Read
/// from the paths' text, which stored paths have one form of: definitions are
/// compared by it for every reference that several fit.
pub fn shared_parts(a: &Path, b: &Path) -> usize {
    let is_separator = |byte: &u8| std::path::is_separator(char::from(*byte));
    let (a, b) = (
        a.as_os_str().as_encoded_bytes(),
        b.as_os_str().as_encoded_bytes(),
    );
    let same = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let parts = a[..same].iter().filter(|byte| is_separator(byte)).count();
    let ends = |path: &[u8]| path.get(same).is_none_or(is_separator);
    // The part both end in, or that one goes on below.
    let is_whole = same > 0 && !is_separator(&a[same - 1]) && ends(a) && ends(b);
    parts + usize::from(is_whole)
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

    #[test]
    fn shared_parts_are_the_components_two_paths_start_with() {
        let paths = [
            "/",
            "/a",
            "/a/b",
            "/a/bc",
            "/a/b/c.rs",
            "/ab/b/c.rs",
            "a/b",
            "a/c",
            "a",
            "",
        ];
        for a in paths.map(Path::new) {
            for b in paths.map(Path::new) {
                let shared = a
                    .components()
                    .zip(b.components())
                    .take_while(|(a, b)| a == b)
                    .count();
                assert_eq!(shared_parts(a, b), shared, "{a:?} and {b:?}");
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
