//! C#'s `#if` where tree-sitter-c-sharp has none: in the middle of a
//! declaration, a statement or an expression.
//!
//! The grammar reads conditional code between members, statements and `using`s.
//! Between a class's name and its bases (`partial class Cart` … `#if ASYNC` …
//! `: IAsyncDisposable` … `#endif`) the directive's symbol is taken for the
//! class's name. [`blanked`] puts spaces in the place of such directives, and of
//! what their `#elif` and `#else` hold, which leaves every other byte where it
//! was: the code reads as with the first condition met.

/// What a line of the source is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Line<'a> {
    /// `#if`.
    If,
    /// `#elif` or `#else`.
    Else,
    /// `#endif`.
    End,
    /// Nothing, a comment, or a directive that holds no code.
    Blank,
    /// Code, without the comment after it.
    Code(&'a str),
}

impl<'a> Line<'a> {
    fn of(line: &'a str) -> Self {
        let text = line.trim();
        if let Some(directive) = text.strip_prefix('#') {
            let name = directive
                .trim_start()
                .split(|c: char| !c.is_alphanumeric())
                .next();
            return match name {
                Some("if") => Self::If,
                Some("elif" | "else") => Self::Else,
                Some("endif") => Self::End,
                _ => Self::Blank,
            };
        }
        if text.is_empty() || text.starts_with("//") {
            return Self::Blank;
        }
        Self::Code(text.split(" //").next().unwrap_or(text).trim_end())
    }

    /// Whether the code goes on with what is above it, or is a part of a
    /// `switch`, where the grammar has no conditionals either.
    fn goes_on(self) -> bool {
        let Self::Code(code) = self else {
            return false;
        };
        let word = code
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .next()
            .unwrap_or_default();
        matches!(word, "else" | "case" | "catch" | "finally")
            || code.starts_with("default:")
            || code.starts_with(['.', ',', ')', '&', '|', '?', ':', '+', '*', '=', '{'])
    }

    /// How many more braces the code opens than it closes.
    fn opens(self) -> isize {
        let Self::Code(code) = self else { return 0 };
        code.chars()
            .map(|c| match c {
                '{' => 1,
                '}' => -1,
                _ => 0,
            })
            .sum()
    }
}

/// A conditional: the lines of its directives, the `#endif` last.
struct Conditional {
    directives: Vec<usize>,
}

impl Conditional {
    /// Whether it is inside a declaration, a statement or an expression: one
    /// above goes on in it or after it, or a branch does not close what it
    /// opens.
    fn is_inside(&self, lines: &[Line<'_>]) -> bool {
        let (Some(&first), Some(&last)) = (self.directives.first(), self.directives.last()) else {
            return false;
        };
        let code = |line: &&Line<'_>| matches!(line, Line::Code(_));
        let is_open_above = lines[..first].iter().rev().find(code).is_some_and(|line| {
            let Line::Code(code) = line else { return false };
            !code.ends_with(['{', '}', ';', ']']) && !(code.ends_with(':') && line.goes_on())
        });
        let mut branches = self.directives.windows(2).map(|ends| ends[0] + 1..ends[1]);
        is_open_above
            || lines[last + 1..].iter().find(code).is_some_and(|line| {
                line.goes_on() && !matches!(line, Line::Code(code) if starts_part(code))
            })
            || branches.any(|branch| {
                let branch = &lines[branch];
                branch.iter().find(code).is_some_and(|line| line.goes_on())
                    || branch.iter().map(|line| line.opens()).sum::<isize>() != 0
            })
    }
}

/// Whether `code` starts a part of a `switch`, which follows any statement.
fn starts_part(code: &str) -> bool {
    code.starts_with("case ") || code.starts_with("default:") || code.starts_with('{')
}

/// `content` without the conditionals inside a declaration, a statement or an
/// expression; `None` when it has none.
pub(super) fn blanked(content: &str) -> Option<String> {
    if !content.contains("#if") {
        return None;
    }
    let source: Vec<&str> = content.split_inclusive('\n').collect();
    let lines: Vec<Line> = source.iter().map(|line| Line::of(line)).collect();
    let mut open: Vec<Conditional> = Vec::new();
    let mut out = vec![false; lines.len()];
    for (at, line) in lines.iter().enumerate() {
        match line {
            Line::If => open.push(Conditional {
                directives: vec![at],
            }),
            Line::Else => {
                if let Some(conditional) = open.last_mut() {
                    conditional.directives.push(at);
                }
            }
            Line::End => {
                let Some(mut conditional) = open.pop() else {
                    continue;
                };
                conditional.directives.push(at);
                if !conditional.is_inside(&lines) {
                    continue;
                }
                let over = conditional.directives.get(1).copied().unwrap_or(at);
                out[conditional.directives[0]] = true;
                out[over..=at].fill(true);
            }
            Line::Blank | Line::Code(_) => {}
        }
    }
    if !out.contains(&true) {
        return None;
    }
    let mut blanked = String::with_capacity(content.len());
    for (line, blanks) in source.iter().zip(out) {
        let code = line.trim_end();
        if blanks {
            blanked.extend(std::iter::repeat_n(' ', code.len()));
            blanked.push_str(&line[code.len()..]);
        } else {
            blanked.push_str(line);
        }
    }
    Some(blanked)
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
    fn a_conditional_that_a_statement_goes_on_in_is_read_as_met() {
        let lines = |source: &str| -> Vec<String> {
            let read = blanked(source).expect("a conditional inside a statement");
            assert_eq!(read.len(), source.len());
            read.lines()
                .map(|line| line.trim().to_string())
                .filter(|line| !line.is_empty())
                .collect()
        };
        // An `else`, and a part of a `switch`.
        assert_eq!(
            lines("if (a)\n{\n    A();\n}\n#if B\nelse if (b)\n{\n    B();\n}\n#endif\n"),
            ["if (a)", "{", "A();", "}", "else if (b)", "{", "B();", "}"]
        );
        assert_eq!(
            lines(
                "switch (a)\n{\n#if B\n    case 1:\n        return;\n#endif\n    case 2:\n        return;\n}\n"
            ),
            [
                "switch (a)",
                "{",
                "case 1:",
                "return;",
                "case 2:",
                "return;",
                "}"
            ]
        );
        // Branches that open what is closed after them.
        assert_eq!(
            lines(
                "void A()\n{\n#if B\n    if (b) {\n#else\n    if (a) {\n#endif\n        C();\n    }\n}\n"
            ),
            ["void A()", "{", "if (b) {", "C();", "}", "}"]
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
