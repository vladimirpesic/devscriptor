//! Kotlin's constructors on the line below their class's name, with more than
//! one modifier (`internal actual constructor(…)`): the grammar takes the class
//! to end with its name, and does not understand what follows.

/// `content` without the modifiers of such constructors; `None` when it has
/// none.
pub(super) fn without_modifiers(content: &str) -> Option<String> {
    let mut out: Option<String> = None;
    // The last line of code above.
    let mut above = "";
    let mut at = 0;
    for line in content.split_inclusive('\n') {
        let start = at + line.len() - line.trim_start().len();
        at += line.len();
        let code = line.trim();
        if code.is_empty() || code.starts_with("//") {
            continue;
        }
        if ends_with_class_name(above)
            && let Some(modifiers) = code.find("constructor(")
            && modifiers > 0
            && code[..modifiers].split_whitespace().all(is_modifier)
        {
            out.get_or_insert_with(|| content.to_string())
                .replace_range(start..start + modifiers, &" ".repeat(modifiers));
        }
        above = code;
    }
    out
}

/// Whether `code` declares a class and says no more than its name and its type
/// parameters.
fn ends_with_class_name(code: &str) -> bool {
    let mut words = code.split_whitespace().skip_while(|word| *word != "class");
    words.next().is_some() && words.next().is_some() && !code.contains(['(', '{', ':', '='])
}

/// Whether `word` may be before a constructor: a visibility, `actual`,
/// `expect`, or an annotation.
fn is_modifier(word: &str) -> bool {
    matches!(
        word,
        "public" | "private" | "protected" | "internal" | "actual" | "expect"
    ) || word.strip_prefix('@').is_some_and(|name| {
        name.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | ':'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_constructor_below_its_class_loses_its_modifiers() {
        let source = "internal actual open class Bytes<T>\n  internal actual constructor(\n  val data: T,\n)\n";
        let read = without_modifiers(source).unwrap();
        assert_eq!(read.len(), source.len());
        assert_eq!(
            read.split_whitespace().collect::<Vec<_>>().join(" "),
            "internal actual open class Bytes<T> constructor( val data: T, )"
        );
    }

    #[test]
    fn a_constructor_in_a_class_keeps_them() {
        for source in [
            "class Bytes {\n  internal actual constructor(size: Int)\n}\n",
            "class Bytes internal actual constructor(\n  val data: Int,\n)\n",
            "class Bytes\n\nfun of() = Bytes()\n",
        ] {
            assert_eq!(without_modifiers(source), None, "{source}");
        }
    }
}
