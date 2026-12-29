//! A copy of the shared rows, in a database of its own beside the index, in
//! which sqlite-sync records who changed what. No other connection sees it or
//! has the extension, so an index works the same whether its notes are shared
//! or not, and with a Devscriptor that knows nothing of sharing.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use rusqlite::types::ValueRef;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use super::rows::{Row, Rows, TABLES};
use crate::error::Result;

/// How long one copy's synchronization waits for another's to end.
const WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// What a copy says of itself, in its table `state`.
#[derive(Debug, Clone, Copy)]
pub(super) enum Said {
    /// How many times it changed the index.
    Generation,
    /// 1 once it has all that its index and its folder held when it was made.
    Joined,
    /// The last of its versions of which its files say all.
    Sent,
    /// The version up to which a file was being written.
    Sending,
}

impl Said {
    const fn name(self) -> &'static str {
        match self {
            Self::Generation => "generation",
            Self::Joined => "joined",
            Self::Sent => "sent",
            Self::Sending => "sending",
        }
    }
}

/// The copy, open and locked: no other process or thread has it meanwhile.
#[derive(Debug)]
pub(super) struct Copy {
    conn: Connection,
    site: String,
}

impl Copy {
    /// Where the copy `id` of `database`'s notes is.
    pub(super) fn path(database: &Path, id: &str) -> PathBuf {
        let mut name = database.file_name().unwrap_or_default().to_os_string();
        name.push(format!("{FILE_MARK}{id}"));
        database.with_file_name(name)
    }

    /// Open the copy at `path`, or make it there, once no other has it.
    pub(super) fn open(path: &Path) -> Result<Self> {
        Self::on(Connection::open(path)?)
    }

    /// One that is of no index, and gone when it is closed.
    pub(super) fn in_memory() -> Result<Self> {
        Self::on(Connection::open_in_memory()?)
    }

    fn on(conn: Connection) -> Result<Self> {
        conn.busy_timeout(WAIT)?;
        // The lock is kept until the connection is closed: a synchronization is
        // several transactions, and all of them one's. It is taken before that
        // is asked for, which has a connection keep the lock it reads with, too:
        // two that wait would each keep the other from it.
        conn.execute_batch(
            "PRAGMA synchronous = NORMAL;
             BEGIN EXCLUSIVE;
             PRAGMA locking_mode = EXCLUSIVE;
             COMMIT;",
        )?;
        devscriptor_sqlite_sync::load(&conn)?;
        let mut copy = Self {
            conn,
            site: String::new(),
        };
        if !copy.is_made()? {
            copy.make()?;
        }
        copy.site = copy
            .conn
            .query_row("SELECT lower(hex(cloudsync_siteid()))", [], |row| {
                row.get(0)
            })?;
        Ok(copy)
    }

    fn is_made(&self) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'state')",
            [],
            |row| row.get(0),
        )?)
    }

    fn make(&self) -> Result<()> {
        self.transaction(|| {
            for table in &TABLES {
                self.conn.execute_batch(&format!(
                    "CREATE TABLE {} (uid TEXT PRIMARY KEY NOT NULL, {} TEXT)",
                    table.name,
                    table.columns.join(" TEXT, ")
                ))?;
                self.conn
                    .query_row("SELECT cloudsync_init(?1)", [table.name], |_| Ok(()))?;
            }
            // What the index held after the last synchronization; how far the
            // files of each other copy were read; what this one says of itself.
            self.conn.execute_batch(
                "CREATE TABLE held (
                     tbl TEXT NOT NULL, uid TEXT NOT NULL, row TEXT NOT NULL,
                     PRIMARY KEY (tbl, uid)
                 ) WITHOUT ROWID;
                 CREATE TABLE read (site TEXT PRIMARY KEY, until INTEGER NOT NULL) WITHOUT ROWID;
                 CREATE TABLE state (name TEXT PRIMARY KEY, value INTEGER NOT NULL) WITHOUT ROWID;",
            )?;
            Ok(())
        })
    }

    /// Run `work` in a transaction, of which nothing stays if it fails.
    fn transaction<T>(&self, work: impl FnOnce() -> Result<T>) -> Result<T> {
        let transaction = self.conn.unchecked_transaction()?;
        let done = work()?;
        transaction.commit()?;
        Ok(done)
    }

    /// The id under which its changes go to the others.
    pub(super) fn site(&self) -> &str {
        &self.site
    }

    pub(super) fn said(&self, what: Said) -> Result<i64> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM state WHERE name = ?1",
                [what.name()],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(0))
    }

    pub(super) fn say(&self, what: Said, value: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO state (name, value) VALUES (?1, ?2) \
             ON CONFLICT (name) DO UPDATE SET value = excluded.value",
            params![what.name(), value],
        )?;
        Ok(())
    }

    /// Its rows, those that another copy has yet to send the rest of included.
    pub(super) fn rows(&self) -> Result<Rows> {
        let mut rows = Rows::default();
        for (at, table) in TABLES.iter().enumerate() {
            let mut select = self.conn.prepare(&format!(
                "SELECT uid, {} FROM {}",
                table.columns.join(", "),
                table.name
            ))?;
            let mut found = select.query([])?;
            while let Some(row) = found.next()? {
                // What came from another copy may be of any type.
                let text = |at: usize| -> Result<Option<String>> {
                    Ok(match row.get_ref(at)? {
                        ValueRef::Text(text) => std::str::from_utf8(text).ok().map(Into::into),
                        _ => None,
                    })
                };
                if let Some(id) = text(0)? {
                    let columns: Result<Row> = (1..=table.columns.len()).map(text).collect();
                    rows.of_mut(at).insert(id, columns?);
                }
            }
        }
        Ok(rows)
    }

    /// The ids of the rows of the table numbered `at` that some copy deleted.
    fn deleted(&self, at: usize) -> Result<BTreeSet<String>> {
        let mut select = self.conn.prepare(
            "SELECT cloudsync_pk_decode(pk, 1) FROM cloudsync_changes \
             WHERE tbl = ?1 AND col_name = '__[RIP]__' AND cl % 2 = 0",
        )?;
        let deleted = select
            .query_map([TABLES[at].name], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(deleted)
    }

    /// What the index held after the last synchronization.
    pub(super) fn held(&self) -> Result<Rows> {
        let mut rows = Rows::default();
        let mut select = self
            .conn
            .prepare("SELECT uid, row FROM held WHERE tbl = ?1")?;
        for (at, table) in TABLES.iter().enumerate() {
            let mut found = select.query([table.name])?;
            while let Some(row) = found.next()? {
                let columns: Row = serde_json::from_str(&row.get::<_, String>(1)?)?;
                rows.of_mut(at).insert(row.get(0)?, columns);
            }
        }
        Ok(rows)
    }

    /// Record that the index holds `rows`, where it held `before`, once it was
    /// changed `generation` times.
    pub(super) fn hold(&self, before: &Rows, rows: &Rows, generation: i64) -> Result<()> {
        self.transaction(|| {
            for (at, table) in TABLES.iter().enumerate() {
                let (before, rows) = (before.of(at), rows.of(at));
                for id in before.keys().filter(|id| !rows.contains_key(*id)) {
                    self.conn
                        .prepare_cached("DELETE FROM held WHERE tbl = ?1 AND uid = ?2")?
                        .execute([table.name, id])?;
                }
                for (id, row) in rows.iter().filter(|(id, row)| before.get(*id) != Some(row)) {
                    self.conn
                        .prepare_cached(
                            "INSERT INTO held (tbl, uid, row) VALUES (?1, ?2, ?3) \
                             ON CONFLICT (tbl, uid) DO UPDATE SET row = excluded.row",
                        )?
                        .execute(params![table.name, id, serde_json::to_string(row)?])?;
                }
            }
            self.say(Said::Generation, generation)?;
            self.say(Said::Joined, 1)
        })
    }

    /// Take in what the index changed: it holds `index`, and `held` before.
    /// Returns the ids of the notes that this changed.
    pub(super) fn take_changes(&self, held: &Rows, index: &Rows) -> Result<BTreeSet<String>> {
        let own = self.rows()?;
        self.transaction(|| {
            let mut changed = BTreeSet::new();
            for at in 0..TABLES.len() {
                let (held, index, own) = (held.of(at), index.of(at), own.of(at));
                for (id, row) in index {
                    let done = match (held.get(id), own.get(id)) {
                        (Some(before), _) if before == row => false,
                        (Some(before), Some(own)) => {
                            self.update(at, id, own, row, |column| before[column] != row[column])?
                        }
                        // Another deleted it, which holds for a change of it, too.
                        (Some(_), None) => false,
                        (None, Some(own)) => self.update(at, id, own, row, |_| true)?,
                        (None, None) => self.insert(at, id, row)?,
                    };
                    if done {
                        changed.insert(note_of(at, id, row));
                    }
                }
                for (id, row) in held {
                    if !index.contains_key(id) && own.contains_key(id) && self.delete(at, id)? {
                        changed.insert(note_of(at, id, row));
                    }
                }
            }
            Ok(changed)
        })
    }

    /// Take in an index whose notes were not shared by this copy before; what
    /// its folder holds was read. Of two versions of a note the newer one stays,
    /// and a note that was deleted does not come back.
    pub(super) fn take_index(&self, index: &Rows) -> Result<BTreeSet<String>> {
        let own = self.rows()?;
        self.transaction(|| {
            let mut changed = BTreeSet::new();
            for at in 0..TABLES.len() {
                let deleted = self.deleted(at)?;
                for (id, row) in index.of(at) {
                    let done = match own.of(at).get(id) {
                        Some(own) if at == 0 && super::rows::is_newer(row, own) => {
                            self.update(at, id, own, row, |_| true)?
                        }
                        Some(_) => false,
                        None if deleted.contains(id) => false,
                        None => self.insert(at, id, row)?,
                    };
                    if done {
                        changed.insert(note_of(at, id, row));
                    }
                }
            }
            Ok(changed)
        })
    }

    fn insert(&self, at: usize, id: &str, row: &Row) -> Result<bool> {
        let table = &TABLES[at];
        self.conn
            .prepare_cached(&format!(
                "INSERT INTO {} (uid, {}) VALUES (?{})",
                table.name,
                table.columns.join(", "),
                ", ?".repeat(table.columns.len())
            ))?
            .execute(params_from_iter(
                std::iter::once(Some(id)).chain(row.iter().map(Option::as_deref)),
            ))?;
        Ok(true)
    }

    /// Give the row `id`, now `own`, the columns of `row` that are `wanted`.
    fn update(
        &self,
        at: usize,
        id: &str,
        own: &Row,
        row: &Row,
        wanted: impl Fn(usize) -> bool,
    ) -> Result<bool> {
        let changed: Vec<usize> = (0..row.len())
            .filter(|column| wanted(*column) && own[*column] != row[*column])
            .collect();
        if changed.is_empty() {
            return Ok(false);
        }
        let table = &TABLES[at];
        let columns: Vec<String> = changed
            .iter()
            .map(|column| format!("{} = ?", table.columns[*column]))
            .collect();
        self.conn.execute(
            &format!(
                "UPDATE {} SET {} WHERE uid = ?",
                table.name,
                columns.join(", ")
            ),
            params_from_iter(
                changed
                    .iter()
                    .map(|column| row[*column].as_deref())
                    .chain(std::iter::once(Some(id))),
            ),
        )?;
        Ok(true)
    }

    fn delete(&self, at: usize, id: &str) -> Result<bool> {
        let sql = format!("DELETE FROM {} WHERE uid = ?1", TABLES[at].name);
        Ok(self.conn.prepare_cached(&sql)?.execute([id])? > 0)
    }

    /// How far the files of each other copy were read.
    pub(super) fn read(&self) -> Result<HashMap<String, i64>> {
        let mut select = self.conn.prepare("SELECT site, until FROM read")?;
        let read = select
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(read)
    }

    /// Merge the changes in `payloads`, with which `site`'s are read up to its
    /// version `until`.
    pub(super) fn merge(&self, site: &str, until: i64, payloads: &[Vec<u8>]) -> Result<()> {
        self.transaction(|| {
            let mut apply = self
                .conn
                .prepare_cached("SELECT cloudsync_payload_apply(?1)")?;
            for payload in payloads {
                apply.query_row([payload], |_| Ok(()))?;
            }
            self.conn.execute(
                "INSERT INTO read (site, until) VALUES (?1, ?2) \
                 ON CONFLICT (site) DO UPDATE SET until = excluded.until",
                params![site, until],
            )?;
            Ok(())
        })
    }

    /// The changes made in this copy after its version `since`, as payloads,
    /// and the version they go up to; none when there are none.
    pub(super) fn changes(&self, since: i64) -> Result<(Vec<Vec<u8>>, i64)> {
        let mut select = self.conn.prepare(
            "SELECT payload, watermark_db_version FROM cloudsync_payload_chunks \
             WHERE since_db_version = ?1 AND site_id = cloudsync_siteid() ORDER BY chunk_index",
        )?;
        let mut until = since;
        let mut payloads = Vec::new();
        let mut chunks = select.query([since])?;
        while let Some(chunk) = chunks.next()? {
            payloads.push(chunk.get(0)?);
            until = chunk.get(1)?;
        }
        Ok((payloads, until))
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        if let Err(e) = devscriptor_sqlite_sync::unload(&self.conn) {
            tracing::debug!("a copy of shared notes was not closed as it should be: {e}");
        }
    }
}

/// The id of the note that the row `id` of the table numbered `at` is or links.
fn note_of(at: usize, id: &str, row: &Row) -> String {
    match &row[0] {
        Some(note) if at > 0 => note.clone(),
        _ => id.to_string(),
    }
}

/// What a copy's file is called after its database's name, before its id.
const FILE_MARK: &str = "-notes-";

/// The files of the copies of `database`'s notes.
pub fn files(database: &Path) -> Vec<PathBuf> {
    let mark = match database.file_name() {
        Some(name) => format!("{}{FILE_MARK}", name.to_string_lossy()),
        None => return Vec::new(),
    };
    let directory = match database.parent() {
        Some(parent) if parent != Path::new("") => parent,
        _ => Path::new("."),
    };
    let Ok(files) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    files
        .flatten()
        .filter(|file| file.file_name().to_string_lossy().starts_with(&mark))
        .map(|file| file.path())
        .collect()
}
