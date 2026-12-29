//! The user's list of what this machine shares: the notes of which project go
//! through which folder. It is the user's and not an index's, so that every
//! index that holds a project follows it, the one of the command line as the one
//! of the MCP server; and a folder is used only once it is in it, so that notes
//! that came with a repository wait for the user to approve them.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::copy::Copy;
use super::folder::Folder;
use crate::error::{Error, Result};

/// A folder that notes are shared through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Share {
    /// The folder.
    pub folder: PathBuf,
    /// The projects whose notes are, by their directories on this machine.
    pub projects: Vec<PathBuf>,
}

/// The list, in the file it is kept in.
#[derive(Debug, Clone)]
pub struct ShareList {
    file: PathBuf,
}

/// What the file holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Listed {
    shares: Vec<Share>,
}

/// A note in a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundNote {
    /// Its type, as `adr`.
    pub note_type: String,
    /// Its title.
    pub title: String,
    /// Its text.
    pub content: String,
    /// Who wrote it, as the note says.
    pub author: Option<String>,
}

/// What a folder holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// The notes, the oldest first.
    pub notes: Vec<FoundNote>,
    /// What could not be read.
    pub problems: Vec<String>,
}

impl ShareList {
    /// The user's: `<config dir>/devscriptor/shared-notes.json`. None when there
    /// is no configuration folder.
    #[must_use]
    pub fn of_user() -> Option<Self> {
        let directory = crate::user_dirs::config_dir()?;
        Some(Self::at(
            directory.join("devscriptor").join("shared-notes.json"),
        ))
    }

    /// The list in `file`, which need not exist.
    #[must_use]
    pub const fn at(file: PathBuf) -> Self {
        Self { file }
    }

    /// The folders in it.
    ///
    /// # Errors
    /// Returns an error if the file is there and cannot be read.
    pub fn shares(&self) -> Result<Vec<Share>> {
        Ok(self.read()?.shares)
    }

    /// The folder that the notes of `project` are shared through.
    ///
    /// # Errors
    /// Returns an error if the list cannot be read.
    pub fn folder_of(&self, project: &Path) -> Result<Option<PathBuf>> {
        Ok(self
            .shares()?
            .into_iter()
            .find(|share| share.projects.iter().any(|shared| shared == project))
            .map(|share| share.folder))
    }

    /// The project that `directory` is in: the listed one that holds it, the
    /// nearest, else the one whose repository brings notes.
    ///
    /// # Errors
    /// Returns an error if the list cannot be read.
    pub fn project_at(&self, directory: &Path) -> Result<Option<PathBuf>> {
        Ok(self
            .listed_project(directory)?
            .or_else(|| project_with_folder(directory).map(Path::to_path_buf)))
    }

    /// The folder of the notes that came with the repository `directory` is in,
    /// when it is not in the list.
    ///
    /// # Errors
    /// Returns an error if the list cannot be read.
    pub fn unapproved(&self, directory: &Path) -> Result<Option<PathBuf>> {
        let Some(project) = project_with_folder(directory) else {
            return Ok(None);
        };
        let is_listed = self.listed_project(directory)?.is_some();
        Ok((!is_listed).then(|| repository_folder(project)))
    }

    fn listed_project(&self, directory: &Path) -> Result<Option<PathBuf>> {
        Ok(self
            .shares()?
            .into_iter()
            .flat_map(|share| share.projects)
            .filter(|project| directory.starts_with(project))
            .max_by_key(|project| project.components().count()))
    }

    /// Share the notes of the project at `project` through `folder`, which is
    /// made when it is not there: every index that holds the project does from
    /// its next exchange on.
    ///
    /// # Errors
    /// Returns an error if the folder cannot be used, if the project's notes are
    /// shared through another, or if the list cannot be written.
    pub fn share(&self, folder: &Path, project: &Path) -> Result<Share> {
        let project = dunce::canonicalize(project)?;
        self.change(|listed| {
            let real = dunce::canonicalize(folder).ok();
            if let Some(other) = listed
                .shares
                .iter()
                .find(|share| share.projects.contains(&project))
                && real.as_ref() != Some(&other.folder)
            {
                return Err(Error::Generic(format!(
                    "the notes of {} are shared through {}: end that first",
                    project.display(),
                    other.folder.display()
                )));
            }
            let folder = Folder::create(folder)?.path().to_path_buf();
            let at = listed
                .shares
                .iter()
                .position(|share| share.folder == folder)
                .unwrap_or_else(|| {
                    listed.shares.push(Share {
                        folder,
                        projects: Vec::new(),
                    });
                    listed.shares.len() - 1
                });
            let share = &mut listed.shares[at];
            if !share.projects.contains(&project) {
                share.projects.push(project);
            }
            Ok(share.clone())
        })
    }

    /// Stop sharing notes through `path`, or those of the project at it. They
    /// stay where they are, here and with the others. Returns the folders this
    /// was so of, each with the projects whose notes are no longer shared.
    ///
    /// # Errors
    /// Returns an error if the list cannot be read or written.
    pub fn unshare(&self, path: &Path) -> Result<Vec<Share>> {
        let given = std::path::absolute(path)?;
        let real = dunce::canonicalize(&given).unwrap_or_else(|_| given.clone());
        let is_given = |path: &PathBuf| *path == given || *path == real;
        self.change(|listed| {
            let mut ended = Vec::new();
            listed.shares.retain_mut(|share| {
                let is_folder = is_given(&share.folder);
                let (gone, left) = std::mem::take(&mut share.projects)
                    .into_iter()
                    .partition(|project| is_folder || is_given(project));
                share.projects = left;
                if !gone.is_empty() {
                    ended.push(Share {
                        folder: share.folder.clone(),
                        projects: gone,
                    });
                }
                !share.projects.is_empty()
            });
            Ok(ended)
        })
    }

    fn read(&self) -> Result<Listed> {
        let text = match fs::read_to_string(&self.file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Listed::default()),
            Err(e) => return Err(self.error(&e)),
        };
        serde_json::from_str(&text).map_err(|e| self.error(&e))
    }

    /// Change the list, one process after the other.
    fn change<T>(&self, change: impl FnOnce(&mut Listed) -> Result<T>) -> Result<T> {
        if let Some(directory) = self.file.parent() {
            fs::create_dir_all(directory).map_err(|e| self.error(&e))?;
        }
        let lock = File::create(self.file.with_extension("lock")).map_err(|e| self.error(&e))?;
        lock.lock().map_err(|e| self.error(&e))?;
        let before = self.read()?;
        let mut listed = before.clone();
        let changed = change(&mut listed)?;
        if listed == before {
            return Ok(changed);
        }
        // Written beside it and renamed: another reads all of it or none.
        let unfinished = self.file.with_extension("json.partial");
        fs::write(&unfinished, serde_json::to_string_pretty(&listed)?)
            .and_then(|()| fs::rename(&unfinished, &self.file))
            .map_err(|e| self.error(&e))?;
        Ok(changed)
    }

    fn error(&self, error: &dyn std::fmt::Display) -> Error {
        Error::Generic(format!("{}: {error}", self.file.display()))
    }
}

/// Where in a project the folder is whose notes come with the repository.
#[must_use]
pub fn repository_folder(project: &Path) -> PathBuf {
    project.join(".devscriptor").join("notes")
}

/// The directory, `directory` or the nearest that holds it, in which such a
/// folder is.
fn project_with_folder(directory: &Path) -> Option<&Path> {
    directory
        .ancestors()
        .find(|project| Folder::is_at(&repository_folder(project)))
}

/// The notes that `folder` holds, read without using them. None in one that is
/// not there or that no notes are shared through yet.
///
/// # Errors
/// Returns an error if the folder is there and cannot be read.
pub fn notes_in(folder: &Path) -> Result<Found> {
    if !Folder::is_at(folder) {
        return Ok(Found::default());
    }
    let folder = Folder::open(folder)?;
    let copy = Copy::in_memory()?;
    let problems = super::merge_others(&folder, &copy)?;
    let mut rows = copy.rows()?;
    rows.keep_whole();
    let notes = rows.found_notes();
    Ok(Found { notes, problems })
}
