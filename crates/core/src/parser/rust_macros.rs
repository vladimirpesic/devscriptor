//! Rust's macros that take expressions, read as the calls they look like.
//!
//! tree-sitter-rust reads a macro's arguments as tokens, in which
//! `cart.total()` is no call and `cart` no value. Those of `assert!`,
//! `println!`, `info!` and the like are expressions, though: without its `!`,
//! `assert!(cart.is_empty())` reads as a call with them for arguments.
//! [`Blanked`] puts a space in the place of each such `!`, which leaves every
//! other byte where it was; the text itself tells the macro from a function
//! ([`is_macro_call`]).

use std::ops::Range;

use tree_sitter::Node;

/// The macros whose arguments are expressions: the standard library's, and
/// those of `log`, `tracing`, `anyhow` and `futures`.
const TAKING_EXPRESSIONS: &[&str] = &[
    "anyhow",
    "assert",
    "assert_eq",
    "assert_ne",
    "bail",
    "dbg",
    "debug",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
    "ensure",
    "eprint",
    "eprintln",
    "error",
    "format",
    "format_args",
    "info",
    "join",
    "panic",
    "print",
    "println",
    "todo",
    "trace",
    "try_join",
    "unimplemented",
    "unreachable",
    "warn",
    "write",
    "writeln",
];

/// A file's source without the `!` of its macros that take expressions.
pub(super) struct Blanked<'c> {
    source: &'c str,
    /// Where each call of one starts and ends, and where its `!` is.
    calls: Vec<(Range<usize>, usize)>,
}

impl<'c> Blanked<'c> {
    /// `source` read so; `None` when it calls no such macro.
    pub(super) fn of(source: &'c str) -> Option<Self> {
        let calls: Vec<(Range<usize>, usize)> = source
            .match_indices("!(")
            .filter_map(|(at, _)| {
                let start = source[..at]
                    .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .map_or(0, |before| before + 1);
                // In a `macro_rules!`, what it is given has a `$`.
                TAKING_EXPRESSIONS
                    .contains(&source.get(start..at)?)
                    .then(|| closing(source, at + 1).map(|end| (start..end, at)))?
            })
            .collect();
        (!calls.is_empty()).then_some(Self { source, calls })
    }

    /// The source to parse.
    pub(super) fn text(&self) -> String {
        let mut bytes = self.source.as_bytes().to_vec();
        for (_, at) in &self.calls {
            bytes[*at] = b' ';
        }
        String::from_utf8(bytes).unwrap_or_else(|_| self.source.to_string())
    }

    /// The same with the macros left as they are that the tree under `root`,
    /// parsed from [`Self::text`], could not read: `info!(target: "x", …)`.
    /// `None` when no other is left.
    pub(super) fn without_unread(self, root: Node) -> Option<Self> {
        let mut unread = Vec::new();
        errors(root, &mut unread);
        let calls: Vec<_> = self
            .calls
            .into_iter()
            .filter(|(call, _)| {
                !unread
                    .iter()
                    .any(|error| error.start < call.end && call.start <= error.end)
            })
            .collect();
        (!calls.is_empty()).then_some(Self {
            source: self.source,
            calls,
        })
    }
}

/// Where the parenthesis open at `open` closes, strings and characters aside.
fn closing(source: &str, open: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut depth = 0usize;
    let mut at = open;
    while at < bytes.len() {
        match bytes[at] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            b'"' => {
                at += 1;
                while at < bytes.len() && bytes[at] != b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
            }
            // `'('`, not the lifetime `'a`.
            b'\'' if bytes.get(at + 2) == Some(&b'\'') => at += 2,
            _ => {}
        }
        at += 1;
    }
    None
}

/// The bytes of each part of the tree under `node` that is no code.
fn errors(node: Node, out: &mut Vec<Range<usize>>) {
    if !node.has_error() {
        return;
    }
    if node.is_error() || node.is_missing() {
        out.push(node.byte_range());
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        errors(child, out);
    }
}

/// Whether the name that ends at the byte `end` of `content` is a macro's,
/// called there.
pub(super) fn is_macro_call(content: &str, end: usize) -> bool {
    content.as_bytes().get(end) == Some(&b'!') && content.as_bytes().get(end + 1) != Some(&b'=')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_macro_of_expressions_reads_as_a_call() {
        let source = "fn f() { assert!(cart.ok(\")\")); vec![1]; log::info!(\"{}\", a != b); }";
        let blanked = Blanked::of(source).unwrap();
        assert_eq!(
            blanked.text(),
            "fn f() { assert (cart.ok(\")\")); vec![1]; log::info (\"{}\", a != b); }"
        );
        assert!(Blanked::of("fn f() { select!(a); if !(b) {} }").is_none());
    }

    #[test]
    fn a_macro_that_cannot_be_read_stays() {
        let source =
            "fn f() {\n    info!(target: \"shop\", \"x\");\n    println!(\"{}\", total());\n}\n";
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&crate::parser::language_loader::get_language("rust").unwrap())
            .unwrap();
        let blanked = Blanked::of(source).unwrap();
        let tree = parser.parse(blanked.text(), None).unwrap();
        let left = blanked.without_unread(tree.root_node()).unwrap();
        assert!(left.text().contains("info!(target"));
        assert!(left.text().contains("println (\"{}\", total())"));
    }

    #[test]
    fn the_text_tells_a_macro_from_a_function() {
        assert!(is_macro_call("assert!(a)", 6));
        assert!(!is_macro_call("assert(a)", 6));
        assert!(!is_macro_call("a!=b", 1));
    }
}
