//! `Database::embed_entities`, which `devscriptor embed` and the MCP server's
//! `generate_embeddings` run: a text the embedding cache holds is not embedded
//! again unless that is asked for.

use devscriptor_core::{
    database::{Database, DatabaseConfig},
    embeddings::{
        EmbeddingSelection, EmbeddingService, MockEmbeddingProvider, provider::EmbeddingProvider,
    },
    entities::EntityId,
    error::Result,
    parser::ParserConfig,
    pipeline::{CodebasePipeline, PipelineConfig},
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tempfile::TempDir;

/// The mock model, counting the texts it is given.
struct CountingProvider {
    mock: MockEmbeddingProvider,
    texts: Arc<AtomicUsize>,
}

impl EmbeddingProvider for CountingProvider {
    fn generate_embedding(&self, text: &str) -> Result<Vec<f32>> {
        self.texts.fetch_add(1, Ordering::Relaxed);
        self.mock.generate_embedding(text)
    }

    fn generate_embeddings_batch(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        self.texts.fetch_add(texts.len(), Ordering::Relaxed);
        self.mock.generate_embeddings_batch(texts)
    }

    fn dimensions(&self) -> Result<usize> {
        self.mock.dimensions()
    }

    fn model_name(&self) -> String {
        self.mock.model_name()
    }

    fn is_loaded(&self) -> bool {
        true
    }
}

/// The entities of `db` that `embed` would embed.
async fn pending(db: &Database, force: bool) -> Vec<EntityId> {
    db.get_unembedded_entity_ids(force, EmbeddingSelection::Standard)
        .await
        .expect("the entities to embed")
        .0
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_text_embedded_before_comes_from_the_cache() {
    let dir = TempDir::new().expect("tempdir");
    let source = dir.path().join("project");
    std::fs::create_dir(&source).expect("create the project");
    std::fs::write(
        source.join("ledger.py"),
        "def post(entry):\n    return entry\n\n\ndef void(entry):\n    return None\n",
    )
    .expect("write the source");

    let database = DatabaseConfig {
        path: dir.path().join("index.db").to_string_lossy().into_owned(),
        cache_size: 512,
        ..DatabaseConfig::default()
    };
    let db = Arc::new(Database::new(database.clone()).expect("open the index"));
    let config = PipelineConfig {
        database,
        parser: ParserConfig {
            enable_cache: false,
            ..ParserConfig::default()
        },
        max_concurrency: 1,
        ..PipelineConfig::default()
    };
    CodebasePipeline::with_database_and_service(config, Arc::clone(&db), None)
        .expect("pipeline")
        .analyze_directory(&source)
        .await
        .expect("scan");

    let texts = Arc::new(AtomicUsize::new(0));
    let service = EmbeddingService::with_provider(CountingProvider {
        mock: MockEmbeddingProvider::new(),
        texts: Arc::clone(&texts),
    });

    let ids = pending(&db, false).await;
    assert!(ids.len() >= 2, "both functions await a vector");
    let first = db
        .embed_entities(&service, &ids, false)
        .await
        .expect("embed");
    assert_eq!((first.stored, first.from_cache), (ids.len(), 0));
    assert_eq!(texts.swap(0, Ordering::Relaxed), ids.len());
    assert!(pending(&db, false).await.is_empty());

    // The vectors are gone, the cache is not.
    db.conn_pool()
        .get()
        .expect("connection")
        .execute("DELETE FROM entity_vectors", [])
        .expect("drop the vectors");
    assert_eq!(pending(&db, false).await.len(), ids.len());
    let again = db
        .embed_entities(&service, &ids, false)
        .await
        .expect("embed again");
    assert_eq!((again.stored, again.from_cache), (ids.len(), ids.len()));
    assert_eq!(texts.load(Ordering::Relaxed), 0, "the model has not run");
    assert!(pending(&db, false).await.is_empty());

    let forced = db
        .embed_entities(&service, &pending(&db, true).await, true)
        .await
        .expect("embed with force");
    assert_eq!((forced.stored, forced.from_cache), (ids.len(), 0));
    assert_eq!(texts.load(Ordering::Relaxed), ids.len());
}
