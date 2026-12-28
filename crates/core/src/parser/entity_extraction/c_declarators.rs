//! What a C, C++, CUDA or Objective-C definition declares, read from its
//! declarator: `const Cart& Order::cart(int n) const` declares `cart`, of
//! `Order`, with the parameters `(int n)`, and gives a `const Cart&`. The name is
//! at the bottom of a chain of declarators, and the type before it, so neither
//! is a part of the definition by itself.

use super::*;

/// Whether `language` declares as C does.
pub(super) fn declares_as_c(language: &str) -> bool {
    matches!(language, "c" | "cpp" | "cuda" | "objc" | "objective_c")
}

/// The declarator inside `node`, a definition or another declarator. A
/// reference's and a parenthesized one's are in no field.
fn inner(node: Node) -> Option<Node> {
    if let Some(declarator) = node.child_by_field_name("declarator") {
        return Some(declarator);
    }
    if !matches!(
        node.kind(),
        "reference_declarator" | "parenthesized_declarator" | "attributed_declarator"
    ) {
        return None;
    }
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .find(|child| child.kind().ends_with("_declarator") || is_name(*child))
}

fn is_name(node: Node) -> bool {
    matches!(
        node.kind(),
        "identifier"
            | "field_identifier"
            | "type_identifier"
            | "qualified_identifier"
            | "destructor_name"
            | "operator_name"
            | "operator_cast"
            | "template_function"
            | "template_method"
            | "primitive_type"
    )
}

/// The declarator of the function `node` defines or declares: the innermost,
/// as one that gives a function pointer has two (`int (*pick(int n))(int)`).
/// `None` for what is no function.
pub(super) fn function_declarator(node: Node) -> Option<Node> {
    let mut found = None;
    let mut declarator = inner(node);
    while let Some(at) = declarator {
        if at.kind() == "function_declarator" {
            found = Some(at);
        }
        declarator = inner(at);
    }
    found
}

/// Whether `node` declares a function — a header's `int total(const cart_t *cart);`
/// — and no value: a pointer to a function (`void (*handler)(int);`) is one.
pub(super) fn declares_function(node: Node) -> bool {
    function_declarator(node)
        .and_then(inner)
        .is_some_and(is_name)
}

/// The name `node` declares and the type or namespace that qualifies it:
/// `total` and `Cart` of `int Cart::total()`, `~Cart`, `operator==`,
/// `operator bool`.
pub(super) fn declared_name(node: Node, content: &str) -> Option<(String, Option<String>)> {
    let mut name = inner(node)?;
    while !is_name(name) {
        name = inner(name)?;
    }
    let mut scope = None;
    while name.kind() == "qualified_identifier" {
        scope = name.child_by_field_name("scope");
        name = name.child_by_field_name("name")?;
    }
    if matches!(name.kind(), "template_function" | "template_method") {
        name = name.child_by_field_name("name")?;
    }
    let text = if name.kind() == "operator_cast" {
        let to = name.child_by_field_name("type")?;
        // `operator Cart*()`: the pointer is in the declarator.
        let sigils: String = name
            .child_by_field_name("declarator")
            .map(|declarator| node_text(declarator, content))
            .unwrap_or_default()
            .chars()
            .take_while(|c| matches!(c, '*' | '&' | ' '))
            .filter(|c| *c != ' ')
            .collect();
        format!("operator {}{sigils}", node_text(to, content).trim())
    } else {
        let text = node_text(name, content);
        match text.strip_prefix("operator") {
            // `operator ==` is `operator==`, and `operator new` stays so.
            Some(operator) if name.kind() == "operator_name" => {
                let operator = operator.trim();
                let space = if operator.starts_with(|c: char| c.is_alphabetic()) {
                    " "
                } else {
                    ""
                };
                format!("operator{space}{operator}")
            }
            _ => text.trim().to_string(),
        }
    };
    let scope = scope
        .map(|scope| scope.child_by_field_name("name").unwrap_or(scope))
        .map(|scope| node_text(scope, content).trim().to_string())
        .filter(|scope| !scope.is_empty());
    (!text.is_empty()).then_some((text, scope))
}

/// The parameters of the function `node` defines, as written.
pub(super) fn parameters(node: Node, content: &str) -> Option<String> {
    let parameters = function_declarator(node)?.child_by_field_name("parameters")?;
    Some(node_text(parameters, content).to_string())
}

/// The type the function `node` defines gives, as written: what is before its
/// name (`const Cart&`), without the words that say something of the function
/// itself (`static`, `virtual`), or what follows its arrow (`auto f() -> Cart`).
/// `None` for a constructor, a destructor and a conversion.
pub(super) fn return_type(node: Node, content: &str) -> Option<String> {
    if let Some(trailing) =
        function_declarator(node).and_then(|f| named_child_of_kind(f, "trailing_return_type"))
    {
        let text = node_text(trailing, content).trim_start_matches("->").trim();
        return Some(text.to_string());
    }
    let ty = node.child_by_field_name("type")?;
    let mut cursor = node.walk();
    let mut words: Vec<&str> = node
        .children(&mut cursor)
        .take_while(|child| child.start_byte() < ty.start_byte())
        .filter(|child| child.kind() == "type_qualifier")
        .map(|child| node_text(child, content).trim())
        .filter(|word| !matches!(*word, "constexpr" | "consteval" | "constinit"))
        .collect();
    words.push(node_text(ty, content).trim());
    let mut text = words.join(" ");
    let mut declarator = inner(node);
    while let Some(at) = declarator.filter(|at| at.kind() != "function_declarator") {
        match at.kind() {
            "pointer_declarator" => text.push('*'),
            "reference_declarator" => text.push_str(
                at.child(0)
                    .map_or("&", |sigil| node_text(sigil, content).trim()),
            ),
            _ => {}
        }
        declarator = inner(at);
    }
    Some(text)
}
