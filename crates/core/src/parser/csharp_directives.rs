//! C#'s `#if` where tree-sitter-c-sharp has none: in the middle of a
//! declaration, a statement or an expression.
//!
//! The grammar reads conditional code between members, statements and `using`s.
//! Between a class's name and its bases (`partial class Cart` … `#if ASYNC` …
//! `: IAsyncDisposable` … `#endif`) the directive's symbol is taken for the
//! class's name. [`blanked`] puts spaces in the place of such directives, and of
//! what their `#elif` and `#else` hold, which leaves every other byte where it
//! was: the code reads as with the first condition met.

/// `content` without the conditionals inside a declaration, a statement or an
/// expression; `None` when it has none.
pub(super) fn blanked(content: &str) -> Option<String> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    // Each open `#if`: whether it is blanked, and whether its first branch is
    // over.
    let mut open: Vec<(bool, bool)> = Vec::new();
    // The last character of code before the line.
    let mut before = None;
    let mut at = 0;
    for line in content.split_inclusive('\n') {
        let whole = at..at + line.trim_end().len();
        at += line.len();
        let text = line.trim();
        if let Some(directive) = text.strip_prefix('#') {
            let directive = directive.trim_start();
            let is = |name: &str| {
                directive
                    .strip_prefix(name)
                    .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
            };
            let blanks = if is("if") {
                let inside = before.is_some_and(|c| !matches!(c, '{' | '}' | ';' | ']'));
                open.push((inside, false));
                inside
            } else if is("elif") || is("else") {
                open.last_mut().is_some_and(|(blanks, over)| {
                    *over = true;
                    *blanks
                })
            } else if is("endif") {
                open.pop().is_some_and(|(blanks, _)| blanks)
            } else {
                false
            };
            if blanks {
                out.push(whole);
            }
            continue;
        }
        if open.iter().any(|(blanks, over)| *blanks && *over) {
            out.push(whole);
            continue;
        }
        if text.is_empty() || text.starts_with("//") {
            continue;
        }
        let code = text.split(" //").next().unwrap_or(text).trim_end();
        before = code.chars().next_back().or(before);
    }
    if out.is_empty() {
        return None;
    }
    let mut bytes = content.as_bytes().to_vec();
    for range in out {
        bytes[range].fill(b' ');
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conditional_inside_a_declaration_is_read_as_met() {
        let source = "partial class Cart\n#if ASYNC\n    : IAsyncDisposable\n#else\n    : IDisposable\n#endif\n{\n#if ASYNC\n    int A() => 1;\n#else\n    int B() => 2;\n#endif\n}\n";
        let read = blanked(source).unwrap();
        assert_eq!(read.len(), source.len());
        let lines: Vec<&str> = read.lines().map(str::trim).collect();
        assert_eq!(
            lines,
            [
                "partial class Cart",
                "",
                ": IAsyncDisposable",
                "",
                "",
                "",
                "{",
                "#if ASYNC",
                "int A() => 1;",
                "#else",
                "int B() => 2;",
                "#endif",
                "}"
            ]
        );
    }

    #[test]
    fn a_conditional_between_declarations_stays() {
        for source in [
            "#if ASYNC\nusing System;\n#endif\nclass Cart {}\n",
            "using A;\n// bases\n#if ASYNC\nusing System;\n#endif\n",
            "class Cart\n{\n    int a; // the sum\n#if B\n    int b;\n#endif\n}\n",
            "#region Cart\nclass Cart {}\n#endregion\n",
        ] {
            assert_eq!(blanked(source), None, "{source}");
        }
    }
}
