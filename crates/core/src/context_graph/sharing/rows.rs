//! The rows that are shared: a project's notes with their links, as the index
//! holds them and as every copy does.
//!
//! In an index a row has a number of its own, and a path is this machine's. In a
//! copy a row has an id that is the same everywhere, and a path is relative to
//! the project.

use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path, PathBuf};

use rusqlite::types::{FromSql, ValueRef};
use rusqlite::{Connection, params_from_iter};
use time::OffsetDateTime;
use xxhash_rust::xxh3::Xxh3;

use super::list::FoundNote;
use crate::database::operations::begin_write_transaction;
use crate::error::Result;

/// A table of the Context Graph.
pub(super) struct Table {
    /// Its name in a copy.
    pub(super) name: &'static str,
    /// Its name in the index.
    local: &'static str,
    /// The columns that are shared. A link's first is its note's id.
    pub(super) columns: &'static [&'static str],
    /// Which of them holds a path.
    path: Option<usize>,
    /// Which of them a row must have.
    needed: &'static [usize],
    is_link: bool,
}

/// The tables, a row's before those of what belongs to it.
pub(super) const TABLES: [Table; 3] = [
    Table {
        name: "notes",
        local: "context_notes",
        columns: &[
            "note_type",
            "title",
            "content",
            "summary",
            "author",
            "priority",
            "status",
            "created_at",
            "updated_at",
            "effective_from",
            "effective_until",
            "tags",
            "structured_data",
            "metadata",
        ],
        path: None,
        needed: &[0, 1, 2, 6],
        is_link: false,
    },
    Table {
        name: "entity_links",
        local: "context_entity_links",
        columns: &[
            "note",
            "entity_type",
            "entity_name",
            "file_path",
            "link_type",
            "created_at",
        ],
        path: Some(3),
        needed: &[0, 1, 4],
        is_link: true,
    },
    Table {
        name: "concept_links",
        local: "context_concept_links",
        columns: &[
            "note",
            "concept_type",
            "concept_name",
            "concept_path",
            "link_type",
            "created_at",
        ],
        path: Some(3),
        needed: &[0, 1, 2, 4],
        is_link: true,
    },
];

/// The places of a note's `note_type`, `title`, `content`, `author`,
/// `created_at` and `updated_at` among its columns.
const TYPE: usize = 0;
const TITLE: usize = 1;
const CONTENT: usize = 2;
const AUTHOR: usize = 4;
const CREATED: usize = 7;
const UPDATED: usize = 8;

/// A row's columns.
pub(super) type Row = Vec<Option<String>>;

/// The rows of each of [`TABLES`], by id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Rows([BTreeMap<String, Row>; TABLES.len()]);

impl Rows {
    pub(super) fn of(&self, table: usize) -> &BTreeMap<String, Row> {
        &self.0[table]
    }

    pub(super) fn of_mut(&mut self, table: usize) -> &mut BTreeMap<String, Row> {
        &mut self.0[table]
    }

    /// The ids of the notes.
    pub(super) fn notes(&self) -> impl Iterator<Item = &String> {
        self.0[0].keys()
    }

    /// The notes, the oldest first.
    pub(super) fn found_notes(&self) -> Vec<FoundNote> {
        let mut notes: Vec<&Row> = self.0[0].values().collect();
        notes.sort_by_key(|note| time(note, CREATED));
        let text = |note: &Row, at: usize| note[at].clone().unwrap_or_default();
        notes
            .into_iter()
            .map(|note| FoundNote {
                note_type: text(note, TYPE),
                title: text(note, TITLE),
                content: text(note, CONTENT),
                author: note[AUTHOR].clone(),
            })
            .collect()
    }

    /// Drop the rows an index would not take: a note or a link of which a part
    /// is yet to arrive, or holds what is none, and a link to no note.
    pub(super) fn keep_whole(&mut self) {
        for (table, rows) in TABLES.iter().zip(&mut self.0) {
            rows.retain(|_, row| is_whole(table, row));
        }
        let [notes, links @ ..] = &mut self.0;
        for links in links {
            links.retain(|_, link| {
                link[0]
                    .as_ref()
                    .is_some_and(|note| notes.contains_key(note))
            });
        }
    }
}

fn is_whole(table: &Table, row: &Row) -> bool {
    table.needed.iter().all(|at| row[*at].is_some())
        && table.columns.iter().zip(row).all(|(column, value)| {
            let Some(value) = value else { return true };
            match *column {
                "priority" => value.parse::<i32>().is_ok(),
                "created_at" | "updated_at" | "effective_from" | "effective_until" => {
                    OffsetDateTime::column_result(ValueRef::Text(value.as_bytes())).is_ok()
                }
                _ => true,
            }
        })
}

/// The time in the column `at` of `row`.
fn time(row: &Row, at: usize) -> Option<OffsetDateTime> {
    let text = row[at].as_ref()?;
    OffsetDateTime::column_result(ValueRef::Text(text.as_bytes())).ok()
}

/// Whether the note `one` was changed after the note `other`.
pub(super) fn is_newer(one: &Row, other: &Row) -> bool {
    time(one, UPDATED) > time(other, UPDATED)
}

/// The directories of a project, on this machine.
#[derive(Debug, Clone)]
pub(super) struct Places(pub(super) Vec<PathBuf>);

impl Places {
    /// `path` as every copy has it: relative to the project, `/` between its
    /// parts. One that is not in the project stays as it is.
    fn shared(&self, path: &str) -> String {
        let file = Path::new(path);
        let within = self
            .0
            .iter()
            .filter_map(|root| file.strip_prefix(root).ok())
            .min_by_key(|path| path.components().count());
        match within {
            Some(path) if path.components().next().is_some() => path
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/"),
            _ => path.to_string(),
        }
    }

    /// The shared `path` on this machine, where the project has such a file.
    fn local(&self, path: &str) -> String {
        let relative = Path::new(path);
        if path.is_empty()
            || !relative
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        {
            return path.to_string();
        }
        self.0
            .iter()
            .map(|root| root.join(relative.components().collect::<PathBuf>()))
            .filter(|file| file.exists())
            .map(|file| file.to_string_lossy().into_owned())
            // What is given back must be what was given.
            .find(|file| self.shared(file) == path)
            .unwrap_or_else(|| path.to_string())
    }
}

/// `count` placeholders for the values of an `IN`.
fn placeholders(count: usize) -> String {
    vec!["?"; count].join(", ")
}

/// The notes of some projects in an index.
pub(super) struct Index<'a> {
    pub(super) conn: &'a Connection,
    /// The projects, as `context_notes.project` names them.
    pub(super) projects: &'a [String],
    /// The one that notes of others become notes of.
    pub(super) project: &'a str,
    pub(super) places: &'a Places,
}

impl Index<'_> {
    /// The rows, once each has an id.
    pub(super) fn identified_rows(&self) -> Result<Rows> {
        let own = placeholders(self.projects.len());
        let lacks_id: bool = self.conn.query_row(
            &format!(
                "SELECT EXISTS (SELECT 1 FROM context_notes n WHERE n.project IN ({own}) AND ( \
                     n.uid IS NULL \
                     OR EXISTS (SELECT 1 FROM context_entity_links l \
                                WHERE l.context_note_id = n.id AND l.uid IS NULL) \
                     OR EXISTS (SELECT 1 FROM context_concept_links l \
                                WHERE l.context_note_id = n.id AND l.uid IS NULL)))"
            ),
            params_from_iter(self.projects),
            |row| row.get(0),
        )?;
        if lacks_id {
            let tx = begin_write_transaction(self.conn)?;
            self.give_ids()?;
            tx.commit()?;
        }
        self.rows()
    }

    /// Give every note and link that has no id one: the same for the same note
    /// in two indexes, as when one was copied.
    fn give_ids(&self) -> Result<()> {
        let own = placeholders(self.projects.len());
        let mut taken: HashMap<String, usize> = HashMap::new();
        let mut id = |kind: &str, parts: &[Option<String>]| {
            let mut hash = Xxh3::new();
            for part in
                std::iter::once(kind).chain(parts.iter().map(|p| p.as_deref().unwrap_or("")))
            {
                hash.update(part.as_bytes());
                hash.update(&[0]);
            }
            let seen = taken
                .entry(format!("{:032x}", hash.digest128()))
                .or_insert(0);
            *seen += 1;
            hash.update(&seen.to_le_bytes());
            uuid::Uuid::from_u128(hash.digest128()).to_string()
        };
        // In the order they were made, so that equal ones are told apart alike.
        let sql = format!(
            "SELECT id, uid, note_type, title, content, CAST(created_at AS TEXT) \
             FROM context_notes WHERE project IN ({own}) ORDER BY id"
        );
        let notes = self.read(&sql, 5)?;
        let mut set = self
            .conn
            .prepare("UPDATE context_notes SET uid = ?2 WHERE id = ?1")?;
        for (number, columns) in &notes {
            let new = id("note", &columns[1..]);
            if columns[0].is_none() {
                set.execute(rusqlite::params![number, new])?;
            }
        }
        for table in TABLES.iter().filter(|table| table.is_link) {
            let sql = format!(
                "SELECT l.id, l.uid, n.uid, {} FROM {} l JOIN context_notes n \
                 ON n.id = l.context_note_id WHERE n.project IN ({own}) ORDER BY l.id",
                casts("l", &table.columns[1..]),
                table.local
            );
            let links = self.read(&sql, table.columns.len() + 1)?;
            let mut set = self.conn.prepare(&format!(
                "UPDATE {} SET uid = ?2 WHERE id = ?1",
                table.local
            ))?;
            for (number, mut columns) in links {
                let link = &mut columns[1..];
                if let Some(path) = table.path.and_then(|at| link[at].as_mut()) {
                    *path = self.places.shared(path);
                }
                let new = id(table.name, link);
                if columns[0].is_none() {
                    set.execute(rusqlite::params![number, new])?;
                }
            }
        }
        Ok(())
    }

    /// The rows that have an id, as every copy has them.
    fn rows(&self) -> Result<Rows> {
        let own = placeholders(self.projects.len());
        let mut rows = Rows::default();
        for (at, table) in TABLES.iter().enumerate() {
            let sql = if table.is_link {
                format!(
                    "SELECT l.id, l.uid, n.uid, {} FROM {} l JOIN context_notes n \
                     ON n.id = l.context_note_id WHERE l.uid IS NOT NULL AND n.uid IS NOT NULL \
                     AND n.project IN ({own})",
                    casts("l", &table.columns[1..]),
                    table.local
                )
            } else {
                format!(
                    "SELECT n.id, n.uid, {} FROM {} n WHERE n.uid IS NOT NULL AND n.project IN ({own})",
                    casts("n", table.columns),
                    table.local
                )
            };
            for (_, mut columns) in self.read(&sql, table.columns.len() + 1)? {
                let mut row = columns.split_off(1);
                if let Some(path) = table.path.and_then(|at| row[at].as_mut()) {
                    *path = self.places.shared(path);
                }
                if let Some(id) = columns.pop().flatten() {
                    rows.0[at].insert(id, row);
                }
            }
        }
        Ok(rows)
    }

    /// What `sql` selects for the projects: a number, and `columns` texts.
    fn read(&self, sql: &str, columns: usize) -> Result<Vec<(i64, Row)>> {
        let mut statement = self.conn.prepare(sql)?;
        let rows = statement
            .query_map(params_from_iter(self.projects), |row| {
                let columns: rusqlite::Result<Row> = (1..=columns).map(|at| row.get(at)).collect();
                Ok((row.get(0)?, columns?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Make the rows those of `after` where they are still as `before` says, and
    /// return what they are then: a row changed meanwhile is left as it is, and
    /// given as `before` has it.
    pub(super) fn update(&self, before: &Rows, after: &Rows) -> Result<Rows> {
        let now = self.rows()?;
        let mut settled = Rows::default();
        for (at, table) in TABLES.iter().enumerate() {
            let (now, before, after) = (now.of(at), before.of(at), after.of(at));
            let ids: std::collections::BTreeSet<&String> =
                before.keys().chain(after.keys()).collect();
            for id in ids {
                let (is, was, will) = (now.get(id), before.get(id), after.get(id));
                let end = if is == was {
                    if is != will {
                        self.write(table, id, is, will)?;
                    }
                    will
                } else {
                    was
                };
                if let Some(row) = end {
                    settled.of_mut(at).insert(id.clone(), row.clone());
                }
            }
        }
        Ok(settled)
    }

    /// Make the row `id` of `table`, now `is`, `will`.
    fn write(&self, table: &Table, id: &str, is: Option<&Row>, will: Option<&Row>) -> Result<()> {
        let own = placeholders(self.projects.len());
        let of_projects = if table.is_link {
            format!("context_note_id IN (SELECT id FROM context_notes WHERE project IN ({own}))")
        } else {
            format!("project IN ({own})")
        };
        let Some(will) = will else {
            // A note's links go with it.
            let sql = format!(
                "DELETE FROM {} WHERE uid = ? AND {of_projects}",
                table.local
            );
            let values = std::iter::once(id).chain(self.projects.iter().map(String::as_str));
            self.conn.execute(&sql, params_from_iter(values))?;
            return Ok(());
        };
        let value = |at: usize| match &will[at] {
            Some(path) if table.path == Some(at) => Some(self.places.local(path)),
            value => value.clone(),
        };
        let first = usize::from(table.is_link);
        if let Some(is) = is {
            let changed: Vec<usize> = (first..table.columns.len())
                .filter(|at| is[*at] != will[*at])
                .collect();
            if changed.is_empty() {
                return Ok(());
            }
            let columns: Vec<String> = changed
                .iter()
                .map(|at| format!("{} = ?", table.columns[*at]))
                .collect();
            let sql = format!(
                "UPDATE {} SET {} WHERE uid = ? AND {of_projects}",
                table.local,
                columns.join(", ")
            );
            let values = changed
                .into_iter()
                .map(value)
                .chain(std::iter::once(Some(id.to_string())))
                .chain(self.projects.iter().cloned().map(Some));
            self.conn.execute(&sql, params_from_iter(values))?;
            return Ok(());
        }
        let columns = table.columns[first..].join(", ");
        let shared = placeholders(table.columns.len() - first);
        let values = (first..table.columns.len()).map(value);
        if table.is_link {
            let sql = format!(
                "INSERT INTO {} (uid, {columns}, context_note_id) SELECT ?, {shared}, id \
                 FROM context_notes WHERE uid = ? AND project IN ({own})",
                table.local
            );
            let values = std::iter::once(Some(id.to_string()))
                .chain(values)
                .chain(std::iter::once(will[0].clone()))
                .chain(self.projects.iter().cloned().map(Some));
            self.conn.execute(&sql, params_from_iter(values))?;
        } else {
            let sql = format!(
                "INSERT INTO {} (uid, {columns}, project) VALUES (?, {shared}, ?)",
                table.local
            );
            let values = std::iter::once(Some(id.to_string()))
                .chain(values)
                .chain(std::iter::once(Some(self.project.to_string())));
            self.conn.execute(&sql, params_from_iter(values))?;
        }
        Ok(())
    }
}

fn casts(table: &str, columns: &[&str]) -> String {
    columns
        .iter()
        .map(|column| format!("CAST({table}.{column} AS TEXT)"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_shared_from_the_project_on() {
        let directory = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(directory.path()).unwrap();
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(root.join("src/cart.rs"), "").unwrap();
        let places = Places(vec![root.join("elsewhere"), root.clone()]);
        let file = root.join("src").join("cart.rs");
        let file = file.to_string_lossy();
        assert_eq!(places.shared(&file), "src/cart.rs");
        assert_eq!(places.local("src/cart.rs"), file);
        // Neither in the project nor a file of it: as it is.
        for path in [
            "",
            "src/gone.rs",
            "src/./cart.rs",
            "../cart.rs",
            "a function",
        ] {
            assert_eq!(places.local(path), path);
            assert_eq!(places.shared(path), path);
        }
        let root = root.to_string_lossy();
        assert_eq!(places.shared(&root), root);
        assert_eq!(places.shared("/other/src/cart.rs"), "/other/src/cart.rs");
    }

    #[test]
    fn a_row_with_a_part_missing_is_left_out() {
        let note = |title: Option<&str>, priority: &str, updated: &str| -> Row {
            let mut row: Row = vec![Some("adr".into()), title.map(Into::into)];
            row.extend([Some("Text".into()), None, None, Some(priority.into())]);
            row.extend([Some("active".into()), None, Some(updated.into())]);
            row.resize(TABLES[0].columns.len(), None);
            row
        };
        let link = |note: &str| -> Row {
            [note, "function", "total", "", "references"]
                .iter()
                .map(|text| Some((*text).to_string()))
                .chain([None])
                .collect()
        };
        let day = "2026-12-28 10:00:00";
        let mut rows = Rows::default();
        for (id, row) in [
            ("whole", note(Some("A"), "5", day)),
            ("untitled", note(None, "5", day)),
            ("priority", note(Some("A"), "high", day)),
            ("undated", note(Some("A"), "5", "some day")),
        ] {
            rows.of_mut(0).insert(id.into(), row);
            rows.of_mut(1).insert(format!("to {id}"), link(id));
        }
        rows.keep_whole();
        assert_eq!(rows.notes().collect::<Vec<_>>(), ["whole"]);
        assert_eq!(rows.of(1).keys().collect::<Vec<_>>(), ["to whole"]);
        let (one, other) = (
            note(Some("A"), "5", day),
            note(Some("A"), "5", "2026-12-28 10:00:01"),
        );
        assert!(is_newer(&other, &one) && !is_newer(&one, &other) && !is_newer(&one, &one));
    }
}
