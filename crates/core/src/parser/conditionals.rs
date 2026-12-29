//! The `#if` of C and VB.NET where their grammars have none: around half a
//! statement, a part of an expression, or what the grammar does not take between
//! two declarations.
//!
//! [`without`] puts spaces in the place of the directives of such conditionals,
//! and of the branches that are not read, which leaves every other byte where
//! it was: the code reads as with the first condition met.

use std::ops::Range;

/// A conditional: its directives, the `#endif` last, each with its line's place
/// in the source.
struct Conditional {
    directives: Vec<Range<usize>>,
    /// Whether its first condition is one that is never met.
    is_never: bool,
}

impl Conditional {
    /// What is not read of it: its directives, and all branches but one, which
    /// is what is left between the two.
    fn blanks(&self) -> [Range<usize>; 2] {
        let (Some(first), Some(last)) = (self.directives.first(), self.directives.last()) else {
            return [0..0, 0..0];
        };
        let read = usize::from(self.is_never);
        match (self.directives.get(read), self.directives.get(read + 1)) {
            (Some(from), Some(to)) => [first.start..from.end, to.start..last.end],
            // `#if 0` with no other branch.
            _ => [first.start..last.end, last.end..last.end],
        }
    }
}

/// `content` without the innermost conditionals that `unread`, what the parser
/// did not understand, is in, and how much code of other branches went with
/// them; `None` when there are none.
pub(super) fn without(
    content: &str,
    language: &str,
    unread: &[Range<usize>],
) -> Option<(String, usize)> {
    let mut open: Vec<Conditional> = Vec::new();
    let mut blanks: Vec<Range<usize>> = Vec::new();
    // What is not read outside the conditionals closed so far.
    let mut unread: Vec<&Range<usize>> = unread.iter().collect();
    let mut lost = 0;
    let mut at = 0;
    // A directive goes on after a line that ends with a backslash.
    let mut goes_on = false;
    for line in content.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let place = start..start + line.trim_end().len();
        let is_rest = std::mem::replace(&mut goes_on, line.trim_end().ends_with('\\'));
        if is_rest {
            // Of a condition.
            if let Some(last) = open.last_mut().and_then(|open| open.directives.last_mut())
                && last.end + 2 >= start
            {
                last.end = place.end;
            }
            continue;
        }
        let Some(directive) = line.trim_start().strip_prefix('#').map(str::trim) else {
            continue;
        };
        // Visual Basic's in any case, `#ElseIf`, `#End If`.
        let directive = directive.to_ascii_lowercase();
        let word = directive
            .split(|c: char| !c.is_ascii_alphanumeric())
            .next()
            .unwrap_or_default();
        match word {
            "if" | "ifdef" | "ifndef" => open.push(Conditional {
                directives: vec![place],
                is_never: is_never(&directive, language),
            }),
            "elif" | "elifdef" | "elifndef" | "else" | "elseif" => {
                if let Some(conditional) = open.last_mut() {
                    conditional.directives.push(place);
                }
            }
            "end" if !directive[3..].trim_start().starts_with("if") => {}
            "endif" | "end" => {
                let Some(mut conditional) = open.pop() else {
                    continue;
                };
                conditional.directives.push(place);
                let whole = conditional.directives[0].start..at;
                let all = unread.len();
                unread.retain(|unread| unread.end < whole.start || whole.end < unread.start);
                if unread.len() < all {
                    let went = conditional.blanks();
                    lost += code_len(content, &went, &conditional.directives);
                    blanks.extend(went);
                }
            }
            _ => {}
        }
    }
    if blanks.is_empty() {
        return None;
    }
    let mut bytes = content.as_bytes().to_vec();
    for blank in blanks {
        for byte in &mut bytes[blank] {
            if !matches!(byte, b'\n' | b'\r') {
                *byte = b' ';
            }
        }
    }
    // Lines are cut at character boundaries, so whole characters went.
    Some((String::from_utf8(bytes).ok()?, lost))
}

/// How much of `ranges` is code: neither space nor in one of the `directives`.
fn code_len(content: &str, ranges: &[Range<usize>], directives: &[Range<usize>]) -> usize {
    let bytes = content.as_bytes();
    let mut len = 0;
    for range in ranges {
        for at in range.clone() {
            len += usize::from(
                !bytes[at].is_ascii_whitespace()
                    && !directives.iter().any(|directive| directive.contains(&at)),
            );
        }
    }
    len
}

/// Whether the condition of `directive` is one that no compiler of `language`
/// meets: `if 0`, and `ifdef __cplusplus` for C's.
fn is_never(directive: &str, language: &str) -> bool {
    let condition = directive.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let condition = condition.split("//").next().unwrap_or(condition);
    let condition = condition.split("/*").next().unwrap_or(condition).trim();
    if directive.starts_with("ifdef") {
        return condition == "__cplusplus" && matches!(language, "c" | "objc" | "objective_c");
    }
    directive.starts_with("if ") && condition == "0"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(source: &str, language: &str, unread: &str) -> Vec<String> {
        let at = source.find(unread).expect("what is not read");
        let unread = Some(at..at + unread.len());
        let (read, _) = without(source, language, unread.as_slice()).expect("a conditional");
        assert_eq!(read.len(), source.len());
        read.lines()
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty())
            .collect()
    }

    #[test]
    fn a_conditional_that_is_not_read_is_taken_as_met() {
        assert_eq!(
            read(
                "#ifdef A\nint a;\n#endif\n#if B && \\\n    C\nif (b) {\n#elif D\nif (d) {\n#else\nif (c) {\n#endif\n}\n",
                "c",
                "if (b) {"
            ),
            ["#ifdef A", "int a;", "#endif", "if (b) {", "}"]
        );
    }

    #[test]
    fn a_condition_that_is_never_met_is_not_taken() {
        assert_eq!(
            read("#if 0\nx y z\n#else\nint a;\n#endif\n", "cpp", "x y z"),
            ["int a;"]
        );
        let guard = "#ifdef __cplusplus\nextern \"C\" {\n#endif\nint a;\n";
        assert_eq!(read(guard, "c", "extern"), ["int a;"]);
        assert_eq!(read(guard, "cpp", "extern"), ["extern \"C\" {", "int a;"]);
    }

    #[test]
    fn only_the_innermost_goes_and_tells_what_went_with_it() {
        let source = "#if A\n#if B\nx y z\n#else\nint b;\n#endif\n#else\nint a;\n#endif\n";
        let unread = source.find("y z").map(|at| at..at + 3);
        let (read, lost) = without(source, "c", unread.as_slice()).unwrap();
        let lines: Vec<&str> = read
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect();
        assert_eq!(lines, ["#if A", "x y z", "#else", "int a;", "#endif"]);
        assert_eq!(lost, "intb;".len());
    }

    #[test]
    fn what_is_read_stays() {
        let source = "#if A\nint a;\n#endif\nx y z\nint b;\n";
        let unread = source.find("y z").map(|at| at..at + 3);
        assert_eq!(without(source, "c", unread.as_slice()), None);
    }
}
