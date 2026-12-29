//! Embedding generation and storage for entities
//!
//! This module provides functionality to generate embeddings for entities
//! and store them in the vector database.

use std::path::{Path, PathBuf};

use crate::database::connection::ConnectionPool;
use crate::database::{operations, vector};
use crate::embeddings::EmbeddingService;
use crate::entities::Entity;
use crate::error::{Error, Result};

/// Configuration for embedding generation
#[derive(Debug, Clone)]
pub struct EmbeddingGenerationConfig {
    /// Enable embedding generation
    pub enabled: bool,
    /// Generate embeddings for functions
    pub embed_functions: bool,
    /// Generate embeddings for classes
    pub embed_classes: bool,
    /// Generate embeddings for other entity types
    pub embed_other: bool,
    /// Maximum batch size for embedding generation
    pub batch_size: usize,
}

impl Default for EmbeddingGenerationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            embed_functions: true,
            embed_classes: true,
            embed_other: true,
            batch_size: 16,
        }
    }
}

/// Generate embeddings for entities and store them in the database
///
/// # Errors
/// Returns an error if embedding generation or database operations fail
pub async fn generate_and_store_embeddings(
    pool: &ConnectionPool,
    embedding_service: &EmbeddingService,
    entities: &[Entity],
    config: &EmbeddingGenerationConfig,
) -> Result<usize> {
    if !config.enabled {
        return Ok(0);
    }

    // Filter entities based on configuration
    let entities_to_embed: Vec<&Entity> = entities
        .iter()
        .filter(|e| match e.entity_type() {
            "function" => config.embed_functions,
            "class" | "table" => config.embed_classes,
            _ => config.embed_other,
        })
        .collect();

    if entities_to_embed.is_empty() {
        return Ok(0);
    }

    let roots = operations::indexed_roots(pool).await?;
    let mut embedded_count = 0;
    let mut failures = Vec::new();

    // Process in batches to avoid memory issues
    for chunk in entities_to_embed.chunks(config.batch_size) {
        // Prepare texts for embedding generation
        let texts: Vec<String> = chunk.iter().map(|e| entity_to_text(e, &roots)).collect();

        // Generate embeddings
        let embeddings = tokio::task::spawn_blocking({
            let embedding_service = embedding_service.clone();
            move || embedding_service.generate_embeddings_batch(&texts)
        })
        .await
        .map_err(|e| Error::Embedding(format!("Embedding task failed: {e}")))??;

        // Store embeddings in the database
        for (entity, embedding) in chunk.iter().zip(embeddings.iter()) {
            let entity_id = entity.id();
            match vector::upsert_embedding(pool, entity_id, embedding).await {
                Ok(()) => embedded_count += 1,
                Err(e) => {
                    tracing::warn!("Failed to store embedding for entity {}: {}", entity_id, e);
                    failures.push((entity_id, e.to_string()));
                }
            }
        }
    }

    tracing::info!("Generated and stored {} embeddings", embedded_count);

    if !failures.is_empty() {
        return Err(Error::Embedding(format!(
            "Failed to store {} of {} embeddings. First failure: entity {} — {}",
            failures.len(),
            entities_to_embed.len(),
            failures[0].0,
            failures[0].1
        )));
    }

    Ok(embedded_count)
}

/// Maximum number of characters fed to the embedding model per entity.
///
/// The tokenizer truncates at `max_length = 512` (see `TractEmbedder::load`), so
/// only the first ~512 tokens of any input are ever used. At ~4 characters per
/// code token that is ≈2048 characters — feeding more only wastes tokenizer
/// work and memory. Capping the *input string* here also bounds the
/// `embed_texts` the pipeline holds between flushes, which matters on large
/// repositories.
pub const MAX_EMBED_TEXT_CHARS: usize = 2048;

/// Maximum number of those characters that are the entity's documentation: a
/// long one leaves room for the code.
const MAX_EMBED_DOCUMENTATION_CHARS: usize = MAX_EMBED_TEXT_CHARS / 2;

/// The start of `text`, at most `max` bytes, on a UTF-8 boundary: as many
/// characters or fewer.
fn start_of(text: &str, max: usize) -> &str {
    &text[..text.floor_char_boundary(max)]
}

/// `path` relative to the deepest of `roots` that contains it, its parts
/// joined by `/`; `path` itself when no root contains it.
fn path_from_root(path: &str, roots: &[PathBuf]) -> String {
    let file = Path::new(path);
    match operations::deepest_root(roots, file).and_then(|root| file.strip_prefix(root).ok()) {
        Some(relative) => relative
            .iter()
            .map(|part| part.to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
        None => path.to_string(),
    }
}

/// Convert an entity to text for embedding generation.
///
/// `roots` are the directories scanned into the index
/// ([`Database::indexed_roots`](crate::database::Database::indexed_roots));
/// a Markdown section names its file relative to the deepest one that contains
/// it.
///
/// The returned text is truncated to [`MAX_EMBED_TEXT_CHARS`] so that batched
/// ONNX inference has a bounded, predictable memory footprint regardless of how
/// large individual code bodies are.
pub fn entity_to_text(entity: &Entity, roots: &[PathBuf]) -> String {
    let mut text = match entity {
        // The heading is the question a reader would ask; the body is the
        // answer. Both go in, with the file so a section is anchored to the
        // document it came from. The file is named from its root, so the text,
        // and the vector cached for it, stay the same wherever the project is
        // checked out.
        Entity::Section(section) => format!(
            "section {} in {}\n",
            section.name,
            path_from_root(&section.file_path, roots)
        ),
        Entity::TypeAlias(alias) => {
            format!("type alias {} = {}\n", alias.name, alias.aliased_type)
        }
        // SQL's tables and views too: their body, the `CREATE TABLE …`, has the
        // columns, so that these are found through the table.
        _ => format!("{} {}\n", entity.entity_type(), entity.name()),
    };
    let (parameters, returns, extends) = match entity {
        Entity::Function(f) => (f.parameters.as_ref(), f.return_type.as_ref(), None),
        Entity::Class(c) => (None, None, c.extends.as_ref()),
        Entity::Extension(e) => (None, None, e.extended_type.as_ref()),
        _ => (None, None, None),
    };
    let documentation = entity
        .docstring()
        .map(|docstring| start_of(docstring, MAX_EMBED_DOCUMENTATION_CHARS));
    for (what, said) in [
        ("parameters", parameters.map(String::as_str)),
        ("returns", returns.map(String::as_str)),
        ("extends", extends.map(String::as_str)),
        ("documentation", documentation),
    ] {
        if let Some(said) = said {
            text.push_str(&format!("{what}: {said}\n"));
        }
    }
    text.push_str(entity.body());
    start_of(&text, MAX_EMBED_TEXT_CHARS).to_string()
}

/// Split a code identifier into space-separated lower-case tokens for FTS5
/// indexing.  Handles:
/// - `snake_case`    → "snake case"
/// - `camelCase`     → "camel case"
/// - `PascalCase`    → "pascal case"
/// - `SCREAMING`     → "screaming"
/// - `dot.notation`  → "dot notation"
/// - `kebab-case`    → "kebab case"
///
/// The result is stored in the `name_tokens` FTS5 column so that substring
/// queries like `userBy` match `getUserById` via the token "get user by id".
pub fn split_identifier_tokens(name: &str) -> String {
    let mut tokens: Vec<String> = Vec::new();
    // First split on non-alphanumeric separators, then at the case changes
    // that start a word: `camel|Case`, and `HTTP|Server`, where the last
    // capital of a run begins the next word. A run of capitals with no
    // lower-case after it is one word (`SCREAMING`, `parse|JSON`). Splitting
    // at every capital turned `SCREAMING` into "s c r e a m i n g".
    for word in name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
    {
        let chars: Vec<char> = word.chars().collect();
        let mut start = 0;
        for i in 1..chars.len() {
            let (prev, cur) = (chars[i - 1], chars[i]);
            let next_is_lower = chars.get(i + 1).is_some_and(|c| c.is_lowercase());
            let starts_word = cur.is_uppercase()
                && (prev.is_lowercase()
                    || prev.is_numeric()
                    || (prev.is_uppercase() && next_is_lower));
            if starts_word {
                tokens.push(chars[start..i].iter().collect::<String>().to_lowercase());
                start = i;
            }
        }
        tokens.push(chars[start..].iter().collect::<String>().to_lowercase());
    }

    tokens.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_split_into_their_words() {
        for (name, tokens) in [
            ("getUserById", "get user by id"),
            ("snake_case", "snake case"),
            ("PascalCase", "pascal case"),
            ("SCREAMING", "screaming"),
            ("FREE_SHIPPING_THRESHOLD", "free shipping threshold"),
            ("HTTPServer", "http server"),
            ("parseJSON", "parse json"),
            ("XMLHttpRequest", "xml http request"),
            ("dot.notation", "dot notation"),
            ("kebab-case", "kebab case"),
            ("sha256Digest", "sha256 digest"),
            ("x", "x"),
        ] {
            assert_eq!(split_identifier_tokens(name), tokens, "{name}");
        }
    }

    fn function(docstring: Option<String>) -> Entity {
        let source = "int total(int rate) { return 0; }";
        let path = std::path::Path::new("cart.c");
        let parsed = crate::parser::parse_content_sync(source, "c", path).unwrap();
        let mut function = parsed.entities.into_iter().next().unwrap();
        function.set_docstring(docstring);
        function
    }

    #[test]
    fn documentation_is_embedded_and_leaves_room_for_the_code() {
        let code = "function total\nparameters: (int rate)\nreturns: int\n";
        let body = "int total(int rate) { return 0; }";
        assert_eq!(
            entity_to_text(&function(None), &[]),
            format!("{code}{body}")
        );
        assert_eq!(
            entity_to_text(&function(Some("The sum.".into())), &[]),
            format!("{code}documentation: The sum.\n{body}")
        );
        let long = entity_to_text(&function(Some("ü".repeat(5_000))), &[]);
        assert!(long.ends_with(body) && long.len() < MAX_EMBED_TEXT_CHARS);
    }

    fn section(file_path: &str) -> Entity {
        let now = time::OffsetDateTime::now_utc();
        Entity::Section(crate::entities::Documentation {
            id: uuid::Uuid::new_v4(),
            name: "Install".to_string(),
            file_path: file_path.to_string(),
            body: "Run the installer.".to_string(),
            location: crate::entities::SourceLocation::new(1, 0, 2, 0),
            language: "markdown".to_string(),
            doc_type: Some("section".to_string()),
            associated_entity: None,
            associated_entity_type: None,
            created_at: now,
            updated_at: now,
        })
    }

    #[test]
    fn a_section_names_its_file_from_the_deepest_root() {
        let roots = [PathBuf::from("/work"), PathBuf::from("/work/app")];
        assert_eq!(
            entity_to_text(&section("/work/app/docs/guide.md"), &roots),
            "section Install in docs/guide.md\nRun the installer."
        );
    }

    #[test]
    fn a_section_reads_the_same_wherever_its_project_is() {
        let here = entity_to_text(
            &section("/home/a/app/docs/guide.md"),
            &[PathBuf::from("/home/a/app")],
        );
        let there = entity_to_text(
            &section("/srv/b/app-copy/docs/guide.md"),
            &[PathBuf::from("/srv/b/app-copy")],
        );
        assert_eq!(here, there);
    }

    #[test]
    fn a_section_outside_every_root_keeps_its_path() {
        assert_eq!(
            entity_to_text(&section("/elsewhere/notes.md"), &[PathBuf::from("/work")]),
            "section Install in /elsewhere/notes.md\nRun the installer."
        );
    }
}
