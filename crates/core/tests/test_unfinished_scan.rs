//! What a scan leaves out until its end, and what a scan after one that ended
//! early makes good.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use devscriptor_core::database::{Database, DatabaseConfig};
use devscriptor_core::pipeline::{CodebasePipeline, PipelineConfig};

fn open(dir: &Path) -> Arc<Database> {
    Arc::new(
        Database::new(DatabaseConfig {
            path: dir.join("index.db").to_string_lossy().into_owned(),
            ..DatabaseConfig::default()
        })
        .expect("database"),
    )
}

fn pipeline(db: &Arc<Database>) -> CodebasePipeline {
    let config = PipelineConfig {
        incremental: true,
        skip_embeddings: true,
        ..PipelineConfig::default()
    };
    CodebasePipeline::with_database(config, Arc::clone(db)).expect("pipeline")
}

/// A project of two files, one of which calls the other's function.
fn project(dir: &Path) -> std::path::PathBuf {
    let root = dir.join("shop");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("cart.py"), "def total():\n    return 1\n").unwrap();
    std::fs::write(
        root.join("order.py"),
        "from cart import total\n\ndef close():\n    return total()\n",
    )
    .unwrap();
    root
}

/// The edges stored, by the names of their ends.
async fn edges(db: &Database) -> BTreeSet<(String, String, String)> {
    let conn = db.conn_pool().get().unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT s.name, r.relationship_type, t.name FROM relationships r \
             JOIN entities s ON s.id = r.source_id JOIN entities t ON t.id = r.target_id",
        )
        .unwrap();
    stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Delete the edges a scan derives last; members come with their file.
fn forget_derived_edges(db: &Database) {
    db.conn_pool()
        .get()
        .unwrap()
        .execute(
            "DELETE FROM relationships WHERE relationship_type NOT IN ('has_method', 'method_of')",
            [],
        )
        .unwrap();
}

/// The names of the indexes on the tables.
fn indexes(db: &Database) -> BTreeSet<String> {
    let conn = db.conn_pool().get().unwrap();
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'index'")
        .unwrap();
    stmt.query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// The names a keyword search for `word` finds.
fn found(db: &Database, word: &str) -> Vec<String> {
    let conn = db.conn_pool().get().unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT e.name FROM entities_fts f JOIN entities e ON e.rowid = f.rowid \
             WHERE entities_fts MATCH ?1 AND e.type = 'function' ORDER BY e.name",
        )
        .unwrap();
    stmt.query_map([word], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// A scan that ends between storing its files and deriving their edges leaves
/// files that are up to date and say nothing of each other: the next scan, to
/// which none of them changed, derives the edges of all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_after_one_that_ended_early_derives_its_edges() {
    let dir = tempfile::tempdir().unwrap();
    let root = project(dir.path());
    let db = open(dir.path());
    pipeline(&db).analyze_directory(&root).await.unwrap();
    let all = edges(&db).await;
    let call = ("close".into(), "calls".into(), "total".into());
    assert!(all.contains(&call), "{all:?}");

    // As a process killed there leaves it.
    let tree = std::fs::canonicalize(&root).unwrap();
    drop(db.begin_run(&tree, true).await.unwrap());
    forget_derived_edges(&db);

    let result = pipeline(&db).analyze_directory(&root).await.unwrap();
    assert_eq!(result.files_parsed, 0, "no file changed");
    assert_eq!(edges(&db).await, all);
    assert!(!db.has_unended_run(&tree).await.unwrap());

    // One that ended has nothing to make good.
    forget_derived_edges(&db);
    pipeline(&db).analyze_directory(&root).await.unwrap();
    assert!(!edges(&db).await.contains(&call));
}

/// A first scan makes its indexes last. It leaves those a new database has, and
/// a full-text index of all it stored, which follows what is stored later.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_first_scan_leaves_every_index() {
    let dir = tempfile::tempdir().unwrap();
    let root = project(dir.path());
    let db = open(dir.path());
    let before = indexes(&db);
    assert!(before.contains("idx_rel_target"), "{before:?}");
    pipeline(&db).analyze_directory(&root).await.unwrap();
    assert_eq!(indexes(&db), before);
    assert_eq!(found(&db, "total"), ["close", "total"]);

    std::fs::write(root.join("till.py"), "def refund():\n    return 2\n").unwrap();
    pipeline(&db).analyze_directory(&root).await.unwrap();
    assert_eq!(found(&db, "refund"), ["refund"]);
}

/// A load that ended with its process leaves the full-text index behind the
/// entities, which nothing is then taken out of or put into: the next run
/// makes it anew.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_text_index_left_behind_is_made_anew() {
    let dir = tempfile::tempdir().unwrap();
    let root = project(dir.path());
    let db = open(dir.path());
    std::mem::forget(db.begin_load(true).await.unwrap());
    assert!(!indexes(&db).contains("idx_entities_name"));
    drop(db);

    let db = open(dir.path());
    assert!(indexes(&db).contains("idx_entities_name"));
    let files = [root.join("cart.py"), root.join("order.py")];
    let pipeline = pipeline(&db);
    pipeline.reindex_paths(&root, &files).await.unwrap();
    assert_eq!(found(&db, "total"), ["close", "total"]);
}

/// A load that fails, or is cancelled, puts back what it left out.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_load_that_fails_restores_the_indexes() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(dir.path());
    let before = indexes(&db);
    let load = db.begin_load(true).await.unwrap();
    assert_ne!(indexes(&db), before);
    drop(load);
    for _ in 0..200 {
        if indexes(&db) == before {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("the indexes were not made again: {:?}", indexes(&db));
}
