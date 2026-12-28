//! Context graph command implementation

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result};

use devscriptor_core::context_graph::{
    ContextConfig, ContextGraphManager, ContextNote, EntityLinkSpec, PruneStatistics, Synced,
};
use devscriptor_core::database::Database;

/// Commands for managing the context graph
#[derive(Debug, Clone, clap::Subcommand)]
pub enum ContextCommands {
    /// Add a new context note
    Add {
        /// Note title
        #[arg(short, long)]
        title: String,
        /// Note content
        #[arg(short, long)]
        content: String,
        /// Note type: adr, standard, optimization, failure, practice,
        /// reflection, general, file_description, or modification
        #[arg(short, long, default_value = "general")]
        note_type: String,
        /// Related entity UUIDs (comma-separated)
        #[arg(long, value_delimiter = ',')]
        entities: Vec<String>,
        /// Entity type for linked entities (function, class, etc.)
        #[arg(long, default_value = "function")]
        entity_type: String,
    },
    /// List all context notes
    List {
        /// Maximum number of notes
        #[arg(short, long, default_value = "20")]
        limit: usize,
        /// Offset for pagination
        #[arg(short, long, default_value = "0")]
        offset: usize,
    },
    /// Search context notes
    Search {
        /// Search query
        query: String,
        /// Maximum results
        #[arg(short, long, default_value = "10")]
        limit: usize,
    },
    /// Show a specific note by ID
    Show {
        /// Note ID
        id: i64,
    },
    /// Delete a note by ID
    Delete {
        /// Note ID
        id: i64,
    },
    /// Prune old notes
    Prune {
        /// Maximum age in days
        #[arg(short, long, default_value = "90")]
        max_age_days: u32,
        /// Preview only (dry run)
        #[arg(long)]
        dry_run: bool,
    },
    /// Get context related to an entity type
    Entity {
        /// Entity type (function, class, etc.)
        entity_type: String,
    },
    /// Get context related to a concept
    Concept {
        /// Concept name
        concept: String,
    },
    /// Share a project's notes with others through a folder
    Share {
        /// A new or empty folder that the others reach, too, or one that notes
        /// are shared through already
        folder: PathBuf,
        /// The project whose notes are shared [default: the one in the current
        /// directory]
        #[arg(short, long)]
        project: Option<PathBuf>,
        /// Share the notes that do not say which project they are of, too
        #[arg(long)]
        all: bool,
    },
    /// Stop sharing notes; every one stays where it is
    Unshare {
        /// The folder they are shared through, or the project they are of
        /// [default: the project in the current directory]
        path: Option<PathBuf>,
    },
    /// Exchange notes with those who share them
    Sync,
}

/// The exchange of shared notes that a command begins or ends with: what goes
/// wrong is a warning, and the notes here are there all the same.
async fn exchange(manager: &ContextGraphManager) -> Result<()> {
    for (share, synced) in manager.sharing().sync().await? {
        let problems = match synced {
            Ok(synced) => synced.problems,
            Err(e) => vec![e.to_string()],
        };
        warn(&share.folder, &problems);
    }
    Ok(())
}

fn warn(folder: &Path, problems: &[String]) {
    for problem in problems {
        eprintln!(
            "Warning: notes shared through {}: {problem}",
            folder.display()
        );
    }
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

/// Exchange the notes shared through `folder`, or through every one, and say
/// what that did.
async fn sync(manager: &ContextGraphManager, folder: Option<&Path>) -> Result<()> {
    let mut failed = Vec::new();
    for (share, synced) in manager.sharing().sync().await? {
        if folder.is_some_and(|folder| folder != share.folder) {
            continue;
        }
        match synced {
            Ok(synced) => {
                println!("{}: {}", share.folder.display(), exchanged(&synced));
                warn(&share.folder, &synced.problems);
            }
            Err(e) => {
                warn(&share.folder, &[e.to_string()]);
                failed.push(share.folder.display().to_string());
            }
        }
    }
    if failed.is_empty() {
        return Ok(());
    }
    anyhow::bail!("no notes were exchanged through {}", failed.join(", "))
}

async fn share(
    db: &Database,
    manager: &ContextGraphManager,
    folder: &Path,
    project: Option<PathBuf>,
    all: bool,
) -> Result<()> {
    let sharing = manager.sharing();
    let project = match project {
        Some(project) => dunce::canonicalize(&project)
            .with_context(|| format!("no project at {}", project.display()))?,
        None => sharing.project_at(&std::env::current_dir()?).await?,
    };
    let (share, left) = sharing.share(folder, &project, all).await?;
    println!(
        "The notes of {} in {} are shared through {}",
        project.display(),
        dunce::canonicalize(db.path())
            .unwrap_or_else(|_| PathBuf::from(db.path()))
            .display(),
        share.folder.display()
    );
    if left > 0 {
        println!(
            "Not shared, as they do not say which project they are of: {left} of the notes. With \
             `--all` they are, too."
        );
    }
    #[cfg(feature = "mcp")]
    hint_at_the_servers_database(db);
    sync(manager, Some(&share.folder)).await
}

/// Say where the MCP server keeps the notes of agents, when that is not `db`.
#[cfg(feature = "mcp")]
fn hint_at_the_servers_database(db: &Database) {
    let of_servers = devscriptor_mcp::DevscriptorServerState::default_db_path();
    if of_servers.exists()
        && dunce::canonicalize(&of_servers).ok() != dunce::canonicalize(db.path()).ok()
    {
        println!(
            "The MCP server keeps the notes of agents in {0} unless it is given another database; \
             `devscriptor --database {0} context share` shares those",
            of_servers.display()
        );
    }
}

async fn unshare(manager: &ContextGraphManager, path: Option<PathBuf>) -> Result<()> {
    let sharing = manager.sharing();
    let path = match path {
        Some(path) => path,
        None => sharing.project_at(&std::env::current_dir()?).await?,
    };
    let ended = sharing.unshare(&path).await?;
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
    Ok(())
}

/// Execute context graph commands
pub async fn execute(db: Arc<Database>, command: ContextCommands) -> Result<()> {
    let config = ContextConfig::default();
    let directory = std::env::current_dir().and_then(dunce::canonicalize).ok();
    let manager =
        ContextGraphManager::new(Arc::clone(&db), config).in_workspace(directory.as_deref());
    let writes = match command {
        ContextCommands::Share {
            folder,
            project,
            all,
        } => return share(&db, &manager, &folder, project, all).await,
        ContextCommands::Unshare { path } => return unshare(&manager, path).await,
        ContextCommands::Sync => {
            if manager.sharing().shares().await?.is_empty() {
                println!("No notes are shared; `devscriptor context share <FOLDER>` shares them.");
            }
            return sync(&manager, None).await;
        }
        ContextCommands::Add { .. }
        | ContextCommands::Delete { .. }
        | ContextCommands::Prune { dry_run: false, .. } => true,
        _ => false,
    };
    exchange(&manager).await?;

    match command {
        ContextCommands::Add {
            title,
            content,
            note_type,
            entities,
            entity_type,
        } => {
            let nt = devscriptor_core::context_graph::NoteType::from_str(&note_type)
                .unwrap_or(devscriptor_core::context_graph::NoteType::General);
            let note = ContextNote::new(nt, title, content);
            let entity_links: Option<Vec<EntityLinkSpec>> = if entities.is_empty() {
                None
            } else {
                Some(
                    entities
                        .into_iter()
                        .map(|e| EntityLinkSpec::new(&entity_type).with_entity_id(e))
                        .collect(),
                )
            };
            let result = manager.add_note(note, entity_links, None).await?;
            println!(
                "Created note #{}: {} ({})",
                result.note_id, result.title, result.status
            );
            if !result.entity_links.is_empty() {
                println!("  Linked to {} entities", result.entity_links.len());
            }
        }
        ContextCommands::List { limit, offset } => {
            let notes = manager.list_notes(limit, offset).await?;
            if notes.is_empty() {
                println!("No context notes found.");
            } else {
                println!("Context Notes ({} total shown):", notes.len());
                for note in notes {
                    println!(
                        "  #{} [{}] {} — {}",
                        note.id.unwrap_or(0),
                        note.note_type.as_str(),
                        note.title,
                        note.content.chars().take(60).collect::<String>()
                    );
                }
            }
        }
        ContextCommands::Search { query, limit } => {
            let results = manager.search_notes(&query, limit).await?;
            if results.is_empty() {
                println!("No notes matching '{}'.", query);
            } else {
                println!("Search results for '{}':", query);
                for r in results {
                    println!(
                        "  #{} [{}] {} (score: {:.2})",
                        r.note.id.unwrap_or(0),
                        r.note.note_type.as_str(),
                        r.note.title,
                        r.score
                    );
                }
            }
        }
        ContextCommands::Show { id } => match manager.get_note(id).await {
            Ok(note) => {
                println!("Note #{} [{}]", id, note.note_type.as_str());
                println!("Title: {}", note.title);
                println!("Content: {}", note.content);
                if let Some(created) = note.created_at {
                    println!("Created: {}", created);
                }
                if let Some(updated) = note.updated_at {
                    println!("Updated: {}", updated);
                }
            }
            Err(e) => {
                println!("Note #{} not found: {}", id, e);
            }
        },
        ContextCommands::Delete { id } => {
            let result = manager.delete_note(id).await?;
            println!(
                "Note #{} {} ({} links removed)",
                result.note_id, result.status, result.links_deleted
            );
        }
        ContextCommands::Prune {
            max_age_days,
            dry_run,
        } => {
            if dry_run {
                let stats: PruneStatistics = manager.get_prune_statistics(max_age_days).await?;
                println!(
                    "Dry run: {} old active + {} old archived notes eligible for pruning (older than {} days)",
                    stats.old_active_notes, stats.old_archived_notes, max_age_days
                );
            } else {
                let (archived, deleted) = manager.prune_notes(max_age_days, false).await?;
                println!(
                    "Pruned {} archived, {} deleted notes (older than {} days)",
                    archived, deleted, max_age_days
                );
            }
        }
        ContextCommands::Entity { entity_type } => {
            let results = manager.get_context_for_entity(&entity_type).await?;
            if results.is_empty() {
                println!("No context notes for entity type '{}'.", entity_type);
            } else {
                println!("Context for '{}' entities:", entity_type);
                for r in results {
                    println!(
                        "  #{} {} (score: {:.2})",
                        r.note.id.unwrap_or(0),
                        r.note.title,
                        r.score
                    );
                }
            }
        }
        ContextCommands::Concept { concept } => {
            let results = manager.get_context_for_concept(&concept).await?;
            if results.is_empty() {
                println!("No context notes for concept '{}'.", concept);
            } else {
                println!("Context for '{}':", concept);
                for r in results {
                    println!(
                        "  #{} {} (score: {:.2})",
                        r.note.id.unwrap_or(0),
                        r.note.title,
                        r.score
                    );
                }
            }
        }
        ContextCommands::Share { .. } | ContextCommands::Unshare { .. } | ContextCommands::Sync => {
        }
    }
    if writes {
        exchange(&manager).await?;
    }

    Ok(())
}
