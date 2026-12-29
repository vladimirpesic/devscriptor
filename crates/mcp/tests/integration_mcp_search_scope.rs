//! An unqualified `semantic_search` must search every entity type.
//!
//! A default `entity_type` of `function` would give a caller who asked a plain
//! question a function-only answer that looks complete: classes, modules and
//! documentation sections absent with nothing to say they had been filtered
//! out — indistinguishable, from the caller's side, from those entities not
//! existing.

use std::sync::Arc;

use devscriptor_mcp::{CoreModule, ToolResult};
use serde_json::json;
use tempfile::TempDir;

fn setup() -> (CoreModule, TempDir) {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("index.db");
    let state =
        devscriptor_mcp::DevscriptorServerState::with_db_path(db_path).expect("server state");
    (CoreModule::new(Arc::new(state)), dir)
}

fn text(result: ToolResult) -> String {
    match result {
        ToolResult::Success(v) => serde_json::to_string(&v).expect("serializes"),
        ToolResult::Error(e) => panic!("expected success, got error: {e}"),
    }
}

async fn scanned_project() -> (CoreModule, TempDir) {
    let (module, dir) = setup();
    std::fs::write(
        dir.path().join("thresholds.py"),
        "MAX_SAFE_CELSIUS_CENTI = 8500\n\n\nclass ReadingGuard:\n    \
         # Too hot to run.\n    def is_unsafe(self, centi):\n        return centi > MAX_SAFE_CELSIUS_CENTI\n",
    )
    .expect("write");

    let scan = module
        .handle_tool(
            "scan_codebase",
            Some(json!({ "path": dir.path().to_string_lossy() })),
        )
        .await
        .expect("scan");
    let _ = text(scan);
    (module, dir)
}

/// Without an `entity_type` the search must reach kinds other than `function`.
#[tokio::test]
async fn an_unqualified_search_is_not_limited_to_functions() {
    let (module, _dir) = scanned_project().await;

    let out = text(
        module
            .handle_tool(
                "semantic_search",
                Some(json!({ "query": "MAX_SAFE_CELSIUS_CENTI", "limit": 10 })),
            )
            .await
            .expect("search"),
    );

    assert!(
        out.contains("MAX_SAFE_CELSIUS_CENTI"),
        "the constant the query names was filtered out of its own search: {out}"
    );
    assert!(
        !out.contains("\"entity_type\":\"function\"") || out.contains("constant"),
        "results should not be function-only: {out}"
    );
}

/// An explicit `entity_type` must still narrow the search — the default
/// changing must not cost callers the filter.
#[tokio::test]
async fn an_explicit_entity_type_still_filters() {
    let (module, _dir) = scanned_project().await;

    let out = text(
        module
            .handle_tool(
                "semantic_search",
                Some(json!({
                    "query": "MAX_SAFE_CELSIUS_CENTI",
                    "entity_type": "constant",
                    "limit": 10
                })),
            )
            .await
            .expect("search"),
    );

    assert!(
        !out.contains("\"entity_type\":\"function\""),
        "a constant-filtered search returned functions: {out}"
    );
}

/// Each match carries its lines, so it can be cited as `file:line` without
/// reading the file, and from `semantic_search` what the comment above it says.
#[tokio::test]
async fn search_results_carry_the_lines_of_each_match() {
    let (module, _dir) = scanned_project().await;

    for (tool, docstring) in [
        ("semantic_search", json!("Too hot to run.")),
        ("fuzzy_search", json!(null)),
    ] {
        let args = json!({ "query": "is_unsafe", "limit": 10 });
        let out: serde_json::Value = serde_json::from_str(&text(
            module.handle_tool(tool, Some(args)).await.expect(tool),
        ))
        .expect("json");
        let hit = out["results"]
            .as_array()
            .and_then(|results| results.iter().find(|r| r["name"] == "is_unsafe"))
            .unwrap_or_else(|| panic!("{tool} did not find is_unsafe: {out}"));
        assert_eq!(hit["start_line"], 6, "{tool}: {hit}");
        assert_eq!(hit["end_line"], 7, "{tool}: {hit}");
        assert_eq!(hit["docstring"], docstring, "{tool}: {hit}");
    }
}

/// `search_classes` answers with every kind of type definition the parsers
/// find, each match naming its `kind`: Go and Rust have no classes, so a
/// class-only search found none of their types. The same holds with a
/// `file_path` filter, which takes another path through the search.
#[tokio::test]
async fn search_classes_finds_the_types_of_languages_without_classes() {
    let (module, dir) = setup();
    std::fs::write(
        dir.path().join("batch.go"),
        "package batch\n\ntype Batch struct {\n\tsize int\n}\n\n\
         type Committer interface {\n\tCommit() error\n}\n",
    )
    .expect("write");
    std::fs::write(
        dir.path().join("shape.rs"),
        "pub trait Shape {\n    fn area(&self) -> f64;\n}\n\n\
         pub enum ShapeKind {\n    Circle,\n    Square,\n}\n",
    )
    .expect("write");
    std::fs::write(
        dir.path().join("options.ts"),
        "export interface BatchOptions {\n  size: number;\n}\n\n\
         export type BatchSize = number;\n",
    )
    .expect("write");
    let scan = module
        .handle_tool(
            "scan_codebase",
            Some(json!({ "path": dir.path().to_string_lossy() })),
        )
        .await
        .expect("scan");
    let _ = text(scan);

    let kinds = |arguments: serde_json::Value| {
        let module = &module;
        async move {
            let answer: serde_json::Value = serde_json::from_str(&text(
                module
                    .handle_tool("search_classes", Some(arguments))
                    .await
                    .expect("search_classes"),
            ))
            .expect("json");
            let mut kinds: Vec<(String, String)> = answer["classes"]
                .as_array()
                .expect("classes")
                .iter()
                .map(|c| {
                    (
                        c["name"].as_str().expect("name").to_string(),
                        c["kind"].as_str().expect("kind").to_string(),
                    )
                })
                .collect();
            kinds.sort_unstable();
            kinds
        }
    };
    let pairs = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(name, kind)| ((*name).to_string(), (*kind).to_string()))
            .collect()
    };

    assert_eq!(
        kinds(json!({ "query": "Batch" })).await,
        pairs(&[
            ("Batch", "struct"),
            ("BatchOptions", "interface"),
            ("BatchSize", "type_alias"),
        ])
    );
    assert_eq!(
        kinds(json!({ "query": "Shape" })).await,
        // The Rust parser indexes a trait as an interface.
        pairs(&[("Shape", "interface"), ("ShapeKind", "enum")])
    );
    assert_eq!(
        kinds(json!({ "query": "Commit", "file_path": "batch.go" })).await,
        pairs(&[("Committer", "interface")])
    );
}

/// Every `file_path` filter takes `/` and `\` alike, whichever the scan
/// stored: `\` on Windows, `/` elsewhere.
#[tokio::test]
async fn a_file_filter_takes_either_separator() {
    let (module, dir) = setup();
    for folder in ["billing", "orders"] {
        let folder = dir.path().join("app").join(folder);
        std::fs::create_dir_all(&folder).expect("mkdir");
        std::fs::write(
            folder.join("rules.py"),
            "def apply_rules(value):\n    if value > 1:\n        return check(value)\n    \
             return value\n\n\ndef check(value):\n    return value\n",
        )
        .expect("write");
    }
    let scan = module
        .handle_tool(
            "scan_codebase",
            Some(json!({ "path": dir.path().to_string_lossy() })),
        )
        .await
        .expect("scan");
    let _ = text(scan);

    for file in ["billing/rules.py", r"billing\rules.py"] {
        for (tool, args) in [
            (
                "search_functions",
                json!({ "query": "apply_rules", "file_path": file }),
            ),
            (
                "get_entity_details",
                json!({ "entity_type": "function", "name": "apply_rules", "file_path": file }),
            ),
            (
                "get_relationships",
                json!({ "entity_name": "apply_rules", "file_path": file }),
            ),
            ("analyze_complexity", json!({ "file_path": file })),
            (
                "query_with_context",
                json!({ "query": "apply_rules", "file_path": file, "force_broad_search": true }),
            ),
        ] {
            let out = text(module.handle_tool(tool, Some(args)).await.expect(tool));
            assert!(out.contains("apply_rules"), "{tool} with {file}: {out}");
            assert!(
                out.replace("\\\\", "/").contains("app/billing/rules.py"),
                "{tool} with {file} missed the file: {out}"
            );
            assert!(
                !out.contains("orders"),
                "{tool} with {file} answered from another file: {out}"
            );
        }

        let stats = text(
            module
                .handle_tool("get_statistics", Some(json!({ "path": file })))
                .await
                .expect("statistics"),
        );
        let stats: serde_json::Value = serde_json::from_str(&stats).expect("JSON");
        assert_eq!(stats["total_files"], 1, "{file}: {stats}");
    }
}
