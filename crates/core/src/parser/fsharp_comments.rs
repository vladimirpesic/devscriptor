//! F#'s comments at the end of a line, kept out of tree-sitter's way.
//!
//! F# is read by its indentation, which tree-sitter-fsharp's scanner takes from
//! what follows a `=`, `->` or `with`. A comment there (`type Cart() = // …`)
//! is taken for it: the type's block ends before it starts, and every member in
//! it is read as an expression after the type. [`blanked`] puts spaces in the
//! place of each comment that follows code on its line, which leaves every
//! other byte where it was. A comment on a line of its own stays.

/// `content` without its comments at the end of a line; `None` when it has
/// none.
pub(super) fn blanked(content: &str) -> Option<String> {
    let bytes = content.as_bytes();
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    let mut follows_code = false;
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let rest = &content[at..];
        match byte {
            b'\n' => {
                follows_code = false;
                at += 1;
                continue;
            }
            _ if byte.is_ascii_whitespace() => {
                at += 1;
                continue;
            }
            b'/' if rest.starts_with("//") => {
                let end = at + rest.find('\n').unwrap_or(rest.len());
                if follows_code {
                    out.push(at..end);
                }
                at = end;
                continue;
            }
            // `(*)` is the multiplication operator.
            b'(' if rest.starts_with("(*") && !rest.starts_with("(*)") => {
                at += rest.find("*)").map_or(rest.len(), |end| end + 2);
                continue;
            }
            b'"' => at += string_len(rest, bytes[..at].ends_with(b"@")),
            // A character (`'a'`, `'\n'`), not a type parameter (`'T`).
            b'\'' => {
                at += match rest.as_bytes() {
                    [_, b'\\', _, b'\'', ..] => 4,
                    [_, _, b'\'', ..] => 3,
                    _ => 1,
                }
            }
            _ => at += rest.chars().next().map_or(1, char::len_utf8),
        }
        follows_code = true;
    }
    if out.is_empty() {
        return None;
    }
    let mut blanked = bytes.to_vec();
    for range in out {
        blanked[range].fill(b' ');
    }
    String::from_utf8(blanked).ok()
}

/// How long the string `text` starts with is: a triple-quoted one, a verbatim
/// one, whose quotes are doubled, or one with escapes.
fn string_len(text: &str, verbatim: bool) -> usize {
    if let Some(rest) = text.strip_prefix("\"\"\"") {
        return rest.find("\"\"\"").map_or(text.len(), |end| end + 6);
    }
    let bytes = text.as_bytes();
    let mut at = 1;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\\' if !verbatim => at += 2,
            b'"' if verbatim && bytes.get(at + 1) == Some(&b'"') => at += 2,
            b'"' => return at + 1,
            _ => at += 1,
        }
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_comment_after_code_on_its_line_goes() {
        let source = "type Cart() = // a cart\n    // its total\n    member _.Total = \"//\" // of \
                      'all\n    let q = '\"' // x\n    let v = @\"c:\\\" // y\n    \
                      let t = \"\"\"a \" // \"\"\" // z\n    (* // *) let u: 'T = f\n";
        let blanked = blanked(source).expect("it has comments after code");
        assert_eq!(blanked.len(), source.len());
        let lines: Vec<&str> = blanked.lines().map(str::trim_end).collect();
        assert_eq!(
            lines,
            [
                "type Cart() =",
                "    // its total",
                "    member _.Total = \"//\"",
                "    let q = '\"'",
                "    let v = @\"c:\\\"",
                "    let t = \"\"\"a \" // \"\"\"",
                "    (* // *) let u: 'T = f",
            ]
        );
        assert_eq!(super::blanked("// one\nlet a = \"http://x\"\n"), None);
    }
}
