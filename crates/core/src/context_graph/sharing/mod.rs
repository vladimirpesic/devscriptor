//! Sharing a project's notes with the others who work on it, or with one's own
//! other machines, through a folder that all of them reach: on a network drive,
//! in one that a synchronizer keeps in step, or in the repository.
//!
//! Every index that takes part has a [copy](copy) of the shared rows, in which
//! sqlite-sync records who changed which column of which row; the changes go to
//! the others as [files](folder). They merge the same in whatever order they
//! are read: a column changed twice keeps the change made last by those who knew
//! of the other, and a deleted note stays deleted. Nothing else is shared: the
//! index of the code is each machine's own, of its own checkout.
//!
//! A synchronization takes what the index changed since the last one into the
//! copy, merges the files of the others, brings the index up to date, and writes
//! a file of its own changes. It can end anywhere and be begun again.

mod copy;
mod folder;
mod rows;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

pub use self::copy::files as copies_of;
use self::copy::{Copy, Said};
use self::folder::Folder;
use self::rows::{Index, Places, Rows};
use crate::database::Database;
use crate::database::operations::{begin_write_transaction, deepest_root};
use crate::error::{Error, Result};

/// With how many files of its own in the folder a copy writes one that says all
/// of them.
const MOST_FILES: usize = 16;

/// A folder that notes of the index are shared through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Share {
    /// The folder.
    pub folder: PathBuf,
    /// The projects whose notes are, by their directories on this machine.
    pub projects: Vec<PathBuf>,
}

/// What a synchronization did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Synced {
    /// Notes added, changed or deleted here since the last one.
    pub sent: usize,
    /// Notes of others that are new here.
    pub added: usize,
    /// Notes that others changed.
    pub changed: usize,
    /// Notes that others deleted.
    pub deleted: usize,
    /// What could not be read of the others', or not yet.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
}

/// The sharing of an index's notes.
#[derive(Clone)]
pub struct NoteSharing {
    database: Arc<Database>,
}

impl NoteSharing {
    /// The sharing of `database`'s notes.
    #[must_use]
    pub fn new(database: Arc<Database>) -> Self {
        Self { database }
    }

    /// Run `work` on a connection to the index, off the async threads.
    async fn on<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Connection, &Path) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let pool = self.database.conn_pool().clone();
        let path = PathBuf::from(self.database.path());
        tokio::task::spawn_blocking(move || work(&*pool.get()?, &path))
            .await
            .map_err(|e| Error::task_join("share notes", e))?
    }

    /// The folders that notes are shared through.
    ///
    /// # Errors
    /// Returns an error if the index cannot be read.
    pub async fn shares(&self) -> Result<Vec<Share>> {
        self.on(|conn, _| Ok(shares(conn)?.into_iter().map(|share| share.share).collect()))
            .await
    }

    /// The project that a note written in `directory` is of: the scanned one
    /// that holds it, else the directory itself.
    ///
    /// # Errors
    /// Returns an error if the index cannot be read, or the directory is none.
    pub async fn project_at(&self, directory: &Path) -> Result<PathBuf> {
        let directory = dunce::canonicalize(directory)?;
        self.on(move |conn, _| {
            Ok(project_of(conn, Some(&directory), [])?.map_or(directory, PathBuf::from))
        })
        .await
    }

    /// Share the notes of the project at `project` through `folder`, which is
    /// made when it is not there. Notes that do not say which project they are
    /// of are taken for this one's when the index holds no other, when they link
    /// a file of this one, or with `all`. Returns the share and how many notes
    /// are left that do not say.
    ///
    /// # Errors
    /// Returns an error if the folder cannot be used, or if the project's notes
    /// are shared through another.
    pub async fn share(&self, folder: &Path, project: &Path, all: bool) -> Result<(Share, usize)> {
        let folder = std::path::absolute(folder)?;
        let project = dunce::canonicalize(project)?;
        self.on(move |conn, _| {
            let given = |share: &Kept| share.share.projects.contains(&project);
            if let Some(other) = shares(conn)?.into_iter().find(|share| given(share))
                && dunce::canonicalize(&folder).ok().as_ref() != Some(&other.share.folder)
            {
                return Err(Error::Generic(format!(
                    "the notes of {} are shared through {}: end that first",
                    project.display(),
                    other.share.folder.display()
                )));
            }
            let folder = Folder::create(&folder)?.path().to_path_buf();
            let tx = begin_write_transaction(conn)?;
            let mut kept = shares(&tx)?;
            let share = match kept.iter_mut().find(|share| share.share.folder == folder) {
                Some(share) => {
                    if !given(share) {
                        share.share.projects.push(project.clone());
                    }
                    share.share.clone()
                }
                None => Share {
                    folder,
                    projects: vec![project.clone()],
                },
            };
            tx.execute(
                "INSERT INTO context_shares (folder, projects, copy) VALUES (?1, ?2, ?3) \
                 ON CONFLICT (folder) DO UPDATE SET projects = excluded.projects",
                params![
                    share.folder.to_string_lossy(),
                    serde_json::to_string(&share.projects)?,
                    new_copy()
                ],
            )?;
            let left = claim(&tx, &project, all)?;
            tx.commit()?;
            Ok((share, left))
        })
        .await
    }

    /// Stop sharing notes through `folder`, or those of the project at it.
    /// They stay where they are, here and with the others. Returns the folders
    /// this was so of, each with the projects whose notes are no longer shared.
    ///
    /// # Errors
    /// Returns an error if the index cannot be written.
    pub async fn unshare(&self, folder: &Path) -> Result<Vec<Share>> {
        let given = std::path::absolute(folder)?;
        let real = dunce::canonicalize(&given).unwrap_or_else(|_| given.clone());
        self.on(move |conn, database| {
            let tx = begin_write_transaction(conn)?;
            let is_given = |path: &PathBuf| *path == given || *path == real;
            let (mut ended, mut copies) = (Vec::new(), Vec::new());
            for Kept { share, copy, .. } in shares(&tx)? {
                let folder = share.folder.to_string_lossy().into_owned();
                let (gone, left): (Vec<_>, Vec<_>) = share
                    .projects
                    .into_iter()
                    .partition(|project| is_given(&share.folder) || is_given(project));
                if gone.is_empty() {
                    continue;
                }
                if left.is_empty() {
                    tx.execute("DELETE FROM context_shares WHERE folder = ?1", [&folder])?;
                    copies.push(copy);
                } else {
                    // Notes that the copy has and the index no longer shares
                    // would be deleted: a new one takes its place.
                    tx.execute(
                        "UPDATE context_shares SET projects = ?1, copy = ?2, generation = 0 \
                         WHERE folder = ?3",
                        params![serde_json::to_string(&left)?, new_copy(), folder],
                    )?;
                    copies.push(copy);
                }
                ended.push(Share {
                    folder: share.folder,
                    projects: gone,
                });
            }
            tx.commit()?;
            for copy in copies {
                remove_copy(database, &copy);
            }
            Ok(ended)
        })
        .await
    }

    /// Exchange notes with the others through every folder, each on its own:
    /// one that cannot be reached does not keep the rest from it.
    ///
    /// # Errors
    /// Returns an error if the index cannot be read.
    pub async fn sync(&self) -> Result<Vec<(Share, Result<Synced>)>> {
        self.on(|conn, database| {
            Ok(shares(conn)?
                .into_iter()
                .map(|kept| {
                    let synced = sync(conn, database, &kept.share.folder);
                    (kept.share, synced)
                })
                .collect())
        })
        .await
    }
}

/// A share, as `context_shares` has it.
#[derive(Debug, Clone)]
struct Kept {
    share: Share,
    /// The id of its copy.
    copy: String,
    /// How many times a synchronization changed the index: a copy that knows of
    /// more was made for a later state of it than this one, a restored one.
    generation: i64,
}

fn shares(conn: &Connection) -> Result<Vec<Kept>> {
    let mut select = conn
        .prepare("SELECT folder, projects, copy, generation FROM context_shares ORDER BY folder")?;
    let mut found = select.query([])?;
    let mut shares = Vec::new();
    while let Some(row) = found.next()? {
        shares.push(Kept {
            share: Share {
                folder: PathBuf::from(row.get::<_, String>(0)?),
                projects: serde_json::from_str(&row.get::<_, String>(1)?)?,
            },
            copy: row.get(2)?,
            generation: row.get(3)?,
        });
    }
    Ok(shares)
}

fn new_copy() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..12].to_string()
}

fn remove_copy(database: &Path, id: &str) {
    let path = Copy::path(database, id);
    let mut journal = path.clone().into_os_string();
    journal.push("-journal");
    for file in [path, PathBuf::from(journal)] {
        if let Err(e) = std::fs::remove_file(&file)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("{} could not be removed: {e}", file.display());
        }
    }
}

/// The project a note is of that is written in `workspace` and links `files`:
/// the scanned one that holds one of these, else the one that holds the
/// workspace, else the workspace itself.
pub(super) fn project_of<'a>(
    conn: &Connection,
    workspace: Option<&Path>,
    files: impl IntoIterator<Item = &'a str>,
) -> Result<Option<String>> {
    let roots = indexed_roots(conn)?;
    let of_file = files
        .into_iter()
        .find_map(|file| deepest_root(&roots, Path::new(file)));
    let of_workspace = || {
        let workspace = workspace?;
        let root = roots
            .iter()
            .filter(|root| workspace.starts_with(root))
            .max_by_key(|root| root.components().count());
        Some(root.map_or(workspace, PathBuf::as_path))
    };
    Ok(of_file
        .map(PathBuf::as_path)
        .or_else(of_workspace)
        .map(|project| project.to_string_lossy().into_owned()))
}

/// The directories that were scanned.
fn indexed_roots(conn: &Connection) -> Result<Vec<PathBuf>> {
    let roots: Option<String> = conn
        .query_row(
            "SELECT value FROM metadata WHERE key = 'indexed_roots'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(roots
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default())
}

/// Make the notes that do not say which project they are of `project`'s: those
/// that link a file in it, and the rest if the index holds no other project or
/// with `all`. Returns how many are left.
fn claim(conn: &Connection, project: &Path, all: bool) -> Result<usize> {
    let name = project.to_string_lossy();
    let is_only = indexed_roots(conn)?
        .iter()
        .all(|root| root.starts_with(project) || project.starts_with(root));
    if all || is_only {
        conn.execute(
            "UPDATE context_notes SET project = ?1 WHERE project IS NULL",
            [&name],
        )?;
        return Ok(0);
    }
    let mut linked = conn.prepare(
        "SELECT DISTINCT n.id, l.file_path FROM context_notes n \
         JOIN context_entity_links l ON l.context_note_id = n.id \
         WHERE n.project IS NULL AND l.file_path <> ''",
    )?;
    let linked = linked
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(i64, String)>>>()?;
    for (note, file) in linked {
        if Path::new(&file).starts_with(project) {
            conn.execute(
                "UPDATE context_notes SET project = ?1 WHERE id = ?2",
                params![name, note],
            )?;
        }
    }
    let left: i64 = conn.query_row(
        "SELECT COUNT(*) FROM context_notes WHERE project IS NULL",
        [],
        |row| row.get(0),
    )?;
    Ok(usize::try_from(left).unwrap_or(0))
}

/// The projects, as notes name them, whose notes go through `folder`: each is of
/// the shared directory nearest to it.
fn projects_of(conn: &Connection, shares: &[Kept], folder: &Path) -> Result<Vec<String>> {
    let mut named =
        conn.prepare("SELECT DISTINCT project FROM context_notes WHERE project IS NOT NULL")?;
    let named = named
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    let nearest = |project: &Path| {
        shares
            .iter()
            .flat_map(|kept| kept.share.projects.iter().map(move |root| (kept, root)))
            .filter(|(_, root)| project.starts_with(root))
            .max_by_key(|(_, root)| root.components().count())
            .map(|(kept, _)| kept.share.folder.as_path())
    };
    Ok(named
        .into_iter()
        .filter(|project| nearest(Path::new(project)) == Some(folder))
        .collect())
}

/// Exchange the notes shared through `folder` with the others.
fn sync(conn: &Connection, database: &Path, folder: &Path) -> Result<Synced> {
    let folder = Folder::open(folder)?;
    let Some((kept, copy)) = open_copy(conn, database, &folder)? else {
        return Ok(Synced::default());
    };
    let mut result = Synced::default();

    // What the index holds, and what it held.
    let shares = shares(conn)?;
    let mut projects = projects_of(conn, &shares, folder.path())?;
    let project =
        kept.share.projects.first().ok_or_else(|| {
            Error::Generic(format!("{} is no project's", folder.path().display()))
        })?;
    let project = project.to_string_lossy().into_owned();
    // The notes of others are to be found under it.
    if !projects.contains(&project) {
        projects.push(project.clone());
    }
    let places = Places(kept.share.projects.clone());
    let index = Index {
        conn,
        projects: &projects,
        project: &project,
        places: &places,
    };
    let before = index.identified_rows()?;
    let held = copy.held()?;
    let joined = copy.said(Said::Joined)? == 1;

    let mut sent = BTreeSet::new();
    if joined {
        sent = copy.take_changes(&held, &before)?;
    }
    result.problems = merge_others(&folder, &copy)?;
    if !joined {
        sent = copy.take_index(&before)?;
    }

    let own = copy.rows()?;
    let mut after = own.clone();
    after.keep_whole();
    keep_what_is_whole_here(&before, &own, &mut after);
    let mut generation = kept.generation;
    let settled = if before == after {
        after
    } else {
        let tx = begin_write_transaction(conn)?;
        let settled = index.update(&before, &after)?;
        generation += 1;
        tx.execute(
            "UPDATE context_shares SET generation = ?1 WHERE folder = ?2 AND copy = ?3",
            params![generation, folder.path().to_string_lossy(), kept.copy],
        )?;
        tx.commit()?;
        settled
    };
    if !joined || held != settled || copy.said(Said::Generation)? != generation {
        copy.hold(&held, &settled, generation)?;
    }

    count(&before, &settled, &mut result);
    result.sent = sent.len();
    let deleted = held
        .notes()
        .chain(before.notes())
        .any(|note| !settled.of(0).contains_key(note));
    send(&folder, &copy, deleted)?;
    Ok(result)
}

/// The copy of the notes shared through `folder`, locked, and the share as it is
/// then; none when it has ended. One that is not of this index as it is, or
/// that writes under the name of another, is left for a new one, which begins
/// with what the folder holds.
fn open_copy(conn: &Connection, database: &Path, folder: &Folder) -> Result<Option<(Kept, Copy)>> {
    let find = || -> Result<Option<Kept>> {
        Ok(shares(conn)?
            .into_iter()
            .find(|kept| kept.share.folder == folder.path()))
    };
    loop {
        let Some(kept) = find()? else {
            return Ok(None);
        };
        let copy = Copy::open(&Copy::path(database, &kept.copy))?;
        // Another process may have had it until now.
        let Some(now) = find()? else {
            drop(copy);
            remove_copy(database, &kept.copy);
            return Ok(None);
        };
        if now.copy != kept.copy {
            drop(copy);
            remove_copy(database, &kept.copy);
            continue;
        }
        if is_current(&copy, &now, folder)? {
            return Ok(Some((now, copy)));
        }
        tracing::warn!(
            "The notes shared through {} are read anew: the index, or its copy of them, was \
             restored or copied",
            folder.path().display()
        );
        conn.execute(
            "UPDATE context_shares SET copy = ?1, generation = 0 WHERE folder = ?2 AND copy = ?3",
            params![new_copy(), folder.path().to_string_lossy(), now.copy],
        )?;
        drop(copy);
        remove_copy(database, &now.copy);
    }
}

/// Whether `copy` follows the index as it is, and alone writes its files.
fn is_current(copy: &Copy, kept: &Kept, folder: &Folder) -> Result<bool> {
    if copy.said(Said::Joined)? == 0 {
        // Never used, unless the index was changed by one with its id.
        return Ok(kept.generation <= 1);
    }
    let generation = copy.said(Said::Generation)?;
    let written = copy.said(Said::Sent)?.max(copy.said(Said::Sending)?);
    let last = folder
        .parts(copy.site())?
        .iter()
        .map(|part| part.until)
        .max()
        .unwrap_or(0);
    // A synchronization that ended early changed the index and not its count.
    Ok((generation..=generation + 1).contains(&kept.generation) && last <= written)
}

/// Merge what the others wrote. Returns what could not be.
fn merge_others(folder: &Folder, copy: &Copy) -> Result<Vec<String>> {
    let unread = folder.unread(copy.site(), &copy.read()?)?;
    let mut problems = unread.problems;
    let mut stopped = BTreeSet::new();
    for part in unread.parts {
        if stopped.contains(&part.site) {
            continue;
        }
        let merged = part
            .payloads()
            .and_then(|payloads| copy.merge(&part.site, part.until, &payloads));
        if let Err(e) = merged {
            problems.push(e.to_string());
            stopped.insert(part.site);
        }
    }
    Ok(problems)
}

/// Keep in `after` the rows of `before` of which the copy has a version that an
/// index does not take.
fn keep_what_is_whole_here(before: &Rows, copy: &Rows, after: &mut Rows) {
    for table in 0..rows::TABLES.len() {
        for (id, row) in before.of(table) {
            if copy.of(table).contains_key(id) && !after.of(table).contains_key(id) {
                after.of_mut(table).insert(id.clone(), row.clone());
            }
        }
    }
}

fn count(before: &Rows, after: &Rows, result: &mut Synced) {
    let (before, after) = (before.of(0), after.of(0));
    for (note, row) in after {
        match before.get(note) {
            None => result.added += 1,
            Some(was) if was != row => result.changed += 1,
            Some(_) => {}
        }
    }
    result.deleted = before
        .keys()
        .filter(|note| !after.contains_key(*note))
        .count();
}

/// Write what this copy changed for the others. When its files are many, or say
/// what was `deleted` since, or some of them are gone, one takes their place.
fn send(folder: &Folder, copy: &Copy, deleted: bool) -> Result<()> {
    let sent = copy.said(Said::Sent)?;
    let parts = folder.parts(copy.site())?;
    let anew =
        folder::reach(&parts) < sent || parts.len() >= MOST_FILES || (deleted && !parts.is_empty());
    let since = if anew { 0 } else { sent };
    let (payloads, until) = copy.changes(since)?;
    if payloads.is_empty() {
        if anew {
            // Nothing is left of what it changed.
            copy.say(Said::Sent, 0)?;
            for part in parts {
                part.remove()?;
            }
        }
        return Ok(());
    }
    copy.say(Said::Sending, until)?;
    let written = folder.write(copy.site(), (since, until), &payloads)?;
    copy.say(Said::Sent, until)?;
    if anew {
        for part in parts {
            if !part.is_at(&written) {
                part.remove()?;
            }
        }
    }
    Ok(())
}
