//! Notes shared through a folder, as the MCP tools show them, and what the
//! tools say of the notes as a whole.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use devscriptor_mcp::{CoreModule, DevscriptorServerState, ToolResult, project::ProjectSettings};
use serde_json::{Value, json};
use tempfile::TempDir;

/// A server with a workspace of its own.
struct Server {
    module: CoreModule,
    state: Arc<DevscriptorServerState>,
    project: PathBuf,
}

impl Server {
    fn new(place: &Path, name: &str) -> Self {
        let project = place.join(name).join("shop");
        std::fs::create_dir_all(&project).unwrap();
        let project = dunce::canonicalize(project).unwrap();
        let state = Arc::new(
            DevscriptorServerState::for_project(
                place.join(name).join("default.db"),
                ProjectSettings::for_workspace(&project, None),
            )
            .unwrap(),
        );
        Self {
            module: CoreModule::new(Arc::clone(&state)),
            state,
            project,
        }
    }

    async fn call(&self, tool: &str, arguments: Value) -> Value {
        match self.module.handle_tool(tool, Some(arguments)).await {
            Ok(ToolResult::Success(answer)) => answer,
            other => panic!("{tool}: {other:?}"),
        }
    }

    async fn add(&self, title: &str) {
        let note = json!({"note_type": "adr", "title": title, "content": "Prices"});
        self.call("add_context_note", note).await;
    }

    async fn share(&self, folder: &Path) {
        let sharing = self.state.context_manager().sharing();
        sharing.share(folder, &self.project, false).await.unwrap();
    }

    async fn finds(&self, title: &str) -> bool {
        let answer = self.call("search_context", json!({"query": title})).await;
        answer["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|note| note["title"] == title)
    }

    fn sql(&self, sql: &str) {
        let conn = self.state.database().conn_pool().get().unwrap();
        conn.execute_batch(sql).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_note_an_agent_adds_is_found_by_the_agents_of_others() {
    let place = TempDir::new().unwrap();
    let folder = place.path().join("shared");
    let (ann, bob) = (
        Server::new(place.path(), "ann"),
        Server::new(place.path(), "bob"),
    );
    ann.share(&folder).await;
    bob.share(&folder).await;
    ann.add("Cents").await;
    assert!(bob.finds("Cents").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_statistics_say_what_is_shared_and_what_is_wrong_with_it() {
    let place = TempDir::new().unwrap();
    let folder = place.path().join("shared");
    let ann = Server::new(place.path(), "ann");
    let statistics = ann.call("get_context_statistics", json!({})).await;
    assert_eq!(statistics.get("shared_through"), None);

    ann.share(&folder).await;
    let folder = dunce::canonicalize(folder).unwrap();
    // Every write exchanges them.
    ann.add("Cents").await;
    let statistics = ann.call("get_context_statistics", json!({})).await;
    assert_eq!(
        statistics["shared_through"],
        json!([{"folder": folder, "projects": [ann.project]}])
    );

    std::fs::rename(&folder, place.path().join("away")).unwrap();
    ann.add("Euros").await;
    let statistics = ann.call("get_context_statistics", json!({})).await;
    let problem = statistics["shared_through"][0]["problems"][0].as_str();
    assert!(
        problem.is_some_and(|problem| problem.contains("is not there")),
        "{statistics}"
    );
    assert_eq!(statistics["total_notes"], 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_statistics_count_every_note() {
    let place = TempDir::new().unwrap();
    let ann = Server::new(place.path(), "ann");
    ann.sql(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1500) \
         INSERT INTO context_notes (note_type, title, content, priority) \
         SELECT CASE i % 3 WHEN 0 THEN 'adr' ELSE 'general' END, i, '', 4 + i % 3 FROM n",
    );
    let statistics = ann.call("get_context_statistics", json!({})).await;
    assert_eq!(statistics["total_notes"], 1500);
    assert_eq!(
        statistics["notes_by_type"],
        json!({"adr": 500, "general": 1000})
    );
    assert_eq!(statistics["average_priority"], 5.0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pruning_goes_by_the_time_and_a_dry_run_says_what_it_would_delete() {
    let place = TempDir::new().unwrap();
    let ann = Server::new(place.path(), "ann");
    ann.sql(
        "INSERT INTO context_notes (title, note_type, content, status, updated_at) VALUES \
         ('kept', 'adr', '', 'active', datetime('now', '-30 days', '+5 minutes')), \
         ('aged', 'adr', '', 'active', datetime('now', '-30 days', '-5 minutes')), \
         ('gone', 'adr', '', 'archived', datetime('now', '-60 days', '-5 minutes')), \
         ('old', 'adr', '', 'archived', datetime('now', '-60 days', '+5 minutes'))",
    );
    let prune = |dry_run| json!({"max_age_days": 30, "dry_run": dry_run});
    let dry = ann.call("prune_context", prune(true)).await;
    assert_eq!(
        (&dry["would_archive"], &dry["would_delete"]),
        (&json!(1), &json!(1))
    );
    let pruned = ann.call("prune_context", prune(false)).await;
    assert_eq!(
        (&pruned["archived_count"], &pruned["deleted_count"]),
        (&json!(1), &json!(1))
    );
    assert!(ann.finds("kept").await && !ann.finds("gone").await);

    // Further back than there are dates.
    let ages = json!({"max_age_days": u32::MAX, "dry_run": false});
    let pruned = ann.call("prune_context", ages).await;
    assert_eq!(pruned["archived_count"], 0);
}
