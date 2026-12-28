//! TypeScript's members that end with their line: the grammar misses the end
//! of one before a generic call signature, `<T>(value: T): T` on the next
//! line, and leaves the rest of the file unread.

/// `content` with a semicolon in place of the space before each line that
/// starts such a signature after a member; `None` when none does.
pub(super) fn ended(content: &str) -> Option<String> {
    let mut ends: Vec<usize> = Vec::new();
    // The last character of the code above, comments aside.
    let mut above = None;
    let mut in_comment = false;
    let mut at = 0;
    for line in content.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let text = line.trim();
        if in_comment {
            in_comment = !text.contains("*/");
            continue;
        }
        if text.is_empty() || text.starts_with("//") {
            continue;
        }
        if text.starts_with("/*") {
            in_comment = !text.contains("*/");
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent > 0
            && text.starts_with('<')
            && above.is_some_and(ends_member)
            && content.as_bytes()[start + indent - 1].is_ascii_whitespace()
            && is_signature(&content[start + indent..])
        {
            ends.push(start + indent - 1);
        }
        let code = text.split(" //").next().unwrap_or(text).trim_end();
        above = code.chars().last();
    }
    if ends.is_empty() {
        return None;
    }
    let mut out = content.to_string();
    for end in ends {
        out.replace_range(end..=end, ";");
    }
    Some(out)
}

/// Whether a member may end with `last`: the next line does not go on with
/// what it says.
fn ends_member(last: char) -> bool {
    last.is_alphanumeric() || matches!(last, '_' | '$' | ')' | ']' | '}' | '>' | '\'' | '"' | '`')
}

/// Whether `text` starts with type parameters and what they are of:
/// `<T extends Shape>(shape: T)`.
fn is_signature(text: &str) -> bool {
    /// Longer ones are no list of parameters.
    const MAX_LEN: usize = 4096;
    let mut depth = 0usize;
    let mut before = ' ';
    for (at, c) in text.char_indices().take(MAX_LEN) {
        match c {
            '<' => depth += 1,
            // Not of `=>`.
            '>' if before != '=' => {
                depth -= 1;
                if depth == 0 {
                    return text[at + 1..].trim_start().starts_with('(');
                }
            }
            _ => {}
        }
        before = c;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_ends_before_a_generic_signature_on_the_next_line() {
        let source =
            "interface Get {\n  <P>(path: P): Route<P>\n  // more\n  <P, Q>(path: P): Q\n}\n";
        let ended = ended(source).expect("a member ends");
        assert_eq!(
            ended,
            "interface Get {\n  <P>(path: P): Route<P>\n  // more\n ;<P, Q>(path: P): Q\n}\n"
        );
        assert_eq!(ended.len(), source.len());
    }

    #[test]
    fn what_goes_on_or_is_markup_is_left_as_it_is() {
        for source in [
            "type Make =\n  <P>(path: P) => Route<P>\n",
            "const view = (\n  <div>\n    <Cart>empty</Cart>\n  </div>\n)\n",
            "interface Get {\n  <P>(path: P): Route<P>;\n  <Q>(path: Q): Route<Q>;\n}\n",
        ] {
            let ended = ended(source);
            assert!(ended.is_none(), "{ended:?}");
        }
    }
}
