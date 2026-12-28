//! What each file's names give ([`TypeFact`]), and which files' references
//! were resolved by what is said of a name.

use std::collections::HashSet;
use std::path::Path;

use rusqlite::params_from_iter;

use super::connection::ConnectionPool;
use super::operations::{begin_write_transaction, path_range, placeholders};
use crate::entities::EntityId;
use crate::error::Result;
use crate::graph::typing::StoredFact;
use crate::parser::typing::{FactKind, TypeFact};

/// The number a name or a path is known by in `type_dependents`, which would
/// otherwise repeat both for each pair of them.
fn number(text: &str) -> i64 {
    xxhash_rust::xxh3::xxh3_64(text.as_bytes()).cast_signed()
}

/// Store what the file at `path` says its names give.
pub(super) fn insert_facts_of_file(
    tx: &rusqlite::Transaction<'_>,
    path: &str,
    language: &str,
    facts: &[TypeFact],
) -> rusqlite::Result<()> {
    let mut insert = tx.prepare_cached(
        "INSERT INTO type_facts (file_path, language, name, owner, kind, gives) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for fact in facts {
        insert.execute(rusqlite::params![
            path,
            language,
            fact.name,
            fact.owner,
            fact.kind.as_str(),
            fact.gives,
        ])?;
    }
    Ok(())
}

/// Drop what the file at `path` says its names give, and what its references
/// were resolved by.
pub(super) fn forget_facts_of_file(
    tx: &rusqlite::Transaction<'_>,
    path: &str,
) -> rusqlite::Result<()> {
    tx.prepare_cached("DELETE FROM type_facts WHERE file_path = ?1")?
        .execute([path])?;
    forget_dependents(tx, std::slice::from_ref(&path.to_string()))
}

/// Forget what the references of the files at `paths`, which are gone, were
/// resolved by.
pub(super) fn forget_dependents(
    tx: &rusqlite::Transaction<'_>,
    paths: &[String],
) -> rusqlite::Result<()> {
    let mut delete = tx.prepare_cached("DELETE FROM type_dependents WHERE file = ?1")?;
    for path in paths {
        delete.execute([number(path)])?;
    }
    Ok(())
}

fn fact_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<StoredFact>> {
    let kind: String = row.get(4)?;
    Ok(FactKind::parse(&kind).map(|kind| {
        Ok::<_, rusqlite::Error>(StoredFact {
            file_path: row.get(0)?,
            language: row.get(1)?,
            fact: TypeFact {
                name: row.get(2)?,
                owner: row.get(3)?,
                kind,
                gives: row.get(5)?,
            },
        })
    }))
    .and_then(Option::transpose)
}

/// The facts of `names` names (that many placeholders) in a range of paths. The
/// `+` keeps SQLite from reading the whole range in the order asked for, which
/// is nearly all of them, rather than the few of those names.
pub(super) fn facts_named_sql(names: usize) -> String {
    format!(
        "SELECT file_path, language, name, owner, kind, gives FROM type_facts \
         WHERE name IN ({}) AND +file_path >= ? AND +file_path < ? \
         ORDER BY file_path, id",
        placeholders(names)
    )
}

/// See [`super::Database::get_type_facts_named`].
pub(super) async fn get_type_facts_named(
    pool: &ConnectionPool,
    names: &[String],
    root: &Path,
) -> Result<Vec<StoredFact>> {
    let pool = pool.clone();
    let names = names.to_vec();
    let (low, high) = path_range(root);
    tokio::task::spawn_blocking(move || {
        let conn = pool.get()?;
        let mut facts = Vec::new();
        for chunk in names.chunks(900) {
            let mut stmt = conn.prepare(&facts_named_sql(chunk.len()))?;
            let rows =
                stmt.query_map(params_from_iter(chunk.iter().chain([&low, &high])), fact_of)?;
            for row in rows {
                facts.extend(row?);
            }
        }
        Ok(facts)
    })
    .await
    .map_err(|e| crate::error::Error::task_join("read type facts", e))?
}

/// See [`super::Database::get_type_facts_in_files`].
pub(super) async fn get_type_facts_in_files(
    pool: &ConnectionPool,
    paths: &[String],
) -> Result<Vec<StoredFact>> {
    let pool = pool.clone();
    let paths = paths.to_vec();
    tokio::task::spawn_blocking(move || {
        let conn = pool.get()?;
        let mut facts = Vec::new();
        for chunk in paths.chunks(900) {
            let sql = format!(
                "SELECT file_path, language, name, owner, kind, gives FROM type_facts \
                 WHERE file_path IN ({}) ORDER BY file_path, id",
                placeholders(chunk.len())
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk), fact_of)?;
            for row in rows {
                facts.extend(row?);
            }
        }
        Ok(facts)
    })
    .await
    .map_err(|e| crate::error::Error::task_join("read type facts of files", e))?
}

/// See [`super::Database::get_file_paths_under`].
pub(super) async fn get_file_paths_under(
    pool: &ConnectionPool,
    root: &Path,
) -> Result<Vec<String>> {
    let pool = pool.clone();
    let (low, high) = path_range(root);
    tokio::task::spawn_blocking(move || {
        let conn = pool.get()?;
        let mut stmt =
            conn.prepare("SELECT path FROM files WHERE path >= ?1 AND path < ?2 ORDER BY path")?;
        let paths = stmt
            .query_map([&low, &high], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(paths)
    })
    .await
    .map_err(|e| crate::error::Error::task_join("read file paths", e))?
}

/// See [`super::Database::get_indexed_among`].
pub(super) async fn get_indexed_among(
    pool: &ConnectionPool,
    paths: &[String],
) -> Result<Vec<String>> {
    let pool = pool.clone();
    let paths = paths.to_vec();
    tokio::task::spawn_blocking(move || {
        let conn = pool.get()?;
        let mut indexed = Vec::new();
        for chunk in paths.chunks(900) {
            let sql = format!(
                "SELECT path FROM files WHERE path IN ({}) ORDER BY path",
                placeholders(chunk.len())
            );
            let mut stmt = conn.prepare(&sql)?;
            for path in stmt.query_map(params_from_iter(chunk), |row| row.get(0))? {
                indexed.push(path?);
            }
        }
        Ok(indexed)
    })
    .await
    .map_err(|e| crate::error::Error::task_join("read indexed files", e))?
}

/// Record, for each file, the names whose facts its references were resolved
/// by, for [`super::Database::get_sources_resolved_by`].
pub(crate) fn add_dependents(
    conn: &rusqlite::Connection,
    dependents: &[(String, Vec<String>)],
) -> Result<()> {
    if dependents.is_empty() {
        return Ok(());
    }
    let tx = begin_write_transaction(conn)?;
    insert_dependents(&tx, "INSERT OR IGNORE INTO type_dependents", dependents)?;
    tx.commit()?;
    Ok(())
}

/// `insert` a row for each name of each file, as the hashes stored.
pub(super) fn insert_dependents(
    tx: &rusqlite::Transaction<'_>,
    insert: &str,
    dependents: &[(String, Vec<String>)],
) -> rusqlite::Result<()> {
    let mut insert = tx.prepare_cached(&format!("{insert} (name, file) VALUES (?1, ?2)"))?;
    for (file, names) in dependents {
        let file = number(file);
        for name in names {
            insert.execute([number(name), file])?;
        }
    }
    Ok(())
}

/// See [`super::Database::get_sources_resolved_by`].
pub(super) async fn get_sources_resolved_by(
    pool: &ConnectionPool,
    root: &Path,
    names: &[String],
) -> Result<Vec<(EntityId, String)>> {
    let pool = pool.clone();
    let names: Vec<i64> = names.iter().map(|name| number(name)).collect();
    let (low, high) = path_range(root);
    tokio::task::spawn_blocking(move || {
        let conn = pool.get()?;
        let mut files: HashSet<i64> = HashSet::new();
        for chunk in names.chunks(900) {
            let sql = format!(
                "SELECT DISTINCT file FROM type_dependents WHERE name IN ({})",
                placeholders(chunk.len())
            );
            let mut stmt = conn.prepare(&sql)?;
            for file in stmt.query_map(params_from_iter(chunk), |row| row.get(0))? {
                files.insert(file?);
            }
        }
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = conn.prepare("SELECT path FROM files WHERE path >= ?1 AND path < ?2")?;
        let paths: Vec<String> = stmt
            .query_map([&low, &high], |row| row.get::<_, String>(0))?
            .filter(|path| {
                path.as_ref()
                    .map_or(true, |path| files.contains(&number(path)))
            })
            .collect::<rusqlite::Result<_>>()?;
        let mut sources = Vec::new();
        for chunk in paths.chunks(900) {
            let sql = format!(
                "SELECT e.id, e.file_path FROM entities e WHERE e.file_path IN ({}) \
                 AND EXISTS (SELECT 1 FROM symbol_refs r WHERE r.source_id = e.id) ORDER BY e.id",
                placeholders(chunk.len())
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (source, file) = row?;
                if let Ok(source) = uuid::Uuid::parse_str(&source) {
                    sources.push((source, file));
                }
            }
        }
        Ok(sources)
    })
    .await
    .map_err(|e| crate::error::Error::task_join("read dependent sources", e))?
}
