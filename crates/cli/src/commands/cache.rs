//! `devscriptor cache-stats`

use anyhow::Result;

/// Describe the caches: what each holds and how long it lasts.
///
/// There are no counters to show. The embedding cache keeps none, and the
/// in-process caches live only as long as the command that fills them.
pub fn stats() -> Result<()> {
    println!("\n{}", "═".repeat(60));
    println!(" Caches");
    println!("{}", "═".repeat(60));

    println!("\nEmbedding cache (SQLite `embedding_cache` table):");
    println!("  Storage:       persistent (lives in the .db file)");
    println!("  Keyed by:      XXH3 of the entity text");
    println!("  Eviction:      none (goes with the database, as `devscriptor clean` removes it)");

    println!("\nIn-process caches (process-lifetime only):");
    println!("  Grammars:        one Tree-sitter language per grammar in use");
    println!("  Embedding model: one, shared by the runs that go on at once");

    Ok(())
}
