//! The types doc comments write, for the languages whose code need not: JSDoc's
//! `@param {Order} last`, PHPDoc's `@var Order[]` on a field that says `array`.

use crate::parser::typing::FactKind;

/// The doc comment that ends right before the line the byte `at` is in, but for
/// the attributes and decorators between.
pub(super) fn before(content: &str, at: usize) -> Option<&str> {
    let line = content.get(..at)?.rfind('\n').map_or(0, |end| end + 1);
    let mut above = content[..line].trim_end();
    while let Some(last) = above
        .rsplit('\n')
        .next()
        .map(str::trim_start)
        .filter(|last| last.starts_with("#[") || last.starts_with('@'))
    {
        above = above[..above.len() - last.len()].trim_end();
    }
    let body = above.strip_suffix("*/")?;
    let open = body.rfind("/**")?;
    let comment = &body[open + 3..];
    (!comment.contains("*/")).then_some(comment)
}

/// The tags of the doc comment `doc`, each with what is written after it in its
/// line: `param` and `{Order} last`. An analyser's own form of one
/// (`@phpstan-param`) is that one.
fn tags(doc: &str) -> impl Iterator<Item = (&str, &str)> {
    doc.lines().filter_map(|line| {
        let line = line
            .trim()
            .trim_start_matches('*')
            .trim_start()
            .strip_prefix('@')?;
        let (tag, rest) = line.split_once(char::is_whitespace)?;
        let tag = tag
            .strip_prefix("phpstan-")
            .or_else(|| tag.strip_prefix("psalm-"))
            .unwrap_or(tag);
        Some((tag, rest.trim()))
    })
}

/// The type `text` starts with, and what follows it: in braces in JSDoc, up to
/// the first space outside its brackets in PHPDoc.
fn type_and_rest<'t>(text: &'t str, language: &str) -> Option<(&'t str, &'t str)> {
    let mut depth = 0usize;
    let is_braced = language != "php";
    if is_braced && !text.starts_with('{') {
        return None;
    }
    for (at, c) in text.char_indices() {
        match c {
            '{' | '<' | '(' | '[' => depth += 1,
            '}' | '>' | ')' | ']' => {
                depth = depth.checked_sub(1)?;
                if is_braced && depth == 0 {
                    return Some((text[1..at].trim(), text[at + 1..].trim_start()));
                }
            }
            c if c.is_whitespace() && depth == 0 && !is_braced => {
                return Some((&text[..at], text[at..].trim_start()));
            }
            _ => {}
        }
    }
    (!is_braced && !text.is_empty()).then_some((text, ""))
}

/// The type `text` of a doc comment as `language` writes types: what a
/// collection holds as an array of it, a JSDoc type without its own marks.
fn written(text: &str, language: &str) -> Option<String> {
    use crate::parser::typing::written::split_top;
    let mut text = text.trim();
    if language == "php" {
        // `Collection|Order[]` is a collection of orders.
        let alternatives = split_top(text, '|');
        if let Some(listed) = alternatives.iter().find(|part| part.ends_with("[]")) {
            text = listed;
        }
        if let Some((name, held)) = text
            .strip_suffix('>')
            .and_then(|generic| generic.split_once('<'))
            && let parts = split_top(held, ',')
            && let Some(last) = parts.last()
        {
            let holds = matches!(
                name.trim_start_matches(['\\', '?']),
                "array" | "list" | "iterable" | "non-empty-array" | "non-empty-list"
            ) || parts.len() == 2
                && matches!(parts[0].trim(), "int" | "string" | "array-key");
            if holds {
                return Some(format!("{}[]", last.trim()));
            }
        }
        // `array{cart: Cart}`, `class-string<Cart>`.
        if text.contains(['{', '-']) || text.starts_with('$') {
            return None;
        }
        return (!text.is_empty()).then(|| text.to_string());
    }
    // `{!Order}`, `{Order=}`, `{import("./order").Order}`, `{Array.<Order>}`.
    text = text.trim_start_matches('!').trim_end_matches('=');
    if text.starts_with("import(") {
        text = text.rsplit_once(").")?.1;
    }
    (!text.is_empty() && !text.starts_with('{') && text != "*").then(|| text.replace(".<", "<"))
}

/// The type `doc` gives the parameter `name`.
pub(super) fn parameter(doc: &str, name: &str, language: &str) -> Option<String> {
    tags(doc)
        .filter(|(tag, _)| matches!(*tag, "param" | "arg" | "argument"))
        .filter_map(|(_, rest)| type_and_rest(rest, language))
        .find(|(_, rest)| {
            // `[last]` and `[last=null]` may be left out.
            let named = rest
                .trim_start_matches(['.', '&', '$', '['])
                .split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$')))
                .next();
            named == Some(name)
        })
        .and_then(|(ty, _)| written(ty, language))
}

/// The type `doc` gives the field or variable it is written on; for the
/// variable `name`, when it names one.
pub(super) fn variable(doc: &str, name: &str, language: &str) -> Option<String> {
    tags(doc)
        .filter(|(tag, _)| matches!(*tag, "var" | "type"))
        .filter_map(|(_, rest)| type_and_rest(rest, language))
        .find(|(_, rest)| {
            rest.strip_prefix('$')
                .and_then(|rest| rest.split_whitespace().next())
                .is_none_or(|named| named == name)
        })
        .and_then(|(ty, _)| written(ty, language))
}

/// The type `doc` says a function returns.
pub(super) fn returned(doc: &str, language: &str) -> Option<String> {
    tags(doc)
        .filter(|(tag, _)| matches!(*tag, "return" | "returns"))
        .find_map(|(_, rest)| type_and_rest(rest, language))
        .and_then(|(ty, _)| written(ty, language))
}

/// The members `doc` says a class has beside those it writes: PHPDoc's
/// `@property Cart $cart` and `@method Order first()`.
pub(super) fn members(doc: &str, language: &str) -> Vec<(FactKind, String, String)> {
    tags(doc)
        .filter_map(|(tag, rest)| {
            let kind = match tag {
                "property" | "property-read" | "property-write" => FactKind::Value,
                "method" => FactKind::Function,
                _ => return None,
            };
            let rest = rest.strip_prefix("static ").unwrap_or(rest);
            let (ty, rest) = type_and_rest(rest, language)?;
            let name = rest
                .trim_start_matches('$')
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .next()
                .filter(|name| !name.is_empty())?;
            Some((kind, name.to_string(), written(ty, language)?))
        })
        .collect()
}

/// Whether the type `text` a declaration writes says less than its doc comment
/// may: PHP's `array`, which holds no telling what.
pub(super) fn says_little(text: &str) -> bool {
    matches!(
        text.trim_start_matches(['?', '\\']),
        "array"
            | "iterable"
            | "Traversable"
            | "Iterator"
            | "Generator"
            | "Collection"
            | "object"
            | "mixed"
            | "self"
            | "static"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jsdoc_types_are_read() {
        let source = "\n/**\n * Sweeps.\n * @param {Order} last The last.\n \
                      * @param {Array.<Order>} [all=[]]\n * @param {import('./cart').Cart} cart\n \
                      * @returns {Promise<Cart>}\n */\nsweep(last, all, cart) {}\n";
        let doc = before(source, source.find("sweep(").expect("the function")).expect("its doc");
        let of = |name| parameter(doc, name, "javascript");
        assert_eq!(of("last").as_deref(), Some("Order"));
        assert_eq!(of("all").as_deref(), Some("Array<Order>"));
        assert_eq!(of("cart").as_deref(), Some("Cart"));
        assert_eq!(of("other"), None);
        assert_eq!(
            returned(doc, "javascript").as_deref(),
            Some("Promise<Cart>")
        );
    }

    #[test]
    fn phpdoc_types_are_read() {
        let of = |text: &str| variable(&format!(" @var {text} "), "x", "php");
        assert_eq!(of("Order[]").as_deref(), Some("Order[]"));
        assert_eq!(of("array<int, Order>").as_deref(), Some("Order[]"));
        assert_eq!(
            of("Collection|Order[] the orders").as_deref(),
            Some("Order[]")
        );
        assert_eq!(of("Collection<int, Order>").as_deref(), Some("Order[]"));
        assert_eq!(of("Cart|null $x").as_deref(), Some("Cart|null"));
        assert_eq!(of("Cart $other"), None);
        assert_eq!(of("array{cart: Cart}"), None);
        let doc = "\n * @property-read Cart $cart\n * @method static Order first(int $id)\n";
        assert_eq!(
            members(doc, "php"),
            [
                (FactKind::Value, "cart".to_string(), "Cart".to_string()),
                (FactKind::Function, "first".to_string(), "Order".to_string()),
            ]
        );
    }

    /// Only the comment right before a line is its own.
    #[test]
    fn the_comment_right_before_is_read() {
        let source = "/** @var Cart */\n#[Id]\nprivate $a;\nprivate $b;\n";
        let at = |name: &str| before(source, source.find(name).expect("the field"));
        assert_eq!(at("private $a").map(str::trim), Some("@var Cart"));
        assert_eq!(at("private $b"), None);
    }
}
