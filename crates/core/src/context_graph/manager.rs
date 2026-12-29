//! Main orchestrator for Context Graph operations

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::context_graph::{
    ConceptLinkSpec, ContextConfig, ContextNote, ContextSearchResult, EntityLinkSpec,
    linker::NoteLinker,
    operations::{ContextOperations, NoteUpdates},
    search::ContextSearch,
    sharing::{self, NoteSharing, ShareList},
};
use rusqlite::{OptionalExtension, params};

use crate::database::Database;
use crate::database::operations::begin_write_transaction;
use crate::embeddings::EmbeddingService;
use crate::error::Result;

/// Main orchestrator for Context Graph operations
#[derive(Clone)]
pub struct ContextGraphManager {
    /// Configuration
    config: ContextConfig,
    /// CRUD operations
    operations: ContextOperations,
    /// Search operations
    search: ContextSearch,
    /// Link management
    linker: NoteLinker,
    /// The folders notes are shared through
    sharing: NoteSharing,
    /// The last exchange through those folders, locked while there is one
    exchanged: Arc<tokio::sync::Mutex<Option<Exchange>>>,
}

/// An exchange of notes with those who share them.
struct Exchange {
    ended: Instant,
    /// What went wrong, by folder.
    problems: Vec<(PathBuf, String)>,
}

/// `spec` with the name and the file of the entity whose id it gives, when it
/// does not give them itself: by them the note is found once the entity's id is
/// another's, and by those it is shared with, whose index has ids of its own.
fn named(conn: &rusqlite::Connection, mut spec: EntityLinkSpec) -> Result<EntityLinkSpec> {
    if let Some(id) = spec.entity_id.as_deref()
        && (spec.entity_name.is_none() || spec.file_path.is_none())
    {
        let entity: Option<(String, String)> = conn
            .query_row(
                "SELECT name, file_path FROM entities WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((name, file)) = entity {
            spec.entity_name.get_or_insert(name);
            spec.file_path.get_or_insert(file);
        }
    }
    Ok(spec)
}

/// How long a read of the notes takes those of others as they were exchanged
/// last, before they are exchanged again.
const EXCHANGE_EVERY: Duration = Duration::from_secs(10);

/// How long a read or a write of notes waits for an exchange, which a folder on
/// a slow drive can make long; it goes on without it then.
const EXCHANGE_WAIT: Duration = Duration::from_secs(2);

impl ContextGraphManager {
    /// Get a reference to the underlying database
    #[must_use]
    pub fn database(&self) -> Arc<Database> {
        self.operations.database()
    }

    /// Create a new context graph manager without an embedding service.
    ///
    /// Semantic search will degrade to FTS5 keyword search.
    /// Use [`Self::with_embedding_service`] to enable vector-based ranking.
    pub fn new(database: Arc<Database>, config: ContextConfig) -> Self {
        let operations = ContextOperations::new(database.clone(), config.clone());
        let search = ContextSearch::new(database.clone(), config.clone());
        let linker = NoteLinker::new(database.clone(), config.clone());

        Self {
            config,
            operations,
            search,
            linker,
            sharing: NoteSharing::new(database),
            exchanged: Arc::default(),
        }
    }

    /// Create a new context graph manager sharing an existing embedding service.
    ///
    /// The service is shared (backed by `Arc`) so no second model load occurs.
    pub fn with_embedding_service(
        database: Arc<Database>,
        config: ContextConfig,
        embedding_service: EmbeddingService,
    ) -> Self {
        let operations = ContextOperations::new(database.clone(), config.clone());
        let search = ContextSearch::with_embedding_service(
            database.clone(),
            config.clone(),
            embedding_service,
        );
        let linker = NoteLinker::new(database.clone(), config.clone());

        Self {
            config,
            operations,
            search,
            linker,
            sharing: NoteSharing::new(database),
            exchanged: Arc::default(),
        }
    }

    /// The manager, adding the notes that are written in the directory
    /// `workspace`: they are of the project that holds it.
    #[must_use]
    pub fn in_workspace(mut self, workspace: Option<&Path>) -> Self {
        self.sharing = self.sharing.in_workspace(workspace);
        self
    }

    /// The manager, sharing notes as `list` says; without one, none.
    #[must_use]
    pub fn sharing_as(mut self, list: Option<ShareList>) -> Self {
        self.sharing = self.sharing.following(list);
        self
    }

    /// The folders notes are shared through.
    #[must_use]
    pub const fn sharing(&self) -> &NoteSharing {
        &self.sharing
    }

    /// Before notes are read: exchange them with those who share them, unless
    /// that was done a moment ago.
    pub async fn exchange_before_reading(&self) {
        self.exchange(EXCHANGE_EVERY).await;
    }

    /// After notes were written: exchange them with those who share them.
    pub async fn exchange_after_writing(&self) {
        self.exchange(Duration::ZERO).await;
    }

    /// Exchange notes through every folder, unless the last exchange ended less
    /// than `within` ago. What goes wrong is logged and kept for
    /// [`Self::exchange_problems`]: the notes here are there all the same.
    async fn exchange(&self, within: Duration) {
        let sharing = self.sharing.clone();
        let exchanged = Arc::clone(&self.exchanged);
        let exchange = tokio::spawn(async move {
            let mut last = exchanged.lock().await;
            if last
                .as_ref()
                .is_some_and(|last| last.ended.elapsed() < within)
            {
                return;
            }
            let mut problems = Vec::new();
            match sharing.sync().await {
                Ok(folders) => {
                    for (share, synced) in folders {
                        match synced {
                            Ok(synced) => problems.extend(
                                synced
                                    .problems
                                    .into_iter()
                                    .map(|problem| (share.folder.clone(), problem)),
                            ),
                            Err(e) => problems.push((share.folder, e.to_string())),
                        }
                    }
                }
                Err(e) => tracing::warn!("Shared notes could not be exchanged: {e}"),
            }
            for (folder, problem) in &problems {
                tracing::warn!("Notes shared through {}: {problem}", folder.display());
            }
            *last = Some(Exchange {
                ended: Instant::now(),
                problems,
            });
        });
        if tokio::time::timeout(EXCHANGE_WAIT, exchange).await.is_err() {
            tracing::debug!("Shared notes are still being exchanged");
        }
    }

    /// What went wrong in the last exchange of shared notes, by folder.
    pub async fn exchange_problems(&self) -> Vec<(PathBuf, String)> {
        let exchanged = tokio::time::timeout(EXCHANGE_WAIT, self.exchanged.lock()).await;
        exchanged
            .ok()
            .and_then(|last| last.as_ref().map(|last| last.problems.clone()))
            .unwrap_or_default()
    }

    /// Add a new context note with optional links — **transactional**.
    ///
    /// All inserts (note + entity links + concept links) run inside a single
    /// SQLite transaction. If any step fails, the whole operation is rolled
    /// back so the database never ends up with a note that has missing links.
    ///
    /// # Arguments
    /// * `note` - The context note to add
    /// * `related_entities` - List of entity link specifications
    /// * `related_concepts` - List of concept link specifications
    ///
    /// # Returns
    /// Dictionary with note_id and created note info
    ///
    /// # Errors
    /// Returns an error if database operations fail
    pub async fn add_note(
        &self,
        mut note: ContextNote,
        related_entities: Option<Vec<EntityLinkSpec>>,
        related_concepts: Option<Vec<ConceptLinkSpec>>,
    ) -> Result<NoteCreationResult> {
        let pool = self.operations.database().conn_pool().clone();

        // Serialize JSON fields before moving into the blocking task.
        let note_type = note.note_type.as_str().to_string();
        let title = note.title.clone();
        let content = note.content.clone();
        let summary = note.summary.clone();
        let author = note.author.clone();
        let priority = note.priority;
        let status = note.status.as_str().to_string();
        let tags = serde_json::to_string(&note.tags)?;
        let structured = serde_json::to_string(&note.structured_data)?;
        let metadata = serde_json::to_string(&note.metadata)?;
        let related_entities = related_entities.unwrap_or_default();
        let related_concepts = related_concepts.unwrap_or_default();
        let workspace = self.sharing.workspace().map(Path::to_path_buf);

        let (note_id, entity_links, concept_links) =
            tokio::task::spawn_blocking(move || {
                let conn = pool.get()?;

                let tx = begin_write_transaction(&conn)?;
                let related_entities = related_entities
                    .into_iter()
                    .map(|spec| named(&tx, spec))
                    .collect::<Result<Vec<_>>>()?;
                let project = sharing::project_of(
                    &tx,
                    workspace.as_deref(),
                    related_entities.iter().filter_map(|spec| spec.file_path.as_deref()),
                )?;
                tx.execute(
                    "INSERT INTO context_notes (note_type, title, content, summary, author, priority, status, tags, structured_data, metadata, project)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    params![
                        note_type,
                        title,
                        content,
                        summary.unwrap_or_default(),
                        author,
                        priority,
                        status,
                        tags,
                        structured,
                        metadata,
                        project,
                    ],
                )?;
                let note_id = tx.last_insert_rowid();

                let mut entity_links = Vec::new();
                for spec in related_entities {
                    tx.execute(
                        "INSERT INTO context_entity_links (context_note_id, entity_type, entity_id, entity_name, file_path, link_type)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![
                            note_id,
                            spec.entity_type,
                            spec.entity_id.unwrap_or_default(),
                            spec.entity_name.unwrap_or_default(),
                            spec.file_path.unwrap_or_default(),
                            spec.link_type,
                        ],
                    )?;
                    entity_links.push(tx.last_insert_rowid());
                }

                let mut concept_links = Vec::new();
                for spec in related_concepts {
                    tx.execute(
                        "INSERT INTO context_concept_links (context_note_id, concept_type, concept_name, concept_path, link_type)
                         VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![
                            note_id,
                            spec.concept_type,
                            spec.concept_name,
                            spec.concept_path.unwrap_or_default(),
                            spec.link_type,
                        ],
                    )?;
                    concept_links.push(tx.last_insert_rowid());
                }
                tx.commit()?;
                Ok::<_, crate::error::Error>((note_id, entity_links, concept_links))
            })
            .await
            .map_err(|e| crate::error::Error::task_join("blocking task", e))??;

        note.id = Some(note_id);

        Ok(NoteCreationResult {
            note_id,
            status: "created".to_string(),
            title: note.title,
            note_type: note.note_type.as_str().to_string(),
            entity_links,
            concept_links,
        })
    }

    /// Update an existing note
    ///
    /// # Arguments
    /// * `note_id` - ID of the note to update
    /// * `updates` - The updates to apply
    ///
    /// # Returns
    /// Result of the update operation
    ///
    /// # Errors
    /// Returns an error if the note is not found or database operations fail
    pub async fn update_note(
        &self,
        note_id: i64,
        updates: &NoteUpdates,
    ) -> Result<NoteUpdateResult> {
        let affected = self.operations.update_note(note_id, updates).await?;

        Ok(NoteUpdateResult {
            note_id,
            status: if affected > 0 {
                "updated".to_string()
            } else {
                "no_changes".to_string()
            },
            fields_updated: affected,
        })
    }

    /// Delete a note
    ///
    /// # Arguments
    /// * `note_id` - ID of the note to delete
    ///
    /// # Returns
    /// Result of the deletion
    ///
    /// # Errors
    /// Returns an error if the note is not found or database operations fail
    pub async fn delete_note(&self, note_id: i64) -> Result<NoteDeletionResult> {
        // Delete all links first
        let links_deleted = self.linker.delete_all_links(note_id).await?;

        // Delete the note
        let note_deleted = self.operations.delete_note(note_id).await?;

        Ok(NoteDeletionResult {
            note_id,
            status: if note_deleted > 0 {
                "deleted"
            } else {
                "not_found"
            }
            .to_string(),
            links_deleted,
            note_deleted: note_deleted > 0,
        })
    }

    /// Get a note by ID
    ///
    /// # Arguments
    /// * `note_id` - The note ID
    ///
    /// # Returns
    /// The note if found
    ///
    /// # Errors
    /// Returns an error if the note is not found or database operations fail
    pub async fn get_note(&self, note_id: i64) -> Result<ContextNote> {
        self.operations.get_note(note_id).await
    }

    /// Search for notes using the configured search type
    ///
    /// # Arguments
    /// * `query` - The search query
    /// * `top_k` - Number of results to return
    /// * `filters` - Optional filters
    ///
    /// # Returns
    /// List of matching notes with scores
    ///
    /// # Errors
    /// Returns an error if search operations fail
    pub async fn search_notes(
        &self,
        query: &str,
        top_k: usize,
    ) -> Result<Vec<ContextSearchResult>> {
        // Use keyword search by default
        use crate::context_graph::SearchFilters;
        let filters = SearchFilters::new();
        self.search.keyword_search(query, top_k, &filters).await
    }

    /// Search notes using an explicit search strategy.
    ///
    /// Dispatches to keyword (FTS/LIKE), semantic (vector), or hybrid (RRF
    /// fusion of both) search. Semantic and hybrid require an embedding service
    /// (see [`Self::with_embedding_service`]); without one they degrade
    /// gracefully to keyword search.
    ///
    /// # Errors
    /// Returns an error if the underlying search operation fails.
    pub async fn search_notes_with_type(
        &self,
        query: &str,
        top_k: usize,
        search_type: crate::context_graph::SearchType,
        filters: &crate::context_graph::SearchFilters,
    ) -> Result<Vec<ContextSearchResult>> {
        use crate::context_graph::SearchType;
        match search_type {
            SearchType::Keyword => self.search.keyword_search(query, top_k, filters).await,
            SearchType::Semantic => self.search.semantic_search(query, top_k, filters).await,
            SearchType::Hybrid => self.search.hybrid_search(query, filters, top_k).await,
        }
    }

    /// Get context related to a specific entity
    ///
    /// # Arguments
    /// * `entity_type` - Type of entity ('function', 'class', etc.)
    ///
    /// # Returns
    /// List of related context notes
    ///
    /// # Errors
    /// Returns an error if database operations fail
    pub async fn get_context_for_entity(
        &self,
        entity_type: &str,
    ) -> Result<Vec<ContextSearchResult>> {
        self.search.search_by_entity(entity_type).await
    }

    /// Get context related to an entity, narrowed by the linked entity's name
    /// and/or file path.
    ///
    /// # Arguments
    /// * `entity_type` - Type of entity ('function', 'class', etc.)
    /// * `entity_name` - Optional exact entity name
    /// * `file_path` - Optional file-path fragment (substring match)
    ///
    /// # Returns
    /// List of related context notes
    ///
    /// # Errors
    /// Returns an error if database operations fail
    pub async fn get_context_for_entity_filtered(
        &self,
        entity_type: &str,
        entity_name: Option<&str>,
        file_path: Option<&str>,
    ) -> Result<Vec<ContextSearchResult>> {
        self.search
            .search_by_entity_filtered(entity_type, entity_name, file_path)
            .await
    }

    /// Get context related to a concept
    ///
    /// # Arguments
    /// * `concept_name` - Name of the concept
    /// * `concept_type` - Optional concept type
    ///
    /// # Returns
    /// List of related context notes
    ///
    /// # Errors
    /// Returns an error if database operations fail
    pub async fn get_context_for_concept(
        &self,
        concept_name: &str,
    ) -> Result<Vec<ContextSearchResult>> {
        self.search.search_by_concept(concept_name).await
    }

    /// List all notes with pagination
    ///
    /// # Arguments
    /// * `limit` - Maximum number of results
    /// * `offset` - Offset for pagination
    ///
    /// # Returns
    /// List of notes
    ///
    /// # Errors
    /// Returns an error if database operations fail
    pub async fn list_notes(&self, limit: usize, offset: usize) -> Result<Vec<ContextNote>> {
        self.operations.list_notes(limit, offset).await
    }

    /// Prune old notes based on age and status
    ///
    /// # Arguments
    /// * `max_age_days` - Maximum age in days before archiving
    /// * `dry_run` - If true, only preview what would be archived
    ///
    /// # Returns
    /// Tuple of (archived_count, deleted_count) or preview count if dry_run
    ///
    /// # Errors
    /// Returns an error if database operations fail
    pub async fn prune_notes(&self, max_age_days: u32, dry_run: bool) -> Result<(usize, usize)> {
        self.operations.prune_notes(max_age_days, dry_run).await
    }

    /// Prune notes by age and additionally cap the number of retained active
    /// notes at `max_notes` (lowest priority / least recently updated first).
    ///
    /// Returns `(archived_count, deleted_count)`.
    ///
    /// # Errors
    /// Returns an error if database operations fail
    pub async fn prune_notes_capped(
        &self,
        max_age_days: u32,
        max_notes: Option<usize>,
        dry_run: bool,
    ) -> Result<(usize, usize)> {
        self.operations
            .prune_notes_capped(max_age_days, max_notes, dry_run)
            .await
    }

    /// How many notes there are, of which types, and their average priority.
    ///
    /// # Errors
    /// Returns an error if database operations fail
    pub async fn statistics(&self) -> Result<super::operations::NoteStatistics> {
        self.operations.statistics().await
    }

    /// Get pruning statistics
    ///
    /// # Arguments
    /// * `max_age_days` - Maximum age in days for "old" notes
    ///
    /// # Returns
    /// Statistics about notes eligible for pruning
    ///
    /// # Errors
    /// Returns an error if database operations fail
    pub async fn get_prune_statistics(
        &self,
        max_age_days: u32,
    ) -> Result<super::operations::PruneStatistics> {
        self.operations.get_prune_statistics(max_age_days).await
    }

    /// Get the configuration
    #[must_use]
    pub const fn config(&self) -> &ContextConfig {
        &self.config
    }

    /// Get the operations handler
    #[must_use]
    pub const fn operations(&self) -> &ContextOperations {
        &self.operations
    }

    /// Get the search handler
    #[must_use]
    pub const fn search(&self) -> &ContextSearch {
        &self.search
    }

    /// Get the linker handler
    #[must_use]
    pub const fn linker(&self) -> &NoteLinker {
        &self.linker
    }
}

/// Result of creating a note
#[derive(Debug, Clone)]
pub struct NoteCreationResult {
    /// ID of the created note
    pub note_id: i64,
    /// Status of the operation
    pub status: String,
    /// Title of the note
    pub title: String,
    /// Type of the note
    pub note_type: String,
    /// IDs of created entity links
    pub entity_links: Vec<i64>,
    /// IDs of created concept links
    pub concept_links: Vec<i64>,
}

/// Result of updating a note
#[derive(Debug, Clone)]
pub struct NoteUpdateResult {
    /// ID of the updated note
    pub note_id: i64,
    /// Status of the operation
    pub status: String,
    /// Number of fields updated
    pub fields_updated: usize,
}

/// Result of deleting a note
#[derive(Debug, Clone)]
pub struct NoteDeletionResult {
    /// ID of the deleted note
    pub note_id: i64,
    /// Status of the operation
    pub status: String,
    /// Number of links deleted
    pub links_deleted: usize,
    /// Whether the note was deleted
    pub note_deleted: bool,
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_context_graph_manager_creation() {
        // This test just verifies the types compile correctly
        // Real tests would need a database connection
    }
}
