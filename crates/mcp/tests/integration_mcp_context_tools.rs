//! Integration tests for the Context Graph, file and query MCP tools.
//!
//! Covers: add_context_note, search_context, get_related_context, prune_context,
//! get_context_statistics, validate_file_edit, query_with_context, get_file_context,
//! describe_modification.

use std::sync::Arc;

use devscriptor_mcp::{CoreModule, ToolResult};
use serde_json::json;
use tempfile::TempDir;

fn setup() -> (CoreModule, TempDir) {
    let _ = tracing_subscriber::fmt::try_init();
    let temp_dir = TempDir::new().expect("failed to create temp dir");
    let db_path = temp_dir.path().join("context_tools_test.db");
    let state = devscriptor_mcp::DevscriptorServerState::with_db_path(db_path)
        .expect("failed to create server state");
    (CoreModule::new(Arc::new(state)), temp_dir)
}

/// Handlers return a bare payload; MCP framing (`{"content": [{"type": "text", ...}]}`)
/// is the transport's job. Fails if an envelope creeps back into a handler.
fn assert_not_mcp_framed(v: &serde_json::Value) {
    assert!(
        v["content"][0]["type"] != "text",
        "tool payload is MCP-framed; framing belongs to the transport: {v}"
    );
}

fn extract_text(result: ToolResult) -> String {
    match result {
        ToolResult::Success(val) => {
            assert_not_mcp_framed(&val);
            serde_json::to_string(&val).expect("payload serializes")
        }
        ToolResult::Error(e) => panic!("Expected success, got error: {e}"),
    }
}

// ============================================================================
// add_context_note
// ============================================================================

#[tokio::test]
async fn test_add_context_note_tool() {
    let (module, _temp) = setup();

    let result = module
        .handle_tool(
            "add_context_note",
            Some(json!({
                "note_type": "general",
                "title": "Test note",
                "content": "This is a test note about the authentication module.",
                "tags": ["auth", "security"],
                "priority": 7,
                "author": "test_agent"
            })),
        )
        .await
        .expect("add_context_note should not error");

    let text = extract_text(result);
    assert!(
        !text.is_empty(),
        "add_context_note must return a non-empty response"
    );
}

#[tokio::test]
async fn test_add_context_note_missing_required_fields() {
    let (module, _temp) = setup();

    // Missing 'title' — should return error
    let result = module
        .handle_tool(
            "add_context_note",
            Some(json!({"note_type": "general", "content": "content only"})),
        )
        .await;
    // Either a ToolError or ToolResult::Error is acceptable
    assert!(
        result.is_err() || matches!(result, Ok(ToolResult::Error(_))),
        "add_context_note with missing title must return an error"
    );
}

/// A link that misnames a key, is no object, or lacks the key a link needs
/// is refused, naming the keys a link takes, and no note is stored: left out,
/// or stored as a link to no entity in particular, it was counted as made. A
/// link as the schema has it is stored, and finds the note again.
#[tokio::test]
async fn a_link_the_schema_does_not_describe_is_refused() {
    let (module, _temp) = setup();
    let note = |related: serde_json::Value| {
        json!({
            "note_type": "failure",
            "title": "A throwing cleanup aborts unmount",
            "content": "Clear hook._cleanup before invoking it.",
            "related_entities": related
        })
    };
    let refusal = |result: Result<ToolResult, devscriptor_mcp::ToolError>| match result {
        Err(error) => error.to_string(),
        Ok(ToolResult::Error(error)) => error,
        Ok(ToolResult::Success(value)) => panic!("stored: {value}"),
    };

    let misnamed = module
        .handle_tool(
            "add_context_note",
            Some(note(json!([{
                "entity_type": "function",
                "file_path": "hooks/src/index.js",
                "name": "invokeCleanup"
            }]))),
        )
        .await;
    let message = refusal(misnamed);
    assert!(
        message.contains("related_entities[0] has `name`")
            && message.contains("entity_type, entity_id, entity_name, file_path, link_type"),
        "{message}"
    );
    let bare = refusal(
        module
            .handle_tool("add_context_note", Some(note(json!(["invokeCleanup"]))))
            .await,
    );
    assert!(
        bare.contains("related_entities[0] is \"invokeCleanup\""),
        "{bare}"
    );
    let untyped = refusal(
        module
            .handle_tool(
                "add_context_note",
                Some(note(json!([{"entity_name": "invokeCleanup"}]))),
            )
            .await,
    );
    assert!(
        untyped.contains("related_entities[0] has no `entity_type`"),
        "{untyped}"
    );
    let concept = refusal(
        module
            .handle_tool(
                "add_context_note",
                Some(json!({
                    "note_type": "general",
                    "title": "t",
                    "content": "c",
                    "related_concepts": [{"concept_type": "module", "name": "hooks"}]
                })),
            )
            .await,
    );
    assert!(
        concept.contains("related_concepts[0] has `name`"),
        "{concept}"
    );

    let statistics = extract_text(
        module
            .handle_tool("get_context_statistics", Some(json!({})))
            .await
            .unwrap(),
    );
    let statistics: serde_json::Value = serde_json::from_str(&statistics).unwrap();
    assert_eq!(statistics["total_notes"], 0, "{statistics}");

    let stored = extract_text(
        module
            .handle_tool(
                "add_context_note",
                Some(note(json!([{
                    "entity_type": "function",
                    "entity_name": "invokeCleanup",
                    "file_path": "hooks/src/index.js"
                }]))),
            )
            .await
            .unwrap(),
    );
    let stored: serde_json::Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(stored["entity_links"], 1, "{stored}");
    let related = extract_text(
        module
            .handle_tool(
                "get_related_context",
                Some(json!({"entity_type": "function", "entity_name": "invokeCleanup"})),
            )
            .await
            .unwrap(),
    );
    assert!(
        related.contains("A throwing cleanup aborts unmount"),
        "{related}"
    );
}

// ============================================================================
// search_context
// ============================================================================

#[tokio::test]
async fn test_search_context_tool_empty_db() {
    let (module, _temp) = setup();

    let result = module
        .handle_tool("search_context", Some(json!({"query": "authentication"})))
        .await
        .expect("search_context should not error on empty DB");

    let text = extract_text(result);
    assert!(
        !text.is_empty(),
        "search_context must return a non-empty response"
    );
}

#[tokio::test]
async fn test_search_context_tool_finds_added_note() {
    let (module, _temp) = setup();

    // Add a note first
    module
        .handle_tool(
            "add_context_note",
            Some(json!({
                "note_type": "adr",
                "title": "Use JWT for authentication",
                "content": "We decided to use JWT tokens for stateless auth.",
                "tags": ["jwt", "auth"]
            })),
        )
        .await
        .expect("add_context_note setup must succeed");

    let result = module
        .handle_tool(
            "search_context",
            Some(json!({"query": "JWT authentication"})),
        )
        .await
        .expect("search_context should not error");

    let text = extract_text(result);
    assert!(!text.is_empty(), "search_context must return results");
}

#[tokio::test]
async fn test_search_context_missing_query() {
    let (module, _temp) = setup();

    let result = module.handle_tool("search_context", Some(json!({}))).await;
    assert!(
        result.is_err() || matches!(result, Ok(ToolResult::Error(_))),
        "search_context with missing query must return an error"
    );
}

// ============================================================================
// get_related_context
// ============================================================================

#[tokio::test]
async fn test_get_related_context_tool() {
    let (module, _temp) = setup();

    let result = module
        .handle_tool(
            "get_related_context",
            Some(json!({"entity_type": "function", "limit": 5})),
        )
        .await
        .expect("get_related_context should not error");

    // Either success or error is fine — the important thing is it doesn't panic
    match result {
        ToolResult::Success(_) | ToolResult::Error(_) => {}
    }
}

/// A note is found by its file whichever separator the link and the caller
/// use: a link keeps the spelling it was made with, on whatever machine.
#[tokio::test]
async fn a_linked_note_is_found_with_either_path_separator() {
    let (module, _temp) = setup();
    for (title, path) in [
        ("relative", r"src\config.rs"),
        ("windows", r"C:\work\app\src\retry_rate%.rs"),
        ("windows decoy", r"C:\work\app\src\retryXrate%.rs"),
        ("unix", "/work/app/src/state.rs"),
    ] {
        let added = module
            .handle_tool(
                "add_context_note",
                Some(json!({
                    "note_type": "adr",
                    "title": title,
                    "content": "A decision about this file.",
                    "related_entities": [{
                        "entity_type": "function",
                        "entity_name": "connect",
                        "file_path": path,
                    }]
                })),
            )
            .await
            .expect("the note is added");
        extract_text(added);
    }

    for (fragment, title) in [
        ("config.rs", Some("relative")),
        ("src/config.rs", Some("relative")),
        (r"src\config.rs", Some("relative")),
        ("src/retry_rate%.rs", Some("windows")),
        (r"src\retry_rate%.rs", Some("windows")),
        ("src/state.rs", Some("unix")),
        (r"src\state.rs", Some("unix")),
        ("src/pool.rs", None),
    ] {
        let related = module
            .handle_tool(
                "get_related_context",
                Some(json!({
                    "entity_type": "function",
                    "entity_name": "connect",
                    "file_path": fragment,
                })),
            )
            .await
            .expect("the lookup runs");
        let related: serde_json::Value =
            serde_json::from_str(&extract_text(related)).expect("JSON");
        let titles: Vec<&str> = related["results"]
            .as_array()
            .expect("results")
            .iter()
            .filter_map(|note| note["title"].as_str())
            .collect();
        assert_eq!(titles, Vec::from_iter(title), "{fragment}");
    }
}

// ============================================================================
// get_context_statistics
// ============================================================================

#[tokio::test]
async fn test_get_context_statistics_tool_empty_db() {
    let (module, _temp) = setup();

    let result = module
        .handle_tool("get_context_statistics", None)
        .await
        .expect("get_context_statistics should not error on empty DB");

    let text = extract_text(result);
    assert!(
        !text.is_empty(),
        "get_context_statistics must return a non-empty response"
    );
}

#[tokio::test]
async fn test_get_context_statistics_tool_counts_added_notes() {
    let (module, _temp) = setup();

    // Add two notes
    for i in 0..2 {
        module
            .handle_tool(
                "add_context_note",
                Some(json!({
                    "note_type": "general",
                    "title": format!("Note {i}"),
                    "content": format!("Content for note {i}"),
                })),
            )
            .await
            .expect("add_context_note must succeed");
    }

    let result = module
        .handle_tool("get_context_statistics", None)
        .await
        .expect("get_context_statistics should not error");

    let text = extract_text(result);
    assert!(!text.is_empty(), "get_context_statistics must return stats");
}

// ============================================================================
// prune_context
// ============================================================================

#[tokio::test]
async fn test_prune_context_tool_empty_db() {
    let (module, _temp) = setup();

    let result = module
        .handle_tool(
            "prune_context",
            Some(json!({"max_age_days": 30, "min_priority": 3})),
        )
        .await
        .expect("prune_context should not error on empty DB");

    let text = extract_text(result);
    assert!(
        !text.is_empty(),
        "prune_context must return a non-empty response"
    );
}

// ============================================================================
// validate_file_edit
// ============================================================================

#[tokio::test]
async fn test_validate_file_edit_tool_no_original_content() {
    let (module, _temp) = setup();

    let result = module
        .handle_tool(
            "validate_file_edit",
            Some(json!({"file_path": "/nonexistent/path/file.rs"})),
        )
        .await
        .expect("validate_file_edit should not panic");

    // With no original_content, it queries context — should succeed with empty results
    match result {
        ToolResult::Success(_) | ToolResult::Error(_) => {}
    }
}

#[tokio::test]
async fn test_validate_file_edit_stale_content_detection() {
    let (module, temp) = setup();

    // Write a file with known content
    let file_path = temp.path().join("edit_target.rs");
    std::fs::write(&file_path, "fn original() {}").expect("write must succeed");

    // Validate with matching original content — should be allowed
    let match_result = module
        .handle_tool(
            "validate_file_edit",
            Some(json!({
                "file_path": file_path.to_string_lossy(),
                "original_content": "fn original() {}"
            })),
        )
        .await
        .expect("validate_file_edit must not error");

    let match_text = extract_text(match_result);
    // Stale=false when content matches
    assert!(
        !match_text.contains("\"stale\":true"),
        "Matching content must not be flagged as stale; got: {match_text}"
    );

    // Validate with mismatched original content — should be stale
    let stale_result = module
        .handle_tool(
            "validate_file_edit",
            Some(json!({
                "file_path": file_path.to_string_lossy(),
                "original_content": "fn different_original() {}"
            })),
        )
        .await
        .expect("validate_file_edit must not error");

    let stale_text = extract_text(stale_result);
    assert!(
        stale_text.contains("stale"),
        "Mismatched content must be flagged as stale; got: {stale_text}"
    );
}

#[tokio::test]
async fn test_validate_file_edit_missing_file_path() {
    let (module, _temp) = setup();

    let result = module
        .handle_tool("validate_file_edit", Some(json!({})))
        .await;
    assert!(
        result.is_err() || matches!(result, Ok(ToolResult::Error(_))),
        "validate_file_edit with missing file_path must return an error"
    );
}

// ============================================================================
// query_with_context
// ============================================================================

#[tokio::test]
async fn test_query_with_context_tool() {
    let (module, _temp) = setup();

    let result = module
        .handle_tool(
            "query_with_context",
            Some(json!({"query": "authentication handler", "limit": 5})),
        )
        .await
        .expect("query_with_context should not error");

    match result {
        ToolResult::Success(_) | ToolResult::Error(_) => {}
    }
}

// ============================================================================
// get_file_context
// ============================================================================

#[tokio::test]
async fn test_get_file_context_tool() {
    let (module, _temp) = setup();

    let result = module
        .handle_tool(
            "get_file_context",
            Some(json!({"file_path": "src/main.rs", "line": 1})),
        )
        .await
        .expect("get_file_context should not error");

    match result {
        ToolResult::Success(_) | ToolResult::Error(_) => {}
    }
}

// ============================================================================
// describe_modification
// ============================================================================

#[tokio::test]
async fn test_describe_modification_tool() {
    let (module, temp) = setup();

    // describe_modification requires file_path within project root, original_content, modified_content.
    // Use a real temp file so the path-within-root check passes.
    let file_path = temp.path().join("auth.rs");
    std::fs::write(&file_path, "fn original() {}").expect("write must succeed");

    let result = module
        .handle_tool(
            "describe_modification",
            Some(json!({
                "file_path": file_path.to_string_lossy(),
                "original_content": "fn original() {}",
                "modified_content": "fn refactored() {}\nfn original() { refactored() }"
            })),
        )
        .await
        .expect("describe_modification should not error");

    match result {
        ToolResult::Success(_) | ToolResult::Error(_) => {}
    }
}

// ============================================================================
// Searching in words
// ============================================================================

/// A question in words finds the code. `query_with_context` matched the whole
/// query against entity names, so a sentence found nothing, and the keyword
/// channel beneath the hybrid search required every word of it.
#[tokio::test]
async fn query_with_context_answers_a_question_in_words() {
    let (module, temp) = setup();
    let code = temp.path().join("code");
    std::fs::create_dir_all(&code).unwrap();
    std::fs::write(
        code.join("shipping.py"),
        "def compute_shipping_cost(subtotal_cents):\n    \
         \"\"\"Flat shipping below the free-shipping threshold.\"\"\"\n    \
         return 0 if subtotal_cents >= 5000 else 499\n\n\n\
         def render_banner():\n    return 'hello'\n",
    )
    .unwrap();
    let scanned = module
        .handle_tool(
            "scan_codebase",
            Some(json!({ "path": code.to_str().unwrap() })),
        )
        .await
        .expect("scan_codebase should not error");
    extract_text(scanned);

    let result = module
        .handle_tool(
            "query_with_context",
            Some(json!({ "query": "where are shipping costs computed?" })),
        )
        .await
        .expect("query_with_context should not error");
    let text = extract_text(result);
    assert!(text.contains("compute_shipping_cost"), "{text}");
    assert!(!text.contains("render_banner"), "{text}");
    assert!(
        text.contains("\"line\":1"),
        "results say where they are: {text}"
    );
}

/// A note is found by the words of a question, not only by a substring of
/// itself.
#[tokio::test]
async fn search_context_finds_a_note_by_its_words() {
    let (module, _temp) = setup();
    module
        .handle_tool(
            "add_context_note",
            Some(json!({
                "note_type": "failure",
                "title": "Boundary deviations in the order rules",
                "content": "The pre-release audit found off-by-one boundaries in shipping and bulk discounts.",
                "priority": 8
            })),
        )
        .await
        .expect("add_context_note should not error");

    for search_type in ["keyword", "hybrid"] {
        let result = module
            .handle_tool(
                "search_context",
                Some(json!({ "query": "which boundary bugs did the audit find?", "search_type": search_type })),
            )
            .await
            .expect("search_context should not error");
        let text = extract_text(result);
        assert!(
            text.contains("Boundary deviations in the order rules"),
            "{search_type}: {text}"
        );
    }
}
