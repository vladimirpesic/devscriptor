//! Calls: what a call expression calls, from which entity, and with what
//! receiver, and the names a function binds itself.

use super::*;
use crate::parser::arity::arguments_of;
use crate::parser::overloads::{Argument, arguments_given, has_overloads};
use crate::parser::rust_macros::is_macro_call;
use crate::parser::typing::{Chain, Step};

/// Record the call a call expression makes from its containing entity, and
/// link it to each definition of the called name in this file (see
/// [`LocalNames::candidates`]).
pub(super) fn extract_call_relationships<'a>(
    node: Node<'a>,
    content: &str,
    language: &str,
    names: &LocalNames<'a>,
    line_index: &Extents,
    out: &mut Extraction,
) {
    // Find the containing entity (source of the call)
    let Some(source_id) = find_containing_entity(node, line_index) else {
        return; // No containing entity found
    };

    // Try to find the function name being called
    let mut called_name = if language == "graphql" {
        graphql_called_name(node, content)
    } else if node.kind() == "as_clause" {
        type_made_by(node, content)
    } else if node.kind() == "implicit_object_creation_expression" {
        type_wanted(node, content)
    } else {
        extract_called_function_name(node, content)
    };
    let is_macro = node.kind() == "macro_invocation"
        || language == "rust"
            && node
                .child_by_field_name("function")
                .is_some_and(|called| is_macro_call(content, called.end_byte()));
    let mut qualifier = if is_macro {
        Some(MACRO.to_string())
    } else if language == "graphql" {
        graphql_selected_type(node, content)
    } else {
        call_receiver(node, get_language_config(language), content)
    };
    // Ruby's `Cart.new` makes a `Cart`, as `new Cart()` does elsewhere.
    if language == "ruby"
        && called_name == "new"
        && let Some(class) = qualifier
            .as_deref()
            .and_then(|qualifier| qualifier.strip_suffix("::"))
    {
        called_name = last_segment(class).to_string();
        qualifier = class
            .rsplit_once("::")
            .map(|(path, _)| path.trim())
            .filter(|path| !path.is_empty())
            .map(|path| Taken::Made(path).to_string());
    }
    if called_name.is_empty() {
        return;
    }
    // An element of the page (`<button>`), not a component (`<Button>`).
    if node.kind().starts_with("jsx_")
        && qualifier.is_none()
        && called_name.starts_with(|c: char| c.is_lowercase())
    {
        return;
    }
    let is_path = matches!(language, "cpp" | "cuda") && node.kind() == "new_expression";
    if (qualifier.is_none() || is_path)
        && names.namespaces.is_none()
        && let Some(path) = path_of_made(node, content)
    {
        qualifier = Some(Taken::Made(path).to_string());
    }
    // Scala's `new Cart()` is of the class, `Cart()` of its object.
    if node.kind() == "instance_expression" && qualifier.is_none() {
        qualifier = Some(Taken::Made("").to_string());
    }
    // PHP's `$make()` calls what the variable holds, never a function `make`.
    let mut calls_a_value = false;
    if qualifier.is_none() && names.namespaces.is_some() {
        match names.placed_call(node, &called_name, source_id, content) {
            Some((name, namespace)) => {
                called_name = name;
                qualifier = Some(namespace);
            }
            None => calls_a_value = true,
        }
    }
    let receiver = match qualifier.as_deref() {
        // `log::debug!(…)` is `log`'s.
        Some(MACRO) => node
            .child_by_field_name("macro")
            .and_then(|path| {
                node_text(path, content)
                    .trim_start_matches(':')
                    .split_once("::")
            })
            .map(|(krate, _)| krate.trim())
            .filter(|krate| !matches!(*krate, "crate" | "self" | "super" | "$crate"))
            .map(|krate| Chain(vec![Step::Path(krate.to_string())])),
        Some(placed) if Taken::read(placed).is_some() => None,
        Some(_) => names.receiver(
            names.bindings.receiver(node),
            source_id,
            node,
            names.bindings.object(node),
        ),
        None => (calls_a_value || names.calls_a_value(&called_name, node))
            .then(|| Chain::typed("fn()"))
            .flatten(),
    };
    let call = Call {
        name: called_name,
        qualifier,
        receiver,
        arguments: if is_macro {
            None
        } else {
            arguments_of(node, content, language)
        },
        given: (has_overloads(language) && !is_macro)
            .then(|| {
                let given =
                    arguments_given(node, content, language, |value| names.bindings.chain(value));
                Argument::encode(&given)
            })
            .flatten(),
    };
    record_call(node, source_id, call, names, out);
}

/// The fields of a declaration that hold what it is given rather than what it
/// binds: a value, a default, a type, a body.
pub(super) const VALUE_FIELDS: &[&str] = &[
    "value",
    "right",
    "default_value",
    "initializer",
    "type",
    "body",
    "condition",
    "arguments",
    "function",
];

/// The names a function binds itself: its parameters and those of the
/// closures in it, and what it declares, assigns, loops over, catches or
/// matches in its body. Used as a value, one is a variable of its own, not a
/// constant or function anywhere.
pub(super) fn locally_bound_names(
    function: Node,
    content: &str,
) -> std::collections::HashSet<String> {
    fn identifiers(node: Node, content: &str, out: &mut std::collections::HashSet<String>) {
        // A member assigned (`self.total = 0`) is written, not bound.
        if member_name(node).is_some() {
            return;
        }
        let kind = node.kind();
        if kind.ends_with("identifier")
            || kind.ends_with("identifier_pattern")
            || kind == "variable_name"
        {
            let name = node_text(node, content).trim().trim_start_matches('$');
            if !name.is_empty() {
                out.insert(name.to_string());
            }
            return;
        }
        // What a declaration is given — its value, type or body — binds
        // nothing: `int x = Limits.MAX + MAX` binds `x` alone.
        for (child, field) in children_and_fields(node) {
            if child.is_named() && !field.is_some_and(|field| VALUE_FIELDS.contains(&field)) {
                identifiers(child, content, out);
            }
        }
    }
    /// Kotlin's `variable_declaration` names its variable in no field: its
    /// first name that is no type.
    fn declared_name(node: Node) -> Option<Node> {
        children_and_fields(node)
            .into_iter()
            .find(|(child, field)| {
                matches!(child.kind(), "identifier" | "simple_identifier") && field.is_none()
            })
            .map(|(child, _)| child)
    }
    /// Kotlin's declarations name their variable in a child, not a field.
    fn declared_variable(node: Node) -> Option<Node> {
        let mut cursor = node.walk();
        node.named_children(&mut cursor).find(|child| {
            matches!(
                child.kind(),
                "variable_declaration" | "multi_variable_declaration"
            )
        })
    }
    fn declarations(node: Node, content: &str, out: &mut std::collections::HashSet<String>) {
        let kind = node.kind();
        let bound = match kind {
            "variable_declarator"
            | "init_declarator"
            | "let_declaration"
            | "const_declaration"
            | "var_declaration"
            | "property_declaration"
            | "local_variable_declaration"
            | "variable_assignment"
            | "variable_declaration"
            | "initialized_variable_definition"
            | "dim_statement"
            | "catch_declaration" => node
                .child_by_field_name("name")
                .or_else(|| node.child_by_field_name("pattern"))
                .or_else(|| node.child_by_field_name("declarator"))
                .or_else(|| declared_variable(node))
                .or_else(|| declared_name(node)),
            "short_var_declaration" | "assignment" | "assignment_expression" | "var_spec" => node
                .child_by_field_name("left")
                .or_else(|| node.child_by_field_name("name")),
            "as_pattern" => node.child_by_field_name("alias"),
            // F#'s `let x = …` and `let f o = …` inside a function.
            "value_declaration_left" | "function_declaration_left" => Some(node),
            _ if is_loop(kind) => node
                .child_by_field_name("left")
                .or_else(|| node.child_by_field_name("item"))
                .or_else(|| node.child_by_field_name("variable"))
                .or_else(|| node.child_by_field_name("name"))
                .or_else(|| node.child_by_field_name("declarator"))
                .or_else(|| declared_variable(node)),
            _ => None,
        };
        if let Some(bound) = bound {
            identifiers(bound, content, out);
        }
        // A pattern binds what it names (`if let Some(x)`, a match arm, a
        // destructuring); a closure's, a catch's or a lambda's parameters
        // are its own.
        if let Some(pattern) = node.child_by_field_name("pattern") {
            identifiers(pattern, content, out);
        }
        if kind.contains("parameter") || kind == "argument_patterns" {
            identifiers(node, content, out);
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            declarations(child, content, out);
        }
    }
    let mut names = std::collections::HashSet::new();
    let mut cursor = function.walk();
    for part in function.named_children(&mut cursor) {
        if part.kind().contains("parameter") {
            identifiers(part, content, &mut names);
        }
    }
    for field in ["parameters", "parameter"] {
        if let Some(parameters) = function.child_by_field_name(field) {
            identifiers(parameters, content, &mut names);
        }
    }
    declarations(function, content, &mut names);
    names
}

/// The calls written in a Rust token tree (a macro's arguments): a name
/// followed by a parenthesized group, its qualifier what is written before it
/// ([`qualifier_before`]). A macro
/// invoked inside (`vec![…]`) is no call here: its own token tree is read in
/// turn. A function defined inside (`fn helper()`) is no call either.
pub(super) fn extract_token_tree_calls<'a>(
    node: Node<'a>,
    content: &str,
    names: &LocalNames<'a>,
    line_index: &Extents,
    out: &mut Extraction,
) {
    let mut cursor = node.walk();
    let tokens: Vec<Node> = node.children(&mut cursor).collect();
    for (i, token) in tokens.iter().enumerate() {
        let is_call = token.kind() == "identifier"
            && !is_macro_call(content, token.end_byte())
            && tokens.get(i + 1).is_some_and(|next| {
                next.kind() == "token_tree" && node_text(*next, content).starts_with('(')
            })
            && !(i > 0 && tokens[i - 1].kind() == "fn");
        if !is_call {
            continue;
        }
        let Some(source_id) = find_containing_entity(*token, line_index) else {
            continue;
        };
        let name = node_text(*token, content).to_string();
        let qualifier = qualifier_before(*token, content);
        let receiver = if qualifier.is_none() && names.calls_a_value(&name, *token) {
            Chain::typed("fn()")
        } else {
            let before = names.bindings.before_token(*token);
            names.receiver(before, source_id, *token, None)
        };
        let call = Call {
            name,
            qualifier,
            receiver,
            arguments: None,
            given: None,
        };
        record_call(*token, source_id, call, names, out);
    }
}

/// The name of the type a function written in one of its members is in, whose
/// object the function names as the member does: a Python function or a
/// JavaScript arrow function.
pub(super) fn type_around<'a>(node: Node, content: &'a str, language: &str) -> Option<&'a str> {
    let mut around = node.parent()?;
    loop {
        match around.kind() {
            "class_definition" | "class_declaration" | "class" | "abstract_class_declaration" => {
                let name = around.child_by_field_name("name")?;
                return content.get(name.start_byte()..name.end_byte());
            }
            // These have a `this` of their own.
            "function_declaration" | "function_expression" | "object" if language != "python" => {
                return None;
            }
            _ => around = around.parent()?,
        }
    }
}

/// What a call names: what it calls, what it is written on, and what that is.
pub(super) struct Call {
    name: String,
    qualifier: Option<String>,
    receiver: Option<Chain>,
    arguments: Option<u8>,
    given: Option<String>,
}

impl Call {
    /// A call of `name` on nothing, with no argument.
    pub(super) fn bare(name: String) -> Self {
        Self {
            name,
            qualifier: None,
            receiver: None,
            arguments: Some(0),
            given: None,
        }
    }
}

/// Record the call `node` makes from `source_id`, and link it to each
/// definition of its name in this file.
pub(super) fn record_call(
    node: Node,
    source_id: Uuid,
    call: Call,
    names: &LocalNames,
    out: &mut Extraction,
) {
    let Call {
        name: called_name,
        qualifier,
        receiver,
        arguments,
        given,
    } = call;
    // A qualified call is of a member of the type its qualifier names, and
    // one through a path of nothing else.
    let scope = CallScope::of(
        qualifier.as_deref(),
        names.owner_of(source_id),
        &called_name,
        names.language,
    )
    .on(receiver.as_ref());
    let of_function = (qualifier.is_none() && receiver.is_none())
        .then(|| names.value_named(&called_name, node.start_byte()))
        .flatten();
    let placed = names.placed(
        &called_name,
        qualifier.as_deref(),
        node.start_byte(),
        source_id,
    );
    let (targets, candidates) = if let Some(seen) = of_function.as_ref().or(placed.as_ref()) {
        let (targets, candidates) = names.capped(seen);
        (targets.to_vec(), candidates)
    } else if qualifier.is_none() && receiver.is_some() {
        // What a value of the function's own holds.
        (Vec::new(), 0)
    } else {
        names.member_candidates(&called_name, scope)
    };
    let qualifier = of_function.map(|seen| at_lines(&seen)).or(qualifier);
    out.refs.push(SymbolRef {
        source_id,
        kind: RelationshipType::Calls,
        target_name: called_name.clone(),
        qualifier,
        receiver: receiver.map(|chain| names.encoded(chain, start_line(node))),
        arguments,
        given,
        line: start_line(node),
    });

    let source_location = format!(
        "{}:{}-{}:{}",
        node.start_position().row + 1,
        node.start_position().column,
        node.end_position().row + 1,
        node.end_position().column
    );
    out.relationships.extend(targets.iter().map(|target| {
        let mut relationship = Relationship {
            source_id,
            target_id: target.id(),
            relationship_type: RelationshipType::Calls,
            metadata: Some(serde_json::json!({
                "called_name": called_name,
                "source_location": source_location,
            })),
        };
        relationship.mark_ambiguous(candidates);
        relationship
    }));
}

/// The name a GraphQL selection (`order(id: 1)`, `mine: order`, the fragment of
/// `...CartFields`) or directive use (`@include(if: true)`) refers to: its
/// `name` child. The first child is an alias or the `@` token, which the
/// generic rule would take.
pub(super) fn graphql_called_name(node: Node, content: &str) -> String {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .find(|child| matches!(child.kind(), "name" | "fragment_name"))
        .map(|name| node_text(name, content).trim().to_string())
        .unwrap_or_default()
}

/// The type a VB.NET declaration makes one of (`Dim basket As New Cart()`),
/// which the grammar reads as a type with an error before it; empty for one
/// that only names its type (`Dim basket As Cart`).
fn type_made_by(as_clause: Node, content: &str) -> String {
    let mut words = node_text(as_clause, content).split_whitespace().skip(1);
    if !words
        .next()
        .is_some_and(|word| word.eq_ignore_ascii_case("new"))
    {
        return String::new();
    }
    let made = words.next().unwrap_or_default();
    let name = made.split('(').next().unwrap_or_default();
    last_segment(name).to_string()
}

/// The path before the name of the type that `node`, a `new` of its language's,
/// makes: `Cart` of Java's `new Cart.Item()`.
fn path_of_made<'c>(node: Node, content: &'c str) -> Option<&'c str> {
    if !matches!(
        node.kind(),
        "object_creation_expression" | "instance_expression" | "new_expression"
    ) {
        return None;
    }
    let made = node.child_by_field_name("type").or_else(|| {
        let mut cursor = node.walk();
        node.named_children(&mut cursor)
            .find(|child| child.kind().contains("type"))
    })?;
    let made = node_text(made, content);
    let name = made.split(['<', '(', '[', '{']).next().unwrap_or(made);
    let (path, _) = name.trim().rsplit_once(['.', ':'])?;
    let path = path.trim_end_matches(':').trim_start_matches(':').trim();
    (!path.is_empty() && !path.contains(char::is_whitespace)).then_some(path)
}

/// The type C#'s `new()` makes one of: the one its declaration writes, or the
/// function it is returned from; empty where neither is around it.
fn type_wanted(node: Node, content: &str) -> String {
    let mut around = node.parent();
    let mut is_returned = false;
    while let Some(outer) = around {
        let field = match outer.kind() {
            "variable_declarator"
            | "equals_value_clause"
            | "parenthesized_expression"
            | "conditional_expression"
            | "block"
            | "if_statement"
            | "else_clause" => {
                around = outer.parent();
                continue;
            }
            "return_statement" | "arrow_expression_clause" => {
                is_returned = true;
                around = outer.parent();
                continue;
            }
            "variable_declaration" | "property_declaration" | "parameter" => "type",
            "method_declaration" | "local_function_statement" if is_returned => "returns",
            _ => break,
        };
        let written = outer
            .child_by_field_name(field)
            .or_else(|| outer.child_by_field_name("type"))
            .map_or("", |ty| node_text(ty, content));
        let name = written.split(['<', '?', '[']).next().unwrap_or_default();
        return if name == "var" {
            String::new()
        } else {
            last_segment(name.trim()).to_string()
        };
    }
    String::new()
}

/// The type a GraphQL selection's field is of, as a path, where the document
/// says it: a fragment's (`on Cart`), or the root type of its operation
/// (`query { cart }` is `Query`'s `cart`). A field selected in another field is
/// of that one's type, which only the schema says.
fn graphql_selected_type(node: Node, content: &str) -> Option<String> {
    let mut ancestor = node.parent()?;
    loop {
        let mut cursor = ancestor.walk();
        let mut child = |kind: &str| {
            ancestor
                .named_children(&mut cursor)
                .find(|child| child.kind() == kind)
                .map(|child| node_text(child, content).trim().to_string())
        };
        match ancestor.kind() {
            "field" => return None,
            "fragment_definition" | "inline_fragment" => {
                let condition = child("type_condition")?;
                let named = condition.split_whitespace().last()?;
                return Some(format!("{named}::"));
            }
            "operation_definition" => {
                let root = match child("operation_type").as_deref() {
                    Some("mutation") => "Mutation",
                    Some("subscription") => "Subscription",
                    _ => "Query",
                };
                return Some(format!("{root}::"));
            }
            _ => ancestor = ancestor.parent()?,
        }
    }
}

/// The name a call expression calls: the last name of its callee, so that
/// `calc.add(1)`, `pkg.Func()`, `Money::new()` and `self.repo.save()` call
/// `add`, `Func`, `new` and `save`. A call that names its method itself
/// (Java `method_invocation`, PHP member calls: `name`; Ruby `call`:
/// `method`) is read there; otherwise the callee expression is.
pub(super) fn extract_called_function_name(node: Node, content: &str) -> String {
    // C++'s `new (place) Cart(1)`; `new char[8]` calls nothing.
    if let ("new_expression", Some(made)) = (node.kind(), node.child_by_field_name("type")) {
        return if made.kind() == "primitive_type" {
            String::new()
        } else {
            callee_name(made, content)
        };
    }
    ["name", "method", "function", "constructor", "macro"]
        .iter()
        .find_map(|field| node.child_by_field_name(field))
        .or_else(|| node.named_child(0))
        .map(|callee| callee_name(callee, content))
        .unwrap_or_default()
}

/// The last name in a callee expression: down its name-like fields (a
/// member's `property`, `attribute`, `field` or `name`), else its last named
/// child (Kotlin and Swift navigation suffixes), to an identifier; failing
/// that, the last identifier in its text before any type arguments.
pub(super) fn callee_name(node: Node, content: &str) -> String {
    /// Deep enough for any callee; bounds a pathological tree.
    const MAX_DESCENT: usize = 16;
    let mut node = node;
    for _ in 0..MAX_DESCENT {
        if node.named_child_count() == 0 {
            break;
        }
        let next = [
            "property",
            "attribute",
            "field",
            "name",
            "method",
            "function",
        ]
        .iter()
        .find_map(|field| node.child_by_field_name(field))
        .or_else(|| {
            // Its name, not the types it is given: `List` of `new List<Cart>()`.
            let mut cursor = node.walk();
            node.named_children(&mut cursor)
                .filter(|child| !child.kind().starts_with("type_arg"))
                .last()
        });
        match next {
            Some(next) => node = next,
            None => break,
        }
    }
    // A name is the whole of its leaf: Ruby's `same_day?` and `save!` lost
    // their `?` and `!` to the split below, JavaScript's `#total` its `#` and
    // F#'s `f'` its prime, and called nothing named so.
    if node.named_child_count() == 0 && node.kind().ends_with("identifier") {
        let name = node_text(node, content).trim();
        if !name.is_empty() {
            return name.to_string();
        }
    }
    let text = node_text(node, content);
    let text = text.split(['<', '(']).next().unwrap_or(text);
    text.rsplit(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .find(|token| {
            token
                .chars()
                .next()
                .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
        })
        .unwrap_or_default()
        .to_string()
}

/// Extract node text with bounds checking
pub(super) fn node_text<'a>(node: Node, content: &'a str) -> &'a str {
    let start = node.start_byte();
    let end = node.end_byte();
    if start <= end && end <= content.len() {
        &content[start..end]
    } else {
        ""
    }
}
