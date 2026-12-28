//! The parameters a function takes and the type it gives, as its declaration
//! writes them, in every grammar's shape: `None` where it writes none.

use super::*;
use crate::parser::vb_source;

/// The parameters of `node`, with the parentheses a language has around them:
/// `(cart: Cart, count: Int)`; F#'s `(cart: Cart) count`; an Objective-C
/// method's as it names them, `:(Cart *)cart with:(int)count`. Type parameters
/// are none of them.
pub(super) fn parameters(node: Node, content: &str, language: &str) -> Option<String> {
    let text = |part: Node| node_text(part, content).trim().to_string();
    match language {
        _ if c_declarators::declares_as_c(language) && node.kind() != "method_definition" => {
            match node.kind() {
                "method_declaration" => objc_parameters(node, content),
                _ => c_declarators::parameters(node, content),
            }
        }
        "objc" | "objective_c" => objc_parameters(node, content),
        "vb_net" => vb_source::header(after_name(node, content)?)
            .parameters
            .map(str::to_string),
        "kotlin" => named_child_of_kind(node, "function_value_parameters").map(text),
        // Their parameters are the declaration's own children.
        "swift" | "solidity" => parenthesized(node, "parameter", content),
        "fsharp" => {
            if let Some(left) = named_child_of_kind(node, "function_declaration_left") {
                return named_child_of_kind(left, "argument_patterns").map(text);
            }
            let member = named_child_of_kind(node, "method_or_prop_defn").unwrap_or(node);
            let arguments = member.child_by_field_name("args")?;
            // `(cart: Cart) : Order`: the arguments, then what the method gives.
            Some(text(if arguments.kind() == "typed_pattern" {
                arguments.named_child(0).unwrap_or(arguments)
            } else {
                arguments
            }))
        }
        _ => {
            let declaration = signature(node);
            let mut cursor = declaration.walk();
            let lists: Vec<String> = declaration
                .children_by_field_name("parameters", &mut cursor)
                .filter(|list| list.kind() != "type_parameters")
                .map(text)
                .collect();
            if !lists.is_empty() {
                return Some(lists.concat());
            }
            // A lambda's one parameter has no parentheses (`x => x + 1`).
            declaration.child_by_field_name("parameter").map(text)
        }
    }
}

/// The type `node` gives, as written: `List<Cart>`, `[Cart]?`, `Promise<Cart>`.
/// `None` for a constructor and wherever none is written.
pub(super) fn return_type(node: Node, content: &str, language: &str) -> Option<String> {
    let text = |part: Node| node_text(part, content).trim().to_string();
    let given = match language {
        _ if c_declarators::declares_as_c(language) => match node.kind() {
            "method_definition" | "method_declaration" => {
                let given = named_child_of_kind(node, "method_type")?;
                Some(text(given).trim_matches(['(', ')']).trim().to_string())
            }
            _ => c_declarators::return_type(node, content),
        },
        "vb_net" => vb_source::header(after_name(node, content)?)
            .gives
            .map(str::to_string),
        "kotlin" => {
            let mut cursor = node.walk();
            node.named_children(&mut cursor)
                .skip_while(|child| child.kind() != "function_value_parameters")
                .skip(1)
                .find(|child| child.kind().ends_with("_type"))
                .map(text)
        }
        "fsharp" => {
            let holder = named_child_of_kind(node, "method_or_prop_defn")
                .and_then(|member| member.child_by_field_name("args"))
                .filter(|arguments| arguments.kind() == "typed_pattern")
                .unwrap_or(node);
            let mut cursor = holder.walk();
            holder
                .named_children(&mut cursor)
                .find(|child| child.kind().ends_with("_type"))
                .map(text)
        }
        "solidity" => {
            let given = node.child_by_field_name("return_type")?;
            let given = text(given);
            Some(
                given
                    .strip_prefix("returns")
                    .unwrap_or(&given)
                    .trim()
                    .to_string(),
            )
        }
        // An annotation: `: Promise<Cart>`.
        "typescript" | "tsx" | "vue" | "svelte" => node
            .child_by_field_name("return_type")
            .map(|given| text(given).trim_start_matches(':').trim().to_string()),
        _ => {
            let declaration = signature(node);
            ["return_type", "returns", "result", "type"]
                .into_iter()
                .find_map(|field| declaration.child_by_field_name(field))
                .map(text)
        }
    };
    given.filter(|given| !given.is_empty())
}

/// The part of `node` that holds its signature: Dart's, in a `signature` of
/// the declaration, or in the signature a member declares by itself.
fn signature(node: Node) -> Node {
    let mut at = node;
    if let Some(signature) = at.child_by_field_name("signature") {
        at = signature;
    }
    while at.child_by_field_name("parameters").is_none() {
        let mut cursor = at.walk();
        let inner = at
            .named_children(&mut cursor)
            .find(|child| child.kind().ends_with("_signature"));
        match inner {
            Some(inner) => at = inner,
            None => break,
        }
    }
    at
}

/// The text of `node` from the parenthesis before its first child of `kind` to
/// the one after the last, `()` where it has none.
fn parenthesized(node: Node, kind: &str, content: &str) -> Option<String> {
    let mut cursor = node.walk();
    let children: Vec<Node> = node.children(&mut cursor).collect();
    let open = children.iter().position(|child| child.kind() == "(")?;
    let last = children
        .iter()
        .rposition(|child| child.kind() == kind)
        .unwrap_or(open);
    let close = children[last..].iter().find(|child| child.kind() == ")")?;
    content
        .get(children[open].start_byte()..close.end_byte())
        .map(str::to_string)
}

/// An Objective-C method's parameters with the words that name them.
fn objc_parameters(node: Node, content: &str) -> Option<String> {
    let mut cursor = node.walk();
    let parameters: Vec<Node> = node
        .named_children(&mut cursor)
        .filter(|child| child.kind() == "method_parameter")
        .collect();
    content
        .get(parameters.first()?.start_byte()..parameters.last()?.end_byte())
        .map(|text| text.trim().to_string())
}

/// What is written after the name of the VB.NET member `node` declares.
pub(super) fn after_name<'c>(node: Node, content: &'c str) -> Option<&'c str> {
    let at = match node.child_by_field_name("name") {
        Some(name) => name.end_byte(),
        // `Sub New(…)`, a constructor, is named by its keyword.
        None => {
            let text = node_text(node, content).to_ascii_lowercase();
            node.start_byte() + text.find("new")? + "new".len()
        }
    };
    content.get(at..)
}
