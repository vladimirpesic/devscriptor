//! Imports: what a file imports, recorded as a reference of the entity that
//! imports it.

use super::*;
use crate::parser::symbol_table::Taken;

/// Record each name the import statement `node` brings into its containing
/// entity as a `uses` reference to what its module gives of that name, and in
/// Python, whose modules are entities, the module as one too.
pub(super) fn extract_import_relationship(
    node: Node,
    names: &LocalNames,
    line_index: &Extents,
    out: &mut Extraction,
) {
    let Some(source_id) = find_containing_entity(node, line_index) else {
        return;
    };
    if names.namespaces.is_some() {
        namespaces::record_taken(source_id, node, names.bindings.content, out);
        return;
    }
    let last_line = u32::try_from(node.end_position().row + 1).unwrap_or(u32::MAX);
    let lines = start_line(node)..=last_line;
    let is_python = names.language == "python";
    let mut last_module = None;
    for import in names.imports {
        if !lines.contains(&import.line) {
            continue;
        }
        let module = import.source_module.as_str();
        let mut link = |name: &str, taken: Taken<'_>| {
            // Python's `from . import cart` names no module by its dots.
            if name.chars().all(|c| c == '.') {
                return;
            }
            out.refs.push(SymbolRef {
                source_id,
                kind: RelationshipType::Uses,
                target_name: name.to_string(),
                qualifier: Some(taken.to_string()),
                receiver: None,
                arguments: None,
                given: None,
                line: import.line,
            });
        };
        if is_python && last_module.replace(module) != Some(module) {
            link(last_segment(module), Taken::Module(module));
        }
        // `import shop.cart` takes nothing but the module.
        if !import.is_wildcard && !(is_python && import.original_name.is_none()) {
            let name = import.original_name.as_ref().unwrap_or(&import.local_name);
            link(last_segment(name), Taken::From(module));
        }
    }
}
