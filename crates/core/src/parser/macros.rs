//! C's macros, seen as the parser must: gone.
//!
//! A macro that stands for a specifier, an attribute or a whole line
//! (`FMT_API void print();`, `class QT_EXPORT Widget`, `Q_OBJECT`) is no part
//! of the language's grammar, so a parser that does not expand it reads the
//! declaration around it wrong: its class's end is lost, and with it which
//! class each method is a member of. [`blanked`] puts spaces in their place,
//! which leaves every other byte where it was.

use std::collections::HashSet;
use std::ops::Range;

/// A token of a C-like source, as far as finding macros takes.
#[derive(Debug, Clone, Copy)]
struct Token<'a> {
    text: &'a str,
    start: usize,
    /// The line it is on, 1-based.
    line: u32,
    /// Whether it is the first on its line.
    starts_line: bool,
}

impl Token<'_> {
    fn is_word(&self) -> bool {
        self.text
            .starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
    }
}

/// A source without the macros in its declarations.
pub(super) struct Blanked<'a> {
    /// The source, as many spaces in each macro's place.
    pub(super) content: String,
    /// The macros called (`UCLASS(Abstract)`), each with its line, 1-based.
    pub(super) called: Vec<(&'a str, u32)>,
}

/// What the brace a token is in is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Block {
    /// A file, a namespace or a type, which hold declarations.
    Declarations,
    /// A function's body, an initializer, an enum's names.
    Code,
}

/// `content` with the macros in its declarations replaced with as many spaces;
/// `None` when it has none.
pub(super) fn blanked(content: &str) -> Option<Blanked<'_>> {
    let tokens = tokens(content);
    let types = declared_types(&tokens);
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut called = Vec::new();
    let mut previous: Option<usize> = None;
    let mut blocks: Vec<Block> = Vec::new();
    // The tokens of the statement read, without its macros.
    let mut header: Vec<&str> = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        let token = &tokens[at];
        let block = blocks.last().copied().unwrap_or(Block::Declarations);
        let end = if is_macro(token.text) {
            macro_end(&tokens, at)
        } else {
            at + 1
        };
        if stands_apart(&tokens, previous, at, end, &types, block)
            || (block == Block::Declarations && is_statement(&tokens, previous, at, end))
        {
            let last = &tokens[end - 1];
            out.push(token.start..last.start + last.text.len());
            if end > at + 1 {
                called.push((token.text, token.line));
            }
            at = end;
            continue;
        }
        match token.text {
            "{" => blocks.push(block_of(&header)),
            "}" => {
                blocks.pop();
            }
            _ => {}
        }
        if matches!(token.text, "{" | "}" | ";") {
            header.clear();
        } else {
            header.push(token.text);
        }
        previous = Some(at);
        at += 1;
    }
    if out.is_empty() {
        return None;
    }
    let mut bytes = content.as_bytes().to_vec();
    for range in out {
        for byte in &mut bytes[range] {
            if !matches!(byte, b'\n' | b'\r') {
                *byte = b' ';
            }
        }
    }
    // Tokens are cut at character boundaries, so whole characters went.
    Some(Blanked {
        content: String::from_utf8(bytes).ok()?,
        called,
    })
}

/// The block that the brace after `header` opens: `class Cart : Base`,
/// `namespace shop`, `extern "C"`, else code.
fn block_of(header: &[&str]) -> Block {
    let declares = header
        .iter()
        .any(|token| matches!(*token, "class" | "struct" | "union" | "namespace" | "\"C\""));
    // `struct Cart open(int id) {` is a function, and an `enum class` holds
    // names.
    if declares
        && !header
            .iter()
            .any(|token| matches!(*token, "(" | "=" | "enum"))
    {
        Block::Declarations
    } else {
        Block::Code
    }
}

/// Whether the macro at `at..end` is all of a statement: `DISALLOW_COPY(Cart);`
/// is a declaration of nothing where declarations are.
fn is_statement(tokens: &[Token], previous: Option<usize>, at: usize, end: usize) -> bool {
    end > at + 1
        && is_macro(tokens[at].text)
        && text(tokens, end) == ";"
        && matches!(
            previous.map_or("", |previous| tokens[previous].text),
            "" | ";" | "{" | "}" | ":" | ")"
        )
}

/// Whether `name` is written as macros are: capitals, digits and underscores,
/// three or more, as no type parameter is.
pub(super) fn is_macro(name: &str) -> bool {
    name.len() > 2
        && name.starts_with(|c: char| c.is_ascii_uppercase() || c == '_')
        && name.contains(|c: char| c.is_ascii_uppercase())
        && name
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// The end of the macro at `at`, its arguments included.
fn macro_end(tokens: &[Token], at: usize) -> usize {
    if text(tokens, at + 1) == "(" {
        closing(tokens, at + 1, "(", ")").map_or(at + 1, |close| close + 1)
    } else {
        at + 1
    }
}

fn text<'a>(tokens: &[Token<'a>], at: usize) -> &'a str {
    tokens.get(at).map_or("", |token| token.text)
}

/// The token closing the bracket at `open`.
fn closing(tokens: &[Token], open: usize, opens: &str, closes: &str) -> Option<usize> {
    /// Longer arguments are a body, not a macro's.
    const MAX_TOKENS: usize = 512;
    let mut depth = 0usize;
    for (at, token) in tokens.iter().enumerate().skip(open).take(MAX_TOKENS) {
        if token.text == opens {
            depth += 1;
        } else if token.text == closes {
            depth -= 1;
            if depth == 0 {
                return Some(at);
            }
        }
    }
    None
}

/// The classes, structs and unions the tokens declare, whose constructors
/// have no type before their name.
fn declared_types<'a>(tokens: &[Token<'a>]) -> HashSet<&'a str> {
    (0..tokens.len())
        .filter(|&at| matches!(tokens[at].text, "class" | "struct" | "union"))
        .filter_map(|at| {
            let mut name = at + 1;
            while is_macro(text(tokens, name))
                && tokens
                    .get(macro_end(tokens, name))
                    .is_some_and(Token::is_word)
            {
                name = macro_end(tokens, name);
            }
            tokens.get(name).filter(|token| token.is_word())
        })
        .map(|token| token.text)
        .collect()
}

/// Whether the macro at `at..end` (or, in the kernel's way, the lower-case
/// `__init`) is no part of the declaration around it, after `previous`, in a
/// `block`.
fn stands_apart(
    tokens: &[Token],
    previous: Option<usize>,
    at: usize,
    end: usize,
    types: &HashSet<&str>,
    block: Block,
) -> bool {
    let before = previous.map_or("", |previous| tokens[previous].text);
    let after = text(tokens, end);
    if !is_macro(tokens[at].text) {
        return is_annotation(tokens[at].text)
            && previous.is_some_and(|previous| {
                tokens[previous].is_word() || matches!(tokens[previous].text, "*" | "&")
            })
            && (tokens.get(end).is_some_and(Token::is_word) || after == "*");
    }
    let has_arguments = end > at + 1;
    // `class QT_EXPORT Widget {`, not `struct POINT origin;`.
    if matches!(before, "class" | "struct" | "union" | "enum") {
        return tokens.get(end).is_some_and(Token::is_word)
            && (before == "class"
                || matches!(text(tokens, end + 1), "{" | ":" | "final" | "<" | "::"));
    }
    // `void close() FMT_NOEXCEPT;`
    if let Some(previous) = previous
        && (before == ")" || matches!(before, "const" | "noexcept" | "override"))
        && matches!(after, "{" | ";" | "=" | ":" | "->" | "override" | "final")
    {
        return closes_parameters(tokens, previous);
    }
    // `Q_OBJECT`, `UCLASS(Abstract)`, on a line of its own.
    let ends_line = tokens.get(end).is_none_or(|token| token.starts_line);
    if tokens[at].starts_line
        && ends_line
        && matches!(before, "" | ";" | "{" | "}" | ":")
        && !matches!(
            after,
            "{" | ";"
                | "="
                | "."
                | ","
                | "->"
                | "("
                | ")"
                | "+"
                | "-"
                | "|"
                | "&"
                | "?"
                | ":"
                | "<<"
        )
    {
        // The last of an enum's names is one of it; `UV_PRIVATE_FIELDS`, last in
        // a struct, stands for more of its members.
        return has_arguments || after != "}" || before == ";" || block == Block::Declarations;
    }
    !matches!(before, "." | "->" | "::") && declares(tokens, end, types)
}

/// Whether what starts at `at` is a whole declaration: a specifier, a
/// destructor, a type and the name it is of (`std::string name`), or the
/// constructor of one of `types`. Else a macro before it is its type, as
/// `DWORD` is in `DWORD count`.
fn declares(tokens: &[Token], at: usize, types: &HashSet<&str>) -> bool {
    let Some(first) = tokens.get(at) else {
        return false;
    };
    if first.text == "~" {
        return true;
    }
    if !first.is_word() {
        return false;
    }
    if matches!(
        first.text,
        "static"
            | "inline"
            | "virtual"
            | "explicit"
            | "extern"
            | "friend"
            | "typedef"
            | "using"
            | "namespace"
            | "template"
            | "constexpr"
            | "consteval"
            | "class"
            | "struct"
            | "enum"
            | "union"
            | "void"
            | "auto"
    ) {
        return true;
    }
    if text(tokens, at + 1) == "(" && types.contains(first.text) {
        return true;
    }
    if first.text == "operator" {
        return tokens.get(at + 1).is_some_and(Token::is_word);
    }
    // The type: a name, its arguments, and the names it is in.
    let mut next = at + 1;
    loop {
        if text(tokens, next) == "<" {
            match closing(tokens, next, "<", ">") {
                Some(close) => next = close + 1,
                None => return false,
            }
        }
        if text(tokens, next) != "::" {
            break;
        }
        next += 2;
    }
    while matches!(text(tokens, next), "*" | "&") {
        next += 1;
        if tokens.get(next).is_some_and(Token::is_word) {
            return true;
        }
    }
    tokens.get(next).is_some_and(Token::is_word)
}

/// Whether the parenthesis closed at `close`, or before the specifier there,
/// is of a function's parameters, not of an `if`'s condition.
fn closes_parameters(tokens: &[Token], close: usize) -> bool {
    let Some(close) = (0..=close).rev().find(|&at| tokens[at].text == ")") else {
        return false;
    };
    let mut depth = 0usize;
    for at in (0..=close).rev() {
        match tokens[at].text {
            ")" => depth += 1,
            "(" => {
                depth -= 1;
                if depth == 0 {
                    return at.checked_sub(1).is_some_and(|name| {
                        tokens[name].is_word()
                            && !matches!(tokens[name].text, "if" | "while" | "for" | "switch")
                    });
                }
            }
            "{" | "}" => return false,
            _ => {}
        }
    }
    false
}

/// Whether `name` is an annotation of the Linux kernel's kind (`__init`,
/// `__user`), and none of a compiler's own words.
fn is_annotation(name: &str) -> bool {
    name.strip_prefix("__").is_some_and(|rest| {
        !rest.is_empty()
            && !rest.ends_with("__")
            && rest.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            && !matches!(
                rest,
                "attribute"
                    | "declspec"
                    | "asm"
                    | "typeof"
                    | "inline"
                    | "restrict"
                    | "extension"
                    | "volatile"
                    | "const"
                    | "signed"
                    | "global"
                    | "device"
                    | "host"
                    | "shared"
                    | "constant"
                    | "managed"
                    | "thread"
                    | "block"
                    | "weak"
                    | "strong"
                    | "bridge"
                    | "kindof"
                    | "nullable"
                    | "nonnull"
            )
    })
}

/// The tokens of `content`: words, numbers, literals and single punctuation
/// marks but `::` and `->`. Comments and preprocessor lines have none.
fn tokens(content: &str) -> Vec<Token<'_>> {
    let bytes = content.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    let mut starts_line = true;
    let (mut line, mut counted) = (1, 0);
    while let Some(&byte) = bytes.get(at) {
        let rest = &content[at..];
        let len = match byte {
            b'\n' => {
                starts_line = true;
                at += 1;
                continue;
            }
            _ if byte.is_ascii_whitespace() => {
                at += 1;
                continue;
            }
            b'#' if starts_line => {
                at += directive_len(rest);
                continue;
            }
            b'/' if rest.starts_with("//") => {
                at += rest.find('\n').unwrap_or(rest.len());
                continue;
            }
            b'/' if rest.starts_with("/*") => {
                at += rest.find("*/").map_or(rest.len(), |end| end + 2);
                continue;
            }
            b'"' | b'\'' => super::language_config::quoted_len(rest),
            b':' if rest.starts_with("::") => 2,
            b'-' if rest.starts_with("->") => 2,
            _ if byte.is_ascii_alphanumeric() || byte == b'_' => rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(rest.len()),
            _ => rest.chars().next().map_or(1, char::len_utf8),
        };
        line += content[counted..at].matches('\n').count();
        counted = at;
        found.push(Token {
            text: &rest[..len],
            start: at,
            line: u32::try_from(line).unwrap_or(u32::MAX),
            starts_line,
        });
        starts_line = false;
        at += len;
    }
    found
}

/// How long the preprocessor line `text` starts with is, with the lines it
/// goes on to and any comment that ends beyond it.
fn directive_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\n' => return at,
            b'\\' if bytes.get(at + 1) == Some(&b'\r') => at += 3,
            b'\\' => at += 2,
            b'/' if text[at..].starts_with("/*") => {
                at += text[at..].find("*/").map_or(text.len(), |end| end + 2);
            }
            b'/' if text[at..].starts_with("//") => {
                at += text[at..].find('\n').unwrap_or(text.len());
            }
            _ => at += 1,
        }
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is left of each source, its runs of spaces made one.
    fn left(source: &str) -> String {
        let blanked = blanked(source).map_or_else(|| source.to_string(), |without| without.content);
        assert_eq!(blanked.len(), source.len(), "every byte keeps its place");
        blanked.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_macro_that_is_no_part_of_a_declaration_goes() {
        for (source, expected) in [
            ("FMT_API void print();", "void print();"),
            (
                "FMT_CONSTEXPR auto next(int id) -> int { return id; }",
                "auto next(int id) -> int { return id; }",
            ),
            (
                "static FMT_INLINE std::string name(Order* o);",
                "static std::string name(Order* o);",
            ),
            (
                "class QT_EXPORT(4) Widget : public Base {\n  Q_OBJECT\n public:\n  \
                 API explicit Widget(int id);\n  API Widget(Widget&& o) NOEXCEPT;\n  API ~Widget();\n};",
                "class Widget : public Base { public: explicit Widget(int id); \
                 Widget(Widget&& o) ; ~Widget(); };",
            ),
            (
                "UCLASS(Abstract, meta = (A = 1))\nclass Actor;",
                "class Actor;",
            ),
            (
                "class Cart {\n  DISALLOW_COPY(Cart);\n  int a;\n};\nEXPORT_SYMBOL(start);",
                "class Cart { ; int a; }; ;",
            ),
            ("BEGIN_NAMESPACE\nint a;\nEND_NAMESPACE\n", "int a;"),
            (
                "static int __init start(void) {}",
                "static int start(void) {}",
            ),
            ("int read(char __user *buf);", "int read(char *buf);"),
            ("BOOL CALLBACK Proc(int a) {}", "CALLBACK Proc(int a) {}"),
            (
                "struct req {\n  REQ_FIELDS\n  int a;\n  PRIVATE_FIELDS\n};\nstruct b {\n  REQ_FIELDS\n};",
                "struct req { int a; }; struct b { };",
            ),
        ] {
            assert_eq!(left(source), expected, "{source}");
        }
    }

    #[test]
    fn a_macro_called_in_a_declaration_is_told_with_its_line() {
        let without = blanked("/* a */\nUCLASS(Abstract)\nclass API Cart {\n  DISALLOW(Cart);\n};")
            .expect("it has macros");
        assert_eq!(without.called, [("UCLASS", 2), ("DISALLOW", 4)]);
    }

    #[test]
    fn a_macro_that_is_a_type_a_value_or_a_call_stays() {
        for source in [
            "DWORD count = 0;",
            "enum class Color {\n  RED\n};",
            "HANDLE open(DWORD mode);",
            "HANDLE Store::open(int mode) { return 0; }",
            "FILE *file;",
            "struct POINT origin;",
            "enum { FIRST\n};",
            "enum E { FIRST,\n SECOND\n};",
            "int size = MAX_SIZE;",
            "if (done) RETURN_OK;",
            "TEST(Cart, Total)\n{ run(); }",
            "void run() { CHECK(a == b); }",
            "return MIN(a, b);",
            "const char* kind = PREFIX \"x\";",
            "template <typename T, int N> T first();",
            "__attribute__((unused)) int a;",
            "#define API __declspec(dllexport)\nint a;",
            "// FMT_API void old();\nint a;",
            "puts(\"FMT_API void x\");",
        ] {
            assert!(blanked(source).is_none(), "{source}");
        }
    }
}
