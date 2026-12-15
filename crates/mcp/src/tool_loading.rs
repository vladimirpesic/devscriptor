//! The tools a client should hold from the start, marked in their `_meta`
//! with `"anthropic/alwaysLoad": true`.
//!
//! Claude Code defers MCP tools behind its tool search: the model sees a
//! tool's name and loads its definition before the first call. A model
//! reaches first for the tools it holds, so the ones that find code and
//! describe what was found ask to be loaded upfront, and the rest stay
//! deferred (`docs/decisions.md`, "Six tools ask to be loaded upfront").
//!
//! The key is Claude Code's. A client that does not know it ignores it, as
//! the MCP specification has clients do with `_meta` keys, and whoever adds
//! the server to Claude Code can still defer these six too, with
//! `"alwaysLoad": false` in its configuration.

use rmcp::model::{MetaObject, Tool};

/// The `_meta` key Claude Code reads to load a tool upfront.
pub const ALWAYS_LOAD: &str = "anthropic/alwaysLoad";

/// The tools marked to load upfront: semantic search, the searches by
/// function and by type name, a file's outline, an entity's details and a
/// symbol's references. `get_references` is a language server tool, served
/// only by a build that has them.
pub const UPFRONT_TOOLS: &[&str] = &[
    "semantic_search",
    "search_functions",
    "search_classes",
    "get_file_context",
    "get_entity_details",
    "get_references",
];

/// `tool`, marked to load upfront when it is one of [`UPFRONT_TOOLS`]; any
/// other `_meta` key it has is kept.
#[must_use]
pub fn load_upfront(mut tool: Tool) -> Tool {
    if UPFRONT_TOOLS.contains(&tool.name.as_ref()) {
        tool.meta
            .get_or_insert_with(MetaObject::new)
            .0
            .insert(ALWAYS_LOAD.to_owned(), serde_json::Value::Bool(true));
    }
    tool
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(name: &'static str) -> Tool {
        Tool::new(name, "A tool", serde_json::Map::new())
    }

    /// A tool of the six goes out with the key in its `_meta`, beside any
    /// key it had; any other tool goes out as it came.
    #[test]
    fn only_the_six_are_marked_and_other_keys_are_kept() {
        let marked = serde_json::to_value(load_upfront(tool("semantic_search"))).unwrap();
        assert_eq!(marked["_meta"], json!({ "anthropic/alwaysLoad": true }));

        let mut meta = MetaObject::new();
        meta.0.insert("example/key".to_owned(), json!("kept"));
        let marked =
            serde_json::to_value(load_upfront(tool("get_references").with_meta(meta))).unwrap();
        assert_eq!(
            marked["_meta"],
            json!({ "example/key": "kept", "anthropic/alwaysLoad": true })
        );

        assert_eq!(load_upfront(tool("scan_codebase")), tool("scan_codebase"));
        let unmarked = serde_json::to_value(load_upfront(tool("scan_codebase"))).unwrap();
        assert!(unmarked.get("_meta").is_none(), "{unmarked}");
    }
}
