//! The folder notes are shared through: a directory of each copy's own, in
//! which that copy alone writes. A file holds the changes the copy made between
//! two of its versions and is never changed, so a file synchronizer or a merge
//! never has two versions of one to choose from.

use std::collections::HashMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use xxhash_rust::xxh3::xxh3_64;

use crate::error::{Error, Result};

/// The file that makes a directory such a folder.
const MARKER: &str = "devscriptor-notes.json";
/// What the files and the tables their payloads are of look like.
const FORMAT: u32 = 1;
const EXTENSION: &str = "notes";
/// The largest file read. Notes are text that people and agents write.
const MOST_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Marker {
    format: u32,
    about: String,
}

/// A file's first line; the payloads follow it, one after the other.
#[derive(Serialize, Deserialize)]
struct Header {
    format: u32,
    site: String,
    since: i64,
    until: i64,
    sizes: Vec<usize>,
    /// The payloads' XXH3.
    hash: String,
}

/// The changes a copy made after its version `since`, up to `until`.
#[derive(Debug)]
pub(super) struct Part {
    pub(super) site: String,
    pub(super) since: i64,
    pub(super) until: i64,
    path: PathBuf,
}

/// What [`Folder::unread`] found.
#[derive(Debug, Default)]
pub(super) struct Unread {
    /// The parts to read, those of a site one after the other.
    pub(super) parts: Vec<Part>,
    /// What keeps the rest from being read.
    pub(super) problems: Vec<String>,
}

#[derive(Debug)]
pub(super) struct Folder {
    path: PathBuf,
}

impl Folder {
    /// The folder at `path`, made there if it is not.
    pub(super) fn create(path: &Path) -> Result<Self> {
        fs::create_dir_all(path).map_err(|e| io(path, "cannot be made", &e))?;
        let marker = path.join(MARKER);
        if !marker.exists() {
            let mut held = fs::read_dir(path).map_err(|e| io(path, "cannot be read", &e))?;
            if held.next().is_some() {
                return Err(Error::Generic(format!(
                    "{} holds other files, and no notes are shared through it: name a new or an \
                     empty folder",
                    path.display()
                )));
            }
            let text = serde_json::to_string_pretty(&Marker {
                format: FORMAT,
                about: "Devscriptor shares the notes of its Context Graph through this folder. \
                        Each directory in it is one copy's, and only that copy writes there."
                    .to_string(),
            })?;
            write(path, &marker, format!("{text}\n").as_bytes())?;
        }
        Self::open(&dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
    }

    /// Whether notes are shared through a folder at `path`.
    pub(super) fn is_at(path: &Path) -> bool {
        path.join(MARKER).is_file()
    }

    /// The folder at `path`, through which notes are shared already.
    pub(super) fn open(path: &Path) -> Result<Self> {
        let marker = path.join(MARKER);
        let text = match fs::read_to_string(&marker) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::Generic(format!(
                    "{} is not there, or holds no {MARKER}",
                    path.display()
                )));
            }
            Err(e) => return Err(io(&marker, "cannot be read", &e)),
        };
        let marker: Marker = serde_json::from_str(&text)
            .map_err(|e| Error::Generic(format!("{}: {e}", marker.display())))?;
        if marker.format != FORMAT {
            return Err(Error::Generic(format!(
                "the notes in {} are of format {}, and this version of Devscriptor reads format \
                 {FORMAT}: all who share them need the same one",
                path.display(),
                marker.format
            )));
        }
        Ok(Self {
            path: path.to_path_buf(),
        })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// The parts `site` wrote, the first first.
    pub(super) fn parts(&self, site: &str) -> Result<Vec<Part>> {
        let directory = self.path.join(site);
        let files = match fs::read_dir(&directory) {
            Ok(files) => files,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io(&directory, "cannot be read", &e)),
        };
        let mut parts = Vec::new();
        for file in files {
            let path = file
                .map_err(|e| io(&directory, "cannot be read", &e))?
                .path();
            if let Some((since, until)) = window(&path) {
                parts.push(Part {
                    site: site.to_string(),
                    since,
                    until,
                    path,
                });
            }
        }
        parts.sort_by_key(|part| (part.since, part.until));
        Ok(parts)
    }

    /// The parts of the sites other than `own` that go beyond what was read of
    /// each before (`read`).
    pub(super) fn unread(&self, own: &str, read: &HashMap<String, i64>) -> Result<Unread> {
        let mut unread = Unread::default();
        let mut sites = Vec::new();
        for entry in fs::read_dir(&self.path).map_err(|e| io(&self.path, "cannot be read", &e))? {
            let entry = entry.map_err(|e| io(&self.path, "cannot be read", &e))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_site(&name) && name != own {
                sites.push(name);
            }
        }
        sites.sort();
        for site in sites {
            let mut parts = self.parts(&site)?;
            let mut until = read.get(&site).copied().unwrap_or(0);
            while let Some(next) = furthest(&parts, until) {
                let part = parts.swap_remove(next);
                until = part.until;
                unread.parts.push(part);
            }
            if parts.iter().any(|part| part.until > until) {
                unread.problems.push(format!(
                    "files of {site} before version {} are missing: they may not have arrived yet",
                    parts
                        .iter()
                        .filter(|part| part.until > until)
                        .map(|part| part.since)
                        .min()
                        .unwrap_or_default()
                ));
            }
        }
        Ok(unread)
    }

    /// Write the changes `site` made after `since`, up to `until`.
    pub(super) fn write(
        &self,
        site: &str,
        (since, until): (i64, i64),
        payloads: &[Vec<u8>],
    ) -> Result<PathBuf> {
        let directory = self.path.join(site);
        fs::create_dir_all(&directory).map_err(|e| io(&directory, "cannot be made", &e))?;
        let body = payloads.concat();
        let hash = format!("{:016x}", xxh3_64(&body));
        let path = directory.join(format!("{since:08}-{until:08}-{}.{EXTENSION}", &hash[..8]));
        let header = Header {
            format: FORMAT,
            site: site.to_string(),
            since,
            until,
            sizes: payloads.iter().map(Vec::len).collect(),
            hash,
        };
        let mut file = serde_json::to_vec(&header)?;
        file.push(b'\n');
        file.extend(body);
        write(&directory, &path, &file)?;
        Ok(path)
    }
}

impl Part {
    /// The payloads in it.
    pub(super) fn payloads(&self) -> Result<Vec<Vec<u8>>> {
        let wrong = |what: &str| Error::Generic(format!("{} {what}", self.path.display()));
        let size = fs::metadata(&self.path)
            .map_err(|e| io(&self.path, "cannot be read", &e))?
            .len();
        if size > MOST_BYTES {
            return Err(wrong("is larger than notes are"));
        }
        let file = fs::read(&self.path).map_err(|e| io(&self.path, "cannot be read", &e))?;
        let end = file
            .iter()
            .position(|byte| *byte == b'\n')
            .ok_or_else(|| wrong("is not whole"))?;
        let header: Header = serde_json::from_slice(&file[..end])
            .map_err(|_| wrong("does not begin as a file of notes does"))?;
        let body = &file[end + 1..];
        if header.format != FORMAT {
            return Err(wrong("is of another version of Devscriptor"));
        }
        let size = header
            .sizes
            .iter()
            .try_fold(0_usize, |sum, size| sum.checked_add(*size));
        if size != Some(body.len()) || header.hash != format!("{:016x}", xxh3_64(body)) {
            return Err(wrong("is not whole, or was changed"));
        }
        if (header.site.as_str(), header.since, header.until)
            != (self.site.as_str(), self.since, self.until)
        {
            return Err(wrong("does not hold what its name says"));
        }
        let mut payloads = Vec::with_capacity(header.sizes.len());
        let mut rest = body;
        for size in header.sizes {
            let (payload, after) = rest.split_at(size);
            payloads.push(payload.to_vec());
            rest = after;
        }
        Ok(payloads)
    }

    pub(super) fn remove(self) -> Result<()> {
        fs::remove_file(&self.path).map_err(|e| io(&self.path, "cannot be removed", &e))
    }

    pub(super) fn is_at(&self, path: &Path) -> bool {
        self.path == path
    }
}

/// How far `parts`, sorted, go on from the first version without a gap.
pub(super) fn reach(parts: &[Part]) -> i64 {
    let mut until = 0;
    while let Some(next) = furthest(parts, until) {
        until = parts[next].until;
    }
    until
}

/// The part that goes on from `until`, the one that goes furthest.
fn furthest(parts: &[Part], until: i64) -> Option<usize> {
    parts
        .iter()
        .enumerate()
        .filter(|(_, part)| part.since <= until && until < part.until)
        .max_by_key(|(_, part)| part.until)
        .map(|(at, _)| at)
}

/// The versions the name of a part's file gives.
fn window(path: &Path) -> Option<(i64, i64)> {
    if path.extension()? != EXTENSION {
        return None;
    }
    let mut numbers = path.file_stem()?.to_str()?.split('-');
    let since = numbers.next()?.parse().ok()?;
    let until = numbers.next()?.parse().ok()?;
    (0 <= since && since < until).then_some((since, until))
}

/// Whether a directory called `name` is a site's.
fn is_site(name: &str) -> bool {
    name.len() == 32
        && name
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Write `path`, in `directory`, at once: another reads all of it or none.
fn write(directory: &Path, path: &Path, bytes: &[u8]) -> Result<()> {
    let unfinished = directory.join(format!(".{}.tmp", uuid::Uuid::new_v4().simple()));
    let written = fs::File::create_new(&unfinished)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&unfinished, path));
    written.map_err(|e| {
        let _ = fs::remove_file(&unfinished);
        io(path, "cannot be written", &e)
    })
}

fn io(path: &Path, what: &str, error: &std::io::Error) -> Error {
    Error::Generic(format!("{} {what}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITE: &str = "0123456789abcdef0123456789abcdef";
    const OTHER: &str = "ffffffffffffffffffffffffffffffff";

    fn folder() -> (tempfile::TempDir, Folder) {
        let directory = tempfile::tempdir().unwrap();
        let folder = Folder::create(&directory.path().join("notes")).unwrap();
        (directory, folder)
    }

    fn windows(parts: &[Part]) -> Vec<(i64, i64)> {
        parts.iter().map(|part| (part.since, part.until)).collect()
    }

    #[test]
    fn a_part_is_read_as_it_was_written() {
        let (_directory, folder) = folder();
        let payloads = vec![b"one\n\0".to_vec(), Vec::new(), b"two".to_vec()];
        folder.write(SITE, (0, 3), &payloads).unwrap();
        let unread = folder.unread(OTHER, &HashMap::new()).unwrap();
        assert_eq!(windows(&unread.parts), [(0, 3)]);
        assert_eq!(unread.parts[0].payloads().unwrap(), payloads);
        assert!(unread.problems.is_empty());
        assert!(
            folder
                .unread(SITE, &HashMap::new())
                .unwrap()
                .parts
                .is_empty()
        );
    }

    #[test]
    fn what_was_read_before_is_not_read_again() {
        let (_directory, folder) = folder();
        for window in [(0, 3), (3, 4), (4, 9)] {
            folder.write(SITE, window, &[b"x".to_vec()]).unwrap();
        }
        let read = |until| {
            let read = HashMap::from([(SITE.to_string(), until)]);
            windows(&folder.unread(OTHER, &read).unwrap().parts)
        };
        assert_eq!(read(0), [(0, 3), (3, 4), (4, 9)]);
        assert_eq!(read(3), [(3, 4), (4, 9)]);
        assert_eq!(read(9), []);
        // One that says all of it anew is read in place of the others.
        folder.write(SITE, (0, 9), &[b"y".to_vec()]).unwrap();
        assert_eq!(read(3), [(0, 9)]);
        assert_eq!(reach(&folder.parts(SITE).unwrap()), 9);
    }

    #[test]
    fn a_part_waits_for_those_before_it() {
        let (_directory, folder) = folder();
        folder.write(SITE, (0, 3), &[b"x".to_vec()]).unwrap();
        folder.write(SITE, (5, 9), &[b"z".to_vec()]).unwrap();
        let unread = folder.unread(OTHER, &HashMap::new()).unwrap();
        assert_eq!(windows(&unread.parts), [(0, 3)]);
        assert_eq!(unread.problems.len(), 1, "{:?}", unread.problems);
        assert_eq!(reach(&folder.parts(SITE).unwrap()), 3);
    }

    #[test]
    fn a_file_that_is_not_whole_is_not_read() {
        let (_directory, folder) = folder();
        let path = folder
            .write(SITE, (0, 3), &[b"a payload".to_vec()])
            .unwrap();
        let whole = fs::read(&path).unwrap();
        let read = |bytes: &[u8]| {
            fs::write(&path, bytes).unwrap();
            folder.parts(SITE).unwrap()[0].payloads()
        };
        for length in 0..whole.len() {
            assert!(read(&whole[..length]).is_err(), "{length}");
        }
        let mut changed = whole.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(read(&changed).is_err());
        assert!(read(&whole).is_ok());
        // Under another name, it says it is not that.
        let renamed = path.with_file_name("00000000-00000009-00000000.notes");
        fs::rename(&path, &renamed).unwrap();
        assert!(folder.parts(SITE).unwrap()[0].payloads().is_err());
    }

    #[test]
    fn a_folder_with_other_files_is_not_taken() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join("letter.txt"), "Dear").unwrap();
        assert!(Folder::create(directory.path()).is_err());
        assert!(Folder::open(directory.path()).is_err());
        assert!(!directory.path().join(MARKER).exists());
        assert!(Folder::open(&directory.path().join("nowhere")).is_err());
    }

    #[test]
    fn a_folder_of_another_format_is_refused() {
        let (_directory, folder) = folder();
        fs::write(
            folder.path().join(MARKER),
            r#"{"format": 2, "about": "later"}"#,
        )
        .unwrap();
        let error = Folder::create(folder.path()).unwrap_err().to_string();
        assert!(error.contains("format 2"), "{error}");
    }
}
