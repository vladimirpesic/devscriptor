//! C's macros, seen as the parser must: gone.
//!
//! A macro that stands for a specifier, an attribute or a whole line
//! (`FMT_API void print();`, `class QT_EXPORT Widget`, `Q_OBJECT`) is no part
//! of the language's grammar, so a parser that does not expand it reads the
//! declaration around it wrong: its class's end is lost, and with it which
//! class each method is a member of. [`blanked`] puts spaces in their place,
//! which leaves every other byte where it was, and `enum` in the place of the
//! macros Apple's frameworks declare theirs with (`NS_ENUM(NSInteger, Status)`).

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
    /// An enum's names.
    Names,
    /// A function's body, an initializer.
    Code,
}

/// `content` with the macros in its declarations replaced with as many spaces;
/// `None` when it has none.
pub(super) fn blanked(content: &str) -> Option<Blanked<'_>> {
    let (tokens, conditionals) = tokens(content);
    let mut conditionals = conditionals.into_iter().peekable();
    // The blocks that each conditional the token is in starts in.
    let mut started: Vec<Vec<Block>> = Vec::new();
    let types = declared_types(&tokens);
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut called = Vec::new();
    let mut enums: Vec<usize> = Vec::new();
    let mut previous: Option<usize> = None;
    let mut blocks: Vec<Block> = Vec::new();
    // The tokens of the statement read, without its macros.
    let mut header: Vec<&str> = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        let token = &tokens[at];
        // One branch of a conditional is read, so each starts in the same.
        while let Some((_, part)) = conditionals.next_if(|(before, _)| *before <= at) {
            match part {
                Part::If => started.push(blocks.clone()),
                Part::Else => {
                    if let Some(started) = started.last() {
                        blocks.clone_from(started);
                    }
                }
                Part::End => {
                    started.pop();
                }
            }
        }
        let block = blocks.last().copied().unwrap_or(Block::Declarations);
        let end = if is_macro(token.text) {
            macro_end(&tokens, at)
        } else {
            at + 1
        };
        if text(&tokens, end) == "{"
            && let Some(name) = declares_enum(&tokens, at, end)
        {
            if let Some(typedef) = previous
                && tokens[typedef].text == "typedef"
            {
                out.push(tokens[typedef].start..token.start);
            }
            enums.push(token.start);
            let close = tokens[end - 1].start;
            match name {
                Some(name) => {
                    out.push(token.start..name.start);
                    out.push(close..close + 1);
                }
                None => out.push(token.start..close + 1),
            }
            header.push("enum");
            previous = Some(end - 1);
            at = end;
            continue;
        }
        if block == Block::Names
            && end > at + 1
            && matches!(
                previous.map_or("", |previous| tokens[previous].text),
                "{" | ","
            )
            && matches!(text(&tokens, end), "," | "}")
        {
            // `OPTION(OPTION_URL, STRING, 1),` in an enum is one of its names,
            // and `STATUS(open),` more than can be told.
            let name = &tokens[at + 2];
            let is_named = is_macro(name.text) && matches!(text(&tokens, at + 3), "," | ")");
            let close = &tokens[end - 1];
            if is_named {
                out.push(token.start..name.start);
                out.push(name.start + name.text.len()..close.start + 1);
                previous = Some(at + 2);
                at = end;
            } else {
                let comma = usize::from(text(&tokens, end) == ",");
                let last = &tokens[end - 1 + comma];
                out.push(token.start..last.start + 1);
                at = end + comma;
            }
            continue;
        }
        // Objective-C's methods and directives end no statement above them.
        if token.starts_line && matches!(token.text, "-" | "+" | "@") {
            header.clear();
        }
        if stands_apart(&tokens, previous, at, end, &types, block)
            || (is_macro(token.text) && is_remark(&tokens, previous, end, block, &header))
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
    for at in enums {
        bytes[at..at + 4].copy_from_slice(b"enum");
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
    // `struct Cart open(int id) {` is a function.
    let is_code = header.iter().any(|token| matches!(*token, "(" | "="));
    if header.contains(&"enum") && !is_code {
        Block::Names
    } else if declares && !is_code {
        Block::Declarations
    } else {
        Block::Code
    }
}

/// Whether the macro at `at..end` declares an enum, as Apple's do, and its name
/// if it has one: `Status` of `NS_ENUM(NSInteger, Status)`.
fn declares_enum<'t, 'a>(
    tokens: &'t [Token<'a>],
    at: usize,
    end: usize,
) -> Option<Option<&'t Token<'a>>> {
    let is_one = matches!(
        tokens[at].text,
        "NS_ENUM"
            | "NS_OPTIONS"
            | "NS_CLOSED_ENUM"
            | "NS_ERROR_ENUM"
            | "CF_ENUM"
            | "CF_OPTIONS"
            | "CF_CLOSED_ENUM"
    );
    if !is_one || end < at + 4 {
        return None;
    }
    Some((text(tokens, end - 3) == ",").then(|| &tokens[end - 2]))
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
    if is_convention(tokens, previous, at, end, block) {
        return true;
    }
    // `BOOL CALLBACK Proc(int id);`
    if !has_arguments && is_convention(tokens, Some(at), end, macro_end(tokens, end), block) {
        return false;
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

/// Whether the macro that ends before `end` says more of the name before it:
/// of one of an enum's (`RED DEPRECATED("a") = 1`), or of an Objective-C method
/// or property, whose `header` is read (`- (void)run DEPRECATED("a");`).
fn is_remark(
    tokens: &[Token],
    previous: Option<usize>,
    end: usize,
    block: Block,
    header: &[&str],
) -> bool {
    let Some(previous) = previous.map(|previous| &tokens[previous]) else {
        return false;
    };
    let after = text(tokens, end);
    if block == Block::Names {
        return previous.is_word()
            && !matches!(previous.text, "enum")
            && matches!(after, "=" | "," | "}");
    }
    let is_objective_c =
        matches!(header, ["-" | "+", "(", ..] | ["@", "property", ..]) && !header.contains(&"=");
    is_objective_c && (previous.is_word() || previous.text == ")") && after == ";"
}

/// Whether the macro at `at..end` says how a function is called, or more of it:
/// between the type it returns and its name (`void APIENTRY draw(int id);`,
/// `int DEPRECATED("a") draw(int id);`), or before the name of a pointer to one
/// (`void (APIENTRY *draw)(int id);`).
fn is_convention(
    tokens: &[Token],
    previous: Option<usize>,
    at: usize,
    end: usize,
    block: Block,
) -> bool {
    let Some(previous) = previous.map(|previous| &tokens[previous]) else {
        return false;
    };
    let name = text(tokens, at);
    if !is_macro(name) || (end == at + 1 && !CONVENTIONS.iter().any(|end| name.ends_with(end))) {
        return false;
    }
    if previous.text == "(" {
        let name = end + usize::from(text(tokens, end) == "*");
        return tokens.get(name).is_some_and(Token::is_word)
            && text(tokens, name + 1) == ")"
            && text(tokens, name + 2) == "(";
    }
    block == Block::Declarations
        && (previous.is_word() || matches!(previous.text, "*" | "&"))
        && !matches!(
            previous.text,
            "static" | "inline" | "extern" | "virtual" | "friend" | "const" | "typedef" | "else"
        )
        && tokens.get(end).is_some_and(Token::is_word)
        && matches!(text(tokens, end + 1), "(" | "::")
}

/// How the names of the macros that say how a function is called end.
const CONVENTIONS: [&str; 10] = [
    "APIENTRY",
    "APIENTRYP",
    "CALLBACK",
    "WINAPI",
    "STDCALL",
    "CDECL",
    "FASTCALL",
    "VECTORCALL",
    "JNICALL",
    "STDMETHODCALLTYPE",
];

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
/// is of a function's parameters, or of a pointer to one's (`void (^done)(int)`),
/// not of an `if`'s condition.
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
                    let is_pointer = at >= 4
                        && text(tokens, at - 1) == ")"
                        && tokens[at - 2].is_word()
                        && matches!(text(tokens, at - 3), "*" | "^");
                    return is_pointer
                        || at.checked_sub(1).is_some_and(|name| {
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

/// A directive of a conditional.
#[derive(Debug, Clone, Copy)]
enum Part {
    /// `#if`, `#ifdef`, `#ifndef`.
    If,
    /// `#else`, `#elif`.
    Else,
    /// `#endif`.
    End,
}

/// The tokens of `content`: words, numbers, literals and single punctuation
/// marks but `::` and `->`. Comments and preprocessor lines have none; those of
/// conditionals are told apart, each with the place of the token after it.
fn tokens(content: &str) -> (Vec<Token<'_>>, Vec<(usize, Part)>) {
    let bytes = content.as_bytes();
    let mut found = Vec::new();
    let mut conditionals = Vec::new();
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
                let directive = rest[1..].trim_start_matches([' ', '\t']);
                let part = match directive {
                    _ if directive.starts_with("if") => Some(Part::If),
                    _ if directive.starts_with("el") => Some(Part::Else),
                    _ if directive.starts_with("endif") => Some(Part::End),
                    _ => None,
                };
                conditionals.extend(part.map(|part| (found.len(), part)));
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
    (found, conditionals)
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
            ("BOOL CALLBACK Proc(int a) {}", "BOOL Proc(int a) {}"),
            (
                "extern void GLAPIENTRY glEnd(GLenum);\nWINGDIAPI const char *APIENTRY name(void);",
                "extern void glEnd(GLenum); const char * name(void);",
            ),
            (
                "API code OLD(7.5, \"b\") add(int a);\nstatic LIST(int) all(void);",
                "code add(int a); static LIST(int) all(void);",
            ),
            (
                "typedef void (APIENTRYP DRAW)(int);\ntypedef BOOL (WINAPI *OPEN)(int);",
                "typedef void ( DRAW)(int); typedef BOOL ( *OPEN)(int);",
            ),
            (
                "enum Color {\n  RED OLD(8.0, \"b\") = 1,\n  GREEN HIDDEN,\n  BLUE OLD(1, \"\")\n};",
                "enum Color { RED = 1, GREEN , BLUE };",
            ),
            (
                "enum Option {\n  OPTION(OPTION_URL, STRING, 1),\n  STATUS(open),\n  OPTION(OPTION_LAST)\n};",
                "enum Option { OPTION_URL , OPTION_LAST };",
            ),
            (
                "int f() {\n#ifdef A\n  if (a) {\n#else\n  if (b) {\n#endif\n  }\n}\nAPI int b;",
                "int f() { #ifdef A if (a) { #else if (b) { #endif } } int b;",
            ),
            (
                "@optional\n- (void)run:(int)a OLD(\"b\", ios(8.0));\n@property (copy) id b OLD(\"c\");\n",
                "@optional - (void)run:(int)a ; @property (copy) id b ;",
            ),
            (
                "typedef void (^Done)(int id) API_AVAILABLE(ios(10), macosx(10.12));",
                "typedef void (^Done)(int id) ;",
            ),
            (
                "typedef NS_ENUM(NSInteger, Status) {\n  Open = -1,\n};\nNS_OPTIONS(NSUInteger) { A };",
                "enum Status { Open = -1, }; enum { A };",
            ),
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
            "typedef NS_ENUM(NSInteger, Status);",
            "enum class Color {\n  RED\n};",
            "HANDLE open(DWORD mode);",
            "HANDLE Store::open(int mode) { return 0; }",
            "FILE *file;",
            "struct POINT origin;",
            "enum { FIRST\n};",
            "enum E { FIRST,\n SECOND\n};",
            "enum E { FIRST = SIZE(1), SECOND = FIRST | THIRD };",
            "- (int)run { return SIZE(1); }",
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
