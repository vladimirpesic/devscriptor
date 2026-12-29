//! `generate_embeddings` takes the vectors the embedding cache holds from
//! there, as `devscriptor embed` does: a text embedded before does not need the
//! model again. The cache here is filled by hand, so no model is ever loaded.

use std::sync::Arc;

use devscriptor_core::database::vector::embedding_text_hash;
use devscriptor_core::embeddings::{EMBEDDING_DIMENSION, EmbeddingSelection};
use devscriptor_mcp::{CoreModule, DevscriptorServerState, ToolResult};
use serde_json::{Value, json};
use tempfile::TempDir;

/// What the tool `name` answers.
async fn call(module: &CoreModule, name: &str, arguments: Value) -> Value {
    match module.handle_tool(name, Some(arguments)).await {
        Ok(ToolResult::Success(answer)) => answer,
        Ok(ToolResult::Error(error)) => panic!("{name}: {error}"),
        Err(error) => panic!("{name}: {error:?}"),
    }
}

#[tokio::test]
async fn a_text_the_cache_holds_does_not_need_the_model() {
    let dir = TempDir::new().expect("tempdir");
    let project = dir.path().join("project");
    std::fs::create_dir(&project).expect("create the project");
    std::fs::write(
        project.join("ledger.py"),
        "def post(entry):\n    return entry\n\n\ndef void(entry):\n    return None\n",
    )
    .expect("write the source");

    let state = Arc::new(
        DevscriptorServerState::with_db_path(dir.path().join("index.db")).expect("server state"),
    );
    let module = CoreModule::new(Arc::clone(&state));
    call(&module, "scan_codebase", json!({ "path": project })).await;

    let db = state.database();
    let pending = async || {
        db.get_unembedded_entity_ids(false, EmbeddingSelection::Standard)
            .await
            .expect("the entities to embed")
            .0
    };
    let ids = pending().await;
    assert!(ids.len() >= 2, "both functions await a vector");
    let mut vector = vec![0.0; EMBEDDING_DIMENSION];
    vector[0] = 1.0;
    let cached: Vec<(String, Vec<f32>)> = db
        .get_entity_texts_for_ids(&ids)
        .await
        .expect("the entities' texts")
        .iter()
        .map(|(_, text)| (embedding_text_hash(text), vector.clone()))
        .collect();
    db.store_embedding_cache(&cached)
        .await
        .expect("fill the cache");

    let answer = call(&module, "generate_embeddings", json!({})).await;
    assert_eq!(answer["embedded"], ids.len(), "{answer}");
    assert_eq!(answer["remaining"], 0, "{answer}");
    assert!(pending().await.is_empty(), "every entity has its vector");
    let service = state
        .searcher()
        .embedding_service()
        .expect("the server's embedding service");
    assert!(!service.is_model_loaded(), "the model was loaded");
}
