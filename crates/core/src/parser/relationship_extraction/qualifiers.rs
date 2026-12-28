//! Qualifiers: what a call or a use of a member is made on — `cart` in
//! `cart.total()`, `Money::` in `Money::zero()` — in each grammar's syntax.
//!
//! A name's qualifier is recorded with its reference ([`SymbolRef::qualifier`])
//! and decides which definitions the name may be of ([`CallScope`]). A name
//! with none may be of any, so a member is never recorded without one: an
//! object that is no short name is recorded shortened.

use super::*;
use crate::parser::language_config::LanguageNodeConfig;
use crate::parser::symbol_table::UNNAMED;

/// The member and path kinds, by grammar, each with the fields its name may be
/// in, looked for in order: a kind with none (Kotlin's `navigation_expression`,
/// PHP's `class_constant_access_expression`, F#'s `long_identifier`) names its
/// last named child.
const MEMBER_ACCESSES: &[(&str, &[&str])] = &[
    ("attribute", &["attribute"]),
    ("member_expression", &["property"]),
    ("null_aware_member_expression", &["property"]),
    ("field_expression", &["field"]),
    ("selector_expression", &["field"]),
    ("field_access", &["field"]),
    ("dot_expression", &["field"]),
    ("navigation_expression", &["suffix"]),
    ("member_access_expression", &["name"]),
    ("nullsafe_member_access_expression", &["name"]),
    ("conditional_access_expression", &[]),
    ("member_access", &["member"]),
    ("scoped_identifier", &["name"]),
    ("qualified_identifier", &["name"]),
    ("scope_resolution", &["name"]),
    ("scoped_property_access_expression", &["name"]),
    ("class_constant_access_expression", &[]),
    ("long_identifier", &[]),
];

/// The kinds of [`MEMBER_ACCESSES`] whose object is a path — a type or a
/// module, never a value — whose qualifier ends with its `::`.
const PATH_ACCESSES: &[&str] = &[
    "scoped_identifier",
    "qualified_identifier",
    "scope_resolution",
    "scoped_property_access_expression",
    "class_constant_access_expression",
];

/// The kinds around a callee that add nothing to what it names, each with the
/// field the callee is in, or none when it is the last named child: type
/// arguments (`xs.collect::<Vec<_>>()`), Solidity's call options
/// (`to.call{value: 1}()`), parentheses, F#'s pipe (`xs |> List.map f`), the
/// `await` that TypeScript's grammar takes with a callee that has type
/// arguments (`await load<Cart>()`).
pub(super) const CALLEE_WRAPPERS: &[(&str, Option<&str>)] = &[
    ("generic_function", Some("function")),
    ("struct_expression", Some("type")),
    ("expression", None),
    ("long_identifier_or_op", None),
    ("parenthesized_expression", None),
    ("paren_expression", None),
    ("infix_expression", None),
    ("await_expression", None),
];

/// Whether a node of `kind` is a member of something, or a path
/// ([`MEMBER_ACCESSES`]).
pub(super) fn is_member_access(kind: &str) -> bool {
    MEMBER_ACCESSES.iter().any(|(access, _)| *access == kind)
}

/// What a call on a string literal is made on (`", ".join(parts)`), as
/// recorded: its text says nothing of what it calls.
const LITERAL: &str = "\"\"";

/// The part of the member or path `node` ([`MEMBER_ACCESSES`]) that is its
/// name, however the grammar wraps it (Swift's `navigation_suffix`, C++'s
/// `template_method`), when it is a member of something: `total` in
/// `cart.total`, `create` in the nested `shop::Cart::create`.
fn name_part(node: Node) -> Option<Node> {
    let kind = node.kind();
    let &(_, fields) = MEMBER_ACCESSES.iter().find(|(member, _)| *member == kind)?;
    let mut part = fields
        .iter()
        .find_map(|field| node.child_by_field_name(field))
        .or_else(|| last_named_child(node))?;
    while PATH_ACCESSES.contains(&part.kind())
        && let Some(name) = part.child_by_field_name("name")
    {
        part = name;
    }
    (part.start_byte() > node.start_byte()).then_some(part)
}

/// The last named child of `node` that is no comment.
pub(super) fn last_named_child(node: Node) -> Option<Node> {
    let mut last = u32::try_from(node.named_child_count()).ok()?;
    loop {
        last = last.checked_sub(1)?;
        let child = node.named_child(last)?;
        if !child.is_extra() {
            return Some(child);
        }
    }
}

/// The name a member or path names, when `node` is one, down to the name
/// itself: Swift's is the `suffix` of its `navigation_suffix`, PHP's
/// `Limits::$count` the `name` of its variable.
pub(super) fn member_name(node: Node) -> Option<Node> {
    /// `navigation_suffix` → `simple_identifier`, `variable_name` → `name`.
    const MAX_DESCENT: usize = 3;
    let mut node = name_part(node)?;
    for _ in 0..MAX_DESCENT {
        if node.named_child_count() == 0 {
            return (node.kind().ends_with("identifier") || NAME_KINDS.contains(&node.kind()))
                .then_some(node);
        }
        node = node
            .child_by_field_name("suffix")
            .or_else(|| node.child_by_field_name("name"))
            .or_else(|| {
                (node.named_child_count() == 1)
                    .then(|| node.named_child(0))
                    .flatten()
            })?;
    }
    None
}

/// Whether `node` is the name of a member or path around it, however its
/// grammar wraps the name (Swift's `navigation_suffix`).
pub(super) fn is_member_name(node: NodeIn) -> bool {
    /// The name, its wrapper, the member.
    const MAX_ASCENT: usize = 3;
    let mut ancestor = node.parent();
    for _ in 0..MAX_ASCENT {
        let Some(member) = ancestor else {
            return false;
        };
        if member_name(*member) == Some(*node) {
            return true;
        }
        ancestor = member.parent();
    }
    false
}

/// What the member or path `node` is of: the text before its name, without
/// its `.`, `?.`, `->` or `::` ([`recorded`]).
pub(super) fn qualifier_of(
    node: Node,
    config: &LanguageNodeConfig,
    content: &str,
) -> Option<String> {
    let part = name_part(node)?;
    let mut text = content.get(node.start_byte()..part.start_byte())?.trim();
    // `cart?.`, Swift's `cart!.`, C++'s `cart->`, PHP's `Limits::$`.
    while let Some(object) = ["->", "::", ".", "?", "!", "$"]
        .iter()
        .find_map(|separator| text.strip_suffix(separator))
    {
        text = object.trim_end();
    }
    let mut object = node.child(0);
    // Dart's grammar reads `() => cart.total()` as a member of `() => cart`.
    while let Some(body) = object
        .filter(|object| object.kind() == "function_expression")
        .and_then(|closure| closure.child_by_field_name("body"))
        .filter(|body| body.kind() == "function_expression_body")
    {
        object = last_named_child(body);
        text = object.map_or("", |object| node_text(object, content).trim());
    }
    // `.medium` in Swift, `::helper()` in Rust and C++: of nothing written.
    (!text.is_empty()).then(|| {
        let path = PATH_ACCESSES.contains(&node.kind());
        recorded(text, object, path, config, content)
    })
}

/// What the call `node` is made on, if anything: the object or the path of
/// its callee, or its own when it names its method itself (Java's
/// `method_invocation`, PHP's member calls, Ruby's `call`, Objective-C's
/// messages, Dart's cascades). A path ends with its `::` — `Money::` in
/// `Money::new()`, `std::` in C++'s `std::abs(x)`, `Tax::` in PHP's
/// `Tax::rate()`, and Ruby's constants (`Cart::` in `Cart.create`) — as it
/// names a type or a module, never a value (see [`CallScope`]).
pub(super) fn call_receiver(
    node: Node,
    config: &LanguageNodeConfig,
    content: &str,
) -> Option<String> {
    for (field, path) in [("object", false), ("receiver", false), ("scope", true)] {
        if let Some(object) = node.child_by_field_name(field) {
            let path = path || matches!(object.kind(), "constant" | "scope_resolution");
            let text = node_text(object, content).trim();
            return Some(recorded(text, Some(object), path, config, content));
        }
    }
    if node.kind() == "cascade_call_expression" {
        let object = cascaded(node)?;
        let text = node_text(object, content).trim();
        return Some(recorded(text, Some(object), false, config, content));
    }
    let mut callee = ["function", "target", "constructor", "macro"]
        .iter()
        .find_map(|field| node.child_by_field_name(field))
        .or_else(|| node.named_child(0))?;
    while let Some((_, field)) = CALLEE_WRAPPERS
        .iter()
        .find(|(kind, _)| *kind == callee.kind())
    {
        callee = match field {
            Some(field) => callee.child_by_field_name(field),
            None => last_named_child(callee),
        }?;
    }
    qualifier_of(callee, config, content)
}

/// What a Dart cascade is of: `cart` in `cart..add(1)..total()`, whose
/// sections follow it.
pub(super) fn cascaded(call: Node) -> Option<Node> {
    let mut section = call.parent()?;
    while section.kind() != "cascade_section" {
        section = section.parent()?;
    }
    section
        .parent()?
        .named_child(0)
        .filter(|object| object.kind() != "cascade_section")
}

/// The qualifier `text`, whose syntax is `object`, as it is recorded: itself
/// when it is short and on one line. Else a path is its last segment, and a
/// value what it starts with and what it ends with, `…` for the rest:
/// `items.….filter()` for `items.iter().filter(|item| …)` over several lines,
/// as an import may bind the one and a type be named like the other.
fn recorded(
    text: &str,
    object: Option<Node>,
    path: bool,
    config: &LanguageNodeConfig,
    content: &str,
) -> String {
    /// Longer ones are chained calls or literals, not a name.
    const MAX_LEN: usize = 64;
    let short = |text: &str| text.len() <= MAX_LEN && !text.contains('\n');
    if path {
        let named = if short(text) {
            text
        } else {
            Some(last_segment(text))
                .filter(|last| short(last))
                .unwrap_or(UNNAMED)
        };
        return format!("{named}::");
    }
    if object.is_some_and(|object| object.kind().contains("string")) {
        return LITERAL.to_string();
    }
    if short(text) {
        return text.to_string();
    }
    let start = text
        .trim_start_matches(['$', '@'])
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .next()
        .filter(|start| short(start))
        .unwrap_or_default();
    let end = object
        .and_then(|object| {
            if matches_node_type(object.kind(), &config.call_nodes) {
                let called = extract_called_function_name(object, content);
                (!called.is_empty()).then(|| format!("{called}()"))
            } else {
                member_name(object).map(|name| node_text(name, content).trim().to_string())
            }
        })
        .filter(|end| short(end))
        .unwrap_or_default();
    [start, UNNAMED, &end]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(".")
}

/// What the name `node`, a token among a Rust macro's arguments, is a member
/// of: the name before its `.` or `::` (`v` in `v.len()`, `Money::` in
/// `Money::zero()`, `total()` in `total(x).abs()`), else `…`. Tokens hold no
/// expression to read it from, so it is read from the text.
pub(super) fn qualifier_before(node: Node, content: &str) -> Option<String> {
    let before = content.get(..node.start_byte())?.trim_end();
    let (object, path) = match before.strip_suffix("::") {
        Some(object) => (object, "::"),
        None => (before.strip_suffix('.')?, ""),
    };
    // A range (`0..total`) has no object, a `?` none of its own.
    if object.ends_with('.') {
        return None;
    }
    let object = object.trim_end().trim_end_matches('?');
    let name_before = |text: &str| -> Option<String> {
        let start = text
            .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
            .map_or(0, |at| {
                at + text[at..].chars().next().map_or(1, char::len_utf8)
            });
        let name = &text[start..];
        (!name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()))
            .then(|| name.to_string())
    };
    let named = match object.strip_suffix(')') {
        Some(arguments) => opening(arguments)
            .and_then(|at| name_before(&arguments[..at]))
            .map(|called| format!("{called}()")),
        None => name_before(object),
    };
    match (named, path) {
        (Some(named), _) => Some(format!("{named}{path}")),
        // `::helper()`: of nothing written.
        (None, "::") if !object.ends_with('>') => None,
        (None, _) => Some(format!("{UNNAMED}{path}")),
    }
}

/// Where the parenthesis open at the end of `text` is, when near.
fn opening(text: &str) -> Option<usize> {
    /// Longer arguments are not read through.
    const MAX_LEN: usize = 256;
    let mut depth = 0usize;
    for (at, c) in text.char_indices().rev().take(MAX_LEN) {
        match c {
            ')' => depth += 1,
            '(' if depth == 0 => return Some(at),
            '(' => depth -= 1,
            _ => {}
        }
    }
    None
}
