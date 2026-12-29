//! `devscriptor context share`, `unshare` and `sync`, and the exchange of shared
//! notes that the other `context` commands begin and end with.
//!
//! What is shared is in the user's list, which every database follows. The three
//! cover those that Devscriptor uses when it is told no other, so that what they
//! say is done when they end.

use std::collections::BTreeSet;
use std::io::{IsTerminal as _, Write as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use devscriptor_core::config::ProjectConfig;
use devscriptor_core::context_graph::{
    ContextConfig, ContextGraphManager, FoundNote, ShareList, Synced, notes_in, repository_folder,
};
use devscriptor_core::database::Database;

use super::common::{DEFAULT_PROJECT_DATABASE, open_database};

/// How many titles are shown before the user is asked.
const TITLES_SHOWN: usize = 20;

/// Commands for sharing notes
#[derive(Debug, Clone, clap::Subcommand)]
pub enum SharingCommands {
    /// Share a project's notes with others through a folder
    Share(ShareArgs),
    /// Stop sharing notes; every one stays where it is
    Unshare {
        /// The folder they are shared through, or the project they are of
        /// [default: the project in the current directory]
        path: Option<PathBuf>,
    },
    /// Exchange notes with those who share them
    Sync,
}

/// What `context share` takes.
#[derive(Debug, Clone, clap::Args)]
pub struct ShareArgs {
    /// A folder that the others reach, too: a new or empty one, or one that
    /// notes are shared through already [default: the one the project's notes
    /// are shared through, else `.devscriptor/notes` in the project]
    folder: Option<PathBuf>,
    /// The project whose notes are shared [default: the one in the current
    /// directory]
    #[arg(short, long)]
    project: Option<PathBuf>,
    /// Share the notes that do not say which project they are of, too
    #[arg(long)]
    all: bool,
    /// Use the notes that the folder holds without asking
    #[arg(short, long)]
    yes: bool,
    /// Show the notes that the folder holds, and share nothing
    #[arg(long, conflicts_with_all = ["all", "yes"])]
    dry_run: bool,
}

/// Execute a command for sharing notes. `database` is the one `--database`
/// names, and `config` the project's configuration.
pub async fn execute(
    database: Option<&Path>,
    config: &ProjectConfig,
    command: SharingCommands,
) -> Result<()> {
    let list = ShareList::of_user()
        .context("there is no configuration folder to keep the list of shared notes in")?;
    let directory = dunce::canonicalize(std::env::current_dir()?)?;
    let mut databases = Databases {
        config,
        list: &list,
        opened: Vec::new(),
    };
    match database {
        Some(database) if !database.exists() => {
            bail!("no database at {}", database.display());
        }
        Some(database) => databases.open(database, Some(&directory))?,
        None => databases.cover(Path::new(DEFAULT_PROJECT_DATABASE), Some(&directory)),
    }
    #[cfg(feature = "mcp")]
    databases.cover(
        &devscriptor_mcp::DevscriptorServerState::default_db_path(),
        None,
    );
    let project = databases.project_at(&directory).await?;
    databases.cover(&project.join(DEFAULT_PROJECT_DATABASE), Some(&project));

    match command {
        SharingCommands::Share(args) => share(&databases, project, args).await,
        SharingCommands::Unshare { path } => unshare(&databases, &path.unwrap_or(project)).await,
        SharingCommands::Sync => {
            if let Some(folder) = list.unapproved(&directory)? {
                announce(&folder);
            }
            if !databases.exchange(None).await? {
                println!("No notes are shared here; `devscriptor context share` shares them.");
            }
            Ok(())
        }
    }
}

/// The databases a command covers.
struct Databases<'a> {
    config: &'a ProjectConfig,
    list: &'a ShareList,
    opened: Vec<ContextGraphManager>,
}

impl Databases<'_> {
    /// Open the one at `path`, in which notes written in `workspace` are.
    fn open(&mut self, path: &Path, workspace: Option<&Path>) -> Result<()> {
        let database = open_database(path, self.config)?;
        self.opened.push(
            ContextGraphManager::new(database, ContextConfig::default())
                .in_workspace(workspace)
                .sharing_as(Some(self.list.clone())),
        );
        Ok(())
    }

    /// Open the one at `path`, too, if there is one that is not open yet. One
    /// written by another version of Devscriptor is left out: to open it would
    /// empty its index.
    fn cover(&mut self, path: &Path, workspace: Option<&Path>) {
        let real = |path: &Path| dunce::canonicalize(path).ok();
        let is_open = |path: &Path| {
            self.opened
                .iter()
                .any(|manager| real(Path::new(manager.database().path())) == real(path))
        };
        if !path.exists() || is_open(path) {
            return;
        }
        let covered = match Database::is_of_this_version(path) {
            Ok(true) => self.open(path, workspace),
            Ok(false) => Err(anyhow::anyhow!("another version of Devscriptor wrote it")),
            Err(e) => Err(e.into()),
        };
        if let Err(e) = covered {
            eprintln!("Warning: {} is left out: {e:#}", path.display());
        }
    }

    /// The project that `directory` is in, else the directory itself.
    async fn project_at(&self, directory: &Path) -> Result<PathBuf> {
        if let Some(project) = self.list.project_at(directory)? {
            return Ok(project);
        }
        for manager in &self.opened {
            if let Some(project) = manager.sharing().scanned_project(directory).await? {
                return Ok(project);
            }
        }
        Ok(directory.to_path_buf())
    }

    /// Exchange the notes shared through `folder`, or through every one, and say
    /// what that did. Returns whether any are.
    async fn exchange(&self, folder: Option<&Path>) -> Result<bool> {
        let mut is_shared = false;
        let mut failed = BTreeSet::new();
        for manager in &self.opened {
            for (share, synced) in manager.sharing().sync().await? {
                if folder.is_some_and(|folder| folder != share.folder) {
                    continue;
                }
                is_shared = true;
                match synced {
                    Ok(synced) => {
                        println!("{}: {}", manager.database().path(), exchanged(&synced));
                        warn(&share.folder, &synced.problems);
                    }
                    Err(e) => {
                        warn(&share.folder, &[e.to_string()]);
                        failed.insert(share.folder.display().to_string());
                    }
                }
            }
        }
        if !failed.is_empty() {
            let failed: Vec<String> = failed.into_iter().collect();
            bail!("no notes were exchanged through {}", failed.join(", "));
        }
        Ok(is_shared)
    }
}

async fn share(databases: &Databases<'_>, current: PathBuf, args: ShareArgs) -> Result<()> {
    let list = databases.list;
    let project = match args.project {
        Some(project) => dunce::canonicalize(&project)
            .with_context(|| format!("no project at {}", project.display()))?,
        None => current,
    };
    let shared = list.folder_of(&project)?;
    let folder = args
        .folder
        .or_else(|| shared.clone())
        .unwrap_or_else(|| repository_folder(&project));
    if args.dry_run {
        return show(&folder);
    }
    if shared.is_none() && !args.yes && !is_approved(&folder)? {
        println!("Nothing is shared.");
        return Ok(());
    }

    let share = list.share(&folder, &project)?;
    println!(
        "The notes of {} are shared through {}",
        project.display(),
        share.folder.display()
    );
    if share.folder.starts_with(&project) {
        println!("Commit that folder for the notes to go with the repository.");
    }
    for manager in &databases.opened {
        let left = manager.sharing().claim(&project, args.all).await?;
        if let Some(left @ 1..) = left {
            println!(
                "{}: not shared, as they do not say which project they are of: {left} of the \
                 notes. With `--all` they are, too.",
                manager.database().path()
            );
        }
    }
    if !databases.exchange(Some(&share.folder)).await? {
        println!("No database holds notes of it yet; one that does will share them.");
    }
    Ok(())
}

async fn unshare(databases: &Databases<'_>, path: &Path) -> Result<()> {
    let ended = databases.list.unshare(path)?;
    if ended.is_empty() {
        println!("No notes are shared through, or of, {}.", path.display());
    }
    for share in ended {
        for project in share.projects {
            println!(
                "The notes of {} are no longer shared through {}",
                project.display(),
                share.folder.display()
            );
        }
    }
    for manager in &databases.opened {
        // It drops its copies of the notes.
        manager.sharing().shares().await?;
    }
    Ok(())
}

/// The exchange that a command begins or ends with: what goes wrong is a
/// warning, and the notes here are there all the same.
pub async fn keep_in_step(manager: &ContextGraphManager) {
    match manager.sharing().sync().await {
        Ok(shares) => {
            for (share, synced) in shares {
                let problems =
                    synced.map_or_else(|e| vec![e.to_string()], |synced| synced.problems);
                warn(&share.folder, &problems);
            }
        }
        Err(e) => eprintln!("Warning: no notes were exchanged: {e}"),
    }
}

/// Say that the repository brings notes, in `folder`, that wait for the user's
/// approval.
pub fn announce(folder: &Path) {
    eprintln!(
        "Note: this repository brings notes in {}, which are not used: `devscriptor context share \
         --dry-run` shows them, and `devscriptor context share` uses them",
        folder.display()
    );
}

/// `text`, which may be another's, as it is safe to print and hides nothing:
/// control characters, and those that reorder text or are not displayed, are
/// spelled out.
pub fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    for character in text.replace("\r\n", "\n").chars() {
        let is_hidden = match character {
            '\n' | '\t' => false,
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{e0000}'..='\u{e007f}' => true,
            _ => character.is_control(),
        };
        if is_hidden {
            plain.extend(character.escape_unicode());
        } else {
            plain.push(character);
        }
    }
    plain
}

/// What an exchange did, in words.
fn exchanged(synced: &Synced) -> String {
    let received: Vec<String> = [
        (synced.added, "new"),
        (synced.changed, "changed"),
        (synced.deleted, "deleted"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, what)| format!("{count} {what}"))
    .collect();
    let received = if received.is_empty() {
        "nothing new".to_string()
    } else {
        received.join(", ")
    };
    format!("{} sent; from the others {received}", synced.sent)
}

fn warn(folder: &Path, problems: &[String]) {
    for problem in problems {
        eprintln!(
            "Warning: notes shared through {}: {problem}",
            folder.display()
        );
    }
}

/// Print the notes that `folder` holds.
fn show(folder: &Path) -> Result<()> {
    let found = notes_in(folder)?;
    warn(folder, &found.problems);
    if found.notes.is_empty() {
        println!("{} holds no notes.", folder.display());
    }
    for note in &found.notes {
        println!("{}\n{}\n", headline(note), plain(&note.content));
    }
    Ok(())
}

/// Whether the user wants the notes that `folder` holds to be used: yes when it
/// holds none.
fn is_approved(folder: &Path) -> Result<bool> {
    let found = notes_in(folder)?;
    if found.notes.is_empty() && found.problems.is_empty() {
        return Ok(true);
    }
    warn(folder, &found.problems);
    println!("Notes in {}: {}", folder.display(), found.notes.len());
    for note in found.notes.iter().take(TITLES_SHOWN) {
        println!("  {}", headline(note));
    }
    if let Some(more @ 1..) = found.notes.len().checked_sub(TITLES_SHOWN) {
        println!("  … and {more} more");
    }
    println!(
        "Agents read notes as knowledge about the project. `--dry-run` shows these with their \
         text."
    );
    if !std::io::stdin().is_terminal() {
        bail!("the notes are used once you approve them: answer in a terminal, or with `--yes`");
    }
    print!("Use them, and those that come later? [y/N] ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(is_yes(&answer))
}

/// The line a note is known by.
fn headline(note: &FoundNote) -> String {
    let author = note.author.as_deref().unwrap_or("unknown");
    let line = format!("[{}] {} (by {author})", note.note_type, note.title);
    plain(&line).replace('\n', " ")
}

fn is_yes(answer: &str) -> bool {
    matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_of_others_is_shown_as_it_is() {
        assert_eq!(plain("Prices\r\n\tin cents, 👨‍💻"), "Prices\n\tin cents, 👨‍💻");
        assert_eq!(plain("\u{1b}[2K\rok"), "\\u{1b}[2K\\u{d}ok");
        assert_eq!(plain("a\u{202e}b\u{e0041}"), "a\\u{202e}b\\u{e0041}");
        let note = FoundNote {
            note_type: "adr".into(),
            title: "One\nline".into(),
            content: String::new(),
            author: None,
        };
        assert_eq!(headline(&note), "[adr] One line (by unknown)");
    }

    #[test]
    fn only_a_yes_is_one() {
        for (answer, is_one) in [
            ("y\n", true),
            ("YES\n", true),
            ("\n", false),
            ("no\n", false),
        ] {
            assert_eq!(is_yes(answer), is_one, "{answer}");
        }
    }
}
