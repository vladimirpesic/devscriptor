//! What a run writes besides its files' rows, and in what order: the indexes of
//! a first scan once their tables are full, and the edges of new entities in the
//! order of their key.
//!
//! A row put into a table in the order of its key goes to the page the last one
//! went to. In any other order each goes to a page of its own, and once those
//! no longer fit SQLite's cache, each row costs a read and two writes.

use std::path::Path;

use r2d2::PooledConnection;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::{Connection, params};

use super::connection::ConnectionPool;
use super::operations::{self, begin_write_transaction};
use super::{schema, type_facts};
use crate::entities::Relationship;
use crate::error::{Error, Result};

/// A run that fills an index holding nothing, or most of it anew: from
/// `Load::start` until [`Load::finish`] the full-text index does not follow
/// the entities, and an index that was empty has only the indexes that its
/// tables' keys are.
///
/// Dropped before that, by a run that failed or was cancelled, it restores them
/// in a thread of its own. After a process that ended meanwhile, opening the
/// database makes the indexes, and the next run the full-text index.
#[derive(Debug)]
pub struct Load {
    pool: Option<ConnectionPool>,
}

impl Load {
    /// Begin a load; `empty` says the index holds nothing.
    pub(super) async fn start(pool: &ConnectionPool, empty: bool) -> Result<Self> {
        let load = Self {
            pool: Some(pool.clone()),
        };
        on(pool, "begin a load", move |conn| {
            let tx = begin_write_transaction(conn)?;
            schema::mark_text_index(&tx)?;
            if empty {
                for (name, _) in schema::FILE_INDEXES.iter().chain(schema::EDGE_INDEXES) {
                    tx.execute_batch(&format!("DROP INDEX IF EXISTS {name}"))?;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
        Ok(load)
    }

    /// Every file's rows are stored: make the indexes on them.
    ///
    /// # Errors
    /// Returns an error if a database write fails.
    pub async fn files_stored(&self) -> Result<()> {
        let Some(pool) = &self.pool else {
            return Ok(());
        };
        on(pool, "index the files' rows", |conn| {
            schema::create_indexes(conn, schema::FILE_INDEXES)?;
            schema::rebuild_text_index(conn)
        })
        .await
    }

    /// Everything is stored: make the indexes left.
    ///
    /// # Errors
    /// Returns an error if a database write fails.
    pub async fn finish(mut self) -> Result<()> {
        let Some(pool) = self.pool.clone() else {
            return Ok(());
        };
        on(&pool, "finish a load", restore).await?;
        self.pool = None;
        Ok(())
    }
}

impl Drop for Load {
    fn drop(&mut self) {
        if let Some(pool) = self.pool.take() {
            std::thread::spawn(move || {
                if let Err(e) = pool.get().and_then(|conn| restore(&conn)) {
                    tracing::warn!("The indexes a scan left out could not be made: {e}");
                }
            });
        }
    }
}

fn restore(conn: &Connection) -> Result<()> {
    schema::create_indexes(conn, schema::FILE_INDEXES)?;
    schema::create_indexes(conn, schema::EDGE_INDEXES)?;
    schema::rebuild_text_index(conn)
}

/// Run `work` on a connection of `pool`, off the async threads.
pub(super) async fn on<T: Send + 'static>(
    pool: &ConnectionPool,
    what: &'static str,
    work: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
) -> Result<T> {
    let pool = pool.clone();
    tokio::task::spawn_blocking(move || work(&*pool.get()?))
        .await
        .map_err(|e| Error::task_join(what, e))?
}

/// The edges and [dependents](super::Database::get_sources_resolved_by) of new
/// entities, in tables of this connection's own until all of them are known,
/// and then stored in the order of their keys.
pub(crate) struct NewEdges {
    conn: PooledConnection<SqliteConnectionManager>,
}

/// Rows stored in one transaction by [`NewEdges::store`]: other writers wait no
/// longer than that takes.
const STORED_AT_ONCE: usize = 100_000;

impl NewEdges {
    pub(crate) fn new(pool: &ConnectionPool) -> Result<Self> {
        let conn = pool.get()?;
        conn.execute_batch(
            "DROP TABLE IF EXISTS temp.new_edges;
             DROP TABLE IF EXISTS temp.new_dependents;
             CREATE TEMP TABLE new_edges (
                 source_id TEXT NOT NULL,
                 relationship_type TEXT NOT NULL,
                 target_id TEXT NOT NULL,
                 metadata TEXT,
                 crosses INTEGER NOT NULL
             );
             CREATE TEMP TABLE new_dependents (name INTEGER NOT NULL, file INTEGER NOT NULL);",
        )?;
        Ok(Self { conn })
    }

    /// Add `edges`, each with whether it joins entities of different files.
    pub(crate) fn add(&self, edges: &[Relationship], crosses: &[bool]) -> Result<()> {
        // Touches no table but this connection's own, so it waits for no lock.
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut insert =
                tx.prepare_cached("INSERT INTO temp.new_edges VALUES (?1, ?2, ?3, ?4, ?5)")?;
            for (edge, crosses) in edges.iter().zip(crosses) {
                insert.execute(params![
                    edge.source_id.to_string(),
                    edge.relationship_type.as_str(),
                    edge.target_id.to_string(),
                    edge.metadata.as_ref().map(ToString::to_string),
                    crosses,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Add the names each file's references were followed by.
    pub(crate) fn add_dependents(&self, dependents: &[(String, Vec<String>)]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        type_facts::insert_dependents(&tx, "INSERT INTO temp.new_dependents", dependents)?;
        tx.commit()?;
        Ok(())
    }

    /// Store them all. Returns how many edges were inserted, and how many of
    /// those join entities of different files; one already stored, or whose
    /// ends are not, is skipped.
    pub(crate) fn store(self) -> Result<(usize, usize)> {
        let (mut inserted, mut across) = (0, 0);
        let mut edges = self.conn.prepare(
            "SELECT source_id, relationship_type, target_id, metadata, crosses \
             FROM temp.new_edges ORDER BY 1, 2, 3",
        )?;
        let mut rows = edges.query([])?;
        let mut more = true;
        while more {
            let tx = begin_write_transaction(&self.conn)?;
            {
                let mut insert = tx.prepare_cached(operations::INSERT_RELATIONSHIP)?;
                for _ in 0..STORED_AT_ONCE {
                    let Some(row) = rows.next()? else {
                        more = false;
                        break;
                    };
                    let crosses: bool = row.get(4)?;
                    let columns = params![
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(3)?,
                    ];
                    if operations::insert_unless_refused(&mut insert, columns)? {
                        inserted += 1;
                        across += usize::from(crosses);
                    }
                }
            }
            tx.commit()?;
        }
        drop(rows);
        drop(edges);
        let tx = begin_write_transaction(&self.conn)?;
        tx.execute(
            "INSERT OR IGNORE INTO type_dependents (name, file) \
             SELECT name, file FROM temp.new_dependents ORDER BY 1, 2",
            [],
        )?;
        tx.commit()?;
        self.conn
            .execute_batch("DROP TABLE temp.new_edges; DROP TABLE temp.new_dependents;")?;
        Ok((inserted, across))
    }
}

/// `metadata` key of the runs under way, each followed by an id of its own; the
/// value is the root of the tree the run covers.
const RUN_KEY: &str = "run:";

/// A run that writes files' rows and derives the edges from them: recorded in
/// the index until both are done, so that a scan after one that ended between
/// them knows that edges may be missing.
#[derive(Debug)]
pub struct Run {
    /// Its key, and those of the runs it makes good.
    keys: Vec<String>,
    /// Whether a run over files of its tree began and did not end.
    pub follows_unfinished: bool,
}

impl Run {
    /// Record a run over files under `root`; `whole`, over all of them, which
    /// makes good the runs over some that did not end.
    pub(super) async fn begin(pool: &ConnectionPool, root: &Path, whole: bool) -> Result<Self> {
        let root = crate::utils::canonical(root);
        on(pool, "record a run", move |conn| {
            let tx = begin_write_transaction(conn)?;
            let mut keys = if whole {
                unended(&tx, &root)?
            } else {
                Vec::new()
            };
            let follows_unfinished = !keys.is_empty();
            let key = format!("{RUN_KEY}{}", uuid::Uuid::new_v4());
            schema::set_metadata(&tx, &key, &root.to_string_lossy())?;
            keys.push(key);
            tx.commit()?;
            Ok(Self {
                keys,
                follows_unfinished,
            })
        })
        .await
    }

    /// Whether a run over files under `root` began and did not end.
    pub(super) async fn is_unended(pool: &ConnectionPool, root: &Path) -> Result<bool> {
        let root = crate::utils::canonical(root);
        on(pool, "look for runs that did not end", move |conn| {
            Ok(!unended(conn, &root)?.is_empty())
        })
        .await
    }

    pub(super) async fn end(self, pool: &ConnectionPool) -> Result<()> {
        on(pool, "record the end of a run", move |conn| {
            let sql = format!(
                "DELETE FROM metadata WHERE key IN ({})",
                operations::placeholders(self.keys.len())
            );
            conn.execute(&sql, rusqlite::params_from_iter(&self.keys))?;
            Ok(())
        })
        .await
    }
}

/// The keys of the runs over files under `root` that are not recorded as ended.
fn unended(conn: &Connection, root: &Path) -> Result<Vec<String>> {
    let mut runs = conn.prepare("SELECT key, value FROM metadata WHERE key GLOB ?1")?;
    let runs = runs.query_map([format!("{RUN_KEY}*")], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut keys = Vec::new();
    for run in runs {
        let (key, tree) = run?;
        if Path::new(&tree).starts_with(root) {
            keys.push(key);
        }
    }
    Ok(keys)
}
